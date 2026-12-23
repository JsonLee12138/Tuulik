//! Compose mail SMTP delivery (`send_mail`) and on-demand IMAP attachment
//! fetching/caching (`download_message_attachment`).

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use tokio::time::Instant;
use tuulik_core::{
    AccountSyncRecord, CoreError, DownloadAttachmentRequest,
    DownloadAttachmentResponseDto, SendMailRequest, SendMailResponseDto,
    TuulikService,
};
use tuulik_mail::{
    ComposeAttachmentPart, ComposeMimeInput, DEFAULT_IMAP_HANDSHAKE_BUDGET,
    DEFAULT_SMTP_SEND_TIMEOUT, ImapCredentials, MAX_COMPOSE_ATTACHMENTS_BYTES,
    MailError, ProviderProfile, SmtpSendOutcome, SmtpSendRequest,
    build_compose_rfc5322, extract_attachment_from_rfc5322, imap_limiter_key,
    open_imap_session_with_timeout, send_smtp_message_many_with_deadline,
};

use crate::quick_reply::{is_readonly_oauth_provider, to_smtp_credentials};
use crate::sync_runner::{LiveImapSyncExecutor, resolve_provider_profile};

const ATTACHMENT_IMAP_IO_TIMEOUT: Duration = Duration::from_secs(45);

/// Send a composed HTML/plaintext/attachments email over SMTP without holding
/// any `SQLite` `Storage` locks across network I/O.
pub fn send_mail_blocking(
    service: &TuulikService,
    sync_executor: &LiveImapSyncExecutor,
    req: &SendMailRequest,
) -> Result<SendMailResponseDto, CoreError> {
    crate::ipc::block_on_isolated(send_mail_async(service, sync_executor, req))
        .map_err(|err| {
            CoreError::Adapter(format!(
                "failed initializing send mail runtime: {err}"
            ))
        })?
}

async fn send_mail_async(
    service: &TuulikService,
    sync_executor: &LiveImapSyncExecutor,
    req: &SendMailRequest,
) -> Result<SendMailResponseDto, CoreError> {
    let account = service
        .list_account_sync_records(Some(req.account_id.trim()))?
        .pop()
        .ok_or_else(|| {
            CoreError::NotFound(format!("account `{}`", req.account_id.trim()))
        })?;

    if account.auth_mode == tuulik_core::AuthMode::Oauth2Pkce
        && is_readonly_oauth_provider(&account.provider_id)
    {
        return Err(CoreError::PermissionDenied(
            "当前邮箱授权暂不支持发信，请更新授权或使用应用专用密码".to_owned(),
        ));
    }

    let attachment_parts = decode_compose_attachments(&req.attachments)?;

    let mime_input = ComposeMimeInput {
        account_email: account.email.clone(),
        from_display_name: Some(account.display_name.clone()),
        to: req.to.clone(),
        cc: req.cc.clone(),
        bcc: req.bcc.clone(),
        subject: req.subject.clone(),
        body_html: req.body_html.clone(),
        body_text: req.body_text.clone(),
        attachments: attachment_parts,
        rfc_message_id: None,
        sent_at_unix: None,
    };
    let built = build_compose_rfc5322(&mime_input)
        .map_err(|err| CoreError::InvalidInput(err.to_string()))?;

    let secret = service.get_account_secret(&account.id)?.ok_or_else(|| {
        CoreError::Credential(
            "missing stored credentials for sending account".to_owned(),
        )
    })?;

    let deadline = Instant::now() + DEFAULT_SMTP_SEND_TIMEOUT;
    let (imap_creds, oauth_cfg) = tokio::time::timeout_at(
        deadline,
        sync_executor.resolve_credentials(&account, &secret),
    )
    .await
    .map_err(|_| {
        CoreError::Adapter(
            "SMTP credential resolution deadline exceeded".to_owned(),
        )
    })?
    .map_err(|err| CoreError::Adapter(err.to_string()))?;

    let first_rcpt = built.rcpt_to_list.first().cloned().ok_or_else(|| {
        CoreError::InvalidInput("missing recipient".to_owned())
    })?;
    let extra_rcpts = built.rcpt_to_list.get(1..).unwrap_or(&[]);

    let smtp_req = SmtpSendRequest {
        host: account.smtp_host.clone(),
        port: account.smtp_port,
        provider_id: account.provider_id.clone(),
        credentials: to_smtp_credentials(&imap_creds),
        mail_from: built.mail_from.clone(),
        rcpt_to: first_rcpt,
        raw_rfc5322: built.raw_rfc5322.clone(),
    };

    let outcome = send_smtp_with_oauth_refresh(
        sync_executor,
        &account,
        oauth_cfg,
        &imap_creds,
        smtp_req,
        extra_rcpts,
        deadline,
    )
    .await?;

    let now_secs = crate::sync_runner::unix_now_secs();
    let local_record =
        build_local_sent_record(&account, req, &built.rfc_message_id, now_secs);
    let _ = service.record_local_sent_mail(&local_record);

    let deleted_draft_id = if let Some(raw_draft_id) = req
        .draft_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        && service.delete_compose_draft(raw_draft_id)?
    {
        Some(raw_draft_id.to_owned())
    } else {
        None
    };

    let _ = service.record_mail_send_audit(
        &account.id,
        built.rcpt_to_list.len(),
        req.attachments.len(),
        &built.rfc_message_id,
    );

    Ok(SendMailResponseDto {
        sent: true,
        rfc_message_id: built.rfc_message_id,
        smtp_response: outcome.smtp_response,
        deleted_draft_id,
    })
}

fn decode_compose_attachments(
    attachments: &[tuulik_core::ComposeAttachmentDto],
) -> Result<Vec<ComposeAttachmentPart>, CoreError> {
    let mut parts = Vec::with_capacity(attachments.len());
    let mut total_bytes = 0_usize;
    for att in attachments {
        let decoded =
            STANDARD.decode(att.data_base64.trim()).map_err(|err| {
                CoreError::InvalidInput(format!(
                    "invalid Base64 payload for attachment `{}`: {err}",
                    att.filename
                ))
            })?;
        total_bytes =
            total_bytes.checked_add(decoded.len()).ok_or_else(|| {
                CoreError::InvalidInput("attachment size overflow".to_owned())
            })?;
        if total_bytes > MAX_COMPOSE_ATTACHMENTS_BYTES {
            return Err(CoreError::InvalidInput(
                "total attachment size exceeds 25 MiB limit".to_owned(),
            ));
        }
        parts.push(ComposeAttachmentPart {
            filename: att.filename.clone(),
            mime_type: att.mime_type.clone(),
            bytes: decoded,
        });
    }
    Ok(parts)
}

async fn send_smtp_with_oauth_refresh(
    sync_executor: &LiveImapSyncExecutor,
    account: &AccountSyncRecord,
    oauth_cfg: Option<tuulik_mail::OAuthProviderConfig>,
    imap_creds: &ImapCredentials,
    mut smtp_req: SmtpSendRequest,
    extra_rcpts: &[String],
    deadline: Instant,
) -> Result<SmtpSendOutcome, CoreError> {
    match send_smtp_message_many_with_deadline(&smtp_req, extra_rcpts, deadline)
        .await
    {
        Ok(ok) => Ok(ok),
        Err(MailError::AuthExpired(_))
            if account.auth_mode == tuulik_core::AuthMode::Oauth2Pkce =>
        {
            let cfg = oauth_cfg.ok_or_else(|| {
                CoreError::PermissionDenied(
                    "SMTP OAuth2 authorization rejected without refresh config"
                        .to_owned(),
                )
            })?;
            let refreshed = tokio::time::timeout_at(
                deadline,
                sync_executor.refresh_credentials_after_auth_failure(
                    account, &cfg, imap_creds,
                ),
            )
            .await
            .map_err(|_| {
                CoreError::Adapter(
                    "OAuth2 refresh deadline exceeded".to_owned(),
                )
            })?
            .map_err(|err| CoreError::PermissionDenied(err.to_string()))?;
            smtp_req.credentials = to_smtp_credentials(&refreshed);
            send_smtp_message_many_with_deadline(
                &smtp_req,
                extra_rcpts,
                deadline,
            )
            .await
            .map_err(|err| CoreError::Adapter(err.to_string()))
        }
        Err(err) => Err(CoreError::Adapter(err.to_string())),
    }
}

/// Download a message attachment (reading from local cache if available, else
/// fetching raw RFC 5322 over IMAP and extracting the part).
pub fn download_message_attachment_blocking(
    service: &TuulikService,
    sync_executor: &Arc<LiveImapSyncExecutor>,
    cache_dir: &Path,
    req: &DownloadAttachmentRequest,
) -> Result<DownloadAttachmentResponseDto, CoreError> {
    crate::ipc::block_on_isolated(download_message_attachment_async(
        service,
        sync_executor,
        cache_dir,
        req,
    ))
    .map_err(|err| {
        CoreError::Adapter(format!(
            "failed initializing attachment download runtime: {err}"
        ))
    })?
}

async fn download_message_attachment_async(
    service: &TuulikService,
    sync_executor: &LiveImapSyncExecutor,
    cache_dir: &Path,
    req: &DownloadAttachmentRequest,
) -> Result<DownloadAttachmentResponseDto, CoreError> {
    let ctx = service
        .get_message_attachment_fetch_context(&req.message_id)?
        .ok_or_else(|| {
            CoreError::NotFound(format!("message `{}`", req.message_id))
        })?;

    let att_meta = ctx
        .attachments
        .iter()
        .find(|a| a.id == req.attachment_id)
        .cloned();
    let filename_hint = att_meta.as_ref().map(|a| a.filename.as_str());

    let msg_seg = sanitize_cache_segment(&req.message_id);
    let att_seg = sanitize_cache_segment(&req.attachment_id);
    let item_dir = cache_dir.join(msg_seg).join(att_seg);
    let cache_payload_path = item_dir.join("payload.bin");

    if cache_payload_path.is_file()
        && let Ok(cached_bytes) = std::fs::read(&cache_payload_path)
        && cached_bytes.len() <= MAX_COMPOSE_ATTACHMENTS_BYTES
    {
        let filename = att_meta.as_ref().map_or_else(
            || "attachment.bin".to_owned(),
            |m| m.filename.clone(),
        );
        let mime_type = att_meta.as_ref().map_or_else(
            || "application/octet-stream".to_owned(),
            |m| m.mime_type.clone(),
        );
        return Ok(DownloadAttachmentResponseDto {
            filename,
            mime_type,
            size_bytes: cached_bytes.len() as u64,
            data_base64: STANDARD.encode(&cached_bytes),
            saved_path: Some(cache_payload_path.to_string_lossy().into_owned()),
        });
    }

    if ctx.remote_uid == 0 {
        return Err(CoreError::InvalidInput(
            "message does not have a valid remote UID for attachment download"
                .to_owned(),
        ));
    }

    let secret =
        service
            .get_account_secret(&ctx.account.id)?
            .ok_or_else(|| {
                CoreError::Credential(
                    "missing stored credentials for attachment download"
                        .to_owned(),
                )
            })?;
    let (creds, oauth_cfg) = sync_executor
        .resolve_credentials(&ctx.account, &secret)
        .await
        .map_err(|err| CoreError::Adapter(err.to_string()))?;

    let profile = resolve_provider_profile(&ctx.account.provider_id);
    let raw_bytes = match fetch_raw_uid_once(
        sync_executor,
        &ctx.account,
        profile,
        &creds,
        &ctx.remote_folder,
        ctx.remote_uid,
    )
    .await
    {
        Ok(bytes) => bytes,
        Err(MailError::AuthExpired(_))
            if ctx.account.auth_mode == tuulik_core::AuthMode::Oauth2Pkce =>
        {
            let cfg = oauth_cfg.ok_or_else(|| {
                CoreError::PermissionDenied(
                    "IMAP OAuth2 session expired".to_owned(),
                )
            })?;
            let refreshed = sync_executor
                .refresh_credentials_after_auth_failure(
                    &ctx.account,
                    &cfg,
                    &creds,
                )
                .await
                .map_err(|err| CoreError::PermissionDenied(err.to_string()))?;
            fetch_raw_uid_once(
                sync_executor,
                &ctx.account,
                profile,
                &refreshed,
                &ctx.remote_folder,
                ctx.remote_uid,
            )
            .await
            .map_err(|err| CoreError::Adapter(err.to_string()))?
        }
        Err(err) => return Err(CoreError::Adapter(err.to_string())),
    };

    let att_id = req.attachment_id.clone();
    let hint_owned = filename_hint.map(ToOwned::to_owned);
    let (filename, mime_type, bytes) = tokio::task::spawn_blocking(move || {
        extract_attachment_from_rfc5322(
            &raw_bytes,
            &att_id,
            hint_owned.as_deref(),
        )
    })
    .await
    .map_err(|err| CoreError::Adapter(format!("extract task failed: {err}")))?
    .map_err(|err| CoreError::Adapter(err.to_string()))?;

    if bytes.len() > MAX_COMPOSE_ATTACHMENTS_BYTES {
        return Err(CoreError::InvalidInput(
            "attachment exceeds 25 MiB safety limit".to_owned(),
        ));
    }

    let saved_path =
        cache_attachment_bytes(&item_dir, &cache_payload_path, &bytes);
    Ok(DownloadAttachmentResponseDto {
        filename,
        mime_type,
        size_bytes: bytes.len() as u64,
        data_base64: STANDARD.encode(&bytes),
        saved_path,
    })
}

async fn fetch_raw_uid_once(
    sync_executor: &LiveImapSyncExecutor,
    account: &AccountSyncRecord,
    profile: &'static ProviderProfile,
    creds: &ImapCredentials,
    remote_folder: &str,
    remote_uid: u32,
) -> Result<Vec<u8>, MailError> {
    let cap = account
        .max_concurrency
        .min(profile.max_concurrent_conns)
        .max(1);
    let limiter_key = imap_limiter_key(&account.imap_host, &account.email);
    let _permit = sync_executor.limiter().acquire(&limiter_key, cap).await?;

    let deadline = Instant::now() + DEFAULT_IMAP_HANDSHAKE_BUDGET;
    let connected = sync_executor
        .connect_stream_with_deadline(
            &account.imap_host,
            account.imap_port,
            deadline,
        )
        .await?;
    let mut session = open_imap_session_with_timeout(
        connected.stream,
        connected.greeting_consumed,
        ATTACHMENT_IMAP_IO_TIMEOUT,
    )
    .await?;
    let _ = session.capability().await?;
    session.authenticate(creds).await?;
    if profile.requires_rfc2971_id {
        session.send_rfc2971_id(env!("CARGO_PKG_VERSION")).await?;
    }
    let _ = session.select_folder(remote_folder, true).await?;
    let raw = session.fetch_raw_message_bytes_for_uid(remote_uid).await?;
    let _ = session.logout().await;
    Ok(raw)
}

fn cache_attachment_bytes(
    item_dir: &Path,
    payload_path: &Path,
    bytes: &[u8],
) -> Option<String> {
    crate::lock::ensure_private_dir(item_dir, None).ok()?;
    tuulik_core::write_atomic_private(payload_path, bytes).ok()?;
    Some(payload_path.to_string_lossy().into_owned())
}

fn build_local_sent_record(
    account: &tuulik_core::AccountSyncRecord,
    req: &SendMailRequest,
    rfc_message_id: &str,
    now_secs: i64,
) -> tuulik_core::NewMessageRecord {
    let uid_uuid = uuid::Uuid::new_v4();
    let local_sent_id = format!("local-sent-{uid_uuid}");
    let uid_bytes = uid_uuid.as_bytes();
    let uid_raw = uid_bytes
        .first_chunk::<4>()
        .copied()
        .map_or(1_u32, u32::from_le_bytes);
    let local_uid = -i64::from((uid_raw & 0x7fff_ffff) | 1);
    let local_thread_id = format!(
        "thr-{}",
        rfc_message_id
            .trim_matches(|c| c == '<' || c == '>')
            .chars()
            .take(48)
            .collect::<String>()
    );
    let snippet: String = req.body_text.chars().take(120).collect();
    tuulik_core::NewMessageRecord {
        id: local_sent_id,
        account_id: account.id.clone(),
        remote_uid: local_uid,
        thread_id: local_thread_id,
        rfc_message_id: Some(rfc_message_id.to_owned()),
        reply_to_email: None,
        in_reply_to: None,
        references_header: None,
        from_name: Some(account.display_name.clone()),
        from_email: account.email.clone(),
        from_domain: account
            .email
            .split_once('@')
            .map_or_else(String::new, |(_, d)| d.to_ascii_lowercase()),
        to_emails: req.to.clone(),
        cc_emails: req.cc.clone(),
        subject: req.subject.clone(),
        snippet,
        body_text: req.body_text.clone(),
        body_html: tuulik_core::html_has_visible_content(&req.body_html)
            .then(|| req.body_html.clone()),
        attachments: Vec::new(),
        list_id: None,
        list_unsubscribe: None,
        list_unsub_post: None,
        folder_role: Some(tuulik_core::FolderRole::Sent),
        remote_msg_id: None,
        body_truncated: false,
        category_id: "work".to_owned(),
        urgency: tuulik_core::Urgency::Silent,
        triage_source: tuulik_core::TriageSource::Fallback,
        is_read: true,
        is_starred: false,
        received_at: now_secs,
    }
}

fn sanitize_cache_segment(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "item".to_owned()
    } else {
        cleaned
    }
}

#[cfg(test)]
mod tests {
    use super::build_local_sent_record;

    #[test]
    fn tc_006_local_sent_record_omits_shell_only_html() {
        let storage = tuulik_core::Storage::open_in_memory().expect("db");
        let service = tuulik_core::TuulikService::new(
            storage,
            tuulik_core::PlatformAdapters::headless_default(),
            tuulik_core::BatchedApprovalPolicy::default(),
            tuulik_core::ServiceRuntimeInfo::default(),
        );
        service
            .add_account(&tuulik_core::NewAccount {
                id: "acc-sent".to_owned(),
                email: "me@example.com".to_owned(),
                display_name: "Me".to_owned(),
                provider_id: "gmail".to_owned(),
                auth_mode: tuulik_core::AuthMode::AppPassword,
                credential_ref: "tuulik.mail:acc-sent".to_owned(),
                imap_host: "imap.gmail.com".to_owned(),
                imap_port: 993,
                smtp_host: "smtp.gmail.com".to_owned(),
                smtp_port: 465,
                sync_status: tuulik_core::SyncStatus::Idle,
                last_sync_at: None,
                created_at: 1_796_400_000,
            })
            .expect("add account");
        let account = service
            .list_account_sync_records(Some("acc-sent"))
            .expect("list")
            .pop()
            .expect("account");
        let req = tuulik_core::SendMailRequest {
            account_id: "acc-sent".to_owned(),
            to: vec!["alice@example.com".to_owned()],
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: "Local Sent Shell HTML".to_owned(),
            body_text: "纯文本已发送正文".to_owned(),
            body_html: "<p></p>".to_owned(),
            draft_id: None,
            attachments: Vec::new(),
        };
        let record = build_local_sent_record(
            &account,
            &req,
            "<sent@example.com>",
            1_796_400_001,
        );
        assert!(record.body_html.is_none());

        service
            .record_local_sent_mail(&record)
            .expect("record local sent");
        let rendered = service
            .render_message_html_with_options(&record.id, false, false)
            .expect("render local sent");
        assert!(rendered.is_plaintext);
        assert!(rendered.html.contains("纯文本已发送正文"));
    }
}
