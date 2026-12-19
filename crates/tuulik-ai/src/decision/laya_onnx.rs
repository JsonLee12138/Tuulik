//! Zero-Python in-process `Laya` ONNX Runtime inference engine (`ort-local`
//! feature).
//!
//! Uses `ort` (`load-dynamic`) and pure-Rust `tokenizers` so no compile-time C++
//! ONNX download is required and zero `unsafe` code is written in `tuulik-ai`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use ort::session::Session;
use ort::value::Tensor;
use serde::Deserialize;
use tokenizers::Tokenizer;

use crate::error::AiError;

static ORT_INITIALIZED: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();

/// Paths required to load an on-disk `Laya` ONNX model + tokenizer + runtime.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayaOnnxConfig {
    pub model_path: PathBuf,
    pub tokenizer_path: PathBuf,
    pub config_path: PathBuf,
    pub ort_dylib_path: PathBuf,
}

/// Structured discrete-choice output from [`LayaOnnxEngine::classify_choice`].
#[derive(Clone, Debug, PartialEq)]
pub struct LayaChoiceResult {
    pub chosen_index: usize,
    pub confidence: f64,
    pub scores: Vec<f64>,
}

#[derive(Clone, Debug, Deserialize)]
struct RlAgentConfigFile {
    #[serde(default = "default_max_len")]
    max_len: usize,
    #[serde(default)]
    temperature: Vec<f32>,
}

const fn default_max_len() -> usize {
    1024
}

impl Default for RlAgentConfigFile {
    fn default() -> Self {
        Self {
            max_len: default_max_len(),
            temperature: vec![1.0],
        }
    }
}

/// Thread-safe in-process ONNX inference wrapper for `laya-multilingual-onnx`.
pub struct LayaOnnxEngine {
    session: Mutex<Session>,
    tokenizer: Tokenizer,
    max_len: usize,
    choice_temperature: f32,
    cls_id: i64,
    sep_id: i64,
    mask_id: i64,
}

impl std::fmt::Debug for LayaOnnxEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LayaOnnxEngine")
            .field("max_len", &self.max_len)
            .field("choice_temperature", &self.choice_temperature)
            .finish_non_exhaustive()
    }
}

impl LayaOnnxEngine {
    /// Load ONNX Runtime dynamic library (`init_from`), tokenizer, config JSON,
    /// and ONNX model session.
    pub fn load(config: &LayaOnnxConfig) -> Result<Self, AiError> {
        ensure_ort_initialized(&config.ort_dylib_path)?;

        let agent_cfg = load_agent_config(&config.config_path);
        let max_len = agent_cfg.max_len.clamp(64, 4096);
        let choice_temperature = agent_cfg
            .temperature
            .first()
            .copied()
            .filter(|t| t.is_finite() && *t > 0.0)
            .unwrap_or(1.0);

        let tokenizer =
            Tokenizer::from_file(&config.tokenizer_path).map_err(|err| {
                AiError::InvalidConfig(format!(
                    "failed loading Laya tokenizer `{}`: {err}",
                    config.tokenizer_path.display()
                ))
            })?;

        let cls_id =
            resolve_special_token_id(&tokenizer, &["[CLS]", "<s>"], 101);
        let sep_id =
            resolve_special_token_id(&tokenizer, &["[SEP]", "</s>"], 102);
        let mask_id =
            resolve_special_token_id(&tokenizer, &["[MASK]", "<mask>"], 103);

        let builder =
            Session::builder().map_err(|err| AiError::Unavailable {
                provider: "laya-onnx".to_owned(),
                reason: format!("failed creating ONNX session builder: {err}"),
            })?;
        let mut builder = builder.with_intra_threads(2).map_err(|err| {
            AiError::Unavailable {
                provider: "laya-onnx".to_owned(),
                reason: format!("failed configuring ONNX threads: {err}"),
            }
        })?;
        let session =
            builder
                .commit_from_file(&config.model_path)
                .map_err(|err| AiError::Unavailable {
                    provider: "laya-onnx".to_owned(),
                    reason: format!(
                        "failed loading Laya ONNX model `{}`: {err}",
                        config.model_path.display()
                    ),
                })?;

        Ok(Self {
            session: Mutex::new(session),
            tokenizer,
            max_len,
            choice_temperature,
            cls_id,
            sep_id,
            mask_id,
        })
    }

    /// Run a discrete choice query across `options`, returning the highest
    /// probability option index and full softmax distribution.
    pub fn classify_choice(
        &self,
        instructions: &str,
        options: &[String],
        content: &str,
    ) -> Result<LayaChoiceResult, AiError> {
        if options.is_empty() {
            return Err(AiError::InvalidConfig(
                "classify_choice requires at least one option".to_owned(),
            ));
        }

        let encoded = build_choice_inputs(
            &self.tokenizer,
            self.max_len,
            self.cls_id,
            self.sep_id,
            self.mask_id,
            instructions,
            options,
            content,
        )?;

        let seq_len = encoded.input_ids.len();
        let num_opts = encoded.marker_pos.len();
        let attention_mask = vec![1_i64; seq_len];
        let marker_mask = vec![true; num_opts];
        let qtype = vec![0_i64];

        let t_ids = Tensor::from_array(([1_usize, seq_len], encoded.input_ids))
            .map_err(map_ort_err)?;
        let t_attn = Tensor::from_array(([1_usize, seq_len], attention_mask))
            .map_err(map_ort_err)?;
        let t_mpos =
            Tensor::from_array(([1_usize, num_opts], encoded.marker_pos))
                .map_err(map_ort_err)?;
        let t_mmask = Tensor::from_array(([1_usize, num_opts], marker_mask))
            .map_err(map_ort_err)?;
        let t_qtype =
            Tensor::from_array(([1_usize], qtype)).map_err(map_ort_err)?;

        let logits_slice: Vec<f32> = {
            let mut session =
                self.session.lock().map_err(|_| AiError::Unavailable {
                    provider: "laya-onnx".to_owned(),
                    reason: "ONNX session lock poisoned".to_owned(),
                })?;
            let outputs = session
                .run(ort::inputs![
                    "input_ids" => t_ids,
                    "attention_mask" => t_attn,
                    "marker_pos" => t_mpos,
                    "marker_mask" => t_mmask,
                    "qtype" => t_qtype,
                ])
                .map_err(map_ort_err)?;
            let logits_val = outputs.get("logits").ok_or_else(|| {
                AiError::InvalidResponse(
                    "laya-onnx: missing `logits` output tensor".to_owned(),
                )
            })?;
            let (_, data) = logits_val
                .try_extract_tensor::<f32>()
                .map_err(map_ort_err)?;
            let out = data.iter().copied().take(num_opts).collect();
            drop(outputs);
            drop(session);
            out
        };

        if logits_slice.len() < num_opts {
            return Err(AiError::InvalidResponse(format!(
                "laya-onnx: expected at least {num_opts} logits, got {}",
                logits_slice.len()
            )));
        }

        let (chosen_index, confidence, scores) =
            softmax_with_temperature(&logits_slice, self.choice_temperature);
        Ok(LayaChoiceResult {
            chosen_index,
            confidence,
            scores,
        })
    }
}

struct EncodedChoiceInputs {
    input_ids: Vec<i64>,
    marker_pos: Vec<i64>,
}

#[expect(
    clippy::too_many_arguments,
    reason = "internal ONNX choice tensor builder keeps tokenized inputs explicit"
)]
fn build_choice_inputs(
    tokenizer: &Tokenizer,
    max_len: usize,
    cls_id: i64,
    sep_id: i64,
    mask_id: i64,
    instructions: &str,
    options: &[String],
    content: &str,
) -> Result<EncodedChoiceInputs, AiError> {
    let mut input_ids = Vec::with_capacity(256);
    let mut marker_pos = Vec::with_capacity(options.len());

    // Reserve >= 50% of `max_len` for `state: {content}` + final `[SEP]` so
    // verbose category descriptions can never crowd out the email body.
    let min_state_budget = (max_len / 2).max(16);
    let max_question_tokens = (max_len / 6).max(8);

    input_ids.push(cls_id);
    let q_enc = tokenizer
        .encode(format!("question: {instructions}"), false)
        .map_err(|err| {
            AiError::InvalidConfig(format!("tokenize error: {err}"))
        })?;
    input_ids.extend(
        q_enc
            .get_ids()
            .iter()
            .take(max_question_tokens)
            .map(|&id| i64::from(id)),
    );
    input_ids.push(sep_id);

    // Account for: `[CLS]`, question, `[SEP]`, trailing `[SEP]` after opts,
    // `min_state_budget` (including state + trailing `[SEP]`).
    let header_and_footer = input_ids
        .len()
        .saturating_add(1)
        .saturating_add(min_state_budget);
    let opts_budget = max_len.saturating_sub(header_and_footer);
    let per_opt_text_max = opts_budget
        .saturating_sub(options.len())
        .checked_div(options.len().max(1))
        .unwrap_or(0)
        .max(1);

    // Never allow options to overflow `max_len - 2` even when `options.len()` is large.
    let hard_opt_ceiling = max_len.saturating_sub(2);
    for opt in options {
        if input_ids.len() >= hard_opt_ceiling {
            break;
        }
        let pos = i64::try_from(input_ids.len()).unwrap_or(0);
        marker_pos.push(pos);
        input_ids.push(mask_id);
        let opt_enc =
            tokenizer.encode(format!(" {opt} "), false).map_err(|err| {
                AiError::InvalidConfig(format!("tokenize option error: {err}"))
            })?;
        let remaining_ceiling =
            hard_opt_ceiling.saturating_sub(input_ids.len());
        let take_n = per_opt_text_max.min(remaining_ceiling);
        input_ids.extend(
            opt_enc
                .get_ids()
                .iter()
                .take(take_n)
                .map(|&id| i64::from(id)),
        );
    }
    input_ids.push(sep_id);

    let budget = max_len.saturating_sub(input_ids.len().saturating_add(1));
    if budget > 0 {
        let s_enc = tokenizer
            .encode(format!("state: {content}"), false)
            .map_err(|err| {
                AiError::InvalidConfig(format!("tokenize state error: {err}"))
            })?;
        input_ids.extend(
            s_enc.get_ids().iter().take(budget).map(|&id| i64::from(id)),
        );
    }
    input_ids.push(sep_id);

    Ok(EncodedChoiceInputs {
        input_ids,
        marker_pos,
    })
}

fn ensure_ort_initialized(dylib_path: &Path) -> Result<(), AiError> {
    let lock = ORT_INITIALIZED.get_or_init(|| Mutex::new(None));
    let mut guard = lock.lock().map_err(|_| AiError::Unavailable {
        provider: "laya-onnx".to_owned(),
        reason: "ONNX init lock poisoned".to_owned(),
    })?;
    if guard.is_some() {
        return Ok(());
    }
    let committed = ort::init_from(dylib_path)
        .map_err(|err| AiError::Unavailable {
            provider: "laya-onnx".to_owned(),
            reason: format!(
                "failed loading ONNX Runtime dynamic library `{}`: {err}",
                dylib_path.display()
            ),
        })?
        .with_name("tuulik-laya")
        .commit();
    if !committed {
        tracing::debug!("ONNX Runtime environment was already committed");
    }
    *guard = Some(dylib_path.to_path_buf());
    drop(guard);
    Ok(())
}

fn load_agent_config(path: &Path) -> RlAgentConfigFile {
    fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<RlAgentConfigFile>(&raw).ok())
        .unwrap_or_default()
}

fn resolve_special_token_id(
    tokenizer: &Tokenizer,
    candidates: &[&str],
    fallback: i64,
) -> i64 {
    for tok in candidates {
        if let Some(id) = tokenizer.token_to_id(tok) {
            return i64::from(id);
        }
    }
    fallback
}

fn softmax_with_temperature(
    logits: &[f32],
    temperature: f32,
) -> (usize, f64, Vec<f64>) {
    if logits.is_empty() {
        return (0, 0.0, Vec::new());
    }
    let temp = if temperature.is_finite() && temperature > 0.0 {
        f64::from(temperature)
    } else {
        1.0
    };
    let scaled: Vec<f64> = logits
        .iter()
        .map(|&v| {
            let x = if v.is_finite() { f64::from(v) } else { -1e9 };
            x / temp
        })
        .collect();
    let max_val = scaled.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let exps: Vec<f64> = scaled.iter().map(|v| (v - max_val).exp()).collect();
    let sum: f64 = exps.iter().sum();
    let denom = if sum.is_finite() && sum > 0.0 {
        sum
    } else {
        1.0
    };
    let probs: Vec<f64> = exps.into_iter().map(|e| e / denom).collect();

    let mut best_idx = 0_usize;
    let mut best_prob = -1.0_f64;
    for (idx, &p) in probs.iter().enumerate() {
        if p > best_prob {
            best_prob = p;
            best_idx = idx;
        }
    }
    (best_idx, best_prob.clamp(0.0, 1.0), probs)
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "used directly as Result::map_err adapter"
)]
fn map_ort_err(err: ort::Error) -> AiError {
    AiError::Unavailable {
        provider: "laya-onnx".to_owned(),
        reason: err.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use tokenizers::AddedToken;
    use tokenizers::models::wordlevel::WordLevel;

    use super::*;

    fn test_tokenizer() -> Tokenizer {
        let mut vocab = HashMap::from([
            ("[UNK]".to_owned(), 0_u32),
            ("[CLS]".to_owned(), 1_u32),
            ("[SEP]".to_owned(), 2_u32),
            ("[MASK]".to_owned(), 3_u32),
            ("question:".to_owned(), 4_u32),
            ("state:".to_owned(), 5_u32),
            ("work".to_owned(), 6_u32),
            ("finance".to_owned(), 7_u32),
            ("invoice".to_owned(), 8_u32),
        ]);
        for i in 0..20 {
            vocab.entry(format!("tok{i}")).or_insert(20 + i);
        }
        let wl = WordLevel::builder()
            .vocab(vocab.into_iter().collect())
            .unk_token("[UNK]".to_owned())
            .build()
            .expect("wordlevel tokenizer");
        let mut tok = Tokenizer::new(wl);
        tok.add_special_tokens(&[
            AddedToken::from("[CLS]", true),
            AddedToken::from("[SEP]", true),
            AddedToken::from("[MASK]", true),
        ]);
        tok
    }

    #[test]
    fn softmax_normalizes_temperatures_and_selects_argmax() {
        let (idx, conf, scores) =
            softmax_with_temperature(&[0.5, 2.5, -1.0], 1.0);
        assert_eq!(idx, 1);
        assert!(conf > 0.85);
        let sum: f64 = scores.iter().sum();
        assert!((sum - 1.0).abs() < 1e-6);
    }

    #[test]
    fn build_choice_inputs_tracks_exact_mask_positions_and_truncates_state() {
        let tok = test_tokenizer();
        let long_state = "invoice ".repeat(50);
        let encoded = build_choice_inputs(
            &tok,
            24,
            1,
            2,
            3,
            "classify",
            &["work".to_owned(), "finance".to_owned()],
            &long_state,
        )
        .expect("encode choice");
        assert!(encoded.input_ids.len() <= 24);
        assert_eq!(encoded.input_ids[0], 1);
        assert_eq!(encoded.input_ids.last().copied(), Some(2));
        assert_eq!(encoded.marker_pos.len(), 2);
        for &pos in &encoded.marker_pos {
            assert_eq!(encoded.input_ids[pos as usize], 3);
        }
    }

    #[test]
    fn build_choice_inputs_caps_verbose_options_and_reserves_half_for_state() {
        let mut tok = test_tokenizer();
        tok.with_pre_tokenizer(Some(
            tokenizers::pre_tokenizers::whitespace::WhitespaceSplit,
        ));
        let verbose_opts: Vec<String> = (0..12)
            .map(|i| format!("category{i}: {}", "tok0 ".repeat(12)))
            .collect();
        let long_state = "invoice ".repeat(100);
        let max_len = 128;
        let encoded = build_choice_inputs(
            &tok,
            max_len,
            1,
            2,
            3,
            "classify this email accurately",
            &verbose_opts,
            &long_state,
        )
        .expect("encode verbose choice");
        assert!(encoded.input_ids.len() <= max_len);
        assert_eq!(encoded.marker_pos.len(), 12);
        // Find the `[SEP]` closing the options section.
        let last_opt_sep = encoded
            .input_ids
            .iter()
            .rposition(|&id| id == 2)
            .expect("trailing sep");
        let second_last_sep = encoded.input_ids[..last_opt_sep]
            .iter()
            .rposition(|&id| id == 2)
            .expect("options closing sep");
        let state_tokens = last_opt_sep - second_last_sep - 1;
        assert!(
            state_tokens >= max_len / 2 - 1,
            "expected >= {} state tokens, got {state_tokens}",
            max_len / 2 - 1
        );
    }
}
