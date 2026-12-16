//! Asynchronous bounded ACP event dispatcher for `tuulik-daemon`.
//!
//! Forwards analyzed Wind Chime notifications (`Instant` / `Digest`) and
//! real-time message updates to the user's configured ACP agent over `stdio`,
//! strictly enforcing the `allow_verification_codes` privacy guard before any
//! subprocess is spawned.

use std::sync::Arc;

use serde_json::json;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tuulik_ai::{
    AcpAgentBackend, AcpClientConfig, AgentTurnRequest, CancelToken,
};
use tuulik_core::{
    AcpConfigDto, TuulikService, Urgency, should_forward_to_acp,
};
use uuid::Uuid;

/// Bounded queue capacity for background ACP event forwarding.
pub const ACP_DISPATCH_QUEUE_CAPACITY: usize = 64;

/// Structured event submitted to [`AcpDispatcher`].
#[derive(Clone, Debug)]
pub enum AcpDispatchEvent {
    AnalyzedNotification {
        message_id: String,
        account_id: String,
        from_email: String,
        subject: String,
        category_id: String,
        category_name: String,
        urgency: Urgency,
        ai_summary: Option<String>,
        has_otp: bool,
        otp_code: Option<String>,
    },
    DigestFlushed {
        item_count: usize,
        title: String,
        body: String,
        batch_id: Option<String>,
    },
    MessageTriaged {
        message_id: String,
        account_id: String,
        from_email: String,
        subject: String,
        category_id: String,
        category_name: String,
        urgency: Urgency,
        ai_summary: Option<String>,
        has_otp: bool,
        otp_code: Option<String>,
    },
    MessageMutated {
        update_kind: String,
        message_ids: Vec<String>,
    },
}

/// Non-blocking handle used by daemon pipelines and IPC handlers to enqueue
/// ACP forwarding events without slowing down mail sync or OS notifications.
#[derive(Clone, Debug)]
pub struct AcpDispatcher {
    tx: mpsc::Sender<AcpDispatchEvent>,
}

impl AcpDispatcher {
    /// Create a bounded `(AcpDispatcher, Receiver)` pair.
    pub fn channel() -> (Self, mpsc::Receiver<AcpDispatchEvent>) {
        let (tx, rx) = mpsc::channel(ACP_DISPATCH_QUEUE_CAPACITY);
        (Self { tx }, rx)
    }

    /// Enqueue an event without blocking the caller; drops cleanly when full
    /// or shut down.
    pub fn try_enqueue(&self, event: AcpDispatchEvent) {
        if let Err(err) = self.tx.try_send(event) {
            tracing::debug!(
                error = %err,
                "dropping ACP event (queue full or receiver closed)"
            );
        }
    }
}

/// Spawn the background ACP worker loop subscribed to `rx`.
pub fn spawn_acp_dispatcher_loop(
    service: Arc<TuulikService>,
    mut rx: mpsc::Receiver<AcpDispatchEvent>,
    mut shutdown_rx: watch::Receiver<bool>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let cancel = CancelToken::new();
        loop {
            if *shutdown_rx.borrow() {
                cancel.cancel();
                break;
            }
            tokio::select! {
                biased;
                res = shutdown_rx.changed() => {
                    if res.is_err() || *shutdown_rx.borrow() {
                        cancel.cancel();
                        break;
                    }
                }
                maybe_evt = rx.recv() => {
                    let Some(evt) = maybe_evt else {
                        break;
                    };
                    dispatch_single_acp_event(&service, evt, &cancel).await;
                }
            }
        }
    })
}

async fn dispatch_single_acp_event(
    service: &Arc<TuulikService>,
    event: AcpDispatchEvent,
    cancel: &CancelToken,
) {
    let svc_for_cfg = service.clone();
    let Ok(Ok(cfg)) =
        tokio::task::spawn_blocking(move || svc_for_cfg.get_acp_config()).await
    else {
        return;
    };
    if !cfg.enabled {
        return;
    }

    let prompts = build_prompts_for_event(service, &cfg, event).await;
    if prompts.is_empty() {
        return;
    }

    let client_cfg = match AcpClientConfig::from_acp_config(&cfg) {
        Ok(c) => c,
        Err(err) => {
            tracing::warn!(error = %err, "invalid ACP configuration");
            return;
        }
    };
    let backend = match AcpAgentBackend::new(client_cfg) {
        Ok(b) => b,
        Err(err) => {
            tracing::warn!(error = %err, "failed initializing ACP backend");
            return;
        }
    };

    for prompt in prompts {
        if cancel.is_cancelled() {
            break;
        }
        let req = AgentTurnRequest {
            session_id: format!("acp-evt-{}", Uuid::new_v4()),
            prompt,
            allow_tools: false,
        };
        if let Err(err) = backend.execute_turn_async(&req, cancel).await {
            tracing::warn!(error = %err, "ACP event push failed");
        }
    }
}

async fn build_prompts_for_event(
    service: &Arc<TuulikService>,
    cfg: &AcpConfigDto,
    event: AcpDispatchEvent,
) -> Vec<String> {
    match event {
        AcpDispatchEvent::AnalyzedNotification {
            message_id,
            account_id,
            from_email,
            subject,
            category_id,
            category_name,
            urgency,
            ai_summary,
            has_otp,
            otp_code,
        } => {
            if !should_forward_to_acp(cfg, &category_id, has_otp, true, false) {
                return Vec::new();
            }
            let payload = json!({
                "eventType": "analyzedNotification",
                "messageId": message_id,
                "accountId": account_id,
                "fromEmail": from_email,
                "subject": subject,
                "categoryId": category_id,
                "categoryName": category_name,
                "urgency": urgency,
                "aiSummary": ai_summary,
                "otpCode": if cfg.allow_verification_codes { otp_code } else { None },
            });
            vec![format_acp_prompt(&cfg.system_prompt, &payload)]
        }
        AcpDispatchEvent::DigestFlushed {
            item_count,
            title,
            body,
            batch_id,
        } => {
            if !should_forward_to_acp(cfg, "", false, true, false) {
                return Vec::new();
            }
            let payload = json!({
                "eventType": "digestFlushed",
                "itemCount": item_count,
                "title": title,
                "body": body,
                "digestBatchId": batch_id,
            });
            vec![format_acp_prompt(&cfg.system_prompt, &payload)]
        }
        AcpDispatchEvent::MessageTriaged {
            message_id,
            account_id,
            from_email,
            subject,
            category_id,
            category_name,
            urgency,
            ai_summary,
            has_otp,
            otp_code,
        } => {
            if !should_forward_to_acp(cfg, &category_id, has_otp, false, true) {
                return Vec::new();
            }
            let payload = json!({
                "eventType": "messageUpdated",
                "updateKind": "triaged",
                "messageId": message_id,
                "accountId": account_id,
                "fromEmail": from_email,
                "subject": subject,
                "categoryId": category_id,
                "categoryName": category_name,
                "urgency": urgency,
                "aiSummary": ai_summary,
                "otpCode": if cfg.allow_verification_codes { otp_code } else { None },
            });
            vec![format_acp_prompt(&cfg.system_prompt, &payload)]
        }
        AcpDispatchEvent::MessageMutated {
            update_kind,
            message_ids,
        } => {
            if !cfg.forward_every_message_update || message_ids.is_empty() {
                return Vec::new();
            }
            let svc = service.clone();
            let allow_otp = cfg.allow_verification_codes;
            let cfg_clone = cfg.clone();
            let Ok(details) = tokio::task::spawn_blocking(move || {
                let mut out = Vec::new();
                for msg_id in message_ids {
                    let Ok(detail) = svc.get_message_detail(&msg_id) else {
                        continue;
                    };
                    let has_otp = detail.has_otp;
                    if !should_forward_to_acp(
                        &cfg_clone,
                        &detail.category_id,
                        has_otp,
                        false,
                        true,
                    ) {
                        continue;
                    }
                    let otp_code = if allow_otp && has_otp {
                        svc.get_message_otp_secret(&msg_id)
                            .ok()
                            .flatten()
                            .map(|s| s.as_str().to_owned())
                    } else {
                        None
                    };
                    out.push((detail, otp_code));
                }
                out
            })
            .await
            else {
                return Vec::new();
            };

            details
                .into_iter()
                .map(|(detail, otp_code)| {
                    let payload = json!({
                        "eventType": "messageUpdated",
                        "updateKind": update_kind,
                        "messageId": detail.id,
                        "accountId": detail.account_id,
                        "fromEmail": detail.from_email,
                        "subject": detail.subject,
                        "categoryId": detail.category_id,
                        "urgency": detail.urgency,
                        "folderRole": detail.folder_role,
                        "isRead": detail.is_read,
                        "isStarred": detail.is_starred,
                        "otpCode": if cfg.allow_verification_codes { otp_code } else { None },
                    });
                    format_acp_prompt(&cfg.system_prompt, &payload)
                })
                .collect()
        }
    }
}

/// Format a simulated ACP notification event payload for Settings connectivity
/// verification (`send_acp_test_event`).
pub fn format_test_acp_event_prompt(
    system_prompt: &str,
    sample_prompt: Option<&str>,
) -> String {
    let custom = sample_prompt.map(str::trim).filter(|s| !s.is_empty());
    let payload = json!({
        "eventType": "analyzedNotification",
        "isTestEvent": true,
        "messageId": "acp-test-sample",
        "accountId": "sample-account",
        "fromEmail": "alice@example.com",
        "subject": custom.unwrap_or("Q4 Release Verification"),
        "categoryId": "work",
        "categoryName": "Work",
        "urgency": "instant",
        "aiSummary": custom.unwrap_or("Tuulik test notification event for verifying ACP response."),
        "otpCode": null,
    });
    format_acp_prompt(system_prompt, &payload)
}

fn format_acp_prompt(
    system_prompt: &str,
    event_payload: &serde_json::Value,
) -> String {
    let json_text = serde_json::to_string_pretty(event_payload)
        .unwrap_or_else(|_| event_payload.to_string());
    let trimmed = system_prompt.trim();
    if trimmed.is_empty() {
        format!("Tuulik Email Event:\n{json_text}")
    } else {
        format!("{trimmed}\n\nTuulik Email Event:\n{json_text}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tuulik_core::{
        AuthMode, BatchedApprovalPolicy, NewAccount, NewMessageRecord,
        PlatformAdapters, ServiceRuntimeInfo, Storage, SyncStatus,
        TriageSource,
    };

    #[tokio::test]
    async fn acp_event_otp_privacy_guard_blocks_unless_allowed() {
        let storage = Storage::open_in_memory().unwrap();
        let service = TuulikService::new(
            storage,
            PlatformAdapters::headless_default(),
            BatchedApprovalPolicy::default(),
            ServiceRuntimeInfo::default(),
        )
        .into_shared();
        let mut cfg = AcpConfigDto {
            enabled: true,
            forward_analyzed_notifications: true,
            forward_every_message_update: true,
            allow_verification_codes: false,
            system_prompt: "Watch carefully".to_owned(),
            ..AcpConfigDto::default()
        };

        let otp_event = AcpDispatchEvent::AnalyzedNotification {
            message_id: "msg-1".to_owned(),
            account_id: "acc-1".to_owned(),
            from_email: "security@example.com".to_owned(),
            subject: "Code 123456".to_owned(),
            category_id: "verification".to_owned(),
            category_name: "Verification".to_owned(),
            urgency: Urgency::Instant,
            ai_summary: Some("OTP code".to_owned()),
            has_otp: true,
            otp_code: Some("123456".to_owned()),
        };
        let prompts_blocked =
            build_prompts_for_event(&service, &cfg, otp_event.clone()).await;
        assert!(prompts_blocked.is_empty());

        cfg.allow_verification_codes = true;
        let prompts_allowed =
            build_prompts_for_event(&service, &cfg, otp_event).await;
        assert_eq!(prompts_allowed.len(), 1);
        assert!(prompts_allowed[0].contains("Watch carefully"));
        assert!(prompts_allowed[0].contains("123456"));

        let triaged_otp = AcpDispatchEvent::MessageTriaged {
            message_id: "msg-2".to_owned(),
            account_id: "acc-1".to_owned(),
            from_email: "auth@example.com".to_owned(),
            subject: "Login".to_owned(),
            category_id: "work".to_owned(),
            category_name: "Work".to_owned(),
            urgency: Urgency::Digest,
            ai_summary: None,
            has_otp: true,
            otp_code: Some("654321".to_owned()),
        };
        cfg.allow_verification_codes = false;
        assert!(
            build_prompts_for_event(&service, &cfg, triaged_otp)
                .await
                .is_empty()
        );
    }

    #[tokio::test]
    async fn acp_event_mutated_respects_forward_every_message_update_and_otp_guard()
     {
        let storage = Storage::open_in_memory().unwrap();
        let service = TuulikService::new(
            storage,
            PlatformAdapters::headless_default(),
            BatchedApprovalPolicy::default(),
            ServiceRuntimeInfo::default(),
        )
        .into_shared();
        service
            .add_account(&NewAccount {
                id: "acc-acp".to_owned(),
                email: "user@gmail.com".to_owned(),
                display_name: "User".to_owned(),
                provider_id: "gmail".to_owned(),
                auth_mode: AuthMode::AppPassword,
                credential_ref: "tuulik.mail:acc-acp".to_owned(),
                imap_host: "imap.gmail.com".to_owned(),
                imap_port: 993,
                smtp_host: "smtp.gmail.com".to_owned(),
                smtp_port: 465,
                sync_status: SyncStatus::Idle,
                last_sync_at: None,
                created_at: 1_700_000_000,
            })
            .unwrap();
        service
            .upsert_message_record(&NewMessageRecord {
                id: "msg-work".to_owned(),
                account_id: "acc-acp".to_owned(),
                remote_uid: 1,
                thread_id: "thr-w".to_owned(),
                rfc_message_id: Some("<w@example.com>".to_owned()),
                reply_to_email: None,
                in_reply_to: None,
                references_header: None,
                from_name: None,
                from_email: "boss@example.com".to_owned(),
                from_domain: "example.com".to_owned(),
                to_emails: vec!["user@gmail.com".to_owned()],
                cc_emails: Vec::new(),
                subject: "Roadmap".to_owned(),
                snippet: "Review".to_owned(),
                body_text: "Body".to_owned(),
                body_html: Some("<p>Body</p>".to_owned()),
                attachments: Vec::new(),
                list_id: None,
                list_unsubscribe: None,
                list_unsub_post: None,
                folder_role: None,
                remote_msg_id: None,
                body_truncated: false,
                category_id: "work".to_owned(),
                urgency: Urgency::Instant,
                triage_source: TriageSource::L1Decision,
                is_read: false,
                is_starred: false,
                received_at: 1_700_000_100,
            })
            .unwrap();
        service
            .upsert_message_record(&NewMessageRecord {
                id: "msg-otp".to_owned(),
                account_id: "acc-acp".to_owned(),
                remote_uid: 2,
                thread_id: "thr-o".to_owned(),
                rfc_message_id: Some("<o@example.com>".to_owned()),
                reply_to_email: None,
                in_reply_to: None,
                references_header: None,
                from_name: None,
                from_email: "security@example.com".to_owned(),
                from_domain: "example.com".to_owned(),
                to_emails: vec!["user@gmail.com".to_owned()],
                cc_emails: Vec::new(),
                subject: "Verify".to_owned(),
                snippet: "111222".to_owned(),
                body_text: "Code 111222".to_owned(),
                body_html: Some("<p>Code 111222</p>".to_owned()),
                attachments: Vec::new(),
                list_id: None,
                list_unsubscribe: None,
                list_unsub_post: None,
                folder_role: None,
                remote_msg_id: None,
                body_truncated: false,
                category_id: "verification".to_owned(),
                urgency: Urgency::Instant,
                triage_source: TriageSource::L0Rule,
                is_read: false,
                is_starred: false,
                received_at: 1_700_000_200,
            })
            .unwrap();

        let mut cfg = AcpConfigDto {
            enabled: true,
            forward_analyzed_notifications: false,
            forward_every_message_update: true,
            allow_verification_codes: false,
            ..AcpConfigDto::default()
        };
        let evt = AcpDispatchEvent::MessageMutated {
            update_kind: "readStateChanged".to_owned(),
            message_ids: vec!["msg-work".to_owned(), "msg-otp".to_owned()],
        };
        let prompts =
            build_prompts_for_event(&service, &cfg, evt.clone()).await;
        assert_eq!(prompts.len(), 1);
        assert!(prompts[0].contains("msg-work"));
        assert!(!prompts[0].contains("msg-otp"));

        cfg.forward_every_message_update = false;
        assert!(
            build_prompts_for_event(&service, &cfg, evt)
                .await
                .is_empty()
        );
    }

    #[test]
    fn format_test_acp_event_prompt_includes_metadata_and_custom_prompt() {
        let default_prompt = format_test_acp_event_prompt("", None);
        assert!(default_prompt.contains("\"isTestEvent\": true"));
        assert!(default_prompt.contains("Q4 Release Verification"));
        assert!(default_prompt.contains("\"otpCode\": null"));

        let custom_prompt = format_test_acp_event_prompt(
            "Be terse.",
            Some("  Ping agent now  "),
        );
        assert!(custom_prompt.starts_with("Be terse.\n\nTuulik Email Event:"));
        assert!(custom_prompt.contains("\"subject\": \"Ping agent now\""));
        assert!(custom_prompt.contains("\"aiSummary\": \"Ping agent now\""));
    }
}
