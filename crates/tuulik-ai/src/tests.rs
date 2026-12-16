use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use tuulik_core::{TriageSource, Urgency};

use crate::CancelToken;
use crate::decision::{
    DecisionBackendKind, DecisionInput, DecisionOutput, DecisionSlot,
    JevApiConfig, LayaSidecarConfig, LayaSidecarSlot, SlotHealth,
};
use crate::error::AiError;
use crate::generative::{
    DirectApiConfig, DirectApiProtocol, DiscoveredModel, GenerativeSlot,
    ModelLatencyResult, StructuredPromptRequest, StructuredPromptResponse,
};
use crate::router::{AiRouter, DEFAULT_CONFIDENCE_THRESHOLD, RoutePath};

enum FakeDecisionBehavior {
    ReturnConfidence(f32),
    Offline,
    Cancelled,
}

struct FakeDecisionSlot {
    behavior: FakeDecisionBehavior,
}

impl DecisionSlot for FakeDecisionSlot {
    fn kind(&self) -> DecisionBackendKind {
        DecisionBackendKind::LayaSidecar
    }

    fn provider_name(&self) -> &'static str {
        "laya-test"
    }

    fn classify(
        &self,
        _input: &DecisionInput,
    ) -> Result<DecisionOutput, AiError> {
        match self.behavior {
            FakeDecisionBehavior::Offline => Err(AiError::Unavailable {
                provider: "laya-test".to_owned(),
                reason: "sidecar offline".to_owned(),
            }),
            FakeDecisionBehavior::Cancelled => Err(AiError::Cancelled),
            FakeDecisionBehavior::ReturnConfidence(confidence) => {
                Ok(DecisionOutput {
                    category_id: "collab".to_owned(),
                    urgency: Urgency::Digest,
                    merge_eligible: true,
                    is_spam: false,
                    is_verification: false,
                    confidence,
                    latency_ms: 8,
                    provider_name: "laya-test".to_owned(),
                    prompt_tokens: 0,
                    completion_tokens: 0,
                })
            }
        }
    }

    fn health_check(&self) -> Result<SlotHealth, AiError> {
        Ok(SlotHealth {
            provider_name: "laya-test".to_owned(),
            healthy: matches!(
                self.behavior,
                FakeDecisionBehavior::ReturnConfidence(_)
            ),
            latency_ms: 2,
            detail: "ok".to_owned(),
        })
    }
}

struct CountingGenerativeSlot {
    calls: AtomicUsize,
    confidence: f32,
}

impl CountingGenerativeSlot {
    const fn new(confidence: f32) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            confidence,
        }
    }

    fn call_count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

impl GenerativeSlot for CountingGenerativeSlot {
    fn provider_name(&self) -> &'static str {
        "openai-test"
    }

    fn generate_structured(
        &self,
        _request: &StructuredPromptRequest,
    ) -> Result<StructuredPromptResponse, AiError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(StructuredPromptResponse {
            category_id: "work".to_owned(),
            urgency: Urgency::Instant,
            summary: Some("Urgent partner proposal".to_owned()),
            confidence: self.confidence,
            prompt_tokens: 320,
            completion_tokens: 48,
            latency_ms: 420,
        })
    }

    fn generate_text_with_cancel(
        &self,
        request: &StructuredPromptRequest,
        _cancel: &CancelToken,
    ) -> Result<crate::RawPromptResponse, AiError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(crate::RawPromptResponse {
            raw_text: format!(
                "<think>internal</think>\n```\n{}\n```",
                request.render_user_prompt()
            ),
            prompt_tokens: 180,
            completion_tokens: 64,
            latency_ms: 210,
        })
    }

    fn list_models(&self) -> Result<Vec<DiscoveredModel>, AiError> {
        Ok(vec![DiscoveredModel {
            id: "gpt-4.1-mini".to_owned(),
            display_name: "GPT-4.1 Mini".to_owned(),
        }])
    }

    fn benchmark_latency(
        &self,
        model_id: &str,
    ) -> Result<ModelLatencyResult, AiError> {
        Ok(ModelLatencyResult {
            model_id: model_id.to_owned(),
            latency_ms: 250,
        })
    }
}

fn sample_input(needs_deep_summary: bool) -> DecisionInput {
    DecisionInput {
        from_email: "notifications@github.com".to_owned(),
        subject: "Review requested".to_owned(),
        body_preview: "Please review PR #1".to_owned(),
        needs_deep_summary,
    }
}

#[test]
fn router_uses_l1_when_confident_and_escalates_on_low_confidence_or_summary() {
    let gen_slot: Arc<dyn GenerativeSlot> =
        Arc::new(CountingGenerativeSlot::new(0.94));

    // High confidence stays on L1 (0 tokens).
    let router_hi = AiRouter::new(
        Some(Arc::new(FakeDecisionSlot {
            behavior: FakeDecisionBehavior::ReturnConfidence(0.93),
        })),
        gen_slot.clone(),
        DEFAULT_CONFIDENCE_THRESHOLD,
    );
    let res = router_hi
        .route_triage(&sample_input(false))
        .expect("l1 route");
    assert_eq!(res.path, RoutePath::DecisionDirect);
    assert_eq!(res.source, TriageSource::L1Decision);
    assert_eq!(res.prompt_tokens, 0);

    // Deep summary request escalates to L2.
    let res_sum = router_hi
        .route_triage(&sample_input(true))
        .expect("summary route");
    assert_eq!(res_sum.path, RoutePath::EscalatedNeedsSummary);
    assert_eq!(res_sum.source, TriageSource::L2Llm);
    assert!(res_sum.summary.is_some());

    // Low confidence escalates to L2.
    let router_lo = AiRouter::new(
        Some(Arc::new(FakeDecisionSlot {
            behavior: FakeDecisionBehavior::ReturnConfidence(0.61),
        })),
        gen_slot.clone(),
        DEFAULT_CONFIDENCE_THRESHOLD,
    );
    let res_lo = router_lo
        .route_triage(&sample_input(false))
        .expect("low conf route");
    assert_eq!(res_lo.path, RoutePath::EscalatedLowConfidence);
    assert_eq!(res_lo.source, TriageSource::L2Llm);

    // Offline L1 seamlessly falls back to L2.
    let router_err = AiRouter::new(
        Some(Arc::new(FakeDecisionSlot {
            behavior: FakeDecisionBehavior::Offline,
        })),
        gen_slot,
        DEFAULT_CONFIDENCE_THRESHOLD,
    );
    let res_err = router_err
        .route_triage(&sample_input(false))
        .expect("fallback route");
    assert_eq!(res_err.path, RoutePath::FallbackDecisionFailed);
    assert_eq!(res_err.source, TriageSource::L2Llm);
}

#[test]
fn router_propagates_cancelled_normalizes_nan_and_avoids_double_llm_calls() {
    // 1. AiError::Cancelled from DecisionSlot must propagate without calling L2.
    let gen_cancel = Arc::new(CountingGenerativeSlot::new(0.9));
    let router_cancel = AiRouter::new(
        Some(Arc::new(FakeDecisionSlot {
            behavior: FakeDecisionBehavior::Cancelled,
        })),
        gen_cancel.clone(),
        DEFAULT_CONFIDENCE_THRESHOLD,
    );
    assert!(matches!(
        router_cancel.route_triage(&sample_input(false)),
        Err(AiError::Cancelled)
    ));
    assert_eq!(gen_cancel.call_count(), 0);

    // 2. with_lightweight_fallback invokes underlying LLM once even on low
    // confidence and attributes TriageSource::L2Llm with real token counts.
    let gen_fb = Arc::new(CountingGenerativeSlot::new(0.42));
    let router_fb = AiRouter::with_lightweight_fallback(gen_fb.clone());
    let res_fb = router_fb
        .route_triage(&sample_input(false))
        .expect("lightweight fallback");
    assert_eq!(gen_fb.call_count(), 1);
    assert_eq!(res_fb.source, TriageSource::L2Llm);
    assert_eq!(res_fb.path, RoutePath::FallbackNoDecisionSlot);
    assert_eq!(res_fb.prompt_tokens, 320);
    assert_eq!(res_fb.completion_tokens, 48);

    let status = router_fb.routing_status(0.72, 128);
    assert_eq!(status.generative_provider, "openai-test");
    assert_eq!(status.decision_provider, "llm-fallback:openai-test");
    assert_eq!(status.ai_calls_30d, 128);

    // 3. NaN and non-finite thresholds normalize to DEFAULT_CONFIDENCE_THRESHOLD.
    for bad_threshold in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let router_nan = AiRouter::new(
            Some(Arc::new(FakeDecisionSlot {
                behavior: FakeDecisionBehavior::ReturnConfidence(0.60),
            })),
            Arc::new(CountingGenerativeSlot::new(0.95)),
            bad_threshold,
        );
        assert!(
            (router_nan.confidence_threshold() - DEFAULT_CONFIDENCE_THRESHOLD)
                .abs()
                < 1e-6
        );
        let res = router_nan
            .route_triage(&sample_input(false))
            .expect("nan normalized");
        assert_eq!(res.path, RoutePath::EscalatedLowConfidence);
    }
}

#[test]
fn laya_sidecar_rejects_ssrf_bypasses_and_config_redacts_secrets() {
    // Valid loopback endpoints succeed.
    for valid in [
        "http://127.0.0.1",
        "http://127.0.0.1:18421",
        "http://127.0.0.1:18421/v1/classify",
        "http://localhost",
        "http://LOCALHOST:18421",
        "http://localhost:8080/health",
        "http://[::1]:18421/classify",
        "http://[::1]",
    ] {
        assert!(
            LayaSidecarSlot::new(LayaSidecarConfig {
                endpoint_url: valid.to_owned(),
                ..LayaSidecarConfig::default()
            })
            .is_ok(),
            "expected valid loopback endpoint `{valid}` to pass"
        );
    }

    // SSRF bypass attempts and invalid ports must be rejected.
    for invalid in [
        "https://127.0.0.1:18421",
        "https://remote.example.com",
        "http://localhost.evil.com",
        "http://localhost.evil.com:18421/v1",
        "http://127.0.0.1.evil.com",
        "http://127.0.0.1@evil.com",
        "http://localhost@evil.com:8080",
        "http://[::1]@evil.com",
        "http://127.0.0.1:0",
        "http://127.0.0.1:99999",
        "http://127.0.0.1:abc",
        "http://localhost:",
        "http://localhost?evil=1",
        "http://a你好世界",
        "http://你好世界:18421",
    ] {
        assert!(
            LayaSidecarSlot::new(LayaSidecarConfig {
                endpoint_url: invalid.to_owned(),
                ..LayaSidecarConfig::default()
            })
            .is_err(),
            "expected invalid/SSRF endpoint `{invalid}` to fail"
        );
    }

    let jev = JevApiConfig::new(
        "https://api.jev.example",
        "jev-fast-v1",
        "jev-secret-key-999",
    )
    .expect("valid jev");
    let jev_debug = format!("{jev:?}");
    assert!(!jev_debug.contains("jev-secret-key-999"));
    assert!(jev_debug.contains("<redacted>"));

    let direct = DirectApiConfig::new(
        DirectApiProtocol::OpenAi,
        "https://api.openai.com/v1",
        "gpt-4.1-mini",
        "sk-openai-secret-123",
    )
    .expect("valid direct");
    let direct_debug = format!("{direct:?}");
    assert!(!direct_debug.contains("sk-openai-secret-123"));
    assert!(direct_debug.contains("<redacted>"));
}

#[cfg(feature = "ai-cli")]
#[test]
fn ai_cli_feature_builds_isolated_command_without_spawning() {
    use crate::cli_adapter::{AiCliConfig, AiCliSlot, AiCliTool};

    let slot = AiCliSlot::new(AiCliConfig {
        tool: AiCliTool::Codex,
        binary_override: None,
        model_id: Some("o4-mini".to_owned()),
        extra_args: vec!["--quiet".to_owned()],
    })
    .expect("valid cli slot");

    assert_eq!(slot.provider_name(), "ai-cli:codex");
    let cmd = slot
        .build_command(&StructuredPromptRequest {
            system_instruction: "classify".to_owned(),
            from_email: "ops@example.com".to_owned(),
            subject: "Alert".to_owned(),
            body_preview: "CPU 99%".to_owned(),
            max_output_tokens: Some(128),
            pre_rendered_user_prompt: None,
        })
        .expect("build cmd");
    assert_eq!(cmd.get_program(), "codex");
    let args: Vec<_> = cmd
        .get_args()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(args.first().map(String::as_str), Some("exec"));
    assert!(args.iter().any(|a| a == "--skip-git-repo-check"));
    assert!(args.iter().any(|a| a == "--ephemeral"));
    assert!(args.windows(2).any(|w| w == ["--model", "o4-mini"]));
    assert!(args.iter().any(|a| a == "--quiet"));

    for forbidden in ["--model", "-m", "--model=gpt-5", "-m=o4-mini"] {
        let err = AiCliSlot::new(AiCliConfig {
            tool: AiCliTool::Codex,
            binary_override: None,
            model_id: None,
            extra_args: vec![forbidden.to_owned()],
        })
        .expect_err("model flag in extra_args must be rejected");
        assert!(matches!(err, AiError::InvalidConfig(_)));
    }
}

#[test]
fn generate_raw_l2_and_sanitize_plain_text_work() {
    let gen_slot = Arc::new(CountingGenerativeSlot::new(0.92));
    let router = AiRouter::with_lightweight_fallback(gen_slot.clone());
    let req = StructuredPromptRequest {
        system_instruction: "Synthesize user profile in Chinese".to_owned(),
        from_email: String::new(),
        subject: String::new(),
        body_preview: String::new(),
        max_output_tokens: None,
        pre_rendered_user_prompt: Some("偏好重要工作邮件即时提醒".to_owned()),
    };

    let (raw, provider) = router
        .generate_raw_l2(&req, &CancelToken::new())
        .expect("generate_raw_l2 succeeds");
    assert_eq!(gen_slot.call_count(), 1);
    assert_eq!(provider, "openai-test");
    assert_eq!(
        crate::sanitize_raw_generative_text(&raw.raw_text),
        "偏好重要工作邮件即时提醒"
    );
}
