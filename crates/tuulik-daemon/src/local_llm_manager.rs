//! Zero-dependency local System 2 LLM manager (`llama-server` + `Qwen3.5` GGUF).
//!
//! Handles `ModelScope`/`HF-Mirror`/`HuggingFace` resumable downloads, SHA-256
//! verification, lazy on-demand startup, and idle memory unload.

use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tuulik_ai::{AiError, DiscoveredModel, LocalLlmBridge};
use tuulik_core::{
    CancelLocalLlmDownloadResponseDto, DEFAULT_LOCAL_LLM_ENDPOINT,
    DEFAULT_LOCAL_LLM_MODEL, DeleteLocalLlmRequest, DeleteLocalLlmResponseDto,
    DownloadLocalLlmRequest, DownloadLocalLlmResponseDto,
    GenerativeSlotProvider, LocalLlmMirrorSource, LocalLlmRuntimeStatusDto,
    LocalLlmTier, TuulikService,
};

use crate::platform::DesktopOs;
use crate::sync_supervisor::{DaemonEvent, DaemonEventBus};

const LLAMA_CPP_TAG: &str = "b13435";
const LLAMA_RUNTIME_INSTALL_TAG: &str = "b13435-r2";
const LLAMA_LISTEN_HOST: &str = "127.0.0.1";
const LLAMA_LISTEN_PORT: u16 = 18422;
const DEFAULT_IDLE_UNLOAD_SECS: u64 = 300;
const STARTUP_HEALTH_TIMEOUT: Duration = Duration::from_secs(45);
const HEALTH_POLL_INTERVAL: Duration = Duration::from_millis(200);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LlamaArchiveSpec {
    pub archive_name: &'static str,
    pub sha256: &'static str,
    pub fallback_archive_name: Option<&'static str>,
    pub fallback_sha256: Option<&'static str>,
    pub server_bin: &'static str,
    pub is_zip: bool,
}

/// Resolve the prebuilt `ggml-org/llama.cpp` server archive specification for
/// a `(DesktopOs, target_arch)` pair unconditionally across all hosts.
pub fn resolve_llama_archive_spec(
    os: DesktopOs,
    arch: &str,
) -> Option<LlamaArchiveSpec> {
    match (os, arch) {
        (DesktopOs::MacOs, "aarch64") => Some(LlamaArchiveSpec {
            archive_name: "llama-b13435-bin-macos-arm64.tar.gz",
            sha256: "b8fc9481304339d3cc5f65765c15a586ac23685a889e7f1c0d72a2e3218240b4",
            fallback_archive_name: None,
            fallback_sha256: None,
            server_bin: "llama-server",
            is_zip: false,
        }),
        (DesktopOs::Linux, "x86_64") => Some(LlamaArchiveSpec {
            archive_name: "llama-b13435-bin-ubuntu-x64.tar.gz",
            sha256: "019514439e3397a7c83686c3529132bfe75787e6fd9893214a1416b84763f045",
            fallback_archive_name: None,
            fallback_sha256: None,
            server_bin: "llama-server",
            is_zip: false,
        }),
        (DesktopOs::Linux, "aarch64") => Some(LlamaArchiveSpec {
            archive_name: "llama-b13435-bin-ubuntu-arm64.tar.gz",
            sha256: "9a892f7a3741e116fcdb0ab6f1de3cf72ece97fb143572b575ca48fe7840c40a",
            fallback_archive_name: None,
            fallback_sha256: None,
            server_bin: "llama-server",
            is_zip: false,
        }),
        (DesktopOs::Windows, "x86_64") => Some(LlamaArchiveSpec {
            archive_name: "llama-b13435-bin-win-vulkan-x64.zip",
            sha256: "3944d9c22ea564b768eff65086dd701686912b9d4c4f88306dff6fe9c35fffc4",
            fallback_archive_name: Some("llama-b13435-bin-win-cpu-x64.zip"),
            fallback_sha256: Some(
                "370cb8d2d0c1735a5fb83eec6d4a6916f39566b9fbb864baee9f0d409b47189c",
            ),
            server_bin: "llama-server.exe",
            is_zip: true,
        }),
        (DesktopOs::Windows, "aarch64") => Some(LlamaArchiveSpec {
            archive_name: "llama-b13435-bin-win-cpu-arm64.zip",
            sha256: "0d8731086664c9c93d9008b5652a0c817513252336f4433da2f58c6c3a4d548c",
            fallback_archive_name: None,
            fallback_sha256: None,
            server_bin: "llama-server.exe",
            is_zip: true,
        }),
        _ => None,
    }
}

/// Build ordered candidate GGUF model download URLs honoring China-direct
/// `ModelScope` preference and mirror fallbacks.
pub fn model_candidate_urls(
    mirror: LocalLlmMirrorSource,
    tier: LocalLlmTier,
) -> Vec<String> {
    let repo = tier.repo_id();
    let file = tier.filename();
    let ms = format!(
        "https://www.modelscope.cn/models/{repo}/resolve/master/{file}"
    );
    let hfm = format!("https://hf-mirror.com/{repo}/resolve/main/{file}");
    let hf = format!("https://huggingface.co/{repo}/resolve/main/{file}");
    match mirror {
        LocalLlmMirrorSource::ModelScope => vec![ms, hfm, hf],
        LocalLlmMirrorSource::HfMirror => vec![hfm, ms, hf],
        LocalLlmMirrorSource::HuggingFace => vec![hf, hfm, ms],
    }
}

/// Build ordered candidate `llama-server` archive download URLs.
pub fn runtime_candidate_urls(
    mirror: LocalLlmMirrorSource,
    archive_name: &str,
) -> Vec<String> {
    let official = format!(
        "https://github.com/ggml-org/llama.cpp/releases/download/{LLAMA_CPP_TAG}/{archive_name}"
    );
    let gh_proxy = format!("https://gh-proxy.com/{official}");
    let mut urls = Vec::with_capacity(3);
    if let Ok(custom_base) = std::env::var("TUULIK_LLAMA_MIRROR_BASE") {
        let trimmed = custom_base.trim().trim_end_matches('/');
        if !trimmed.is_empty() {
            urls.push(format!("{trimmed}/{archive_name}"));
        }
    }
    match mirror {
        LocalLlmMirrorSource::ModelScope | LocalLlmMirrorSource::HfMirror => {
            urls.push(gh_proxy);
            urls.push(official);
        }
        LocalLlmMirrorSource::HuggingFace => {
            urls.push(official);
            urls.push(gh_proxy);
        }
    }
    urls
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LocalLlmInstallMetadata {
    active_tier: Option<LocalLlmTier>,
    #[serde(default)]
    installed_tiers: Vec<LocalLlmTier>,
    #[serde(default)]
    runtime_tag: String,
}

struct RunningLlamaServer {
    child: Child,
    tier: LocalLlmTier,
    last_used_at: Arc<Mutex<Instant>>,
    stop_flag: Arc<AtomicBool>,
    reaper_handle: Option<JoinHandle<()>>,
}

struct LocalLlmManagerState {
    downloading: bool,
    downloading_tier: Option<LocalLlmTier>,
    download_cancel: Option<Arc<AtomicBool>>,
    last_error: Option<String>,
    progress_stage: Option<String>,
    progress_percent: Option<u8>,
    downloaded_bytes: Option<u64>,
    total_bytes: Option<u64>,
    server: Option<RunningLlamaServer>,
}

/// Manages 3-tier local `Qwen3.5` GGUF models, prebuilt `llama-server`
/// extraction, resumable China-friendly downloads, lazy process start, and
/// idle memory unload inside `tuulik-daemon`.
pub struct LocalLlmManager {
    data_dir: PathBuf,
    service: Arc<TuulikService>,
    event_bus: Option<DaemonEventBus>,
    state: Arc<Mutex<LocalLlmManagerState>>,
    idle_unload_secs: u64,
}

impl fmt::Debug for LocalLlmManager {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LocalLlmManager")
            .field("data_dir", &self.data_dir)
            .field("idle_unload_secs", &self.idle_unload_secs)
            .finish_non_exhaustive()
    }
}

impl Drop for LocalLlmManager {
    fn drop(&mut self) {
        self.stop_server();
    }
}

impl LocalLlmManager {
    pub fn new(
        data_dir: PathBuf,
        service: Arc<TuulikService>,
        event_bus: Option<DaemonEventBus>,
    ) -> Self {
        Self {
            data_dir,
            service,
            event_bus,
            state: Arc::new(Mutex::new(LocalLlmManagerState {
                downloading: false,
                downloading_tier: None,
                download_cancel: None,
                last_error: None,
                progress_stage: None,
                progress_percent: None,
                downloaded_bytes: None,
                total_bytes: None,
                server: None,
            })),
            idle_unload_secs: DEFAULT_IDLE_UNLOAD_SECS,
        }
    }

    fn root_dir(&self) -> PathBuf {
        self.data_dir.join("local-llm")
    }

    fn runtime_dir(&self) -> PathBuf {
        self.root_dir().join("runtime")
    }

    fn models_dir(&self) -> PathBuf {
        self.root_dir().join("models")
    }

    fn meta_path(&self) -> PathBuf {
        self.root_dir().join("install.json")
    }

    fn model_path(&self, tier: LocalLlmTier) -> PathBuf {
        self.models_dir().join(tier.filename())
    }

    fn server_bin_path(&self) -> Option<PathBuf> {
        let spec = resolve_llama_archive_spec(
            DesktopOs::current(),
            std::env::consts::ARCH,
        )?;
        let path = self.runtime_dir().join(spec.server_bin);
        path.is_file().then_some(path)
    }

    fn read_install_metadata(&self) -> LocalLlmInstallMetadata {
        let Ok(raw) = fs::read_to_string(self.meta_path()) else {
            return LocalLlmInstallMetadata::default();
        };
        serde_json::from_str(&raw).unwrap_or_default()
    }

    fn write_install_metadata(
        &self,
        meta: &LocalLlmInstallMetadata,
    ) -> Result<(), String> {
        fs::create_dir_all(self.root_dir()).map_err(|e| e.to_string())?;
        let bytes =
            serde_json::to_vec_pretty(meta).map_err(|e| e.to_string())?;
        fs::write(self.meta_path(), bytes).map_err(|e| e.to_string())
    }

    fn detect_installed_tiers_on_disk(&self) -> Vec<LocalLlmTier> {
        let meta = self.read_install_metadata();
        let mut tiers = Vec::new();
        for tier in LocalLlmTier::ALL {
            let model_file = self.model_path(tier);
            if model_file.is_file()
                && fs::metadata(&model_file).is_ok_and(|m| m.len() > 0)
            {
                tiers.push(tier);
            }
        }
        if tiers.is_empty() && !meta.installed_tiers.is_empty() {
            // Reconcile stale metadata if files were deleted externally.
            let cleaned = LocalLlmInstallMetadata {
                active_tier: None,
                installed_tiers: Vec::new(),
                runtime_tag: meta.runtime_tag,
            };
            let _ = self.write_install_metadata(&cleaned);
        }
        tiers
    }

    /// Return `true` when `llama-server` runtime AND the requested tier (or at
    /// least one tier if `model_id` is `None`) are present on disk.
    pub fn is_model_installed(&self, model_id: Option<&str>) -> bool {
        if self.server_bin_path().is_none() {
            return false;
        }
        let installed = self.detect_installed_tiers_on_disk();
        if installed.is_empty() {
            return false;
        }
        match model_id.map(str::trim).filter(|s| !s.is_empty()) {
            Some(id) => LocalLlmTier::from_model_id(id)
                .is_some_and(|tier| installed.contains(&tier)),
            None => true,
        }
    }

    /// Persist the explicitly activated local LLM tier (`None` until saved
    /// or after switching away from `LocalLlm`).
    pub fn set_active_tier(&self, tier: Option<LocalLlmTier>) {
        let mut meta = self.read_install_metadata();
        meta.active_tier = tier;
        let _ = self.write_install_metadata(&meta);
    }

    /// Return the current runtime & download status snapshot.
    pub fn status(&self) -> LocalLlmRuntimeStatusDto {
        let meta = self.read_install_metadata();
        let runtime_ready = self.server_bin_path().is_some();
        let installed_tiers = self.detect_installed_tiers_on_disk();
        let installed = runtime_ready && !installed_tiers.is_empty();
        let active_tier =
            meta.active_tier.filter(|t| installed_tiers.contains(t));
        let model_name = active_tier
            .or_else(|| installed_tiers.first().copied())
            .map_or_else(String::new, |t| t.model_id().to_owned());

        let (
            running,
            downloading,
            downloading_tier,
            last_error,
            progress_stage,
            progress_percent,
            downloaded_bytes,
            total_bytes,
        ) = self.state.lock().map_or_else(
            |_| (false, false, None, None, None, None, None, None),
            |mut guard| {
                let alive = if let Some(srv) = guard.server.as_mut() {
                    if matches!(srv.child.try_wait(), Ok(None)) {
                        true
                    } else {
                        if let Some(mut dead) = guard.server.take() {
                            dead.stop_flag.store(true, Ordering::Release);
                            if let Some(h) = dead.reaper_handle.take() {
                                let _ = h.join();
                            }
                        }
                        false
                    }
                } else {
                    false
                };
                (
                    alive,
                    guard.downloading,
                    guard.downloading_tier,
                    guard.last_error.clone(),
                    guard.progress_stage.clone(),
                    guard.progress_percent,
                    guard.downloaded_bytes,
                    guard.total_bytes,
                )
            },
        );

        let disk_bytes = directory_size_bytes(&self.root_dir());
        LocalLlmRuntimeStatusDto {
            installed,
            running,
            downloading,
            active_tier,
            installed_tiers,
            downloading_tier,
            endpoint: DEFAULT_LOCAL_LLM_ENDPOINT.to_owned(),
            model_name,
            disk_bytes,
            runtime_ready,
            last_error,
            progress_stage,
            progress_percent,
            downloaded_bytes,
            total_bytes,
        }
    }

    /// Start background download & verification for `req.tier`.
    pub fn start_download(
        self: &Arc<Self>,
        req: &DownloadLocalLlmRequest,
    ) -> DownloadLocalLlmResponseDto {
        let cancel_flag = Arc::new(AtomicBool::new(false));
        {
            let Ok(mut guard) = self.state.lock() else {
                return DownloadLocalLlmResponseDto {
                    started: false,
                    message: "Local LLM 状态锁异常".to_owned(),
                };
            };
            if guard.downloading {
                return DownloadLocalLlmResponseDto {
                    started: false,
                    message: "本地模型正在下载中，请勿重复启动".to_owned(),
                };
            }
            guard.downloading = true;
            guard.downloading_tier = Some(req.tier);
            guard.download_cancel = Some(Arc::clone(&cancel_flag));
            guard.last_error = None;
            guard.progress_stage = Some("preparing".to_owned());
            guard.progress_percent = Some(0);
            guard.downloaded_bytes = Some(0);
            guard.total_bytes = Some(req.tier.size_bytes());
        }

        let this = Arc::clone(self);
        let tier = req.tier;
        let mirror = req.mirror;
        let spawned = std::thread::Builder::new()
            .name("tuulik-local-llm-dl".to_owned())
            .spawn(move || {
                this.run_download_task(tier, mirror, &cancel_flag);
            });

        if let Err(err) = spawned {
            if let Ok(mut guard) = self.state.lock() {
                guard.downloading = false;
                guard.downloading_tier = None;
                guard.download_cancel = None;
                guard.last_error = Some(err.to_string());
            }
            return DownloadLocalLlmResponseDto {
                started: false,
                message: format!("启动下载线程失败: {err}"),
            };
        }

        DownloadLocalLlmResponseDto {
            started: true,
            message: format!("已开始下载 {}", req.tier.filename()),
        }
    }

    pub fn cancel_download(&self) -> CancelLocalLlmDownloadResponseDto {
        let mut had_active = false;
        let mut tier_name = String::new();
        if let Ok(mut guard) = self.state.lock() {
            if let Some(t) = guard.downloading_tier {
                t.model_id().clone_into(&mut tier_name);
            }
            if let Some(flag) = guard.download_cancel.as_ref() {
                flag.store(true, Ordering::Release);
                had_active = true;
            } else if guard.downloading {
                had_active = true;
            }
            if guard.downloading {
                guard.downloading = false;
                guard.downloading_tier = None;
                guard.download_cancel = None;
                guard.progress_stage = None;
                guard.progress_percent = None;
                guard.downloaded_bytes = None;
                guard.total_bytes = None;
            }
        }
        if had_active {
            self.emit_progress(&tier_name, "cancelled", 0, None, 0, true, None);
        }
        CancelLocalLlmDownloadResponseDto {
            cancelled: had_active,
        }
    }

    /// Delete either a specific tier (leaving runtime + other tiers intact) or
    /// the entire `local-llm/` directory when `req.tier` is `None`.
    pub fn delete_model(
        &self,
        req: &DeleteLocalLlmRequest,
    ) -> Result<DeleteLocalLlmResponseDto, String> {
        self.cancel_download();

        if let Some(tier) = req.tier {
            let running_this = self.state.lock().ok().is_some_and(|g| {
                g.server.as_ref().is_some_and(|s| s.tier == tier)
            });
            if running_this {
                self.stop_server();
            }

            let model_file = self.model_path(tier);
            let part_file = model_file.with_extension("gguf.part");
            let removed_model = if model_file.exists() {
                fs::remove_file(&model_file).map_err(|err| {
                    format!("failed removing `{}`: {err}", model_file.display())
                })?;
                true
            } else {
                false
            };
            let removed_part =
                part_file.exists() && fs::remove_file(&part_file).is_ok();
            let deleted = removed_model || removed_part;

            let remaining = self.detect_installed_tiers_on_disk();
            let mut meta = self.read_install_metadata();
            meta.installed_tiers.clone_from(&remaining);
            if meta.active_tier == Some(tier) {
                meta.active_tier = remaining.first().copied();
            }
            let _ = self.write_install_metadata(&meta);

            self.sync_ai_config_after_delete(&remaining, meta.active_tier);
            Ok(DeleteLocalLlmResponseDto { deleted })
        } else {
            self.stop_server();
            let dir = self.root_dir();
            if !dir.exists() {
                return Ok(DeleteLocalLlmResponseDto { deleted: false });
            }
            fs::remove_dir_all(&dir).map_err(|err| {
                format!(
                    "failed removing local-llm directory `{}`: {err}",
                    dir.display()
                )
            })?;
            self.sync_ai_config_after_delete(&[], None);
            Ok(DeleteLocalLlmResponseDto { deleted: true })
        }
    }

    fn sync_ai_config_after_delete(
        &self,
        remaining: &[LocalLlmTier],
        next_active: Option<LocalLlmTier>,
    ) {
        if let Ok(mut cfg) = self.service.get_ai_config()
            && cfg.generative_slot.provider == GenerativeSlotProvider::LocalLlm
        {
            if let Some(next_tier) =
                next_active.filter(|t| remaining.contains(t))
            {
                next_tier
                    .model_id()
                    .clone_into(&mut cfg.generative_slot.model);
                let _ = self.service.save_ai_config(&cfg);
            } else if remaining.is_empty() {
                // Keep un-downloaded preset pointed at built-in LocalLlm defaults;
                // runtime & IPC guards block use until a tier is downloaded.
                cfg.generative_slot.provider = GenerativeSlotProvider::LocalLlm;
                DEFAULT_LOCAL_LLM_ENDPOINT
                    .clone_into(&mut cfg.generative_slot.endpoint);
                DEFAULT_LOCAL_LLM_MODEL
                    .clone_into(&mut cfg.generative_slot.model);
                cfg.generative_slot.credential_id = None;
                cfg.generative_slot.cli_preset = None;
                cfg.generative_slot.cli_command = None;
                cfg.generative_slot.cli_extra_args.clear();
                let _ = self.service.save_ai_config(&cfg);
            }
        }
    }

    /// Stop the running `llama-server` child process and wait for clean exit.
    pub fn stop_server(&self) {
        stop_server_in_state(&self.state);
    }

    /// Ensure `llama-server` is running with the requested tier loaded.
    /// Fails closed if the tier is not downloaded on disk.
    pub fn ensure_server_running(&self, model_id: &str) -> Result<(), String> {
        let tier = LocalLlmTier::from_model_id(model_id).ok_or_else(|| {
            format!("未知的本地模型档位 `{model_id}`，请先在设置中选择并下载一档模型")
        })?;
        let Some(server_bin) = self.server_bin_path() else {
            return Err(
                "llama-server 运行时尚未下载，请先在设置中下载本地模型"
                    .to_owned(),
            );
        };
        let model_path = self.model_path(tier);
        if !model_path.is_file() {
            return Err(format!(
                "本地模型 `{}` 尚未下载，请先在设置中完成下载后再启用",
                tier.filename()
            ));
        }

        // Fast path: reuse alive process serving the same tier.
        if let Ok(mut guard) = self.state.lock()
            && let Some(srv) = guard.server.as_mut()
            && srv.tier == tier
            && matches!(srv.child.try_wait(), Ok(None))
        {
            if let Ok(mut ts) = srv.last_used_at.lock() {
                *ts = Instant::now();
            }
            return Ok(());
        }

        // Otherwise stop old server (if switching tiers or dead) and spawn new.
        self.stop_server();

        let runtime_dir = self.runtime_dir();
        ensure_runtime_soname_links(&runtime_dir);
        let stderr_log_path = self.root_dir().join("llama-server.stderr.log");
        let stderr_stdio = File::create(&stderr_log_path)
            .map_or_else(|_| Stdio::null(), Stdio::from);

        let mut cmd = Command::new(&server_bin);
        cmd.args([
            "--host",
            LLAMA_LISTEN_HOST,
            "--port",
            &LLAMA_LISTEN_PORT.to_string(),
            "-m",
            &model_path.to_string_lossy(),
            "--alias",
            tier.model_id(),
            "--ctx-size",
            "8192",
            "--jinja",
            "--no-webui",
        ])
        .current_dir(&runtime_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(stderr_stdio);

        #[cfg(target_os = "linux")]
        {
            let existing = std::env::var("LD_LIBRARY_PATH").unwrap_or_default();
            let combined = if existing.is_empty() {
                runtime_dir.to_string_lossy().into_owned()
            } else {
                format!("{}:{existing}", runtime_dir.display())
            };
            cmd.env("LD_LIBRARY_PATH", combined);
        }

        let mut child = cmd.spawn().map_err(|err| {
            format!(
                "启动 llama-server 失败 (`{}`): {err}",
                server_bin.display()
            )
        })?;

        if let Err(err) =
            wait_for_llama_health(&mut child, Some(&stderr_log_path))
        {
            let _ = child.kill();
            let _ = child.wait();
            return Err(err);
        }

        let last_used_at = Arc::new(Mutex::new(Instant::now()));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let reaper_handle = self.spawn_idle_reaper(
            Arc::clone(&last_used_at),
            Arc::clone(&stop_flag),
        );

        if let Ok(mut guard) = self.state.lock() {
            guard.server = Some(RunningLlamaServer {
                child,
                tier,
                last_used_at,
                stop_flag,
                reaper_handle,
            });
        }
        Ok(())
    }

    fn spawn_idle_reaper(
        &self,
        last_used_at: Arc<Mutex<Instant>>,
        stop_flag: Arc<AtomicBool>,
    ) -> Option<JoinHandle<()>> {
        let idle_limit = Duration::from_secs(self.idle_unload_secs.max(1));
        let weak_state: Weak<Mutex<LocalLlmManagerState>> =
            Arc::downgrade(&self.state);
        std::thread::Builder::new()
            .name("tuulik-local-llm-reaper".to_owned())
            .spawn(move || {
                while !stop_flag.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_secs(10));
                    if stop_flag.load(Ordering::Acquire) {
                        break;
                    }
                    let expired = last_used_at
                        .lock()
                        .ok()
                        .is_some_and(|ts| ts.elapsed() >= idle_limit);
                    if expired {
                        if let Some(state_arc) = weak_state.upgrade() {
                            tracing::info!(
                                "local LLM idle timeout reached; unloading llama-server to reclaim memory"
                            );
                            stop_server_in_state(&state_arc);
                        }
                        break;
                    }
                }
            })
            .ok()
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "mirrors DaemonEvent::LocalLlmDownloadProgress fields directly"
    )]
    fn emit_progress(
        &self,
        tier: &str,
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
            bus.publish(DaemonEvent::LocalLlmDownloadProgress {
                tier: tier.to_owned(),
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
        self: &Arc<Self>,
        tier: LocalLlmTier,
        mirror: LocalLlmMirrorSource,
        cancel_flag: &AtomicBool,
    ) {
        let outcome =
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                self.execute_download_steps(tier, mirror, cancel_flag)
            })) {
                Ok(res) => res,
                Err(payload) => {
                    let msg = payload
                        .downcast_ref::<&str>()
                        .map(|s| (*s).to_owned())
                        .or_else(|| payload.downcast_ref::<String>().cloned())
                        .unwrap_or_else(|| "unknown panic payload".to_owned());
                    Err(format!("本地模型部署内部异常：{msg}"))
                }
            };
        let was_cancelled = cancel_flag.load(Ordering::Acquire);
        if let Ok(mut guard) = self.state.lock() {
            guard.downloading = false;
            guard.downloading_tier = None;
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
        let tier_id = tier.model_id();
        match outcome {
            Ok(()) => {
                self.emit_progress(tier_id, "ready", 0, None, 100, true, None);
            }
            Err(_) if was_cancelled => {
                self.emit_progress(
                    tier_id,
                    "cancelled",
                    0,
                    None,
                    0,
                    true,
                    None,
                );
            }
            Err(err) => {
                tracing::warn!(error = %err, tier = tier_id, "Local LLM deployment failed");
                self.emit_progress(
                    tier_id,
                    "error",
                    0,
                    None,
                    0,
                    true,
                    Some(err),
                );
            }
        }
    }

    fn execute_download_steps(
        self: &Arc<Self>,
        tier: LocalLlmTier,
        mirror: LocalLlmMirrorSource,
        cancel_flag: &AtomicBool,
    ) -> Result<(), String> {
        let root_dir = self.root_dir();
        let runtime_dir = self.runtime_dir();
        let models_dir = self.models_dir();
        fs::create_dir_all(&root_dir).map_err(|e| e.to_string())?;
        fs::create_dir_all(&runtime_dir).map_err(|e| e.to_string())?;
        fs::create_dir_all(&models_dir).map_err(|e| e.to_string())?;

        let tier_id = tier.model_id();

        // 1. Download & extract llama-server runtime if missing or outdated.
        let meta_before = self.read_install_metadata();
        if self.server_bin_path().is_none()
            || meta_before.runtime_tag != LLAMA_RUNTIME_INSTALL_TAG
        {
            let spec = resolve_llama_archive_spec(
                DesktopOs::current(),
                std::env::consts::ARCH,
            )
            .ok_or_else(|| {
                "当前操作系统或 CPU 架构暂不支持预编译 llama-server（macOS 仅支持 Apple Silicon）"
                    .to_owned()
            })?;
            self.download_and_extract_runtime(
                tier_id,
                mirror,
                &spec,
                &runtime_dir,
                cancel_flag,
            )?;
        }

        // 2. Resumable GGUF download + SHA-256 verification.
        let model_dest = self.model_path(tier);
        if !verify_file_sha256(&model_dest, tier.sha256()) {
            let urls = model_candidate_urls(mirror, tier);
            self.stream_download_resumable_with_fallbacks(
                &urls,
                &model_dest,
                Some(tier.sha256()),
                Some(tier.size_bytes()),
                cancel_flag,
                tier_id,
                "model",
                15,
                95,
            )?;
        }

        // 3. Persist install metadata without silently activating preset.
        let mut meta = self.read_install_metadata();
        LLAMA_RUNTIME_INSTALL_TAG.clone_into(&mut meta.runtime_tag);
        if !meta.installed_tiers.contains(&tier) {
            meta.installed_tiers.push(tier);
        }
        self.write_install_metadata(&meta)?;

        // 4. Smoke-verify llama-server starts cleanly with this model, leaving
        //    AI config persistence to explicit user Save.
        if cancel_flag.load(Ordering::Acquire) {
            return Err("下载已取消".to_owned());
        }
        self.emit_progress(tier_id, "starting", 0, None, 97, false, None);
        self.ensure_server_running(tier_id)?;

        Ok(())
    }

    fn download_and_extract_runtime(
        &self,
        tier_id: &str,
        mirror: LocalLlmMirrorSource,
        spec: &LlamaArchiveSpec,
        runtime_dir: &Path,
        cancel_flag: &AtomicBool,
    ) -> Result<(), String> {
        let primary_path = runtime_dir.join(spec.archive_name);
        let primary_urls = runtime_candidate_urls(mirror, spec.archive_name);
        self.emit_progress(tier_id, "runtime", 0, None, 2, false, None);

        let primary_res = self.stream_download_resumable_with_fallbacks(
            &primary_urls,
            &primary_path,
            Some(spec.sha256),
            None,
            cancel_flag,
            tier_id,
            "runtime",
            2,
            15,
        );

        let (downloaded_archive, used_spec_bin) = match primary_res {
            Ok(()) => (primary_path, spec.server_bin),
            Err(primary_err) => {
                if let (Some(fb_name), Some(fb_sha)) =
                    (spec.fallback_archive_name, spec.fallback_sha256)
                {
                    let fb_path = runtime_dir.join(fb_name);
                    let fb_urls = runtime_candidate_urls(mirror, fb_name);
                    self.stream_download_resumable_with_fallbacks(
                        &fb_urls,
                        &fb_path,
                        Some(fb_sha),
                        None,
                        cancel_flag,
                        tier_id,
                        "runtime",
                        2,
                        15,
                    )
                    .map_err(|fb_err| {
                        format!("{primary_err}; CPU 回退包亦失败: {fb_err}")
                    })?;
                    (fb_path, spec.server_bin)
                } else {
                    return Err(primary_err);
                }
            }
        };

        extract_llama_runtime(
            &downloaded_archive,
            runtime_dir,
            used_spec_bin,
            spec.is_zip,
        )?;
        let _ = fs::remove_file(&downloaded_archive);
        Ok(())
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "resumable download helper passes destination, checksum, and progress bounds explicitly"
    )]
    fn stream_download_resumable_with_fallbacks(
        &self,
        urls: &[String],
        dest: &Path,
        expected_sha256: Option<&str>,
        expected_size: Option<u64>,
        cancel_flag: &AtomicBool,
        tier_id: &str,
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
                match self.stream_download_resumable(
                    url,
                    dest,
                    expected_sha256,
                    expected_size,
                    cancel_flag,
                    tier_id,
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
                            "Local LLM artifact download attempt failed"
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
        reason = "resumable download helper passes destination, checksum, and progress bounds explicitly"
    )]
    fn stream_download_resumable(
        &self,
        url: &str,
        dest: &Path,
        expected_sha256: Option<&str>,
        expected_size: Option<u64>,
        cancel_flag: &AtomicBool,
        tier_id: &str,
        stage: &str,
        pct_start: u8,
        pct_end: u8,
    ) -> Result<(), String> {
        if cancel_flag.load(Ordering::Acquire) {
            return Err("下载已取消".to_owned());
        }
        let part_path = dest.with_extension(
            dest.extension()
                .and_then(|s| s.to_str())
                .map_or_else(|| "part".to_owned(), |ext| format!("{ext}.part")),
        );
        let existing_len = fs::metadata(&part_path).map_or(0, |m| m.len());

        // If `.part` already reached `expected_size`, try verifying directly.
        if let Some(exp_len) = expected_size
            && existing_len == exp_len
            && let Some(exp_sha) = expected_sha256
        {
            if verify_file_sha256(&part_path, exp_sha) {
                if dest.exists() {
                    let _ = fs::remove_file(dest);
                }
                fs::rename(&part_path, dest).map_err(|e| e.to_string())?;
                self.emit_progress(
                    tier_id,
                    stage,
                    exp_len,
                    Some(exp_len),
                    pct_end,
                    false,
                    None,
                );
                return Ok(());
            }
            let _ = fs::remove_file(&part_path);
        }

        let agent: ureq::Agent = ureq::Agent::config_builder()
            .proxy(ureq::Proxy::try_from_env())
            .timeout_connect(Some(Duration::from_secs(20)))
            .timeout_recv_response(Some(Duration::from_secs(45)))
            .timeout_recv_body(None)
            .http_status_as_error(false)
            .build()
            .into();

        let resume_offset = fs::metadata(&part_path).map_or(0, |m| m.len());
        let mut req = agent.get(url);
        if resume_offset > 0 {
            req = req.header("Range", &format!("bytes={resume_offset}-"));
        }
        let resp = req
            .call()
            .map_err(|err| format!("请求 `{url}` 失败: {err}"))?;
        let status = resp.status().as_u16();

        if status == 416 && resume_offset > 0 {
            // Range unsatisfied: verify if complete or discard stale `.part`.
            if let Some(exp_sha) = expected_sha256
                && verify_file_sha256(&part_path, exp_sha)
            {
                if dest.exists() {
                    let _ = fs::remove_file(dest);
                }
                fs::rename(&part_path, dest).map_err(|e| e.to_string())?;
                return Ok(());
            }
            let _ = fs::remove_file(&part_path);
            return Err("服务器拒绝断点范围，已清理缓存以便重下".to_owned());
        }

        if !(200..=299).contains(&status) {
            return Err(format!("HTTP {status} from `{url}`"));
        }

        let append_mode = status == 206 && resume_offset > 0;
        let content_len = resp.body().content_length();
        let total = if append_mode {
            content_len
                .map(|rem| resume_offset.saturating_add(rem))
                .or(expected_size)
        } else {
            content_len.or(expected_size)
        };

        let mut file = if append_mode {
            let mut f = OpenOptions::new()
                .create(true)
                .append(true)
                .open(&part_path)
                .map_err(|err| format!("打开续传临时文件失败: {err}"))?;
            f.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?;
            f
        } else {
            File::create(&part_path)
                .map_err(|err| format!("创建临时文件失败: {err}"))?
        };

        let mut reader = resp.into_body().into_reader();
        let mut buf = vec![0_u8; 65_536];
        let mut downloaded = if append_mode { resume_offset } else { 0 };
        let mut last_pct = pct_start;

        self.emit_progress(
            tier_id, stage, downloaded, total, pct_start, false, None,
        );

        loop {
            if cancel_flag.load(Ordering::Acquire) {
                drop(file);
                return Err("下载已取消".to_owned());
            }
            let n = reader
                .read(&mut buf)
                .map_err(|err| format!("读取下载流失败: {err}"))?;
            if n == 0 {
                break;
            }
            let Some(chunk) = buf.get(..n) else {
                drop(file);
                return Err("下载读取长度超出缓冲区".to_owned());
            };
            file.write_all(chunk)
                .map_err(|err| format!("写入本地文件失败: {err}"))?;
            downloaded =
                downloaded.saturating_add(u64::try_from(n).unwrap_or(0));

            if let Some(tot) = total.filter(|&v| v > 0) {
                let span = f64::from(pct_end.saturating_sub(pct_start));
                let frac = (downloaded as f64 / tot as f64).clamp(0.0, 1.0);
                let pct = pct_start.saturating_add((span * frac).round() as u8);
                if pct > last_pct {
                    last_pct = pct;
                    self.emit_progress(
                        tier_id,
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

        if let Some(expected) = expected_sha256
            && !verify_file_sha256(&part_path, expected)
        {
            let _ = fs::remove_file(&part_path);
            return Err(format!(
                "文件 SHA-256 校验失败（期望 {expected}），已删除损坏缓存"
            ));
        }

        if dest.exists() {
            let _ = fs::remove_file(dest);
        }
        fs::rename(&part_path, dest).map_err(|err| {
            format!("保存文件 `{}` 失败: {err}", dest.display())
        })?;
        self.emit_progress(
            tier_id, stage, downloaded, total, pct_end, false, None,
        );
        Ok(())
    }
}

impl LocalLlmBridge for LocalLlmManager {
    fn ensure_ready(&self, model_id: &str) -> Result<(), AiError> {
        self.ensure_server_running(model_id)
            .map_err(AiError::InvalidConfig)
    }

    fn installed_models(&self) -> Vec<DiscoveredModel> {
        if self.server_bin_path().is_none() {
            return Vec::new();
        }
        self.detect_installed_tiers_on_disk()
            .into_iter()
            .map(|tier| DiscoveredModel {
                id: tier.model_id().to_owned(),
                display_name: match tier {
                    LocalLlmTier::Lite => {
                        "Qwen3.5-0.8B (Q8_0 · 老旧机型)".to_owned()
                    }
                    LocalLlmTier::Balanced => {
                        "Qwen3.5-2B (Q4_K_M · 默认首选 8G)".to_owned()
                    }
                    LocalLlmTier::Pro => {
                        "Qwen3.5-4B (Q4_K_M · 高质主力 16G)".to_owned()
                    }
                },
            })
            .collect()
    }

    fn is_installed(&self, model_id: Option<&str>) -> bool {
        self.is_model_installed(model_id)
    }

    fn is_active(&self, model_id: Option<&str>) -> bool {
        if !self.is_model_installed(model_id) {
            return false;
        }
        let Some(active_tier) = self.read_install_metadata().active_tier else {
            return false;
        };
        match model_id.map(str::trim).filter(|s| !s.is_empty()) {
            Some(id) => LocalLlmTier::from_model_id(id) == Some(active_tier),
            None => true,
        }
    }

    fn on_request_finished(&self) {
        if let Ok(guard) = self.state.lock()
            && let Some(srv) = &guard.server
            && let Ok(mut ts) = srv.last_used_at.lock()
        {
            *ts = Instant::now();
        }
    }
}

fn stop_server_in_state(state: &Mutex<LocalLlmManagerState>) {
    let taken = state.lock().ok().and_then(|mut guard| guard.server.take());
    if let Some(mut srv) = taken {
        srv.stop_flag.store(true, Ordering::Release);
        let _ = srv.child.kill();
        let _ = srv.child.wait();
        if let Some(handle) = srv.reaper_handle.take()
            && handle.thread().id() != std::thread::current().id()
        {
            let _ = handle.join();
        }
    }
}

fn read_stderr_tail(stderr_log_path: Option<&Path>) -> Option<String> {
    let path = stderr_log_path?;
    let raw = fs::read_to_string(path).ok()?;
    let lines: Vec<&str> = raw
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    if lines.is_empty() {
        return None;
    }
    let tail_start = lines.len().saturating_sub(4);
    let joined = lines.get(tail_start..).unwrap_or(&lines).join(" | ");
    let mut capped = String::new();
    for ch in joined.chars().take(400) {
        capped.push(ch);
    }
    (!capped.is_empty()).then_some(capped)
}

fn wait_for_llama_health(
    child: &mut Child,
    stderr_log_path: Option<&Path>,
) -> Result<(), String> {
    let deadline = Instant::now() + STARTUP_HEALTH_TIMEOUT;
    let health_url =
        format!("http://{LLAMA_LISTEN_HOST}:{LLAMA_LISTEN_PORT}/health");
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_millis(400)))
        .timeout_recv_response(Some(Duration::from_millis(800)))
        .http_status_as_error(false)
        .build()
        .into();

    loop {
        if let Ok(Some(exit)) = child.try_wait() {
            return Err(read_stderr_tail(stderr_log_path).map_or_else(
                || format!("llama-server 启动后意外退出（exit={exit}）"),
                |tail| {
                    format!(
                        "llama-server 启动后意外退出（exit={exit}）：{tail}"
                    )
                },
            ));
        }
        if let Ok(resp) = agent.get(&health_url).call()
            && resp.status().as_u16() == 200
        {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err("llama-server 启动就绪超时（45s）".to_owned());
        }
        std::thread::sleep(HEALTH_POLL_INTERVAL);
    }
}

fn should_extract_runtime_entry(name: &str, server_bin: &str) -> bool {
    if name == server_bin {
        return true;
    }
    let has_runtime_ext = Path::new(name).extension().is_some_and(|ext| {
        ext.eq_ignore_ascii_case("dylib")
            || ext.eq_ignore_ascii_case("dll")
            || ext.eq_ignore_ascii_case("metal")
            || ext.eq_ignore_ascii_case("metallib")
    });
    has_runtime_ext || name.to_ascii_lowercase().contains(".so")
}

fn clean_stale_runtime_entries(runtime_dir: &Path, archive_path: &Path) {
    let Ok(entries) = fs::read_dir(runtime_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path == archive_path
            || path.extension().and_then(|s| s.to_str()) == Some("part")
        {
            continue;
        }
        let is_dir = fs::symlink_metadata(&path)
            .is_ok_and(|meta| meta.file_type().is_dir());
        if is_dir {
            let _ = fs::remove_dir_all(&path);
        } else {
            let _ = fs::remove_file(&path);
        }
    }
}

fn materialize_runtime_link(
    runtime_dir: &Path,
    link_name: &str,
    target_name: &str,
) -> Result<(), String> {
    if link_name == target_name {
        return Ok(());
    }
    let link_path = runtime_dir.join(link_name);
    if fs::symlink_metadata(&link_path).is_ok() {
        let _ = fs::remove_file(&link_path);
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target_name, &link_path).map_err(|err| {
            format!(
                "创建运行时符号链接 `{}` -> `{target_name}` 失败: {err}",
                link_path.display()
            )
        })?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        let src = runtime_dir.join(target_name);
        if src.is_file() {
            fs::copy(&src, &link_path).map_err(|err| {
                format!("复制运行时库 `{}` 失败: {err}", link_path.display())
            })?;
        }
        Ok(())
    }
}

fn derive_versioned_soname(file_name: &str) -> Option<String> {
    if let Some(base) = file_name.strip_suffix(".dylib") {
        let mut parts = base.rsplitn(4, '.');
        let patch = parts.next()?;
        let minor = parts.next()?;
        let major = parts.next()?;
        let stem = parts.next()?;
        if !stem.is_empty()
            && !major.is_empty()
            && major.bytes().all(|b| b.is_ascii_digit())
            && !minor.is_empty()
            && minor.bytes().all(|b| b.is_ascii_digit())
            && !patch.is_empty()
            && patch.bytes().all(|b| b.is_ascii_digit())
        {
            return Some(format!("{stem}.{major}.dylib"));
        }
    }
    if let Some((stem, rest)) = file_name.split_once(".so.") {
        let mut parts = rest.split('.');
        let major = parts.next()?;
        let minor = parts.next()?;
        let patch = parts.next()?;
        if parts.next().is_none()
            && !stem.is_empty()
            && !major.is_empty()
            && major.bytes().all(|b| b.is_ascii_digit())
            && !minor.is_empty()
            && minor.bytes().all(|b| b.is_ascii_digit())
            && !patch.is_empty()
            && patch.bytes().all(|b| b.is_ascii_digit())
        {
            return Some(format!("{stem}.so.{major}"));
        }
    }
    None
}

fn ensure_runtime_soname_links(runtime_dir: &Path) {
    let Ok(entries) = fs::read_dir(runtime_dir) else {
        return;
    };
    let mut candidates = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if fs::symlink_metadata(&path)
            .is_ok_and(|meta| meta.file_type().is_file())
            && let Some(file_name) =
                path.file_name().and_then(|s| s.to_str()).map(str::to_owned)
            && let Some(soname) = derive_versioned_soname(&file_name)
        {
            candidates.push((soname, file_name));
        }
    }
    for (soname, target_name) in candidates {
        let soname_path = runtime_dir.join(&soname);
        if fs::symlink_metadata(&soname_path).is_err() {
            let _ =
                materialize_runtime_link(runtime_dir, &soname, &target_name);
        }
    }
}

#[cfg(unix)]
fn set_executable_if_unix(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(meta) = fs::metadata(path) {
        let mut perms = meta.permissions();
        perms.set_mode(0o755);
        let _ = fs::set_permissions(path, perms);
    }
}

#[cfg(not(unix))]
const fn set_executable_if_unix(_path: &Path) {}

fn extract_llama_runtime(
    archive_path: &Path,
    runtime_dir: &Path,
    server_bin: &str,
    is_zip: bool,
) -> Result<(), String> {
    clean_stale_runtime_entries(runtime_dir, archive_path);
    let mut found_server = false;
    if is_zip {
        let file = File::open(archive_path).map_err(|e| e.to_string())?;
        let mut zip = zip::ZipArchive::new(file)
            .map_err(|e| format!("ZIP 解析失败: {e}"))?;
        for idx in 0..zip.len() {
            let mut entry = zip.by_index(idx).map_err(|e| e.to_string())?;
            if entry.is_dir() {
                continue;
            }
            let Some(name) = Path::new(entry.name())
                .file_name()
                .and_then(|s| s.to_str())
                .map(str::to_owned)
            else {
                continue;
            };
            if !should_extract_runtime_entry(&name, server_bin) {
                continue;
            }
            let target = runtime_dir.join(&name);
            let mut out = File::create(&target).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
            if name == server_bin {
                found_server = true;
            }
        }
    } else {
        let file = File::open(archive_path).map_err(|e| e.to_string())?;
        let gz = flate2::read::GzDecoder::new(file);
        let mut tar = tar::Archive::new(gz);
        let mut pending_links: Vec<(String, String)> = Vec::new();
        for entry_res in tar.entries().map_err(|e| e.to_string())? {
            let mut entry = entry_res.map_err(|e| e.to_string())?;
            let etype = entry.header().entry_type();
            if !etype.is_file() && !etype.is_symlink() && !etype.is_hard_link()
            {
                continue;
            }
            let path = entry.path().map_err(|e| e.to_string())?;
            let Some(name) =
                path.file_name().and_then(|s| s.to_str()).map(str::to_owned)
            else {
                continue;
            };
            if !should_extract_runtime_entry(&name, server_bin) {
                continue;
            }
            if etype.is_symlink() || etype.is_hard_link() {
                if let Ok(Some(link_target)) = entry.link_name()
                    && let Some(link_name) =
                        link_target.file_name().and_then(|s| s.to_str())
                {
                    pending_links.push((name, link_name.to_owned()));
                }
                continue;
            }
            let target = runtime_dir.join(&name);
            if fs::symlink_metadata(&target).is_ok() {
                let _ = fs::remove_file(&target);
            }
            let mut out = File::create(&target).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut out).map_err(|e| e.to_string())?;
            drop(out);
            set_executable_if_unix(&target);
            if name == server_bin {
                found_server = true;
            }
        }

        let passes = if cfg!(unix) { 1 } else { 3 };
        for _ in 0..passes {
            for (link_name, target_name) in &pending_links {
                materialize_runtime_link(runtime_dir, link_name, target_name)?;
            }
        }
    }

    ensure_runtime_soname_links(runtime_dir);

    if !found_server && !runtime_dir.join(server_bin).is_file() {
        return Err(format!("运行时归档中未找到 `{server_bin}`"));
    }
    Ok(())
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

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    use super::*;

    #[test]
    fn llama_archive_spec_covers_supported_tri_platform_targets() {
        let mac_arm = resolve_llama_archive_spec(DesktopOs::MacOs, "aarch64")
            .expect("mac arm64");
        assert!(!mac_arm.is_zip);
        assert_eq!(mac_arm.server_bin, "llama-server");
        assert!(mac_arm.archive_name.contains("macos-arm64"));

        // Intel Mac has no prebuilt archive in b13435.
        assert!(
            resolve_llama_archive_spec(DesktopOs::MacOs, "x86_64").is_none()
        );

        let linux_x64 = resolve_llama_archive_spec(DesktopOs::Linux, "x86_64")
            .expect("linux x64");
        assert!(!linux_x64.is_zip);

        let linux_arm = resolve_llama_archive_spec(DesktopOs::Linux, "aarch64")
            .expect("linux arm64");
        assert!(!linux_arm.is_zip);

        let win_x64 = resolve_llama_archive_spec(DesktopOs::Windows, "x86_64")
            .expect("win x64");
        assert!(win_x64.is_zip);
        assert_eq!(win_x64.server_bin, "llama-server.exe");
        assert!(win_x64.fallback_archive_name.is_some());

        let win_arm = resolve_llama_archive_spec(DesktopOs::Windows, "aarch64")
            .expect("win arm64");
        assert!(win_arm.is_zip);
    }

    #[test]
    fn model_candidate_urls_honor_mirror_preference() {
        let ms = model_candidate_urls(
            LocalLlmMirrorSource::ModelScope,
            LocalLlmTier::Balanced,
        );
        assert!(ms[0].starts_with("https://www.modelscope.cn/"));
        assert!(ms[1].starts_with("https://hf-mirror.com/"));
        assert!(ms[2].starts_with("https://huggingface.co/"));

        let hf = model_candidate_urls(
            LocalLlmMirrorSource::HuggingFace,
            LocalLlmTier::Pro,
        );
        assert!(hf[0].starts_with("https://huggingface.co/"));
        assert!(hf[1].starts_with("https://hf-mirror.com/"));
        assert!(hf[2].starts_with("https://www.modelscope.cn/"));
    }

    #[test]
    fn un_downloaded_manager_fails_closed_on_ensure_ready() {
        let dir = tempfile::tempdir().expect("tempdir");
        let svc = Arc::new(TuulikService::new_in_memory().expect("svc"));
        let mgr =
            Arc::new(LocalLlmManager::new(dir.path().to_path_buf(), svc, None));
        assert!(!mgr.is_model_installed(None));
        assert!(mgr.installed_models().is_empty());
        assert!(mgr.ensure_ready(LocalLlmTier::Balanced.model_id()).is_err());
    }

    #[test]
    fn ipc_dispatcher_rejects_local_llm_preset_before_download() {
        let dir = tempfile::tempdir().expect("tempdir");
        let svc = Arc::new(TuulikService::new_in_memory().expect("svc"));
        let mgr = Arc::new(LocalLlmManager::new(
            dir.path().to_path_buf(),
            svc.clone(),
            None,
        ));
        let dispatcher = crate::ipc::IpcDispatcher::new(svc, "tok")
            .with_local_llm_manager(mgr);

        let mut cfg = tuulik_core::AiEngineConfigDto::default();
        cfg.generative_slot.provider = GenerativeSlotProvider::LocalLlm;
        cfg.generative_slot.endpoint = DEFAULT_LOCAL_LLM_ENDPOINT.to_owned();
        cfg.generative_slot.model =
            tuulik_core::DEFAULT_LOCAL_LLM_MODEL.to_owned();

        let err = dispatcher
            .save_ai_config(&cfg)
            .expect_err("un-downloaded localLlm preset must be rejected");
        assert!(err.to_string().contains("尚未下载"));

        // Switching to a different un-downloaded tier must also be rejected.
        let mut pro_cfg = cfg.clone();
        pro_cfg.generative_slot.model = LocalLlmTier::Pro.model_id().to_owned();
        let err_pro = dispatcher
            .save_ai_config(&pro_cfg)
            .expect_err("un-downloaded pro localLlm tier must be rejected");
        assert!(err_pro.to_string().contains("尚未下载"));

        // Editing unrelated settings on untouched default localLlm succeeds.
        cfg.global_preference_prompt = "验证码保持即时提醒".to_owned();
        cfg.otp_bypass_silent = false;
        let saved = dispatcher
            .save_ai_config(&cfg)
            .expect("non-generative edit should succeed");
        assert_eq!(saved.global_preference_prompt, "验证码保持即时提醒");
        assert!(!saved.otp_bypass_silent);
    }

    #[test]
    fn installed_local_llm_stays_inactive_until_saved_and_resets_when_switched()
    {
        let dir = tempfile::tempdir().expect("tempdir");
        let svc = Arc::new(TuulikService::new_in_memory().expect("svc"));
        let mgr = Arc::new(LocalLlmManager::new(
            dir.path().to_path_buf(),
            svc.clone(),
            None,
        ));

        let Some(spec) = resolve_llama_archive_spec(
            DesktopOs::current(),
            std::env::consts::ARCH,
        ) else {
            // Targets without a prebuilt llama-server archive (e.g. Intel macOS)
            // intentionally report local LLM as unavailable.
            assert!(
                !mgr.is_model_installed(Some(
                    LocalLlmTier::Balanced.model_id()
                ))
            );
            assert!(mgr.status().active_tier.is_none());
            return;
        };
        fs::create_dir_all(mgr.runtime_dir()).expect("mkdir runtime");
        fs::create_dir_all(mgr.models_dir()).expect("mkdir models");
        fs::write(mgr.runtime_dir().join(spec.server_bin), b"mock-bin")
            .expect("write mock bin");
        fs::write(mgr.model_path(LocalLlmTier::Balanced), b"mock-gguf-weights")
            .expect("write mock gguf");

        assert!(
            mgr.is_model_installed(Some(LocalLlmTier::Balanced.model_id()))
        );
        assert!(mgr.status().active_tier.is_none());
        assert!(!mgr.is_active(Some(LocalLlmTier::Balanced.model_id())));

        let dispatcher = crate::ipc::IpcDispatcher::new(svc, "tok")
            .with_local_llm_manager(mgr.clone());
        let mut local_cfg = tuulik_core::AiEngineConfigDto::default();
        local_cfg.generative_slot.provider = GenerativeSlotProvider::LocalLlm;
        local_cfg.generative_slot.endpoint =
            DEFAULT_LOCAL_LLM_ENDPOINT.to_owned();
        local_cfg.generative_slot.model =
            LocalLlmTier::Balanced.model_id().to_owned();
        dispatcher
            .save_ai_config(&local_cfg)
            .expect("save installed localLlm preset");

        assert_eq!(mgr.status().active_tier, Some(LocalLlmTier::Balanced));
        assert!(mgr.is_active(Some(LocalLlmTier::Balanced.model_id())));

        let mut ollama_cfg = local_cfg;
        ollama_cfg.generative_slot.provider = GenerativeSlotProvider::Ollama;
        ollama_cfg.generative_slot.endpoint =
            "http://127.0.0.1:11434/v1".to_owned();
        ollama_cfg.generative_slot.model = "qwen2.5:7b".to_owned();
        dispatcher
            .save_ai_config(&ollama_cfg)
            .expect("switch away to ollama");

        assert!(mgr.status().active_tier.is_none());
        assert!(!mgr.is_active(Some(LocalLlmTier::Balanced.model_id())));
    }

    #[test]
    fn resumable_download_appends_part_and_verifies_sha256() {
        let dir = tempfile::tempdir().expect("tempdir");
        let svc = Arc::new(TuulikService::new_in_memory().expect("svc"));
        let mgr = LocalLlmManager::new(dir.path().to_path_buf(), svc, None);

        let full_payload = b"hello-tuulik-resumable-gguf-payload!";
        let mut hasher = Sha256::new();
        hasher.update(full_payload);
        let expected_sha = format!("{:x}", hasher.finalize());

        let dest = dir.path().join("test.gguf");
        let part = dir.path().join("test.gguf.part");
        // Seed first 10 bytes as an interrupted partial download.
        fs::write(&part, &full_payload[..10]).expect("seed part");

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        let server_handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().expect("accept");
            let mut reader = BufReader::new(stream.try_clone().expect("clone"));
            let mut range_hdr = None;
            loop {
                let mut line = String::new();
                let n = reader.read_line(&mut line).expect("read line");
                if n == 0 || line == "\r\n" || line == "\n" {
                    break;
                }
                if let Some((k, v)) = line.split_once(':')
                    && k.trim().eq_ignore_ascii_case("range")
                {
                    range_hdr = Some(v.trim().to_owned());
                }
            }
            assert_eq!(range_hdr.as_deref(), Some("bytes=10-"));
            let rest = &full_payload[10..];
            let resp = format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                rest.len()
            );
            stream.write_all(resp.as_bytes()).expect("write hdr");
            stream.write_all(rest).expect("write rest");
        });

        let cancel = AtomicBool::new(false);
        mgr.stream_download_resumable(
            &format!("http://{addr}/test.gguf"),
            &dest,
            Some(&expected_sha),
            Some(full_payload.len() as u64),
            &cancel,
            "qwen3.5-2b-q4_k_m",
            "model",
            0,
            100,
        )
        .expect("resumable download ok");

        server_handle.join().expect("server thread");
        assert_eq!(fs::read(&dest).expect("read dest"), full_payload);
        assert!(!part.exists());
    }

    #[test]
    fn extract_llama_runtime_materializes_symlinks_appearing_before_targets() {
        let dir = tempfile::tempdir().expect("tempdir");
        let archive_path = dir.path().join("llama-test.tar.gz");
        let runtime_dir = dir.path().join("runtime");
        fs::create_dir_all(&runtime_dir).expect("mkdir runtime");

        {
            let file = File::create(&archive_path).expect("create tar.gz");
            let gz = flate2::write::GzEncoder::new(
                file,
                flate2::Compression::default(),
            );
            let mut tar = tar::Builder::new(gz);

            // Symlink appears BEFORE target dylib in tar archive.
            let mut sym_hdr = tar::Header::new_gnu();
            sym_hdr.set_entry_type(tar::EntryType::Symlink);
            sym_hdr.set_size(0);
            sym_hdr.set_mode(0o777);
            tar.append_link(
                &mut sym_hdr,
                "build/bin/libmtmd.1.dylib",
                "libmtmd.1.2.0.dylib",
            )
            .expect("append symlink");

            let dylib_bytes = b"mock-mtmd-dylib";
            let mut dylib_hdr = tar::Header::new_gnu();
            dylib_hdr.set_size(dylib_bytes.len() as u64);
            dylib_hdr.set_mode(0o755);
            tar.append_data(
                &mut dylib_hdr,
                "build/bin/libmtmd.1.2.0.dylib",
                &dylib_bytes[..],
            )
            .expect("append dylib");

            let bin_bytes = b"#!/bin/sh\necho ok\n";
            let mut bin_hdr = tar::Header::new_gnu();
            bin_hdr.set_size(bin_bytes.len() as u64);
            bin_hdr.set_mode(0o755);
            tar.append_data(
                &mut bin_hdr,
                "build/bin/llama-server",
                &bin_bytes[..],
            )
            .expect("append bin");

            tar.into_inner()
                .expect("finish gz")
                .finish()
                .expect("flush");
        }

        extract_llama_runtime(
            &archive_path,
            &runtime_dir,
            "llama-server",
            false,
        )
        .expect("extract ok");

        assert!(runtime_dir.join("llama-server").is_file());
        assert_eq!(
            fs::read(runtime_dir.join("libmtmd.1.dylib")).expect("read link"),
            b"mock-mtmd-dylib"
        );
    }

    #[test]
    fn ensure_runtime_soname_links_repairs_missing_versioned_links() {
        let dir = tempfile::tempdir().expect("tempdir");
        fs::write(dir.path().join("libmtmd.1.2.0.dylib"), b"dylib-data")
            .expect("write dylib");
        fs::write(dir.path().join("libggml.so.1.3.0"), b"so-data")
            .expect("write so");

        ensure_runtime_soname_links(dir.path());

        assert_eq!(
            fs::read(dir.path().join("libmtmd.1.dylib")).expect("read dylib"),
            b"dylib-data"
        );
        assert_eq!(
            fs::read(dir.path().join("libggml.so.1")).expect("read so"),
            b"so-data"
        );
    }
}
