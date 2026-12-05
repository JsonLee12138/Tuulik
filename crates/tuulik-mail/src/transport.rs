//! Protocol-agnostic [`MailTransport`] and [`SyncEngine`] abstractions.
//!
//! v1 targets IMAP/IDLE + SMTP while preserving [`ProtocolKind::JmapReserved`]
//! and [`ProtocolKind::GraphReserved`] so Fastmail/Stalwart JMAP and Microsoft
//! Graph transports can plug in cleanly in v2.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;

use serde::{Deserialize, Serialize};

use crate::error::MailError;
use crate::provider::{CanonicalFolderRole, ProviderProfile};

/// Underlying mail wire protocol.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProtocolKind {
    ImapSmtp,
    /// Reserved for v2 native JMAP transport (Fastmail / Stalwart).
    JmapReserved,
    /// Reserved for v2 Microsoft Graph transport (Outlook / M365).
    GraphReserved,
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
    #[serde(default)]
    pub initial_sync_completed: bool,
    #[serde(default)]
    pub backfill_oldest_uid: Option<u32>,
    #[serde(default)]
    pub backfill_target_uid: Option<u32>,
}

/// Discovered remote folder returned by `LIST`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredFolder {
    pub remote_name_raw: String,
    pub display_name: String,
    pub role: CanonicalFolderRole,
    pub selectable: bool,
    pub delimiter: Option<String>,
}

/// Attachment metadata parsed from a fetched RFC 5322 message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchedAttachmentMeta {
    pub id: String,
    pub filename: String,
    pub mime_type: String,
    pub size_bytes: u64,
}

/// Fetched message envelope & parsed body returned by [`MailTransport`] or
/// async IMAP sync.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchedEnvelope {
    pub remote_uid: u32,
    pub message_id: Option<String>,
    #[serde(default)]
    pub remote_msg_id: Option<String>,
    #[serde(default)]
    pub reply_to_email: Option<String>,
    #[serde(default)]
    pub in_reply_to: Option<String>,
    #[serde(default)]
    pub references_header: Option<String>,
    #[serde(default)]
    pub thread_id: Option<String>,
    #[serde(default)]
    pub gmail_labels: Vec<String>,
    #[serde(default)]
    pub from_name: Option<String>,
    pub from_email: String,
    #[serde(default)]
    pub to_emails: Vec<String>,
    #[serde(default)]
    pub cc_emails: Vec<String>,
    pub subject: String,
    #[serde(default)]
    pub snippet: String,
    pub body_text: String,
    #[serde(default)]
    pub body_html: Option<String>,
    #[serde(default)]
    pub attachments: Vec<FetchedAttachmentMeta>,
    #[serde(default)]
    pub list_id: Option<String>,
    #[serde(default)]
    pub list_unsubscribe: Option<String>,
    #[serde(default)]
    pub list_unsub_post: Option<String>,
    #[serde(default)]
    pub is_read: bool,
    #[serde(default)]
    pub is_starred: bool,
    #[serde(default)]
    pub body_truncated: bool,
    #[serde(default)]
    pub internal_date_epoch: Option<i64>,
    pub received_at: i64,
}

/// Output of one incremental sync step.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncBatch {
    pub next_checkpoint: SyncCheckpoint,
    pub messages: Vec<FetchedEnvelope>,
    pub expunged_uids: Vec<u32>,
    /// True when the server's `UIDVALIDITY` changed and local folder state
    /// must be rebuilt from scratch.
    #[serde(default)]
    pub uid_validity_reset: bool,
    /// True when this batch belongs to background historical backfill or lazy
    /// secondary-folder pagination (zero AI L1/L2 & zero notification sounds).
    #[serde(default)]
    pub is_backfill: bool,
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

/// Server-reported destination mailbox state from RFC 4315 `COPYUID` after a
/// remote `UID MOVE` or `UID COPY` command.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImapMoveOutcome {
    pub dest_folder: String,
    pub dest_uid_validity: Option<u32>,
    /// Mapping of source-folder UID -> destination-folder UID returned by
    /// `COPYUID` (empty if the server omitted `COPYUID`).
    pub copied_uids: BTreeMap<u32, u32>,
}

/// Event emitted by an active `IMAP IDLE` (or JMAP push) watch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WatchEvent {
    NewMailAvailable { folder: String },
    HeartbeatRenewDue,
    ConnectionLost { reason: String },
}

/// Compact summary of one newly arrived message included in [`NewMailEvent`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewMailSummary {
    pub remote_uid: u32,
    pub from_email: String,
    pub from_name: Option<String>,
    pub subject: String,
    pub snippet: String,
    pub received_at: i64,
}

/// Structured mailbox arrival / change event produced after incremental sync,
/// ready for `tuulik-daemon` event-bus broadcast and Phase 3 notification
/// engine subscriptions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewMailEvent {
    pub account_id: String,
    pub folder: String,
    pub new_count: u32,
    pub expunged_count: u32,
    pub uid_validity_reset: bool,
    pub messages: Vec<NewMailSummary>,
    pub synced_at_epoch: i64,
    #[serde(default)]
    pub is_backfill: bool,
}

impl NewMailEvent {
    /// Build a structured [`NewMailEvent`] from a completed [`SyncBatch`].
    pub fn from_sync_batch(
        account_id: impl Into<String>,
        batch: &SyncBatch,
        synced_at_epoch: i64,
    ) -> Self {
        Self::from_new_envelopes(
            account_id,
            batch.next_checkpoint.folder.clone(),
            &batch.messages,
            batch.expunged_uids.len() as u32,
            batch.uid_validity_reset,
            synced_at_epoch,
        )
    }

    /// Build a structured [`NewMailEvent`] from the exact slice of newly
    /// arrived [`FetchedEnvelope`]s (excluding e.g. `CONDSTORE` flag updates
    /// on previously ingested UIDs).
    pub fn from_new_envelopes(
        account_id: impl Into<String>,
        folder: impl Into<String>,
        envelopes: &[FetchedEnvelope],
        expunged_count: u32,
        uid_validity_reset: bool,
        synced_at_epoch: i64,
    ) -> Self {
        let messages: Vec<NewMailSummary> = envelopes
            .iter()
            .map(|msg| NewMailSummary {
                remote_uid: msg.remote_uid,
                from_email: msg.from_email.clone(),
                from_name: msg.from_name.clone(),
                subject: msg.subject.clone(),
                snippet: msg.snippet.clone(),
                received_at: msg.received_at,
            })
            .collect();
        Self {
            account_id: account_id.into(),
            folder: folder.into(),
            new_count: messages.len() as u32,
            expunged_count,
            uid_validity_reset,
            messages,
            synced_at_epoch,
            is_backfill: false,
        }
    }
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

/// Boxed future alias for async mail transport implementations.
pub type BoxMailFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, MailError>> + Send + 'a>>;

/// Cross-platform mail transport abstraction (IMAP/IDLE + SMTP; JMAP/Graph v2).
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

/// Async mail transport abstraction for Tokio-driven IMAP/IDLE, JMAP, and
/// Graph implementations.
pub trait AsyncMailTransport: Send + Sync {
    fn protocol_kind(&self) -> ProtocolKind;

    fn list_folders(&self) -> BoxMailFuture<'_, Vec<DiscoveredFolder>>;

    fn sync_incremental<'a>(
        &'a self,
        checkpoint: &'a SyncCheckpoint,
    ) -> BoxMailFuture<'a, SyncBatch>;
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
                initial_sync_completed: true,
                backfill_oldest_uid: checkpoint.backfill_oldest_uid,
                backfill_target_uid: checkpoint.backfill_target_uid,
            },
            messages: new_msgs,
            expunged_uids: Vec::new(),
            uid_validity_reset: false,
            is_backfill: false,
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
