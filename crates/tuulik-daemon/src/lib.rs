//! `tuulik-daemon`: headless desktop background daemon implementing
//! `tuulik-core`'s [`tuulik_core::PlatformAdapters`] via tri-platform
//! `Factory + Adapter`, periodic distillation/approval scheduling, and local
//! IPC dispatch.

pub mod ipc;
pub mod platform;
pub mod scheduler;

use std::path::PathBuf;
use std::sync::Arc;

use tuulik_core::{
    BatchedApprovalPolicy, CoreError, ServiceRuntimeInfo, Storage,
    TuulikService,
};
use tuulik_mail::ProviderRegistry;

use crate::ipc::{IpcDispatcher, IpcEndpoint};
use crate::platform::{DesktopEnv, DesktopPlatformFactory};
use crate::scheduler::{DaemonScheduler, DistillationScheduleConfig};

/// Top-level headless daemon runtime container.
#[derive(Debug)]
pub struct DaemonRuntime {
    pub env: DesktopEnv,
    pub endpoint: IpcEndpoint,
    pub service: Arc<TuulikService>,
    pub scheduler: DaemonScheduler,
    pub ipc: IpcDispatcher,
}

impl DaemonRuntime {
    /// Boot a headless daemon runtime backed by the provided [`Storage`].
    pub fn boot(
        env: DesktopEnv,
        daemon_executable: PathBuf,
        storage: Storage,
        ipc_token: impl Into<String>,
    ) -> Self {
        let endpoint = IpcEndpoint::resolve(&env);
        let adapters = DesktopPlatformFactory::build(&env, daemon_executable);
        let approval_policy = BatchedApprovalPolicy::default();
        let scheduler = DaemonScheduler::new(
            DistillationScheduleConfig::default(),
            approval_policy.clone(),
        );
        let service = TuulikService::new(
            storage,
            adapters,
            approval_policy,
            ServiceRuntimeInfo {
                connected: true,
                daemon_version: env!("CARGO_PKG_VERSION").to_owned(),
                rss_bytes: 0,
                next_distillation_at: Some("03:00".to_owned()),
                decision_provider: "laya-sidecar".to_owned(),
                generative_provider: "direct-api".to_owned(),
            },
        )
        .into_shared();
        let ipc = IpcDispatcher::new(service.clone(), ipc_token);

        Self {
            env,
            endpoint,
            service,
            scheduler,
            ipc,
        }
    }

    /// Boot an ephemeral in-memory daemon runtime (for smoke checks & tests).
    pub fn boot_in_memory(
        ipc_token: impl Into<String>,
    ) -> Result<Self, CoreError> {
        let env = DesktopEnv::current();
        let exe = std::env::current_exe()
            .unwrap_or_else(|_| PathBuf::from("tuulik-daemon"));
        let storage = Storage::open_in_memory()?;
        Ok(Self::boot(env, exe, storage, ipc_token))
    }

    /// Return the count of built-in mail providers registered in `tuulik-mail`.
    pub const fn registered_provider_count(&self) -> usize {
        ProviderRegistry::all().len()
    }
}

#[cfg(test)]
mod tests;
