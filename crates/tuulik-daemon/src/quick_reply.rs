//! Three-phase lock-free quick-reply executor (`JSO-445`).
//!
//! Handles `OAuth2` single-flight refresh (without poisoning IMAP on
//! `SmtpScopeInsufficient`), `DaemonEvent` emission, and notification
//! failure-receipt building.

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use tokio::time::Instant;
use tuulik_core::{
    AuthMode, CoreError, FinalizeQuickReplyInput, NotificationActionIntent,
    NotificationPayload, NotificationTarget, NotificationTargetKind,
    PrepareQuickReplyOutcome, PreparedQuickReply, SecretString,
    SendQuickReplyRequest, SendQuickReplyResponseDto, TuulikService, Urgency,
};
use tuulik_mail::{
    DEFAULT_SMTP_SEND_TIMEOUT, ImapCredentials, MailError, QuickReplyMimeInput,
    SmtpCredentials, SmtpSendOutcome, SmtpSendRequest,
    build_quick_reply_rfc5322, make_snippet, send_smtp_message_with_deadline,
};

use crate::sync_runner::{LiveImapSyncExecutor, unix_now_secs};
use crate::sync_supervisor::{DaemonEvent, DaemonEventBus};

/// Boxed future returned by [`SmtpQuickReplyTransport`].
pub type BoxSmtpFuture<'a, T> =
    Pin<Box<dyn Future<Output = Result<T, MailError>> + Send + 'a>>;

/// Pluggable SMTP transport boundary for [`QuickReplyExecutor`] (production
/// pure-Rust `tokio-rustls` SMTP or deterministic loopback/mock tests).
pub trait SmtpQuickReplyTransport: Send + Sync + fmt::Debug {
    fn send_smtp<'a>(
        &'a self,
        req: &'a SmtpSendRequest,
        deadline: Instant,
    ) -> BoxSmtpFuture<'a, SmtpSendOutcome>;
}

/// Production pure-Rust SMTP transport backed by `tuulik_mail::smtp`.
#[derive(Clone, Copy, Debug, Default)]
pub struct LiveSmtpQuickReplyTransport;

impl SmtpQuickReplyTransport for LiveSmtpQuickReplyTransport {
    fn send_smtp<'a>(
        &'a self,
        req: &'a SmtpSendRequest,
        deadline: Instant,
    ) -> BoxSmtpFuture<'a, SmtpSendOutcome> {
        Box::pin(send_smtp_message_with_deadline(req, deadline))
    }
}

/// Executes `send_quick_reply` across three phases (short lock -> lock-free
/// SMTP I/O with 25s deadline -> short lock) and broadcasts
/// [`DaemonEvent::QuickReplyResult`].
pub struct QuickReplyExecutor {
    sync_executor: Arc<LiveImapSyncExecutor>,
    smtp_transport: Arc<dyn SmtpQuickReplyTransport>,
    timeout: Duration,
}

impl fmt::Debug for QuickReplyExecutor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("QuickReplyExecutor")
            .field("smtp_transport", &self.smtp_transport)
            .field("timeout", &self.timeout)
            .finish_non_exhaustive()
    }
}

impl QuickReplyExecutor {
    pub fn new(sync_executor: Arc<LiveImapSyncExecutor>) -> Self {
        Self {
            sync_executor,
            smtp_transport: Arc::new(LiveSmtpQuickReplyTransport),
            timeout: DEFAULT_SMTP_SEND_TIMEOUT,
        }
    }

    #[must_use]
    pub fn with_transport(
        mut self,
        transport: Arc<dyn SmtpQuickReplyTransport>,
    ) -> Self {
        self.smtp_transport = transport;
        self
    }

    #[must_use]
    pub const fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub(crate) const fn sync_executor(&self) -> &Arc<LiveImapSyncExecutor> {
        &self.sync_executor
    }

    /// Execute quick reply synchronously via an isolated single-threaded Tokio
    /// runtime (for IPC / blocking Tauri handlers).
    pub fn execute_blocking(
        &self,
        service: &TuulikService,
        event_bus: Option<&DaemonEventBus>,
        req: &SendQuickReplyRequest,
    ) -> Result<SendQuickReplyResponseDto, CoreError> {
        crate::ipc::block_on_isolated(
            self.execute_async(service, event_bus, req),
        )
        .map_err(|err| {
            CoreError::Adapter(format!(
                "failed initializing quick reply runtime: {err}"
            ))
        })?
    }

    /// Execute the 3-phase quick reply pipeline asynchronously without holding
    /// `Storage` locks across network I/O or `OAuth2` refreshes.
    pub async fn execute_async(
        &self,
        service: &TuulikService,
        event_bus: Option<&DaemonEventBus>,
        req: &SendQuickReplyRequest,
    ) -> Result<SendQuickReplyResponseDto, CoreError> {
        // Phase 1 (short lock): validate, check idempotency, reserve `sending`.
        let prepared = match service.prepare_quick_reply_send(req)? {
            PrepareQuickReplyOutcome::IdempotentExisting(resp) => {
                return Ok(resp);
            }
            PrepareQuickReplyOutcome::Ready(prepared) => *prepared,
        };

        // Phase 2 (no Storage lock held): build RFC 5322, resolve creds, send.
        let (built_refs, send_res) =
            self.perform_phase2_network_send(service, &prepared).await;

        let now_secs = unix_now_secs();
        let finalize_input = match send_res {
            Ok(outcome) => FinalizeQuickReplyInput::Sent {
                smtp_response: outcome.smtp_response,
                sent_at: now_secs,
                snippet: make_snippet(&prepared.body_text),
                final_references_header: built_refs,
            },
            Err(err) => {
                let sanitized_error = map_user_facing_quick_reply_error(&err);
                if matches!(err, MailError::SmtpUncertain(_)) {
                    FinalizeQuickReplyInput::Uncertain {
                        sanitized_error,
                        recorded_at: now_secs,
                    }
                } else {
                    FinalizeQuickReplyInput::Failed {
                        sanitized_error,
                        recorded_at: now_secs,
                    }
                }
            }
        };

        // Phase 3 (short lock): commit outcome + LOCAL_SENT row + audit log.
        let response =
            service.finalize_quick_reply_send(&prepared, &finalize_input)?;

        if let Some(bus) = event_bus {
            bus.publish(DaemonEvent::QuickReplyResult {
                reply_id: response.reply_id.clone(),
                message_id: prepared.parent_message_id.clone(),
                account_id: prepared.account.id.clone(),
                recipient_email: response.recipient_email.clone(),
                status: response.status.clone(),
                error_message: response.error_message.clone(),
            });
        }

        Ok(response)
    }

    async fn perform_phase2_network_send(
        &self,
        service: &TuulikService,
        prepared: &PreparedQuickReply,
    ) -> (Option<String>, Result<SmtpSendOutcome, MailError>) {
        let built = match build_quick_reply_rfc5322(&QuickReplyMimeInput {
            account_email: prepared.account.email.clone(),
            from_display_name: Some(prepared.account.display_name.clone()),
            recipient_email: prepared.recipient_email.clone(),
            subject: prepared.subject.clone(),
            body_text: prepared.body_text.clone(),
            parent_rfc_message_id: prepared.parent_rfc_message_id.clone(),
            parent_references_header: prepared.parent_references_header.clone(),
            rfc_message_id: Some(prepared.rfc_message_id.clone()),
            sent_at_unix: Some(unix_now_secs()),
        }) {
            Ok(built) => built,
            Err(err) => return (None, Err(err)),
        };
        let built_refs = built.references_header.clone();

        if prepared.account.auth_mode == AuthMode::Oauth2Pkce
            && is_readonly_oauth_provider(&prepared.account.provider_id)
        {
            return (
                built_refs,
                Err(MailError::SmtpScopeInsufficient(
                    "OAuth2 readonly authorization cannot send SMTP".to_owned(),
                )),
            );
        }

        let secret = match service.get_account_secret(&prepared.account.id) {
            Ok(Some(secret)) => secret,
            Ok(None) => {
                return (
                    built_refs,
                    Err(MailError::Protocol(
                        "missing stored account credentials".to_owned(),
                    )),
                );
            }
            Err(err) => return (built_refs, Err(MailError::Core(err))),
        };

        let deadline = Instant::now() + self.timeout;
        let send_fut = async {
            let (imap_creds, oauth_cfg) = tokio::time::timeout_at(
                deadline,
                self.sync_executor
                    .resolve_credentials(&prepared.account, &secret),
            )
            .await
            .map_err(|_| {
                MailError::Transport(
                    "SMTP quick-reply credential deadline exceeded".to_owned(),
                )
            })??;
            let smtp_creds = to_smtp_credentials(&imap_creds);
            let mut smtp_req = SmtpSendRequest {
                host: prepared.account.smtp_host.clone(),
                port: prepared.account.smtp_port,
                provider_id: prepared.account.provider_id.clone(),
                credentials: smtp_creds,
                mail_from: built.mail_from.clone(),
                rcpt_to: built.rcpt_to.clone(),
                raw_rfc5322: built.raw_rfc5322.clone(),
            };

            match self.smtp_transport.send_smtp(&smtp_req, deadline).await {
                Ok(outcome) => Ok(outcome),
                Err(MailError::AuthExpired(_))
                    if prepared.account.auth_mode == AuthMode::Oauth2Pkce =>
                {
                    let Some(cfg) = oauth_cfg else {
                        return Err(MailError::SmtpScopeInsufficient(
                            "SMTP OAuth2 authorization rejected without refresh config".to_owned(),
                        ));
                    };
                    if self.sync_executor.token_refresher().is_none() {
                        return Err(MailError::SmtpScopeInsufficient(
                            "SMTP OAuth2 authorization rejected".to_owned(),
                        ));
                    }
                    let refreshed_creds = tokio::time::timeout_at(
                        deadline,
                        self.sync_executor
                            .refresh_credentials_after_auth_failure(
                                &prepared.account,
                                &cfg,
                                &imap_creds,
                            ),
                    )
                    .await
                    .map_err(|_| {
                        MailError::Transport(
                            "SMTP quick-reply OAuth2 refresh deadline exceeded"
                                .to_owned(),
                        )
                    })??;
                    smtp_req.credentials =
                        to_smtp_credentials(&refreshed_creds);
                    // Retry at most once with the refreshed token; if SMTP still
                    // rejects 535/530 on a fresh token, treat as SmtpScopeInsufficient
                    // so healthy IMAP sync is never falsely killed.
                    match self
                        .smtp_transport
                        .send_smtp(&smtp_req, deadline)
                        .await
                    {
                        Ok(outcome) => Ok(outcome),
                        Err(MailError::AuthExpired(_)) => {
                            Err(MailError::SmtpScopeInsufficient(
                                "SMTP rejected freshly refreshed OAuth2 token"
                                    .to_owned(),
                            ))
                        }
                        Err(other) => Err(other),
                    }
                }
                Err(other) => Err(other),
            }
        };

        // Give `send_smtp` a small slack past `deadline` so post-DATA timeouts
        // return `MailError::SmtpUncertain` cleanly instead of racing `timeout_at`.
        let outer_deadline = deadline + Duration::from_millis(250);
        let res = match tokio::time::timeout_at(outer_deadline, send_fut).await
        {
            Ok(inner) => inner,
            Err(_) => Err(MailError::Transport(
                "SMTP quick-reply send deadline exceeded".to_owned(),
            )),
        };

        (built_refs, res)
    }
}

pub(crate) fn is_readonly_oauth_provider(provider_id: &str) -> bool {
    matches!(
        provider_id.trim().to_ascii_lowercase().as_str(),
        "feishu" | "lark"
    )
}

pub(crate) fn to_smtp_credentials(creds: &ImapCredentials) -> SmtpCredentials {
    match creds {
        ImapCredentials::Password { username, password } => {
            SmtpCredentials::Password {
                username: username.clone(),
                password: password.clone(),
            }
        }
        ImapCredentials::XOAuth2 {
            email,
            access_token,
        } => SmtpCredentials::XOAuth2 {
            email: email.clone(),
            access_token: SecretString::new(access_token.expose()),
        },
    }
}

/// Map internal [`MailError`] variants into natural, jargon-free Chinese copy
/// for end users (never exposes raw SMTP codes like `535`, `SmtpScopeInsufficient`,
/// `uncertain`, `UIDVALIDITY`, or secrets).
pub fn map_user_facing_quick_reply_error(err: &MailError) -> String {
    match err {
        MailError::SmtpUncertain(_) => {
            "回复可能已发出，点击核对后再决定是否重发".to_owned()
        }
        MailError::SmtpScopeInsufficient(_) => {
            "当前邮箱授权暂不支持发信，请更新授权或使用应用专用密码".to_owned()
        }
        MailError::AuthExpired(_) => {
            "邮箱登录授权已过期，请重新授权后重试".to_owned()
        }
        MailError::InvalidEmail(_) => {
            "收件人或发件人地址格式无效，请打开草稿核对".to_owned()
        }
        _ => "回复发送失败，点击打开草稿重试".to_owned(),
    }
}

/// Build the high-priority failure/uncertain receipt notification payload when
/// an OS notification inline quick reply does not settle to `sent`.
pub fn build_quick_reply_receipt_payload(
    original_target: &NotificationTarget,
    response: &SendQuickReplyResponseDto,
) -> Option<NotificationPayload> {
    if response.status == "sent" {
        return None;
    }
    let is_uncertain = response.status == "uncertain";
    let title = if is_uncertain {
        "回复状态待确认".to_owned()
    } else {
        "回复发送失败".to_owned()
    };
    let body = response
        .error_message
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(
            || {
                if is_uncertain {
                    "回复可能已发出，点击核对后再决定是否重发".to_owned()
                } else {
                    "回复发送失败，点击打开草稿重试".to_owned()
                }
            },
            str::to_owned,
        );

    Some(NotificationPayload {
        title,
        body,
        urgency: Urgency::Instant,
        otp_code: None,
        target: Some(NotificationTarget {
            kind: NotificationTargetKind::Message,
            account_id: original_target.account_id.clone(),
            folder_role: original_target
                .folder_role
                .clone()
                .or_else(|| Some("inbox".to_owned())),
            category_id: original_target.category_id.clone(),
            message_id: original_target.message_id.clone(),
            action_intent: Some(NotificationActionIntent::RetryFailedReply),
            digest_batch_id: None,
            failed_reply_id: Some(response.reply_id.clone()),
        }),
        thread_group_id: original_target.message_id.clone(),
        silent_delivery: false,
        reply_capable: false,
        digest_batch_id: None,
    })
}
