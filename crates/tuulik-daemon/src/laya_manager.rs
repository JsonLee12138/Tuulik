//! Zero-Python embedded `Laya` ONNX Runtime lifecycle manager (`JSO-486`):
//!
//! - Cross-platform download & SHA-256 verification of `soyelmismo/laya-multilingual-onnx`
//!   (`model.onnx` INT8 / `model-fp32.onnx` FP32 + `tokenizer.json` + `rl_agent_config.json`)
//!   with `HuggingFace` official and `hf-mirror.com` mirrors.
//! - Automatic extraction of ONNX Runtime `v1.20.1` shared library for the active
//!   OS & architecture (`macOS` / `Linux` / `Windows`).
//! - Lightweight loopback HTTP/1.1 inference server on `127.0.0.1:18421` backed
//!   by [`LayaOnnxEngine`], exposing `/health`, `/v1/models`, and `/v1/classify`
//!   compatible with `tuulik_ai::LayaSidecarSlot`.
//! - Automatic startup (`autostart_if_configured`) whenever `tuulik-daemon` boots
//!   while `LayaLocal` is enabled, keeping L1 classification warm across OS login
//!   autostart and zero-`WebView` tray background operation.

use std::fmt;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tuulik_ai::{LayaOnnxConfig, LayaOnnxEngine};
use tuulik_core::{
    CancelLayaDownloadResponseDto, DEFAULT_LAYA_ENDPOINT, DecisionSlotProvider,
    DeleteLayaModelResponseDto, DownloadLayaModelRequest,
    DownloadLayaModelResponseDto, LayaMirrorSource, LayaModelVariant,
    LayaRuntimeStatusDto, TuulikService, Urgency,
};

use crate::platform::DesktopOs;
use crate::sync_supervisor::{DaemonEvent, DaemonEventBus};

const HF_REPO_PATH: &str = "soyelmismo/laya-multilingual-onnx/resolve/main";
const ORT_VERSION: &str = "1.20.1";
const LAYA_LISTEN_ADDR: &str = "127.0.0.1:18421";
const MAX_HTTP_REQ_BYTES: usize = 128 * 1024;

const TOKENIZER_FILE: &str = "tokenizer.json";
const TOKENIZER_SHA256: &str =
    "609d8f4c067cd3950f88594c5a802616cea245823836ef5848ee4fc40aab5b6f";
const CONFIG_FILE: &str = "rl_agent_config.json";
const MODEL_INT8_FILE: &str = "model.onnx";
const MODEL_INT8_SHA256: &str =
    "d389d2304822a59569387e257067360a84e016aed43b407f1cfde87dadb7e485";
const MODEL_FP32_FILE: &str = "model-fp32.onnx";
const MODEL_FP32_SHA256: &str =
    "7147e7651132da5ee2c1791c52ea25d4b9f7d9d187b15b60b1373467a436d626";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrtArchiveSpec {
    pub archive_name: &'static str,
    pub dylib_filename: &'static str,
    pub is_zip: bool,
}

/// Resolve the ONNX Runtime release archive and shared library name for a
/// `(DesktopOs, target_arch)` pair cleanly across all three desktop OSes.
pub fn resolve_ort_archive_spec(
    os: DesktopOs,
    arch: &str,
) -> Option<OrtArchiveSpec> {
    match (os, arch) {
        (DesktopOs::MacOs, "aarch64") => Some(OrtArchiveSpec {
            archive_name: "onnxruntime-osx-arm64-1.20.1.tgz",
            dylib_filename: "libonnxruntime.dylib",
            is_zip: false,
        }),
        (DesktopOs::MacOs, "x86_64") => Some(OrtArchiveSpec {
            archive_name: "onnxruntime-osx-x86_64-1.20.1.tgz",
            dylib_filename: "libonnxruntime.dylib",
            is_zip: false,
        }),
        (DesktopOs::Linux, "x86_64") => Some(OrtArchiveSpec {
            archive_name: "onnxruntime-linux-x64-1.20.1.tgz",
            dylib_filename: "libonnxruntime.so",
            is_zip: false,
        }),
        (DesktopOs::Linux, "aarch64") => Some(OrtArchiveSpec {
            archive_name: "onnxruntime-linux-aarch64-1.20.1.tgz",
            dylib_filename: "libonnxruntime.so",
            is_zip: false,
        }),
        (DesktopOs::Windows, "x86_64") => Some(OrtArchiveSpec {
            archive_name: "onnxruntime-win-x64-1.20.1.zip",
            dylib_filename: "onnxruntime.dll",
            is_zip: true,
        }),
        (DesktopOs::Windows, "aarch64") => Some(OrtArchiveSpec {
            archive_name: "onnxruntime-win-arm64-1.20.1.zip",
            dylib_filename: "onnxruntime.dll",
            is_zip: true,
        }),
        _ => None,
    }
}

pub const fn model_filename(variant: LayaModelVariant) -> &'static str {
    match variant {
        LayaModelVariant::Int8 => MODEL_INT8_FILE,
        LayaModelVariant::Fp32 => MODEL_FP32_FILE,
    }
}

pub const fn model_id_for_variant(variant: LayaModelVariant) -> &'static str {
    match variant {
        LayaModelVariant::Int8 => "laya-multilingual-onnx-int8",
        LayaModelVariant::Fp32 => "laya-multilingual-onnx-fp32",
    }
}

const fn model_sha256(variant: LayaModelVariant) -> &'static str {
    match variant {
        LayaModelVariant::Int8 => MODEL_INT8_SHA256,
        LayaModelVariant::Fp32 => MODEL_FP32_SHA256,
    }
}

pub fn hf_file_url(mirror: LayaMirrorSource, filename: &str) -> String {
    let base = match mirror {
        LayaMirrorSource::HuggingFace => "https://huggingface.co",
        LayaMirrorSource::HfMirror => "https://hf-mirror.com",
    };
    format!("{base}/{HF_REPO_PATH}/{filename}")
}

/// Build ordered candidate download URLs for ONNX Runtime `v1.20.1` archives.
pub fn ort_candidate_urls(
    mirror: LayaMirrorSource,
    archive_name: &str,
) -> Vec<String> {
    let official = format!(
        "https://github.com/microsoft/onnxruntime/releases/download/v{ORT_VERSION}/{archive_name}"
    );
    let gh_proxy = format!("https://gh-proxy.com/{official}");
    match mirror {
        LayaMirrorSource::HfMirror => vec![gh_proxy, official],
        LayaMirrorSource::HuggingFace => vec![official, gh_proxy],
    }
}

/// Build ordered candidate download URLs for Hugging Face Laya assets.
pub fn hf_candidate_urls(
    mirror: LayaMirrorSource,
    filename: &str,
) -> Vec<String> {
    let primary = hf_file_url(mirror, filename);
    let fallback_mirror = match mirror {
        LayaMirrorSource::HuggingFace => LayaMirrorSource::HfMirror,
        LayaMirrorSource::HfMirror => LayaMirrorSource::HuggingFace,
    };
    let secondary = hf_file_url(fallback_mirror, filename);
    vec![primary, secondary]
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LayaInstallMetadata {
    variant: LayaModelVariant,
    model_name: String,
}

struct RunningServer {
    stop_flag: Arc<AtomicBool>,
    join_handle: Option<std::thread::JoinHandle<()>>,
}

impl RunningServer {
    fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        // Nudge blocking accept() with a quick loopback connect.
        if let Ok(addr) = LAYA_LISTEN_ADDR.parse() {
            let _ =
                TcpStream::connect_timeout(&addr, Duration::from_millis(100));
        }
        if let Some(handle) = self.join_handle.take() {
            let _ = handle.join();
        }
    }
}

struct LayaManagerState {
    downloading: bool,
    download_cancel: Option<Arc<AtomicBool>>,
    last_error: Option<String>,
    progress_stage: Option<String>,
    progress_percent: Option<u8>,
    downloaded_bytes: Option<u64>,
    total_bytes: Option<u64>,
    server: Option<RunningServer>,
}

/// Manages local Laya ONNX weights, ONNX Runtime dylib extraction, loopback HTTP
/// serving (`127.0.0.1:18421`), and auto-configuration inside `tuulik-daemon`.
pub struct LayaManager {
    data_dir: PathBuf,
    service: Arc<TuulikService>,
    event_bus: Option<DaemonEventBus>,
    state: Mutex<LayaManagerState>,
}

impl fmt::Debug for LayaManager {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LayaManager")
            .field("data_dir", &self.data_dir)
            .finish_non_exhaustive()
    }
}

impl LayaManager {
    pub const fn new(
        data_dir: PathBuf,
        service: Arc<TuulikService>,
        event_bus: Option<DaemonEventBus>,
    ) -> Self {
        Self {
            data_dir,
            service,
            event_bus,
            state: Mutex::new(LayaManagerState {
                downloading: false,
                download_cancel: None,
                last_error: None,
                progress_stage: None,
                progress_percent: None,
                downloaded_bytes: None,
                total_bytes: None,
                server: None,
            }),
        }
    }

    fn laya_dir(&self) -> PathBuf {
        self.data_dir.join("laya")
    }

    fn runtime_dir(&self) -> PathBuf {
        self.laya_dir().join("runtime")
    }

    fn meta_path(&self) -> PathBuf {
        self.laya_dir().join("install.json")
    }

    fn read_install_metadata(&self) -> Option<LayaInstallMetadata> {
        let raw = fs::read_to_string(self.meta_path()).ok()?;
        serde_json::from_str(&raw).ok()
    }

    fn resolved_ort_dylib_path(&self) -> Option<PathBuf> {
        let spec = resolve_ort_archive_spec(
            DesktopOs::current(),
            std::env::consts::ARCH,
        )?;
        let candidate = self.runtime_dir().join(spec.dylib_filename);
        if is_valid_ort_dylib_file(&candidate) {
            Some(candidate)
        } else {
            None
        }
    }

    fn detect_installed_paths(
        &self,
    ) -> Option<(LayaModelVariant, String, LayaOnnxConfig)> {
        let meta = self.read_install_metadata()?;
        let model_path = self.laya_dir().join(model_filename(meta.variant));
        let tokenizer_path = self.laya_dir().join(TOKENIZER_FILE);
        let config_path = self.laya_dir().join(CONFIG_FILE);
        let ort_dylib_path = self.resolved_ort_dylib_path()?;
        if !model_path.is_file()
            || !tokenizer_path.is_file()
            || !config_path.is_file()
        {
            return None;
        }
        Some((
            meta.variant,
            meta.model_name,
            LayaOnnxConfig {
                model_path,
                tokenizer_path,
                config_path,
                ort_dylib_path,
            },
        ))
    }

    pub fn status(&self) -> LayaRuntimeStatusDto {
        let meta = self.read_install_metadata();
        let ort_ready = self.resolved_ort_dylib_path().is_some();
        let installed_cfg = self.detect_installed_paths();
        let disk_bytes = directory_size_bytes(&self.laya_dir());

        let (
            downloading,
            running,
            last_error,
            progress_stage,
            progress_percent,
            downloaded_bytes,
            total_bytes,
        ) = self.state.lock().map_or(
            (false, false, None, None, None, None, None),
            |guard| {
                (
                    guard.downloading,
                    guard.server.is_some(),
                    guard.last_error.clone(),
                    guard.progress_stage.clone(),
                    guard.progress_percent,
                    guard.downloaded_bytes,
                    guard.total_bytes,
                )
            },
        );

        let variant = installed_cfg
            .as_ref()
            .map(|(v, _, _)| *v)
            .or_else(|| meta.as_ref().map(|m| m.variant));
        let model_name = installed_cfg
            .as_ref()
            .map(|(_, name, _)| name.clone())
            .or_else(|| meta.map(|m| m.model_name))
            .unwrap_or_else(|| {
                model_id_for_variant(LayaModelVariant::Int8).to_owned()
            });

        LayaRuntimeStatusDto {
            installed: installed_cfg.is_some(),
            running,
            downloading,
            variant,
            endpoint: DEFAULT_LAYA_ENDPOINT.to_owned(),
            model_name,
            disk_bytes,
            ort_ready,
            last_error,
            progress_stage,
            progress_percent,
            downloaded_bytes,
            total_bytes,
        }
    }

    /// Boot the loopback ONNX inference server at daemon startup when `Laya`
    /// artifacts are present and `ai_config` enables `LayaLocal`.
    pub fn autostart_if_configured(&self) {
        let Ok(cfg) = self.service.get_ai_config() else {
            return;
        };
        if !cfg.decision_slot.enabled
            || cfg.decision_slot.provider != DecisionSlotProvider::LayaLocal
        {
            return;
        }
        if let Err(err) = self.ensure_server_started() {
            tracing::warn!(
                error = %err,
                "autostart_if_configured: unable to start embedded Laya ONNX server"
            );
        }
    }

    /// Load [`LayaOnnxEngine`] (if not already running) and spawn the loopback
    /// HTTP/1.1 inference server on `127.0.0.1:18421`.
    pub fn ensure_server_started(&self) -> Result<(), String> {
        {
            let guard =
                self.state.lock().map_err(|_| "lock poisoned".to_owned())?;
            if guard.server.is_some() {
                return Ok(());
            }
        }
        let (_, model_name, onnx_cfg) =
            self.detect_installed_paths().ok_or_else(|| {
                "Laya ONNX model or runtime files are missing".to_owned()
            })?;
        let engine = Arc::new(
            LayaOnnxEngine::load(&onnx_cfg).map_err(|e| e.to_string())?,
        );

        let listener = TcpListener::bind(LAYA_LISTEN_ADDR).map_err(|err| {
            format!(
                "failed binding Laya loopback HTTP `{LAYA_LISTEN_ADDR}`: {err}"
            )
        })?;
        let stop_flag = Arc::new(AtomicBool::new(false));
        let thread_stop = stop_flag.clone();
        let service = self.service.clone();

        let join_handle = std::thread::Builder::new()
            .name("tuulik-laya-http".to_owned())
            .spawn(move || {
                run_laya_http_loop(
                    &listener,
                    &thread_stop,
                    &engine,
                    &service,
                    &model_name,
                );
            })
            .map_err(|err| {
                format!("failed spawning Laya HTTP thread: {err}")
            })?;

        let mut guard =
            self.state.lock().map_err(|_| "lock poisoned".to_owned())?;
        let existing = guard.server.take();
        guard.last_error = None;
        guard.server = Some(RunningServer {
            stop_flag,
            join_handle: Some(join_handle),
        });
        drop(guard);
        if let Some(mut srv) = existing {
            srv.stop();
        }
        tracing::info!(
            endpoint = DEFAULT_LAYA_ENDPOINT,
            "Laya in-process ONNX HTTP server started"
        );
        Ok(())
    }

    pub fn stop_server(&self) {
        let mut taken = {
            let Ok(mut guard) = self.state.lock() else {
                return;
            };
            guard.server.take()
        };
        if let Some(ref mut srv) = taken {
            srv.stop();
        }
    }

    pub fn shutdown(&self) {
        self.cancel_download();
        self.stop_server();
    }

    pub fn start_download(
        self: &Arc<Self>,
        req: &DownloadLayaModelRequest,
    ) -> DownloadLayaModelResponseDto {
        if resolve_ort_archive_spec(
            DesktopOs::current(),
            std::env::consts::ARCH,
        )
        .is_none()
        {
            return DownloadLayaModelResponseDto {
                started: false,
                message: format!(
                    "当前平台 ({:?}/{}) 暂不支持内置 ONNX Runtime。",
                    DesktopOs::current(),
                    std::env::consts::ARCH
                ),
            };
        }

        let cancel_flag = Arc::new(AtomicBool::new(false));
        {
            let Ok(mut guard) = self.state.lock() else {
                return DownloadLayaModelResponseDto {
                    started: false,
                    message: "内部状态锁异常".to_owned(),
                };
            };
            if guard.downloading {
                return DownloadLayaModelResponseDto {
                    started: false,
                    message: "已有 Laya 模型下载任务正在进行中".to_owned(),
                };
            }
            guard.downloading = true;
            guard.last_error = None;
            guard.progress_stage = Some("runtime".to_owned());
            guard.progress_percent = Some(1);
            guard.downloaded_bytes = Some(0);
            guard.total_bytes = None;
            guard.download_cancel = Some(cancel_flag.clone());
        }

        let this = Arc::clone(self);
        let variant = req.variant;
        let mirror = req.mirror;

        if let Err(err) = std::thread::Builder::new()
            .name("tuulik-laya-download".to_owned())
            .spawn(move || {
                this.run_download_task(variant, mirror, &cancel_flag);
            })
        {
            if let Ok(mut guard) = self.state.lock() {
                guard.downloading = false;
                guard.download_cancel = None;
                guard.last_error = Some(err.to_string());
            }
            return DownloadLayaModelResponseDto {
                started: false,
                message: format!("启动下载线程失败: {err}"),
            };
        }

        DownloadLayaModelResponseDto {
            started: true,
            message: "已开始下载 Laya 本地模型与运行时".to_owned(),
        }
    }

    pub fn cancel_download(&self) -> CancelLayaDownloadResponseDto {
        let mut had_active = false;
        let mut orphaned_downloading = false;
        if let Ok(mut guard) = self.state.lock() {
            if let Some(flag) = guard.download_cancel.as_ref() {
                flag.store(true, Ordering::Release);
                had_active = true;
            } else if guard.downloading {
                orphaned_downloading = true;
            }
            if guard.downloading {
                guard.downloading = false;
                guard.download_cancel = None;
                guard.progress_stage = None;
                guard.progress_percent = None;
                guard.downloaded_bytes = None;
                guard.total_bytes = None;
            }
        }
        let cancelled = had_active || orphaned_downloading;
        if cancelled {
            self.emit_progress("cancelled", 0, None, 0, true, None);
        }
        CancelLayaDownloadResponseDto { cancelled }
    }

    pub fn delete_model(&self) -> Result<DeleteLayaModelResponseDto, String> {
        self.cancel_download();
        self.stop_server();

        let dir = self.laya_dir();
        if !dir.exists() {
            return Ok(DeleteLayaModelResponseDto { deleted: false });
        }
        fs::remove_dir_all(&dir).map_err(|err| {
            format!("failed removing Laya directory `{}`: {err}", dir.display())
        })?;

        if let Ok(mut cfg) = self.service.get_ai_config()
            && cfg.decision_slot.provider == DecisionSlotProvider::LayaLocal
        {
            cfg.decision_slot.enabled = false;
            let _ = self.service.save_ai_config(&cfg);
        }

        Ok(DeleteLayaModelResponseDto { deleted: true })
    }

    fn emit_progress(
        &self,
        stage: &str,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
        percent: u8,
        done: bool,
        error: Option<String>,
    ) {
        if let Ok(mut guard) = self.state.lock() {
            if done {
                guard.progress_stage = None;
                guard.progress_percent = None;
                guard.downloaded_bytes = None;
                guard.total_bytes = None;
            } else {
                guard.progress_stage = Some(stage.to_owned());
                guard.progress_percent = Some(percent);
                guard.downloaded_bytes = Some(downloaded_bytes);
                guard.total_bytes = total_bytes;
            }
        }
        if let Some(bus) = &self.event_bus {
            bus.publish(DaemonEvent::LayaDownloadProgress {
                stage: stage.to_owned(),
                downloaded_bytes,
                total_bytes,
                percent,
                done,
                error,
            });
        }
    }

    fn run_download_task(
        &self,
        variant: LayaModelVariant,
        mirror: LayaMirrorSource,
        cancel_flag: &AtomicBool,
    ) {
        let outcome =
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                self.execute_download_steps(variant, mirror, cancel_flag)
            })) {
                Ok(res) => res,
                Err(payload) => {
                    let msg = payload
                        .downcast_ref::<&str>()
                        .map(|s| (*s).to_owned())
                        .or_else(|| payload.downcast_ref::<String>().cloned())
                        .unwrap_or_else(|| "unknown panic payload".to_owned());
                    Err(format!("Laya 部署内部异常：{msg}"))
                }
            };
        let was_cancelled = cancel_flag.load(Ordering::Acquire);
        if let Ok(mut guard) = self.state.lock() {
            guard.downloading = false;
            guard.download_cancel = None;
            guard.progress_stage = None;
            guard.progress_percent = None;
            guard.downloaded_bytes = None;
            guard.total_bytes = None;
            if was_cancelled {
                guard.last_error = None;
            } else if let Err(ref err) = outcome {
                guard.last_error = Some(err.clone());
            } else {
                guard.last_error = None;
            }
        }
        match outcome {
            Ok(()) => {
                self.emit_progress("ready", 0, None, 100, true, None);
            }
            Err(_) if was_cancelled => {
                self.emit_progress("cancelled", 0, None, 0, true, None);
            }
            Err(err) => {
                tracing::warn!(error = %err, "Laya model deployment failed");
                self.emit_progress("error", 0, None, 0, true, Some(err));
            }
        }
    }

    fn execute_download_steps(
        &self,
        variant: LayaModelVariant,
        mirror: LayaMirrorSource,
        cancel_flag: &AtomicBool,
    ) -> Result<(), String> {
        let dir = self.laya_dir();
        let runtime_dir = self.runtime_dir();
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        fs::create_dir_all(&runtime_dir).map_err(|e| e.to_string())?;

        // 1. Download ONNX Runtime shared library if missing.
        if self.resolved_ort_dylib_path().is_none() {
            let spec = resolve_ort_archive_spec(
                DesktopOs::current(),
                std::env::consts::ARCH,
            )
            .ok_or_else(|| {
                "Unsupported OS/architecture for ONNX Runtime".to_owned()
            })?;
            let archive_path = runtime_dir.join(spec.archive_name);
            let urls = ort_candidate_urls(mirror, spec.archive_name);
            self.emit_progress("runtime", 0, None, 2, false, None);
            self.stream_download_with_fallbacks(
                &urls,
                &archive_path,
                None,
                cancel_flag,
                "runtime",
                0,
                15,
            )?;
            extract_ort_dylib(&archive_path, &runtime_dir, &spec)?;
            let _ = fs::remove_file(&archive_path);
        }

        // 2. Download rl_agent_config.json & tokenizer.json.
        let config_path = dir.join(CONFIG_FILE);
        self.stream_download_with_fallbacks(
            &hf_candidate_urls(mirror, CONFIG_FILE),
            &config_path,
            None,
            cancel_flag,
            "config",
            15,
            20,
        )?;

        let tokenizer_path = dir.join(TOKENIZER_FILE);
        if !verify_file_sha256(&tokenizer_path, TOKENIZER_SHA256) {
            self.stream_download_with_fallbacks(
                &hf_candidate_urls(mirror, TOKENIZER_FILE),
                &tokenizer_path,
                Some(TOKENIZER_SHA256),
                cancel_flag,
                "tokenizer",
                20,
                35,
            )?;
        }

        // 3. Download ONNX model weights (INT8 or FP32).
        let model_file = model_filename(variant);
        let model_path = dir.join(model_file);
        let expected_sha = model_sha256(variant);
        if !verify_file_sha256(&model_path, expected_sha) {
            self.stream_download_with_fallbacks(
                &hf_candidate_urls(mirror, model_file),
                &model_path,
                Some(expected_sha),
                cancel_flag,
                "model",
                35,
                95,
            )?;
        }

        // 4. Write install metadata.
        let model_name = model_id_for_variant(variant).to_owned();
        let meta = LayaInstallMetadata {
            variant,
            model_name: model_name.clone(),
        };
        let meta_json =
            serde_json::to_vec_pretty(&meta).map_err(|e| e.to_string())?;
        fs::write(self.meta_path(), meta_json).map_err(|e| e.to_string())?;

        // 5. Boot loopback HTTP server & auto-save AI configuration.
        if cancel_flag.load(Ordering::Acquire) {
            return Err("下载已取消".to_owned());
        }
        self.emit_progress("starting", 0, None, 97, false, None);
        self.stop_server();
        self.ensure_server_started()?;
        if cancel_flag.load(Ordering::Acquire) {
            self.stop_server();
            return Err("下载已取消".to_owned());
        }

        if let Ok(mut cfg) = self.service.get_ai_config() {
            cfg.decision_slot.enabled = true;
            cfg.decision_slot.provider = DecisionSlotProvider::LayaLocal;
            DEFAULT_LAYA_ENDPOINT.clone_into(&mut cfg.decision_slot.endpoint);
            cfg.decision_slot.model = model_name;
            let _ = self.service.save_ai_config(&cfg);
        }

        Ok(())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "download stream helper passes destination, checksum, and progress bounds explicitly"
    )]
    fn stream_download_with_fallbacks(
        &self,
        urls: &[String],
        dest: &Path,
        expected_sha256: Option<&str>,
        cancel_flag: &AtomicBool,
        stage: &str,
        pct_start: u8,
        pct_end: u8,
    ) -> Result<(), String> {
        let mut last_err = String::from("未提供可用的下载地址");
        for url in urls {
            for attempt in 1..=2 {
                if cancel_flag.load(Ordering::Acquire) {
                    return Err("下载已取消".to_owned());
                }
                match self.stream_download(
                    url,
                    dest,
                    expected_sha256,
                    cancel_flag,
                    stage,
                    pct_start,
                    pct_end,
                ) {
                    Ok(()) => return Ok(()),
                    Err(err) => {
                        if cancel_flag.load(Ordering::Acquire) {
                            return Err("下载已取消".to_owned());
                        }
                        tracing::warn!(
                            stage,
                            attempt,
                            url = %url,
                            error = %err,
                            "Laya artifact download attempt failed"
                        );
                        last_err = err;
                        if attempt < 2 {
                            std::thread::sleep(Duration::from_millis(600));
                        }
                    }
                }
            }
        }
        Err(format!("下载阶段 `{stage}` 失败：{last_err}"))
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "download stream helper passes destination, checksum, and progress bounds explicitly"
    )]
    fn stream_download(
        &self,
        url: &str,
        dest: &Path,
        expected_sha256: Option<&str>,
        cancel_flag: &AtomicBool,
        stage: &str,
        pct_start: u8,
        pct_end: u8,
    ) -> Result<(), String> {
        if cancel_flag.load(Ordering::Acquire) {
            return Err("下载已取消".to_owned());
        }
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .proxy(ureq::Proxy::try_from_env())
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(Duration::from_secs(45)))
            .timeout_recv_body(None)
            .build()
            .into();

        let resp = agent
            .get(url)
            .call()
            .map_err(|err| format!("请求 `{url}` 失败: {err}"))?;
        let total = resp.body().content_length();
        let mut reader = resp.into_body().into_reader();

        let part_path = dest.with_extension("part");
        let mut file = File::create(&part_path)
            .map_err(|err| format!("创建临时文件失败: {err}"))?;
        let mut hasher = Sha256::new();
        let mut buf = vec![0_u8; 65_536];
        let mut downloaded = 0_u64;
        let mut last_pct = pct_start;

        self.emit_progress(stage, 0, total, pct_start, false, None);

        loop {
            if cancel_flag.load(Ordering::Acquire) {
                drop(file);
                let _ = fs::remove_file(&part_path);
                return Err("下载已取消".to_owned());
            }
            let n = reader.read(&mut buf).map_err(|err| {
                let _ = fs::remove_file(&part_path);
                format!("读取下载流失败: {err}")
            })?;
            if n == 0 {
                break;
            }
            let Some(chunk) = buf.get(..n) else {
                let _ = fs::remove_file(&part_path);
                return Err("下载读取长度超出缓冲区".to_owned());
            };
            file.write_all(chunk).map_err(|err| {
                let _ = fs::remove_file(&part_path);
                format!("写入本地文件失败: {err}")
            })?;
            hasher.update(chunk);
            downloaded =
                downloaded.saturating_add(u64::try_from(n).unwrap_or(0));

            if let Some(tot) = total.filter(|&v| v > 0) {
                let span = f64::from(pct_end.saturating_sub(pct_start));
                let frac = (downloaded as f64 / tot as f64).clamp(0.0, 1.0);
                let pct = pct_start.saturating_add((span * frac).round() as u8);
                if pct > last_pct {
                    last_pct = pct;
                    self.emit_progress(
                        stage,
                        downloaded,
                        Some(tot),
                        pct,
                        false,
                        None,
                    );
                }
            }
        }

        file.flush().map_err(|e| e.to_string())?;
        drop(file);

        if let Some(expected) = expected_sha256 {
            let actual = format!("{:x}", hasher.finalize());
            if !actual.eq_ignore_ascii_case(expected) {
                let _ = fs::remove_file(&part_path);
                return Err(format!(
                    "校验 SHA-256 失败（期望 {expected}，实际 {actual}）"
                ));
            }
        }

        if dest.exists() {
            let _ = fs::remove_file(dest);
        }
        fs::rename(&part_path, dest).map_err(|err| {
            format!("保存文件 `{}` 失败: {err}", dest.display())
        })?;
        self.emit_progress(stage, downloaded, total, pct_end, false, None);
        Ok(())
    }
}

fn verify_file_sha256(path: &Path, expected: &str) -> bool {
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let mut hasher = Sha256::new();
    let mut buf = vec![0_u8; 65_536];
    loop {
        match file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if let Some(chunk) = buf.get(..n) {
                    hasher.update(chunk);
                } else {
                    return false;
                }
            }
            Err(_) => return false,
        }
    }
    let actual = format!("{:x}", hasher.finalize());
    actual.eq_ignore_ascii_case(expected)
}

fn extract_ort_dylib(
    archive_path: &Path,
    runtime_dir: &Path,
    spec: &OrtArchiveSpec,
) -> Result<(), String> {
    if spec.is_zip {
        let file = File::open(archive_path).map_err(|e| e.to_string())?;
        let mut zip = zip::ZipArchive::new(file)
            .map_err(|e| format!("ZIP 解析失败: {e}"))?;
        let mut extracted_any = false;
        for idx in 0..zip.len() {
            let mut entry = zip.by_index(idx).map_err(|e| e.to_string())?;
            let Some(name) = Path::new(entry.name())
                .file_name()
                .and_then(|s| s.to_str())
                .map(str::to_owned)
            else {
                continue;
            };
            if Path::new(&name)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("dll"))
            {
                let target = runtime_dir.join(&name);
                let mut out =
                    File::create(&target).map_err(|e| e.to_string())?;
                std::io::copy(&mut entry, &mut out)
                    .map_err(|e| e.to_string())?;
                if name == spec.dylib_filename {
                    extracted_any = true;
                }
            }
        }
        if !extracted_any && !runtime_dir.join(spec.dylib_filename).is_file() {
            return Err(format!(
                "ONNX Runtime archive missing `{}`",
                spec.dylib_filename
            ));
        }
        Ok(())
    } else {
        let file = File::open(archive_path).map_err(|e| e.to_string())?;
        let gz = flate2::read::GzDecoder::new(file);
        let mut tar = tar::Archive::new(gz);
        let mut extracted_primary = false;
        let mut fallback_versioned: Option<PathBuf> = None;

        for entry_res in tar.entries().map_err(|e| e.to_string())? {
            let mut entry = entry_res.map_err(|e| e.to_string())?;
            if !entry.header().entry_type().is_file() {
                continue;
            }
            let path = entry.path().map_err(|e| e.to_string())?;
            if is_debug_symbol_archive_path(&path) {
                continue;
            }
            let Some(name) =
                path.file_name().and_then(|s| s.to_str()).map(str::to_owned)
            else {
                continue;
            };
            if !name.contains("onnxruntime") {
                continue;
            }
            if Path::new(&name)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("dylib"))
                || name.contains(".so")
            {
                let target = runtime_dir.join(&name);
                let mut out =
                    File::create(&target).map_err(|e| e.to_string())?;
                std::io::copy(&mut entry, &mut out)
                    .map_err(|e| e.to_string())?;
                drop(out);
                if !is_valid_ort_dylib_file(&target) {
                    let _ = fs::remove_file(&target);
                    continue;
                }
                if name == spec.dylib_filename {
                    extracted_primary = true;
                } else if fallback_versioned.is_none()
                    && (name.starts_with("libonnxruntime.1")
                        || name.starts_with("libonnxruntime.so."))
                {
                    fallback_versioned = Some(target);
                }
            }
        }

        let primary_path = runtime_dir.join(spec.dylib_filename);
        if !extracted_primary
            && !is_valid_ort_dylib_file(&primary_path)
            && let Some(ver_path) = fallback_versioned
        {
            fs::copy(&ver_path, &primary_path).map_err(|e| e.to_string())?;
        }
        if !is_valid_ort_dylib_file(&primary_path) {
            return Err(format!(
                "ONNX Runtime archive missing valid `{}`",
                spec.dylib_filename
            ));
        }
        Ok(())
    }
}

fn is_debug_symbol_archive_path(path: &Path) -> bool {
    path.components().any(|comp| {
        comp.as_os_str().to_str().is_some_and(|part| {
            let lower = part.to_ascii_lowercase();
            let has_debug_ext =
                Path::new(&lower).extension().is_some_and(|ext| {
                    ext.eq_ignore_ascii_case("dsym")
                        || ext.eq_ignore_ascii_case("pdb")
                        || ext.eq_ignore_ascii_case("dbg")
                });
            has_debug_ext || lower.contains(".dsym") || lower == "dwarf"
        })
    })
}

/// Validate that a host ONNX Runtime shared library file is non-empty and, for
/// macOS `.dylib` Mach-O binaries, is a genuine `MH_DYLIB` (not a `.dSYM` stub).
pub fn is_valid_ort_dylib_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    let Ok(mut file) = File::open(path) else {
        return false;
    };
    let Ok(meta) = file.metadata() else {
        return false;
    };
    if meta.len() < 64 {
        return false;
    }
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("dylib"))
    {
        return true;
    }
    let mut header = [0_u8; 16];
    if file.read_exact(&mut header).is_err() {
        return false;
    }
    let magic_le = [0xcf, 0xfa, 0xed, 0xfe];
    let magic_be = [0xfe, 0xed, 0xfa, 0xcf];
    let fat_magic_be = [0xca, 0xfe, 0xba, 0xbe];
    let fat_magic_le = [0xbe, 0xba, 0xfe, 0xca];
    let magic4 = [header[0], header[1], header[2], header[3]];
    if magic4 == fat_magic_be || magic4 == fat_magic_le {
        return true;
    }
    if magic4 == magic_le {
        let filetype = u32::from_le_bytes([
            header[12], header[13], header[14], header[15],
        ]);
        return filetype == 6; // MH_DYLIB (reject MH_DSYM == 10)
    }
    if magic4 == magic_be {
        let filetype = u32::from_be_bytes([
            header[12], header[13], header[14], header[15],
        ]);
        return filetype == 6;
    }
    false
}

fn directory_size_bytes(dir: &Path) -> u64 {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut total = 0_u64;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            total = total.saturating_add(directory_size_bytes(&path));
        } else if let Ok(meta) = entry.metadata() {
            total = total.saturating_add(meta.len());
        }
    }
    total
}

fn run_laya_http_loop(
    listener: &TcpListener,
    stop_flag: &AtomicBool,
    engine: &Arc<LayaOnnxEngine>,
    service: &Arc<TuulikService>,
    model_name: &str,
) {
    let _ = listener.set_nonblocking(true);
    while !stop_flag.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((stream, _peer)) => {
                if stop_flag.load(Ordering::Acquire) {
                    let _ = stream.shutdown(Shutdown::Both);
                    break;
                }
                let eng = Arc::clone(engine);
                let svc = Arc::clone(service);
                let mname = model_name.to_owned();
                std::thread::spawn(move || {
                    handle_laya_http_conn(stream, &eng, &svc, &mname);
                });
            }
            Err(err) if err.kind() == ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(err) => {
                tracing::debug!(error = %err, "Laya loopback listener ended");
                break;
            }
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LayaClassifyPayload {
    #[serde(default)]
    from_email: String,
    #[serde(default)]
    subject: String,
    #[serde(default)]
    body_preview: String,
}

fn handle_laya_http_conn(
    mut stream: TcpStream,
    engine: &LayaOnnxEngine,
    service: &TuulikService,
    model_name: &str,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let Ok((method, path, body)) = read_http_request(&stream) else {
        let _ = write_json_response(
            &mut stream,
            400,
            br#"{"error":"bad request"}"#,
        );
        return;
    };

    if method == "GET" && path == "/health" {
        let payload =
            serde_json::json!({ "status": "ok", "model": model_name });
        let bytes = serde_json::to_vec(&payload).unwrap_or_default();
        let _ = write_json_response(&mut stream, 200, &bytes);
        return;
    }

    if method == "GET" && path == "/v1/models" {
        let payload = serde_json::json!({ "data": [{ "id": model_name }] });
        let bytes = serde_json::to_vec(&payload).unwrap_or_default();
        let _ = write_json_response(&mut stream, 200, &bytes);
        return;
    }

    if method == "POST" && (path == "/v1/classify" || path == "/classify") {
        let req: LayaClassifyPayload = match serde_json::from_slice(&body) {
            Ok(v) => v,
            Err(err) => {
                let payload = serde_json::json!({ "error": format!("invalid json: {err}") });
                let bytes = serde_json::to_vec(&payload).unwrap_or_default();
                let _ = write_json_response(&mut stream, 400, &bytes);
                return;
            }
        };
        let result = classify_with_laya_engine(engine, service, &req);
        match result {
            Ok((category_id, urgency, confidence)) => {
                let payload = serde_json::json!({
                    "categoryId": category_id,
                    "urgency": urgency.as_str(),
                    "confidence": confidence,
                    "needsL2Summary": false,
                });
                let bytes = serde_json::to_vec(&payload).unwrap_or_default();
                let _ = write_json_response(&mut stream, 200, &bytes);
            }
            Err(err) => {
                let payload = serde_json::json!({ "error": err });
                let bytes = serde_json::to_vec(&payload).unwrap_or_default();
                let _ = write_json_response(&mut stream, 500, &bytes);
            }
        }
        return;
    }

    let _ = write_json_response(&mut stream, 404, br#"{"error":"not found"}"#);
}

fn classify_with_laya_engine(
    engine: &LayaOnnxEngine,
    service: &TuulikService,
    req: &LayaClassifyPayload,
) -> Result<(String, Urgency, f64), String> {
    let cats = service.list_categories_for_prompt().unwrap_or_default();
    let cat_ids: Vec<String> = if cats.is_empty() {
        vec![
            "work".to_owned(),
            "verification".to_owned(),
            "finance".to_owned(),
            "promo".to_owned(),
        ]
    } else {
        cats.iter().map(|c| c.id.clone()).collect()
    };
    let cat_labels: Vec<String> = if cats.is_empty() {
        cat_ids.clone()
    } else {
        let desc_max = if cats.len() > 8 { 36 } else { 52 };
        cats.iter()
            .map(|c| {
                let collapsed = c
                    .description_prompt
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                let short_desc: String =
                    collapsed.chars().take(desc_max).collect();
                if short_desc.is_empty() {
                    format!("{} ({})", c.name, c.id)
                } else {
                    format!("{}: {short_desc}", c.name)
                }
            })
            .collect()
    };
    let cleaned_body = {
        let cleaned = tuulik_core::clean_body_for_triage(&req.body_preview);
        if cleaned.is_empty() {
            req.body_preview.trim().to_owned()
        } else {
            cleaned
        }
    };
    let content = format!(
        "Subject: {}\nBody: {}\nFrom: {}",
        req.subject.trim(),
        cleaned_body,
        req.from_email.trim(),
    );

    let cat_res = engine
        .classify_choice(
            "Select the best matching mailbox category for this email based on its subject and body content.",
            &cat_labels,
            &content,
        )
        .map_err(|e| e.to_string())?;
    let chosen_cat = cat_ids
        .get(cat_res.chosen_index)
        .cloned()
        .unwrap_or_else(|| "work".to_owned());

    let urgency_opts = vec![
        "instant immediate security alert otp direct personal action required"
            .to_owned(),
        "digest routine work update bill receipt collaboration notification"
            .to_owned(),
        "silent promotional marketing advertisement newsletter bulk spam"
            .to_owned(),
    ];
    let urg_res = engine
        .classify_choice(
            "Select the notification urgency level for this email.",
            &urgency_opts,
            &content,
        )
        .map_err(|e| e.to_string())?;
    let chosen_urgency = match urg_res.chosen_index {
        0 => Urgency::Instant,
        2 => Urgency::Silent,
        _ => Urgency::Digest,
    };

    let combined_conf =
        cat_res.confidence.min(urg_res.confidence).clamp(0.0, 1.0);
    Ok((chosen_cat, chosen_urgency, combined_conf))
}

fn read_http_request(
    stream: &TcpStream,
) -> Result<(String, String, Vec<u8>), String> {
    let mut reader = BufReader::new(stream);
    let mut request_line = String::new();
    reader
        .read_line(&mut request_line)
        .map_err(|e| e.to_string())?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_owned();
    let path = parts
        .next()
        .unwrap_or("/")
        .split('?')
        .next()
        .unwrap_or("/")
        .to_owned();

    let mut content_length = 0_usize;
    let mut header_bytes = request_line.len();
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line).map_err(|e| e.to_string())?;
        header_bytes = header_bytes.saturating_add(n);
        if n == 0
            || line == "\r\n"
            || line == "\n"
            || header_bytes > MAX_HTTP_REQ_BYTES
        {
            break;
        }
        if let Some((name, val)) = line.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
            && let Ok(len) = val.trim().parse::<usize>()
        {
            content_length = len.min(MAX_HTTP_REQ_BYTES);
        }
    }

    let mut body = vec![0_u8; content_length];
    if content_length > 0 {
        reader.read_exact(&mut body).map_err(|e| e.to_string())?;
    }
    Ok((method, path, body))
}

fn write_json_response(
    stream: &mut TcpStream,
    status: u16,
    body: &[u8],
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        _ => "Internal Server Error",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tri_platform_ort_archive_resolution_covers_all_targets() {
        for os in [DesktopOs::MacOs, DesktopOs::Linux, DesktopOs::Windows] {
            assert!(
                resolve_ort_archive_spec(os, "aarch64").is_some(),
                "missing arm64 spec for {os:?}"
            );
            assert!(
                resolve_ort_archive_spec(os, "x86_64").is_some(),
                "missing x86_64 spec for {os:?}"
            );
        }
    }

    #[test]
    fn hf_and_ort_candidate_urls_follow_mirror_priority_with_fallback() {
        assert_eq!(
            hf_file_url(LayaMirrorSource::HuggingFace, "model.onnx"),
            "https://huggingface.co/soyelmismo/laya-multilingual-onnx/resolve/main/model.onnx"
        );
        assert_eq!(
            hf_candidate_urls(LayaMirrorSource::HfMirror, "model-fp32.onnx"),
            vec![
                "https://hf-mirror.com/soyelmismo/laya-multilingual-onnx/resolve/main/model-fp32.onnx"
                    .to_owned(),
                "https://huggingface.co/soyelmismo/laya-multilingual-onnx/resolve/main/model-fp32.onnx"
                    .to_owned(),
            ]
        );
        assert_eq!(
            ort_candidate_urls(
                LayaMirrorSource::HfMirror,
                "onnxruntime-osx-arm64-1.20.1.tgz"
            ),
            vec![
                "https://gh-proxy.com/https://github.com/microsoft/onnxruntime/releases/download/v1.20.1/onnxruntime-osx-arm64-1.20.1.tgz"
                    .to_owned(),
                "https://github.com/microsoft/onnxruntime/releases/download/v1.20.1/onnxruntime-osx-arm64-1.20.1.tgz"
                    .to_owned(),
            ]
        );
    }

    #[test]
    fn status_surfaces_live_progress_and_last_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let storage = tuulik_core::Storage::open(&dir.path().join("tuulik.db"))
            .expect("open db");
        let svc = Arc::new(TuulikService::new(
            storage,
            tuulik_core::PlatformAdapters::headless_default(),
            tuulik_core::BatchedApprovalPolicy::default(),
            tuulik_core::ServiceRuntimeInfo::default(),
        ));
        let mgr = LayaManager::new(dir.path().to_path_buf(), svc, None);
        mgr.emit_progress("model", 1024, Some(4096), 42, false, None);
        let mid = mgr.status();
        assert_eq!(mid.progress_stage.as_deref(), Some("model"));
        assert_eq!(mid.progress_percent, Some(42));
        assert_eq!(mid.downloaded_bytes, Some(1024));
        assert_eq!(mid.total_bytes, Some(4096));

        {
            let mut guard = mgr.state.lock().expect("lock");
            guard.last_error = Some("network reset".to_owned());
        }
        mgr.emit_progress(
            "error",
            0,
            None,
            0,
            true,
            Some("network reset".to_owned()),
        );
        let done = mgr.status();
        assert!(done.progress_stage.is_none());
        assert_eq!(done.last_error.as_deref(), Some("network reset"));
    }

    #[test]
    fn valid_ort_dylib_rejects_macho_dsym_and_extract_skips_dsym_entries() {
        let dir = tempfile::tempdir().expect("tempdir");

        let dsym_path = dir.path().join("bad.dylib");
        let mut dsym_bytes = vec![0_u8; 128];
        dsym_bytes[0..4].copy_from_slice(&[0xcf, 0xfa, 0xed, 0xfe]);
        dsym_bytes[12..16].copy_from_slice(&10_u32.to_le_bytes()); // MH_DSYM
        fs::write(&dsym_path, &dsym_bytes).expect("write dsym");
        assert!(!is_valid_ort_dylib_file(&dsym_path));

        let real_path = dir.path().join("good.dylib");
        let mut real_bytes = vec![0_u8; 128];
        real_bytes[0..4].copy_from_slice(&[0xcf, 0xfa, 0xed, 0xfe]);
        real_bytes[12..16].copy_from_slice(&6_u32.to_le_bytes()); // MH_DYLIB
        fs::write(&real_path, &real_bytes).expect("write real");
        assert!(is_valid_ort_dylib_file(&real_path));

        // Build a .tgz containing a valid libonnxruntime.1.20.1.dylib followed
        // by a .dSYM dwarf companion with the same basename; extraction must
        // keep the real dylib and ignore the dSYM entry.
        let tgz_path = dir.path().join("ort.tgz");
        {
            let file = File::create(&tgz_path).expect("create tgz");
            let gz = flate2::write::GzEncoder::new(
                file,
                flate2::Compression::fast(),
            );
            let mut tar = tar::Builder::new(gz);

            let mut hdr1 = tar::Header::new_gnu();
            hdr1.set_size(real_bytes.len() as u64);
            hdr1.set_mode(0o755);
            hdr1.set_cksum();
            tar.append_data(
                &mut hdr1,
                "onnxruntime-osx-arm64-1.20.1/lib/libonnxruntime.1.20.1.dylib",
                real_bytes.as_slice(),
            )
            .expect("append real");

            let mut hdr2 = tar::Header::new_gnu();
            hdr2.set_size(dsym_bytes.len() as u64);
            hdr2.set_mode(0o644);
            hdr2.set_cksum();
            tar.append_data(
                &mut hdr2,
                "onnxruntime-osx-arm64-1.20.1/lib/libonnxruntime.1.20.1.dylib.dSYM/Contents/Resources/DWARF/libonnxruntime.1.20.1.dylib",
                dsym_bytes.as_slice(),
            )
            .expect("append dsym");

            tar.finish().expect("finish tar");
        }

        let runtime_dir = dir.path().join("runtime");
        fs::create_dir_all(&runtime_dir).expect("mkdir runtime");
        let spec = OrtArchiveSpec {
            archive_name: "ort.tgz",
            dylib_filename: "libonnxruntime.dylib",
            is_zip: false,
        };
        extract_ort_dylib(&tgz_path, &runtime_dir, &spec).expect("extract ort");
        let out_dylib = runtime_dir.join("libonnxruntime.dylib");
        assert!(is_valid_ort_dylib_file(&out_dylib));
    }
}
