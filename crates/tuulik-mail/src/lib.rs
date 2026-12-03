//! `tuulik-mail`: 100% cross-platform email provider registry and transport
//! abstractions (IMAP/IDLE + SMTP, JMAP reserved for v2).

pub mod error;
pub mod provider;
pub mod transport;

pub use error::MailError;
pub use provider::{
    CanonicalFolderRole, ProviderProfile, ProviderRegistry,
    build_rfc2971_id_command,
};
pub use transport::{
    BasicSyncEngine, FetchedEnvelope, IdleKeepalivePolicy, MailTransport,
    MockMailTransport, OutboundMessage, ProtocolKind, RemoteMutation,
    SessionState, SyncBatch, SyncCheckpoint, SyncEngine, WatchEvent,
};

#[cfg(test)]
mod tests;
