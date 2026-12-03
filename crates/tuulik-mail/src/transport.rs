//! Protocol-agnostic [`MailTransport`] and [`SyncEngine`] abstractions.
//!
//! v1 targets IMAP/IDLE + SMTP while preserving [`ProtocolKind::JmapReserved`]
//! so Fastmail/Stalwart JMAP support can plug in cleanly in v2.

use serde::{Deserialize, Serialize};

use crate::error::MailError;
use crate::provider::ProviderProfile;

/// Underlying mail wire protocol.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProtocolKind {
    ImapSmtp,
    /// Reserved for v2 native JMAP transport (Fastmail / Stalwart).
    JmapReserved,
}

/// Connection & synchronization state for a single account session.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SessionState {
    Disconnected,
    Connecting,
    Authenticating,
    Syncing,
    Idling,
    Suspended,
    BackoffWait,
    AuthExpired,
}

/// Incremental synchronization checkpoint persisted per account/folder.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncCheckpoint {
    pub folder: String,
    pub uid_validity: Option<u32>,
    pub highest_modseq: Option<u64>,
    pub last_seen_uid: u32,
}

/// Minimal fetched message envelope returned by [`MailTransport`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchedEnvelope {
    pub remote_uid: u32,
    pub message_id: Option<String>,
    pub from_email: String,
    pub subject: String,
    pub body_text: String,
    pub received_at: i64,
}

/// Output of one incremental sync step.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncBatch {
    pub next_checkpoint: SyncCheckpoint,
    pub messages: Vec<FetchedEnvelope>,
    pub expunged_uids: Vec<u32>,
}

/// Outbound SMTP/JMAP message payload.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboundMessage {
    pub from: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub subject: String,
    pub body_text: String,
}

/// Idempotent remote folder/flag mutation pushed via Outbox.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RemoteMutation {
    SetRead { remote_uid: u32, read: bool },
    SetStarred { remote_uid: u32, starred: bool },
    Archive { remote_uid: u32 },
    MoveToTrash { remote_uid: u32 },
    Expunge { remote_uids: Vec<u32> },
}

/// Event emitted by an active `IMAP IDLE` (or JMAP push) watch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WatchEvent {
    NewMailAvailable { folder: String },
    HeartbeatRenewDue,
    ConnectionLost { reason: String },
}

/// Provider-tuned keepalive parameters derived from [`ProviderProfile`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IdleKeepalivePolicy {
    pub renew_interval_secs: u64,
    pub max_concurrent_conns: u8,
    pub send_rfc2971_id: bool,
}

impl IdleKeepalivePolicy {
    pub const fn from_profile(profile: &ProviderProfile) -> Self {
        Self {
            renew_interval_secs: profile.idle_renew_secs,
            max_concurrent_conns: profile.max_concurrent_conns,
            send_rfc2971_id: profile.requires_rfc2971_id,
        }
    }
}

/// Cross-platform mail transport abstraction (IMAP/IDLE + SMTP; JMAP v2).
pub trait MailTransport: Send + Sync {
    fn protocol_kind(&self) -> ProtocolKind;

    fn sync_incremental(
        &self,
        checkpoint: &SyncCheckpoint,
    ) -> Result<SyncBatch, MailError>;

    fn poll_watch(&self) -> Result<Option<WatchEvent>, MailError>;

    fn apply_mutation(
        &self,
        mutation: &RemoteMutation,
    ) -> Result<(), MailError>;

    fn send_message(
        &self,
        message: &OutboundMessage,
    ) -> Result<String, MailError>;
}

/// High-level synchronization engine coordinating checkpoints and transport
/// lifecycles across desktop daemon and mobile background fetch.
pub trait SyncEngine: Send + Sync {
    fn state(&self) -> SessionState;

    fn run_once(
        &mut self,
        checkpoint: &SyncCheckpoint,
    ) -> Result<SyncBatch, MailError>;
}

/// Deterministic in-memory transport for unit testing sync engines and
/// pipelines without network sockets.
#[derive(Clone, Debug, Default)]
pub struct MockMailTransport {
    pub protocol: Option<ProtocolKind>,
    pub pending_messages: Vec<FetchedEnvelope>,
}

impl MailTransport for MockMailTransport {
    fn protocol_kind(&self) -> ProtocolKind {
        self.protocol.unwrap_or(ProtocolKind::ImapSmtp)
    }

    fn sync_incremental(
        &self,
        checkpoint: &SyncCheckpoint,
    ) -> Result<SyncBatch, MailError> {
        let new_msgs: Vec<FetchedEnvelope> = self
            .pending_messages
            .iter()
            .filter(|m| m.remote_uid > checkpoint.last_seen_uid)
            .cloned()
            .collect();
        let next_uid = new_msgs
            .iter()
            .map(|m| m.remote_uid)
            .max()
            .unwrap_or(checkpoint.last_seen_uid);

        Ok(SyncBatch {
            next_checkpoint: SyncCheckpoint {
                folder: checkpoint.folder.clone(),
                uid_validity: checkpoint.uid_validity.or(Some(1)),
                highest_modseq: checkpoint.highest_modseq.map(|m| m + 1),
                last_seen_uid: next_uid,
            },
            messages: new_msgs,
            expunged_uids: Vec::new(),
        })
    }

    fn poll_watch(&self) -> Result<Option<WatchEvent>, MailError> {
        Ok(Some(WatchEvent::HeartbeatRenewDue))
    }

    fn apply_mutation(
        &self,
        _mutation: &RemoteMutation,
    ) -> Result<(), MailError> {
        Ok(())
    }

    fn send_message(
        &self,
        _message: &OutboundMessage,
    ) -> Result<String, MailError> {
        Ok("<mock-message-id@tuulik.local>".to_owned())
    }
}

/// Basic synchronous engine driver wrapping any [`MailTransport`].
#[derive(Debug)]
pub struct BasicSyncEngine<T: MailTransport> {
    transport: T,
    state: SessionState,
}

impl<T: MailTransport> BasicSyncEngine<T> {
    pub const fn new(transport: T) -> Self {
        Self {
            transport,
            state: SessionState::Disconnected,
        }
    }

    pub const fn transport(&self) -> &T {
        &self.transport
    }
}

impl<T: MailTransport> SyncEngine for BasicSyncEngine<T> {
    fn state(&self) -> SessionState {
        self.state
    }

    fn run_once(
        &mut self,
        checkpoint: &SyncCheckpoint,
    ) -> Result<SyncBatch, MailError> {
        self.state = SessionState::Syncing;
        let result = self.transport.sync_incremental(checkpoint);
        self.state = match &result {
            Ok(_) => SessionState::Idling,
            Err(MailError::AuthExpired(_)) => SessionState::AuthExpired,
            Err(_) => SessionState::BackoffWait,
        };
        result
    }
}
