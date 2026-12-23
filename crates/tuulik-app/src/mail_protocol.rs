//! Sandboxed `tuulik-mail://` custom URI scheme protocol handler for Tauri v2.
//!
//! Enforces:
//! - Canonical URL `tuulik-mail://localhost/message/<id>?remoteImages=0|1`,
//!   Tauri cross-platform mapped `http(s)://tuulik-mail.localhost/message/<id>`,
//!   and legacy alias `tuulik-mail://msg/<id>/body?allow_remote=0|1`,
//! - Strict `<id>` validation (illegal IDs / traversal -> `400`, missing ->
//!   `404`),
//! - Strict security headers on **every** response (including error responses),
//! - Defense-in-depth zero-trust HTML sanitization via
//!   [`tuulik_core::render_sandboxed_email_document`].

use tauri::http::{Response, StatusCode, header};
use tuulik_core::{
    EmailRenderTheme, render_sandboxed_email_document_with_theme,
    sanitize_email_html, validate_message_id, wrap_email_document_with_theme,
};
use url::Url;

use crate::ipc_client::DaemonBridge;

/// Registered Tauri v2 custom protocol scheme name.
pub const MAIL_PROTOCOL_SCHEME: &str = "tuulik-mail";

/// Default strict CSP blocking all remote images, scripts, base hijacking,
/// form submissions, and network calls.
pub const CSP_REMOTE_IMAGES_BLOCKED: &str = "default-src 'none'; base-uri 'none'; form-action 'none'; script-src 'none'; connect-src 'none'; style-src 'unsafe-inline'; img-src data: cid:;";

/// Relaxed-image CSP permitting only `https:` remote images while keeping
/// scripts, base hijacking, form submissions, and network connections strictly
/// disabled.
pub const CSP_REMOTE_IMAGES_ALLOWED: &str = "default-src 'none'; base-uri 'none'; form-action 'none'; script-src 'none'; connect-src 'none'; style-src 'unsafe-inline'; img-src https: data: cid:;";

/// Parsed and validated target extracted from a `tuulik-mail://` URI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MailProtocolTarget {
    pub message_id: String,
    pub allow_remote_images: bool,
    pub theme: EmailRenderTheme,
    pub lang: Option<String>,
    pub mask_otp: bool,
}

fn is_valid_bcp47_lang(raw: &str) -> bool {
    if raw.len() < 2 || raw.len() > 32 {
        return false;
    }
    raw.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        && !raw.starts_with('-')
        && !raw.ends_with('-')
        && !raw.contains("--")
}

/// Parse error for malformed or disallowed `tuulik-mail://` URLs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MailProtocolError {
    pub status: StatusCode,
    pub message: String,
}

/// Parse and strictly validate a `tuulik-mail://` (or Tauri cross-platform
/// `http(s)://tuulik-mail.localhost`) URI.
pub fn parse_mail_protocol_url(
    raw_uri: &str,
) -> Result<MailProtocolTarget, MailProtocolError> {
    let url = Url::parse(raw_uri).map_err(|_| MailProtocolError {
        status: StatusCode::BAD_REQUEST,
        message: "malformed tuulik-mail URL".to_owned(),
    })?;

    let scheme = url.scheme();
    let host = url.host_str().unwrap_or("");
    let raw_path = url.path();

    // Reject encoded traversal/separators before segment parsing.
    let lower_raw_path = raw_path.to_ascii_lowercase();
    if lower_raw_path.contains("%2e")
        || lower_raw_path.contains("%2f")
        || lower_raw_path.contains("%5c")
        || raw_path.contains("..")
    {
        return Err(MailProtocolError {
            status: StatusCode::BAD_REQUEST,
            message: "path traversal rejected".to_owned(),
        });
    }

    let segments: Vec<&str> =
        raw_path.split('/').filter(|seg| !seg.is_empty()).collect();

    let message_id = match (scheme, host) {
        (MAIL_PROTOCOL_SCHEME, "localhost")
        | ("http" | "https", "tuulik-mail.localhost") => {
            match segments.as_slice() {
                ["message" | "messages", id] | ["msg", id, "body"] => *id,
                _ => {
                    return Err(MailProtocolError {
                        status: StatusCode::BAD_REQUEST,
                        message: "unsupported tuulik-mail route".to_owned(),
                    });
                }
            }
        }
        (MAIL_PROTOCOL_SCHEME, "msg") => match segments.as_slice() {
            [id, "body"] => *id,
            _ => {
                return Err(MailProtocolError {
                    status: StatusCode::BAD_REQUEST,
                    message: "unsupported legacy tuulik-mail route".to_owned(),
                });
            }
        },
        _ => {
            return Err(MailProtocolError {
                status: StatusCode::BAD_REQUEST,
                message: "invalid tuulik-mail scheme or host".to_owned(),
            });
        }
    };

    let validated_id =
        validate_message_id(message_id).map_err(|_| MailProtocolError {
            status: StatusCode::BAD_REQUEST,
            message: "invalid message identifier".to_owned(),
        })?;

    let mut allow_remote_images = false;
    let mut theme = EmailRenderTheme::Auto;
    let mut lang: Option<String> = None;
    let mut mask_otp = false;
    for (k, v) in url.query_pairs() {
        if k == "remoteImages" || k == "allow_remote" {
            allow_remote_images = v == "1" || v.eq_ignore_ascii_case("true");
        } else if k == "theme" {
            theme = if v.eq_ignore_ascii_case("light") {
                EmailRenderTheme::Light
            } else if v.eq_ignore_ascii_case("dark") {
                EmailRenderTheme::Dark
            } else {
                EmailRenderTheme::Auto
            };
        } else if k == "lang" {
            if !v.is_empty() {
                if !is_valid_bcp47_lang(&v) {
                    return Err(MailProtocolError {
                        status: StatusCode::BAD_REQUEST,
                        message: "invalid lang parameter".to_owned(),
                    });
                }
                lang = Some(v.into_owned());
            }
        } else if k == "maskOtp" {
            mask_otp = v == "1" || v.eq_ignore_ascii_case("true");
        }
    }

    Ok(MailProtocolTarget {
        message_id: validated_id.to_owned(),
        allow_remote_images,
        theme,
        lang,
        mask_otp,
    })
}

/// Serve a `tuulik-mail://` request through `bridge`, enforcing strict CSP,
/// `nosniff`, `no-referrer`, and defense-in-depth Rust HTML sanitization.
pub fn handle_mail_protocol_request(
    uri: &str,
    bridge: &dyn DaemonBridge,
) -> Response<Vec<u8>> {
    let target = match parse_mail_protocol_url(uri) {
        Ok(target) => target,
        Err(err) => {
            return build_error_response(err.status, &err.message);
        }
    };

    let should_mask = target.mask_otp
        || bridge
            .get_privacy_settings()
            .is_ok_and(|p| p.mask_otp_in_display);

    let (raw_body_html, is_plaintext) = if let Some(ref lang) = target.lang
        && let Ok(Some(translated)) = bridge.get_message_translated_html(
            &target.message_id,
            lang,
            should_mask,
        ) {
        (translated, false)
    } else {
        let rendered = match bridge.render_message_html_masked(
            &target.message_id,
            target.allow_remote_images,
            should_mask,
        ) {
            Ok(rendered) => rendered,
            Err(err) => {
                let lower = err.to_ascii_lowercase();
                let status = if lower.contains("not found") {
                    StatusCode::NOT_FOUND
                } else if lower.contains("invalid input") {
                    StatusCode::BAD_REQUEST
                } else {
                    StatusCode::INTERNAL_SERVER_ERROR
                };
                let safe_msg = match status {
                    StatusCode::NOT_FOUND => "Message not found",
                    StatusCode::BAD_REQUEST => "Invalid message request",
                    _ => "Unable to render message",
                };
                return build_error_response(status, safe_msg);
            }
        };
        (rendered.html, rendered.is_plaintext)
    };

    // Defense-in-depth: always pass the body through `tuulik-core`'s zero-trust
    // sanitizer before emitting the HTTP response bytes.
    let mut html_doc = if is_plaintext {
        let cleaned = sanitize_email_html(&raw_body_html, false);
        wrap_email_document_with_theme(&cleaned.html, target.theme, true)
    } else {
        let doc = render_sandboxed_email_document_with_theme(
            &raw_body_html,
            target.allow_remote_images,
            target.theme,
        );
        doc.html
    };
    if should_mask {
        html_doc =
            tuulik_core::mask_otp_in_html(&html_doc, None, "", &raw_body_html);
    }
    let html_bytes = html_doc.into_bytes();
    let csp = if target.allow_remote_images {
        CSP_REMOTE_IMAGES_ALLOWED
    } else {
        CSP_REMOTE_IMAGES_BLOCKED
    };

    build_html_response(StatusCode::OK, csp, html_bytes)
}

fn build_error_response(
    status: StatusCode,
    message: &str,
) -> Response<Vec<u8>> {
    let body = format!(
        "<!DOCTYPE html><html><head><meta charset=\"utf-8\"></head><body><p>{message}</p></body></html>"
    );
    build_html_response(status, CSP_REMOTE_IMAGES_BLOCKED, body.into_bytes())
}

fn build_html_response(
    status: StatusCode,
    csp: &'static str,
    body: Vec<u8>,
) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
        .header(header::CACHE_CONTROL, "no-store")
        .header("X-Content-Type-Options", "nosniff")
        .header("Referrer-Policy", "no-referrer")
        .header("Content-Security-Policy", csp)
        .body(body)
        .unwrap_or_else(|_| Response::new(Vec::new()))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use tauri::http::StatusCode;
    use tuulik_core::{
        AccountSummaryDto, AiRoutingStatusDto, ApprovalProposalSummaryDto,
        CategorySummaryDto, CreateAccountRequest, CredentialSummaryDto,
        DaemonStatusDto, DeleteCredentialResponse, ListMessagesRequest,
        MarkMessageReadResponseDto, MessageDetailDto, MessageListResponseDto,
        MessageSearchHitDto, ProviderDetectionDto, RenderedMessageHtmlDto,
        SaveCredentialRequest, SearchMessagesRequest, TriggerSyncResponseDto,
    };

    use super::{
        CSP_REMOTE_IMAGES_ALLOWED, CSP_REMOTE_IMAGES_BLOCKED,
        handle_mail_protocol_request, parse_mail_protocol_url,
    };
    use crate::ipc_client::DaemonBridge;

    #[derive(Debug, Default)]
    struct MockHtmlBridge {
        bodies: HashMap<String, String>,
        plaintext_ids: std::collections::HashSet<String>,
    }

    impl DaemonBridge for MockHtmlBridge {
        fn get_daemon_status(&self) -> Result<DaemonStatusDto, String> {
            Err("unused".to_owned())
        }
        fn list_accounts(&self) -> Result<Vec<AccountSummaryDto>, String> {
            Err("unused".to_owned())
        }
        fn list_categories(&self) -> Result<Vec<CategorySummaryDto>, String> {
            Err("unused".to_owned())
        }
        fn list_pending_approvals(
            &self,
        ) -> Result<Vec<ApprovalProposalSummaryDto>, String> {
            Err("unused".to_owned())
        }
        fn get_ai_routing_status(&self) -> Result<AiRoutingStatusDto, String> {
            Err("unused".to_owned())
        }
        fn list_credentials(
            &self,
        ) -> Result<Vec<CredentialSummaryDto>, String> {
            Err("unused".to_owned())
        }
        fn save_credential(
            &self,
            _req: &SaveCredentialRequest,
        ) -> Result<CredentialSummaryDto, String> {
            Err("unused".to_owned())
        }
        fn delete_credential(
            &self,
            _id: &str,
        ) -> Result<DeleteCredentialResponse, String> {
            Err("unused".to_owned())
        }
        fn detect_mail_provider(
            &self,
            _email: &str,
            _provider_id: Option<&str>,
        ) -> Result<ProviderDetectionDto, String> {
            Err("unused".to_owned())
        }
        fn create_account(
            &self,
            _req: &CreateAccountRequest,
        ) -> Result<AccountSummaryDto, String> {
            Err("unused".to_owned())
        }
        fn trigger_account_sync(
            &self,
            _account_id: Option<&str>,
        ) -> Result<TriggerSyncResponseDto, String> {
            Err("unused".to_owned())
        }
        fn list_messages(
            &self,
            _req: &ListMessagesRequest,
        ) -> Result<MessageListResponseDto, String> {
            Err("unused".to_owned())
        }
        fn search_messages(
            &self,
            _req: &SearchMessagesRequest,
        ) -> Result<Vec<MessageSearchHitDto>, String> {
            Err("unused".to_owned())
        }
        fn get_message_detail(
            &self,
            _message_id: &str,
        ) -> Result<MessageDetailDto, String> {
            Err("unused".to_owned())
        }
        fn mark_message_read(
            &self,
            _message_id: &str,
            _is_read: bool,
        ) -> Result<MarkMessageReadResponseDto, String> {
            Err("unused".to_owned())
        }
        fn render_message_html(
            &self,
            message_id: &str,
            _allow_remote_images: bool,
        ) -> Result<RenderedMessageHtmlDto, String> {
            self.bodies
                .get(message_id)
                .map(|html| RenderedMessageHtmlDto {
                    message_id: message_id.to_owned(),
                    html: html.clone(),
                    has_remote_images: true,
                    remote_image_count: 1,
                    is_plaintext: self.plaintext_ids.contains(message_id),
                })
                .ok_or_else(|| format!("not found: message `{message_id}`"))
        }
        fn get_autostart_status(
            &self,
        ) -> Result<tuulik_core::AutostartStatusDto, String> {
            Err("unused".to_owned())
        }
        fn set_autostart_enabled(
            &self,
            _enabled: bool,
        ) -> Result<tuulik_core::AutostartStatusDto, String> {
            Err("unused".to_owned())
        }
        fn get_tray_summary(
            &self,
        ) -> Result<tuulik_core::TraySyncSummaryDto, String> {
            Err("unused".to_owned())
        }
        fn get_ai_config(
            &self,
        ) -> Result<tuulik_core::AiEngineConfigDto, String> {
            Err("unused".to_owned())
        }
        fn save_ai_config(
            &self,
            _config: &tuulik_core::AiEngineConfigDto,
        ) -> Result<tuulik_core::AiEngineConfigDto, String> {
            Err("unused".to_owned())
        }
        fn probe_ai_slot(
            &self,
            _req: &tuulik_core::ProbeAiSlotRequest,
        ) -> Result<tuulik_core::ProbeAiSlotResponseDto, String> {
            Err("unused".to_owned())
        }
        fn list_rules(
            &self,
        ) -> Result<tuulik_core::RulesListResponseDto, String> {
            Err("unused".to_owned())
        }
        fn mark_message_triage(
            &self,
            _req: &tuulik_core::MarkMessageTriageRequest,
        ) -> Result<tuulik_core::MarkMessageTriageResponseDto, String> {
            Err("unused".to_owned())
        }
        fn delete_rule(
            &self,
            _rule_id: &str,
        ) -> Result<tuulik_core::DeleteRuleResponseDto, String> {
            Err("unused".to_owned())
        }
        fn get_notification_policy(
            &self,
        ) -> Result<tuulik_core::NotificationPolicyDto, String> {
            Err("unused".to_owned())
        }
        fn save_notification_policy(
            &self,
            _policy: &tuulik_core::NotificationPolicyDto,
        ) -> Result<tuulik_core::NotificationPolicyDto, String> {
            Err("unused".to_owned())
        }
        fn record_message_behavior(
            &self,
            _req: &tuulik_core::RecordMessageBehaviorRequest,
        ) -> Result<tuulik_core::RecordMessageBehaviorResponseDto, String>
        {
            Err("unused".to_owned())
        }
        fn get_analysis_stats(
            &self,
            _window_days: Option<u32>,
        ) -> Result<tuulik_core::AnalysisStatsDto, String> {
            Err("unused".to_owned())
        }
        fn list_distillation_runs(
            &self,
            _limit: Option<u32>,
        ) -> Result<tuulik_core::ListDistillationRunsResponseDto, String>
        {
            Err("unused".to_owned())
        }
        fn run_distillation(
            &self,
            _req: &tuulik_core::RunDistillationRequest,
        ) -> Result<tuulik_core::DistillationRunSummaryDto, String> {
            Err("unused".to_owned())
        }
        fn rollback_distillation_run(
            &self,
            _run_id: &str,
        ) -> Result<tuulik_core::RollbackDistillationRunResponseDto, String>
        {
            Err("unused".to_owned())
        }
        fn update_user_profile_prompt(
            &self,
            _req: &tuulik_core::UpdateUserProfilePromptRequest,
        ) -> Result<tuulik_core::UpdateUserProfilePromptResponseDto, String>
        {
            Err("unused".to_owned())
        }
        fn plan_cleanup(
            &self,
            _req: &tuulik_core::PlanCleanupRequest,
        ) -> Result<tuulik_core::CleanupPlanDto, String> {
            Err("unused".to_owned())
        }
        fn execute_cleanup(
            &self,
            _req: &tuulik_core::ExecuteCleanupRequest,
        ) -> Result<tuulik_core::ExecuteCleanupResponseDto, String> {
            Err("unused".to_owned())
        }
        fn resolve_approval_batch(
            &self,
            _req: &tuulik_core::ResolveApprovalBatchRequest,
        ) -> Result<tuulik_core::ResolveApprovalBatchResponseDto, String>
        {
            Err("unused".to_owned())
        }
        fn unsubscribe_sender(
            &self,
            _message_id: &str,
        ) -> Result<tuulik_core::UnsubscribeSenderResponseDto, String> {
            Err("unused".to_owned())
        }
        fn get_folder_counts(
            &self,
            _account_id: Option<&str>,
        ) -> Result<tuulik_core::FolderCountsDto, String> {
            Err("unused".to_owned())
        }
        fn set_message_starred(
            &self,
            _req: &tuulik_core::SetMessageStarredRequest,
        ) -> Result<tuulik_core::SetMessageStarredResponseDto, String> {
            Err("unused".to_owned())
        }
        fn restore_messages(
            &self,
            _req: &tuulik_core::RestoreMessagesRequest,
        ) -> Result<tuulik_core::MessageFolderActionResponseDto, String>
        {
            Err("unused".to_owned())
        }
        fn report_spam(
            &self,
            _req: &tuulik_core::ReportSpamRequest,
        ) -> Result<tuulik_core::MessageFolderActionResponseDto, String>
        {
            Err("unused".to_owned())
        }
        fn mark_not_spam(
            &self,
            _req: &tuulik_core::MarkNotSpamRequest,
        ) -> Result<tuulik_core::MessageFolderActionResponseDto, String>
        {
            Err("unused".to_owned())
        }
        fn test_account_connection(
            &self,
            _req: &tuulik_core::TestAccountConnectionRequest,
        ) -> Result<tuulik_core::TestAccountConnectionResponseDto, String>
        {
            Err("unused".to_owned())
        }
        fn start_oauth_login(
            &self,
            _req: &tuulik_core::StartOAuthLoginRequest,
        ) -> Result<tuulik_core::StartOAuthLoginResponseDto, String> {
            Err("unused".to_owned())
        }
        fn delete_account(
            &self,
            _account_id: &str,
        ) -> Result<tuulik_core::DeleteAccountResponseDto, String> {
            Err("unused".to_owned())
        }
        fn send_quick_reply(
            &self,
            _req: &tuulik_core::SendQuickReplyRequest,
        ) -> Result<tuulik_core::SendQuickReplyResponseDto, String> {
            Err("unused".to_owned())
        }
        fn list_digest_batch_messages(
            &self,
            _batch_id: &str,
        ) -> Result<tuulik_core::ListDigestBatchResponseDto, String> {
            Err("unused".to_owned())
        }
        fn get_outbound_reply(
            &self,
            _reply_id: &str,
        ) -> Result<Option<tuulik_core::FailedReplyDraftDto>, String> {
            Err("unused".to_owned())
        }
        fn list_audit_logs(
            &self,
            _req: &tuulik_core::ListAuditLogsRequest,
        ) -> Result<tuulik_core::ListAuditLogsResponseDto, String> {
            Err("unused".to_owned())
        }
        fn undo_audit_action(
            &self,
            _undo_token: &str,
        ) -> Result<tuulik_core::UndoAuditActionResponseDto, String> {
            Err("unused".to_owned())
        }
        fn shutdown_daemon(&self) -> Result<(), String> {
            Ok(())
        }
    }

    #[test]
    fn parses_canonical_tauri_mapped_and_legacy_urls_and_rejects_invalid_ids() {
        let canonical = parse_mail_protocol_url(
            "tuulik-mail://localhost/message/msg-123?remoteImages=0&theme=dark",
        )
        .expect("canonical url");
        assert_eq!(canonical.message_id, "msg-123");
        assert!(!canonical.allow_remote_images);
        assert_eq!(canonical.theme, tuulik_core::EmailRenderTheme::Dark);

        let mapped = parse_mail_protocol_url(
            "http://tuulik-mail.localhost/messages/msg_456?remoteImages=1&theme=light",
        )
        .expect("mapped url");
        assert_eq!(mapped.message_id, "msg_456");
        assert!(mapped.allow_remote_images);
        assert_eq!(mapped.theme, tuulik_core::EmailRenderTheme::Light);

        let legacy = parse_mail_protocol_url(
            "tuulik-mail://msg/msg.789/body?allow_remote=1",
        )
        .expect("legacy alias");
        assert_eq!(legacy.message_id, "msg.789");
        assert!(legacy.allow_remote_images);

        for invalid in [
            "tuulik-mail://localhost/message/../../etc/passwd",
            "tuulik-mail://localhost/message/%2e%2e",
            "tuulik-mail://evil.example/message/msg-1",
            "tuulik-mail://localhost/other/msg-1",
            "tuulik-mail://localhost/message/bad$id",
            "https://example.com/message/msg-1",
        ] {
            let err = parse_mail_protocol_url(invalid)
                .expect_err("must reject invalid URL");
            assert_eq!(err.status, StatusCode::BAD_REQUEST);
        }
    }

    #[test]
    fn enforces_csp_headers_sanitizes_xss_and_blocks_missing_or_illegal_ids() {
        let mut bridge = MockHtmlBridge::default();
        bridge.bodies.insert(
            "msg-001".to_owned(),
            "<p>Hello</p><script>alert(1)</script><img src=\"https://cdn.example.com/a.png\" width=\"300\" height=\"200\"><img src=\"https://track.example.com/p.gif\" width=\"1\" height=\"1\">".to_owned(),
        );

        // 1. Default (`remoteImages=0`): strict blocked CSP + XSS & pixel
        //    stripped + remote image rewritten to `data-tuulik-src`.
        let blocked = handle_mail_protocol_request(
            "tuulik-mail://localhost/message/msg-001?remoteImages=0",
            &bridge,
        );
        assert_eq!(blocked.status(), StatusCode::OK);
        assert_eq!(
            blocked.headers().get("Content-Type").expect("ct"),
            "text/html; charset=utf-8"
        );
        assert_eq!(
            blocked
                .headers()
                .get("X-Content-Type-Options")
                .expect("nosniff"),
            "nosniff"
        );
        assert_eq!(
            blocked.headers().get("Referrer-Policy").expect("referrer"),
            "no-referrer"
        );
        assert_eq!(
            blocked
                .headers()
                .get("Content-Security-Policy")
                .expect("csp"),
            CSP_REMOTE_IMAGES_BLOCKED
        );
        assert!(CSP_REMOTE_IMAGES_BLOCKED.contains("base-uri 'none'"));
        assert!(CSP_REMOTE_IMAGES_BLOCKED.contains("form-action 'none'"));
        assert!(CSP_REMOTE_IMAGES_ALLOWED.contains("base-uri 'none'"));
        assert!(CSP_REMOTE_IMAGES_ALLOWED.contains("form-action 'none'"));
        let blocked_body =
            String::from_utf8(blocked.into_body()).expect("utf8");
        assert!(!blocked_body.contains("<script"));
        assert!(!blocked_body.contains("track.example.com"));
        assert!(
            blocked_body
                .contains("data-tuulik-src=\"https://cdn.example.com/a.png\"")
        );
        assert!(
            !blocked_body.contains(" src=\"https://cdn.example.com/a.png\"")
        );

        // 2. Allowed (`remoteImages=1`): `img-src https: data: cid:` CSP +
        //    legit https image rendered while XSS & tracker remain stripped.
        let allowed = handle_mail_protocol_request(
            "tuulik-mail://localhost/message/msg-001?remoteImages=1",
            &bridge,
        );
        assert_eq!(allowed.status(), StatusCode::OK);
        assert_eq!(
            allowed
                .headers()
                .get("Content-Security-Policy")
                .expect("csp"),
            CSP_REMOTE_IMAGES_ALLOWED
        );
        let allowed_body =
            String::from_utf8(allowed.into_body()).expect("utf8");
        assert!(!allowed_body.contains("<script"));
        assert!(!allowed_body.contains("track.example.com"));
        assert!(allowed_body.contains("src=\"https://cdn.example.com/a.png\""));

        // 3. Illegal ID returns 400 with strict blocked CSP.
        let bad_req = handle_mail_protocol_request(
            "tuulik-mail://localhost/message/..%2fsecret",
            &bridge,
        );
        assert_eq!(bad_req.status(), StatusCode::BAD_REQUEST);
        assert_eq!(
            bad_req
                .headers()
                .get("Content-Security-Policy")
                .expect("csp"),
            CSP_REMOTE_IMAGES_BLOCKED
        );

        // 4. Non-existent message ID returns 404 with strict blocked CSP.
        let missing = handle_mail_protocol_request(
            "tuulik-mail://localhost/message/msg-does-not-exist?remoteImages=1",
            &bridge,
        );
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            missing
                .headers()
                .get("Content-Security-Policy")
                .expect("csp"),
            CSP_REMOTE_IMAGES_BLOCKED
        );
    }

    #[test]
    fn preserves_styles_applies_theme_canvas_and_hardens_external_links() {
        let mut bridge = MockHtmlBridge::default();
        bridge.bodies.insert(
            "msg-rich".to_owned(),
            "<style>.cta{color:#ffffff;background:#2563eb}</style><p><a class=\"cta\" href=\"https://example.com/go\">Go</a></p>"
                .to_owned(),
        );
        bridge.bodies.insert(
            "msg-plain".to_owned(),
            "<pre>Plain text body https://example.com/plain</pre>".to_owned(),
        );
        bridge.plaintext_ids.insert("msg-plain".to_owned());

        let rich_dark = handle_mail_protocol_request(
            "tuulik-mail://localhost/message/msg-rich?theme=dark",
            &bridge,
        );
        let rich_html = String::from_utf8(rich_dark.into_body()).expect("utf8");
        assert!(rich_html.contains(
            "<style>.cta{color:#ffffff;background-color:#2563eb}</style>"
        ));
        assert!(rich_html.contains("target=\"_blank\""));
        assert!(rich_html.contains("title=\"https://example.com/go\""));
        assert!(rich_html.contains("background:#0d0f14"));
        assert!(rich_html.contains("background:#ffffff;color:#171717"));

        let plain_dark = handle_mail_protocol_request(
            "tuulik-mail://localhost/message/msg-plain?theme=dark",
            &bridge,
        );
        let plain_html =
            String::from_utf8(plain_dark.into_body()).expect("utf8");
        assert!(plain_html.contains("background:#0d0f14;color:#e5e7eb"));
        assert!(plain_html.contains(
            "<a href=\"https://example.com/plain\" rel=\"noopener noreferrer\" target=\"_blank\" title=\"https://example.com/plain\">https://example.com/plain</a>"
        ));
    }

    #[test]
    fn tc_014_mail_protocol_validates_lang_double_sanitizes_and_masks_otp() {
        let mut bridge = MockHtmlBridge::default();
        bridge.bodies.insert(
            "msg-tr".to_owned(),
            "<p>Your verification code is 482910</p>".to_owned(),
        );

        let bad_lang = handle_mail_protocol_request(
            "tuulik-mail://localhost/message/msg-tr?lang=../etc/passwd",
            &bridge,
        );
        assert_eq!(bad_lang.status(), StatusCode::BAD_REQUEST);

        let bad_lang_script = handle_mail_protocol_request(
            "tuulik-mail://localhost/message/msg-tr?lang=zh<script>",
            &bridge,
        );
        assert_eq!(bad_lang_script.status(), StatusCode::BAD_REQUEST);

        let bad_lang_newline = handle_mail_protocol_request(
            "tuulik-mail://localhost/message/msg-tr?lang=zh-CN%0a",
            &bridge,
        );
        assert_eq!(bad_lang_newline.status(), StatusCode::BAD_REQUEST);

        let masked = handle_mail_protocol_request(
            "tuulik-mail://localhost/message/msg-tr?maskOtp=1",
            &bridge,
        );
        assert_eq!(masked.status(), StatusCode::OK);
        let csp = masked
            .headers()
            .get("Content-Security-Policy")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(csp.contains("script-src 'none'"));
        let masked_html = String::from_utf8(masked.into_body()).expect("utf8");
        assert!(!masked_html.contains("482910"));
        assert!(masked_html.contains(tuulik_core::OTP_DISPLAY_MASK));
    }

    #[test]
    fn tc_004_shell_html_dark_theme_uses_plaintext_dark_canvas() {
        let storage = tuulik_core::Storage::open_in_memory().expect("db");
        let service = tuulik_core::TuulikService::new(
            storage,
            tuulik_core::PlatformAdapters::headless_default(),
            tuulik_core::BatchedApprovalPolicy::default(),
            tuulik_core::ServiceRuntimeInfo::default(),
        );
        service
            .add_account(&tuulik_core::NewAccount {
                id: "acc-shell-dark".to_owned(),
                email: "me@example.com".to_owned(),
                display_name: "Me".to_owned(),
                provider_id: "gmail".to_owned(),
                auth_mode: tuulik_core::AuthMode::AppPassword,
                credential_ref: "tuulik.mail:acc-shell-dark".to_owned(),
                imap_host: "imap.gmail.com".to_owned(),
                imap_port: 993,
                smtp_host: "smtp.gmail.com".to_owned(),
                smtp_port: 465,
                sync_status: tuulik_core::SyncStatus::Idle,
                last_sync_at: None,
                created_at: 1_796_400_000,
            })
            .expect("create account");
        service
            .upsert_message_record(&tuulik_core::NewMessageRecord {
                id: "msg-shell-dark".to_owned(),
                account_id: "acc-shell-dark".to_owned(),
                remote_uid: 1,
                thread_id: "thr-shell-dark".to_owned(),
                rfc_message_id: Some("<shell@example.com>".to_owned()),
                reply_to_email: None,
                in_reply_to: None,
                references_header: None,
                from_name: Some("Gmail".to_owned()),
                from_email: "sender@example.com".to_owned(),
                from_domain: "example.com".to_owned(),
                to_emails: vec!["me@example.com".to_owned()],
                cc_emails: Vec::new(),
                subject: "测试邮件".to_owned(),
                snippet: "你好，这是一封测试邮件".to_owned(),
                body_text: "你好，这是一封测试邮件".to_owned(),
                body_html: Some("<p></p>".to_owned()),
                attachments: Vec::new(),
                list_id: None,
                list_unsubscribe: None,
                list_unsub_post: None,
                folder_role: Some(tuulik_core::FolderRole::Inbox),
                remote_msg_id: None,
                body_truncated: false,
                category_id: "work".to_owned(),
                urgency: tuulik_core::Urgency::Digest,
                triage_source: tuulik_core::TriageSource::Fallback,
                is_read: false,
                is_starred: false,
                received_at: 1_796_400_000,
            })
            .expect("seed shell message");

        let rendered = service
            .render_message_html_with_options("msg-shell-dark", false, false)
            .expect("render");
        let mut bridge = MockHtmlBridge::default();
        bridge
            .bodies
            .insert("msg-shell-dark".to_owned(), rendered.html);
        if rendered.is_plaintext {
            bridge.plaintext_ids.insert("msg-shell-dark".to_owned());
        }

        let resp = handle_mail_protocol_request(
            "tuulik-mail://localhost/message/msg-shell-dark?theme=dark",
            &bridge,
        );
        assert_eq!(resp.status(), StatusCode::OK);
        let html = String::from_utf8(resp.into_body()).expect("utf8");
        assert!(rendered.is_plaintext);
        assert!(html.contains("你好，这是一封测试邮件"));
        assert!(html.contains("background:#0d0f14;color:#e5e7eb"));
        assert!(!html.contains("background:#ffffff;color:#171717"));
    }
}
