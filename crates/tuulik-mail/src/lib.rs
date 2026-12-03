//! `tuulik-mail`: 100% cross-platform email provider registry, `OAuth2` PKCE /
//! `XOAUTH2` single-flight token refresher, and async IMAP over `rustls` sync
//! engine (with JMAP / Graph reserved for v2).

pub mod error;
pub mod imap_sync;
pub mod oauth;
pub mod provider;
pub mod transport;

pub use error::MailError;
pub use imap_sync::{
    AccountConcurrencyLimiter, ImapCredentials, ImapSession, RawMessageDecoder,
    SelectedMailbox, connect_imap_tls, make_snippet, parse_rfc5322_message,
    sync_imap_stream,
};
pub use oauth::{
    AccountAuthStateSink, BoxOAuthFuture, DEFAULT_REFRESH_MARGIN_SECS,
    LazyStoreOAuthBackend, NoopAuthStateSink, OAuthCredentialBackend,
    OAuthHttpClient, OAuthHttpResponse, OAuthProviderConfig, OAuthTokenSet,
    PkceSession, RustlsOAuthHttpClient, SingleFlightTokenRefresher,
    build_authorization_url, build_xoauth2_sasl_response,
    compute_s256_challenge, exchange_authorization_code, verify_oauth_state,
};
pub use provider::{
    CanonicalFolderRole, CustomProviderRule, ProviderProfile, ProviderRegistry,
    ServerOverrides, build_rfc2971_id_command, extract_email_domain,
    map_generic_folder_role,
};
pub use transport::{
    AsyncMailTransport, BasicSyncEngine, BoxMailFuture, DiscoveredFolder,
    FetchedAttachmentMeta, FetchedEnvelope, IdleKeepalivePolicy, MailTransport,
    MockMailTransport, OutboundMessage, ProtocolKind, RemoteMutation,
    SessionState, SyncBatch, SyncCheckpoint, SyncEngine, WatchEvent,
};

#[cfg(test)]
mod tests;
