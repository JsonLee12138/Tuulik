//! `tuulik-mail`: 100% cross-platform email provider registry, `OAuth2` PKCE /
//! `XOAUTH2` single-flight token refresher, China provider compatibility
//! strategies (RFC 2971 ID, QQ concurrency cap, Modified UTF-7, legacy charset
//! & RFC 2231 recovery), and async IMAP over `rustls` sync engine (with JMAP /
//! Graph reserved for v2).

pub mod cn_providers;
pub mod error;
pub mod imap;
pub use imap as imap_sync;
pub mod mime_decode;
pub mod mutf7;
pub mod net;
pub mod oauth;
#[cfg(test)]
mod oauth_build_env;
pub mod oauth_builtin;
pub mod provider;
pub mod smtp;
pub mod transport;
pub mod unsubscribe;

pub use cn_providers::{
    CnProviderFamily, CnProviderPolicy, resolve_cn_policy,
    resolve_cn_policy_by_email, sync_cn_imap_stream,
};
pub use error::MailError;
pub use imap::{
    AccountConcurrencyLimiter, BACKFILL_WINDOW_SECS, CN_MAX_HEARTBEAT_SECS,
    CN_MIN_HEARTBEAT_SECS, DEFAULT_IMAP_IO_TIMEOUT, DEFAULT_UID_FETCH_WINDOW,
    DEGRADED_TEXT_PEEK_BYTES, FIRST_SCREEN_UID_LIMIT, FetchSlicePlan,
    INITIAL_TAIL_UID_LIMIT, IdleEngineConfig, IdleInterrupt, IdleWaitOutcome,
    ImapCredentials, ImapResponseItem, ImapSession, MAX_SLICE_MESSAGE_COUNT,
    MAX_SLICE_PACKED_BYTES, MailboxChangeKind,
    OVERSEAS_DEFAULT_MIN_HEARTBEAT_SECS, ProbedUidInfo,
    RFC2177_SAFE_MAX_HEARTBEAT_SECS, RawFetchBatch, RawMessageDecoder,
    SECONDARY_PAGE_SIZE, SelectedMailbox, connect_imap_stream,
    connect_imap_tls, imap_limiter_key, is_gmail_all_mail_excluded_by_labels,
    is_literal_budget_exceeded, make_snippet, open_imap_session_with_timeout,
    parse_mailbox_change, parse_raw_fetch_batch, parse_rfc5322_message,
    parse_server_bye, plan_byte_packed_slices, probe_connected_imap_stream,
    probe_imap_connection_stream, recommended_idle_heartbeat_secs,
    sync_connected_imap_stream_permitted, sync_imap_stream,
    sync_imap_stream_permitted,
};
pub use mime_decode::{
    decode_bytes_with_charset, decode_bytes_with_fallback,
    decode_header_value_tolerant, decode_hz_gb2312, decode_rfc2231_filename,
    extract_attachment_from_rfc5322, parse_cn_tolerant_message,
};
pub use mutf7::{
    decode_mutf7, decode_mutf7_lossy, encode_mutf7, normalize_cn_folder_role,
};
pub use net::{
    ConnectedImapStream, ConnectedSmtpStream,
    DEFAULT_HANDSHAKE_ATTEMPT_TIMEOUT, DEFAULT_IMAP_HANDSHAKE_BUDGET,
    MAX_HANDSHAKE_ATTEMPTS, MIN_AUTH_RESERVE_BUDGET, NetworkStage, ProxyMode,
    SmtpSecurityMode, connect_imap_stream_with_deadline,
    connect_smtp_stream_with_deadline,
};
pub use oauth::{
    AccountAuthStateSink, BoxOAuthFuture, BrowserOpener,
    DEFAULT_OAUTH_CALLBACK_TIMEOUT, DEFAULT_REFRESH_MARGIN_SECS,
    LazyStoreOAuthBackend, NoopAuthStateSink, OAUTH_CALLBACK_PATH,
    OAuthCallbackOutcome, OAuthCredentialBackend, OAuthHttpClient,
    OAuthHttpResponse, OAuthLoopbackFlowOutcome, OAuthProviderConfig,
    OAuthTokenSet, PkceSession, RustlsOAuthHttpClient,
    SingleFlightTokenRefresher, StoredOAuthBundle, build_authorization_url,
    build_xoauth2_sasl_response, compute_s256_challenge,
    exchange_authorization_code, exchange_authorization_code_with_id_token,
    extract_email_from_id_token, parse_oauth_callback_request_line,
    run_oauth_pkce_loopback_flow, run_oauth_pkce_loopback_flow_with_hooks,
    run_oauth_pkce_loopback_with_listener,
    run_oauth_pkce_loopback_with_listener_hooks,
    sanitize_oauth_diagnostic_text, verify_oauth_state,
};
pub use oauth_builtin::{
    BuiltinOAuthClientCredentials, OAuthCredentialResolutionError,
    OAuthCredentialSource, ResolvedOAuthClientCredentials,
    builtin_oauth_credentials, oauth_provider_env_prefix,
    resolve_oauth_client_credentials,
};
pub use provider::{
    CanonicalFolderRole, CustomProviderRule, ProviderProfile, ProviderRegistry,
    ServerOverrides, build_rfc2971_id_command, extract_email_domain,
    map_generic_folder_role,
};
pub use smtp::{
    BuiltComposeMessage, BuiltQuickReplyMessage, ComposeAttachmentPart,
    ComposeMimeInput, DEFAULT_SMTP_SEND_TIMEOUT, MAX_COMPOSE_ATTACHMENTS_BYTES,
    MAX_QUICK_REPLY_CHARS, MAX_REFERENCES_IDS, QuickReplyMimeInput,
    SmtpCredentials, SmtpSendOutcome, SmtpSendRequest, build_compose_rfc5322,
    build_quick_reply_rfc5322, build_references_header,
    classify_smtp_oauth_rejection, dot_stuff_smtp_data,
    encode_bytes_base64_wrapped, encode_rfc2047_utf8_base64,
    encode_utf8_base64_body, format_reply_subject, format_rfc5322_date_utc,
    generate_tuulik_message_id, normalize_message_id, reject_header_injection,
    resolve_quick_reply_recipient, sanitize_smtp_error_text,
    send_smtp_message_many_with_deadline, send_smtp_message_with_deadline,
    send_smtp_on_connected_stream, send_smtp_on_connected_stream_many,
    validate_single_email_address,
};
pub use transport::{
    AsyncMailTransport, BasicSyncEngine, BoxMailFuture, DiscoveredFolder,
    FetchedAttachmentMeta, FetchedEnvelope, IdleKeepalivePolicy,
    ImapMoveOutcome, MailTransport, MockMailTransport, NewMailEvent,
    NewMailSummary, OutboundMessage, ProtocolKind, RemoteMutation,
    SessionState, SyncBatch, SyncCheckpoint, SyncEngine, WatchEvent,
};
pub use unsubscribe::{
    BoxUnsubscribeFuture, DnsResolver, MAX_UNSUBSCRIBE_RESPONSE_BYTES,
    ParsedUnsubscribeHeaders, RFC8058_ONE_CLICK_BODY,
    RustlsUnsubscribeTransport, TokioDnsResolver, UNSUBSCRIBE_IO_TIMEOUT,
    UnsubscribeHttpResponse, UnsubscribeHttpTransport, ValidatedUnsubscribeUrl,
    execute_rfc8058_unsubscribe, execute_rfc8058_unsubscribe_with_timeout,
    is_public_unicast_ip, parse_unsubscribe_headers,
    resolve_and_pin_public_addr, send_one_click_over_stream,
    validate_unsubscribe_url,
};

#[cfg(test)]
mod tests;
