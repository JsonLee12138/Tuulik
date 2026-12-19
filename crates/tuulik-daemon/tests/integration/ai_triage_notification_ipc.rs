//! End-to-end Local IPC integration tests covering AI engine configuration,
//! slot probing, triage rule marking & deletion, and notification policy
//! commands against a live `DaemonServer`.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::thread;

use tempfile::TempDir;
use tuulik_core::{
    AiEngineConfigDto, AiSlotKind, AuthMode, CredentialKind,
    DecisionSlotConfigDto, DecisionSlotProvider, GenerativeSlotConfigDto,
    GenerativeSlotProvider, MarkMessageTriageRequest, NewAccount, NewMessage,
    NotificationPolicyDto, ProbeAiSlotRequest, SaveCredentialRequest,
    SyncStatus, TriageMarkScope, TriageSource, Urgency,
};
use tuulik_daemon::{DaemonConfig, DaemonServer, IpcClient};

fn spawn_blocking_mock_ai_server(expected_bearer: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
    let addr = listener.local_addr().expect("addr");
    thread::spawn(move || {
        for stream_res in listener.incoming().take(4) {
            let Ok(mut stream) = stream_res else {
                break;
            };
            let mut buf = [0_u8; 4096];
            let Ok(n) = stream.read(&mut buf) else {
                continue;
            };
            let Some(chunk) = buf.get(..n) else {
                continue;
            };
            let req = String::from_utf8_lossy(chunk);
            let first = req.lines().next().unwrap_or("");
            let path = first.split_whitespace().nth(1).unwrap_or("/");
            let (status, content_type, body) = if path == "/v1/models" {
                let lower_req = req.to_ascii_lowercase();
                let expected =
                    format!("authorization: bearer {expected_bearer}")
                        .to_ascii_lowercase();
                if lower_req.contains(&expected) {
                    (
                        200,
                        "application/json",
                        r#"{"data":[{"id":"gpt-4.1-mini"},{"id":"gpt-4.1-nano"}]}"#,
                    )
                } else {
                    (401, "application/json", r#"{"error":"unauthorized"}"#)
                }
            } else if path == "/v1/chat/completions" {
                (
                    200,
                    "text/event-stream",
                    concat!(
                        "data: {\"id\":\"cmpl-ipc\",\"object\":\"chat.completion.chunk\",\"created\":1,\"model\":\"gpt-4.1-nano\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"{\\\"categoryId\\\":\\\"work\\\",\\\"urgency\\\":\\\"digest\\\",\\\"summary\\\":\\\"ok\\\",\\\"confidence\\\":0.99}\"},\"finish_reason\":\"stop\"}]}\n\n",
                        "data: [DONE]\n\n"
                    ),
                )
            } else if path == "/laya/v1/models" {
                (
                    200,
                    "application/json",
                    r#"{"data":[{"id":"laya-local-v1"}]}"#,
                )
            } else {
                (404, "application/json", r#"{"error":"not found"}"#)
            };
            let resp = format!(
                "HTTP/1.1 {status} OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.flush();
        }
    });
    format!("http://{addr}")
}

#[test]
fn phase3a_all_eight_commands_roundtrip_over_live_daemon_ipc() {
    let dir = TempDir::new().expect("tempdir");
    let server = DaemonServer::start(
        DaemonConfig::for_data_dir(dir.path().to_path_buf())
            .with_file_root_key()
            .with_supervisor_enabled(false),
    )
    .expect("start daemon server");

    let mut client = IpcClient::connect_from_data_dir(
        server.endpoint(),
        server.data_dir(),
        "phase3a-test",
    )
    .expect("connect ipc");

    // 1. get_ai_config (defaults) + save_ai_config + otpBypassSilent sync.
    let initial_ai = client.get_ai_config().expect("get_ai_config");
    assert!(initial_ai.otp_bypass_silent);

    let mock_base = spawn_blocking_mock_ai_server("sk-ipc-probe-secret-777");
    let _ = client
        .save_credential(&SaveCredentialRequest {
            id: "openai-ipc-key".to_owned(),
            label: "OpenAI IPC Key".to_owned(),
            kind: CredentialKind::AiApiKey,
            account_or_provider: "openai".to_owned(),
            secret: "sk-ipc-probe-secret-777".to_owned(),
        })
        .expect("save ai credential");

    let updated_ai = client
        .save_ai_config(&AiEngineConfigDto {
            decision_slot: DecisionSlotConfigDto {
                enabled: true,
                provider: DecisionSlotProvider::LayaLocal,
                endpoint: format!("{mock_base}/laya"),
                model: "laya-local-v1".to_owned(),
                credential_id: None,
                confidence_threshold: 0.88,
            },
            generative_slot: GenerativeSlotConfigDto {
                provider: GenerativeSlotProvider::OpenAi,
                endpoint: format!("{mock_base}/v1"),
                model: "gpt-4.1-mini".to_owned(),
                credential_id: Some("openai-ipc-key".to_owned()),
                cli_preset: None,
                cli_command: None,
                cli_extra_args: Vec::new(),
            },
            global_preference_prompt: "优先关注财务和验证码".to_owned(),
            otp_bypass_silent: false,
        })
        .expect("save_ai_config");
    assert!(!updated_ai.otp_bypass_silent);
    assert_eq!(updated_ai.decision_slot.model, "laya-local-v1");

    // Verify otpBypassSilent synchronized into notification_policy.
    let synced_policy = client
        .get_notification_policy()
        .expect("get_notification_policy");
    assert!(!synced_policy.otp_bypass_silent);

    // 2. save_notification_policy synchronizes otpBypassSilent back to ai_config.
    let saved_policy = client
        .save_notification_policy(&NotificationPolicyDto {
            digest_interval_minutes: 45,
            digest_fixed_times: vec!["09:30".to_owned(), "18:30".to_owned()],
            quiet_hours_enabled: true,
            quiet_hours_start: "22:30".to_owned(),
            quiet_hours_end: "07:30".to_owned(),
            otp_bypass_quiet_hours: true,
            otp_bypass_silent: true,
            ..NotificationPolicyDto::default()
        })
        .expect("save_notification_policy");
    assert_eq!(saved_policy.digest_interval_minutes, 45);
    assert!(saved_policy.otp_bypass_silent);
    assert!(
        client
            .get_ai_config()
            .expect("re-read ai_config")
            .otp_bypass_silent
    );

    // 3. probe_ai_slot for both decision and generative slots.
    let dec_probe = client
        .probe_ai_slot(&ProbeAiSlotRequest {
            slot: AiSlotKind::Decision,
            model_override: None,
        })
        .expect("probe decision");
    assert!(dec_probe.ok, "decision probe failed: {}", dec_probe.message);
    assert_eq!(dec_probe.available_models, vec!["laya-local-v1"]);

    let gen_probe = client
        .probe_ai_slot(&ProbeAiSlotRequest {
            slot: AiSlotKind::Generative,
            model_override: Some("gpt-4.1-nano".to_owned()),
        })
        .expect("probe generative");
    assert!(gen_probe.ok, "gen probe failed: {}", gen_probe.message);
    assert_eq!(gen_probe.model, "gpt-4.1-nano");
    assert_eq!(
        gen_probe.available_models,
        vec!["gpt-4.1-mini", "gpt-4.1-nano"]
    );
    assert!(!gen_probe.message.contains("sk-ipc-probe-secret-777"));

    // 4. Seed multi-purpose sender messages & test mark_message_triage,
    //    list_rules, and delete_rule over live IPC.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock")
        .as_secs()
        .cast_signed();
    server
        .service()
        .add_account(&NewAccount {
            id: "acc-p3".to_owned(),
            email: "me@tuulik.test".to_owned(),
            display_name: "Me".to_owned(),
            provider_id: "gmail".to_owned(),
            auth_mode: AuthMode::AppPassword,
            credential_ref: "tuulik.mail:acc-p3".to_owned(),
            imap_host: "imap.gmail.com".to_owned(),
            imap_port: 993,
            smtp_host: "smtp.gmail.com".to_owned(),
            smtp_port: 465,
            sync_status: SyncStatus::Idle,
            last_sync_at: None,
            created_at: now - 100,
        })
        .expect("seed account");
    for (id, uid, cat, subj) in [
        ("msg-p3-1", 1, "verification", "Cloud Login Code 482910"),
        ("msg-p3-2", 2, "work", "Cloud Black Friday Promo"),
    ] {
        server
            .service()
            .add_message(&NewMessage {
                id: id.to_owned(),
                account_id: "acc-p3".to_owned(),
                remote_uid: uid,
                thread_id: format!("thr-{uid}"),
                from_name: None,
                from_email: "noreply@cloud.example".to_owned(),
                from_domain: "cloud.example".to_owned(),
                subject: subj.to_owned(),
                snippet: "Body".to_owned(),
                body_text: "Body".to_owned(),
                category_id: cat.to_owned(),
                urgency: Urgency::Digest,
                triage_source: TriageSource::L2Llm,
                is_read: false,
                is_starred: false,
                received_at: now - 30,
            })
            .expect("seed message");
    }

    let mark_sender = client
        .mark_message_triage(&MarkMessageTriageRequest {
            message_id: "msg-p3-2".to_owned(),
            category_id: "promo".to_owned(),
            urgency: Some(Urgency::Silent),
            scope: TriageMarkScope::SenderRule,
            user_note: None,
        })
        .expect("mark senderRule");
    assert_eq!(mark_sender.category_id, "promo");
    assert_eq!(mark_sender.urgency, Some(Urgency::Silent));
    assert!(
        mark_sender
            .multi_purpose_sender_warning
            .as_deref()
            .is_some_and(|w| w.contains("语义记忆")),
        "multiPurposeSenderWarning must be Option<String> warning text"
    );
    let rule_id = mark_sender.created_rule_id.expect("rule id");

    let mark_mem = client
        .mark_message_triage(&MarkMessageTriageRequest {
            message_id: "msg-p3-2".to_owned(),
            category_id: "promo".to_owned(),
            urgency: None,
            scope: TriageMarkScope::SemanticMemory,
            user_note: Some("Cloud promos should be silent".to_owned()),
        })
        .expect("mark semanticMemory");
    assert_eq!(mark_mem.urgency, None);
    assert!(mark_mem.multi_purpose_sender_warning.is_none());
    assert!(mark_mem.created_memory_id.is_some());

    let rules = client.list_rules().expect("list_rules");
    assert_eq!(rules.hard_rules.len(), 1);
    assert_eq!(rules.hard_rules[0].id, rule_id);
    assert_eq!(rules.hard_rules[0].target_urgency, Some(Urgency::Silent));
    assert_eq!(rules.correction_memories.len(), 1);
    assert_eq!(
        rules.correction_memories[0].user_note.as_deref(),
        Some("Cloud promos should be silent")
    );
    assert_eq!(rules.correction_memories[0].corrected_urgency, None);

    let del = client.delete_rule(&rule_id).expect("delete_rule");
    assert!(del.deleted);
    assert!(
        client
            .list_rules()
            .expect("after delete")
            .hard_rules
            .is_empty()
    );

    server.shutdown();
}
