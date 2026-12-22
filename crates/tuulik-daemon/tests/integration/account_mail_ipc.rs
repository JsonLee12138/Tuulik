//! Integration tests for account onboarding, provider detection, sync trigger,
//! and mail query/read commands over live authenticated `tuulik-daemon` Local IPC,
//! validating strict `camelCase` JSON keys and zero plaintext credential leakage.

use std::sync::Arc;

use tempfile::TempDir;
use tuulik_core::{
    AccountSyncRecord, AuthMode, CREDENTIALS_FILE_NAME, CreateAccountRequest,
    ListMessagesRequest, SearchMessagesRequest, SecretString,
};
use tuulik_daemon::{
    AccountSyncExecutor, DaemonConfig, DaemonServer, IpcClient,
};
use tuulik_mail::{
    FetchedAttachmentMeta, FetchedEnvelope, MailError, SyncBatch,
    SyncCheckpoint,
};

#[derive(Debug)]
struct DeterministicSyncExecutor;

impl AccountSyncExecutor for DeterministicSyncExecutor {
    fn sync_account(
        &self,
        _account: &AccountSyncRecord,
        _secret: &SecretString,
        checkpoint: &SyncCheckpoint,
    ) -> Result<SyncBatch, MailError> {
        Ok(SyncBatch {
            next_checkpoint: SyncCheckpoint {
                folder: checkpoint.folder.clone(),
                uid_validity: Some(2026),
                highest_modseq: Some(42),
                last_seen_uid: 2,
                ..SyncCheckpoint::default()
            },
            messages: vec![
                FetchedEnvelope {
                    remote_uid: 1,
                    message_id: Some("<m1@demo.test>".to_owned()),
                    reply_to_email: None,
                    in_reply_to: None,
                    references_header: None,
                    thread_id: Some("thr-1".to_owned()),
                    gmail_labels: Vec::new(),
                    from_name: Some("Stripe Billing".to_owned()),
                    from_email: "billing@stripe.com".to_owned(),
                    to_emails: vec!["ops@qq.com".to_owned()],
                    cc_emails: vec!["cfo@qq.com".to_owned()],
                    subject: "12月账单与发票 Invoice".to_owned(),
                    snippet: "您的12月发票已生成".to_owned(),
                    body_text: "您的12月发票已生成，请查收附件 PDF。".to_owned(),
                    body_html: Some(
                        "<p>您的12月发票已生成</p><script>alert(1)</script><img src=\"https://cdn.stripe.com/logo.png\" width=\"120\" height=\"40\"><img src=\"https://track.stripe.com/open.gif\" width=\"1\" height=\"1\">"
                            .to_owned(),
                    ),
                    attachments: vec![FetchedAttachmentMeta {
                        id: "att-1".to_owned(),
                        filename: "2026-12-发票.pdf".to_owned(),
                        mime_type: "application/pdf".to_owned(),
                        size_bytes: 8192,
                    }],
                    list_id: None,
                    list_unsubscribe: None,
                    list_unsub_post: None,
                    is_read: false,
                    is_starred: true,
                    received_at: 1_700_001_000,
                    ..FetchedEnvelope::default()
                },
                FetchedEnvelope {
                    remote_uid: 2,
                    message_id: Some("<m2@demo.test>".to_owned()),
                    reply_to_email: None,
                    in_reply_to: None,
                    references_header: None,
                    thread_id: Some("thr-2".to_owned()),
                    gmail_labels: Vec::new(),
                    from_name: Some("GitHub".to_owned()),
                    from_email: "noreply@github.com".to_owned(),
                    to_emails: vec!["ops@qq.com".to_owned()],
                    cc_emails: Vec::new(),
                    subject: "PR #99 merged".to_owned(),
                    snippet: "Merged cleanly".to_owned(),
                    body_text: "PR #99 merged into main.".to_owned(),
                    body_html: None,
                    attachments: Vec::new(),
                    list_id: None,
                    list_unsubscribe: None,
                    list_unsub_post: None,
                    is_read: true,
                    is_starred: false,
                    received_at: 1_700_002_000,
                    ..FetchedEnvelope::default()
                },
            ],
            expunged_uids: Vec::new(),
            uid_validity_reset: false,
            is_backfill: false,
        })
    }
}

fn contains_subsequence(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn phase2_seven_commands_camel_case_contract_and_zero_secret_leak() {
    let dir = TempDir::new().expect("tempdir");
    let data_dir = dir.path().to_path_buf();
    let server = DaemonServer::start(
        DaemonConfig::for_data_dir(data_dir.clone())
            .with_file_root_key()
            .with_sync_executor(Arc::new(DeterministicSyncExecutor)),
    )
    .expect("start daemon");

    let mut client = IpcClient::connect_from_data_dir(
        server.endpoint(),
        server.data_dir(),
        "phase2-ipc-test",
    )
    .expect("connect");

    // 1. detect_mail_provider -> exact camelCase keys
    let detect_raw = client
        .call_raw(
            "detect_mail_provider",
            serde_json::json!({ "email": "ops@qq.com" }),
        )
        .expect("detect raw");
    assert!(detect_raw.ok);
    let d = detect_raw.result.expect("result");
    assert_eq!(d["providerId"], "qq");
    assert_eq!(d["region"], "china");
    assert_eq!(d["imapHost"], "imap.qq.com");
    assert_eq!(d["imapPort"], 993);
    assert_eq!(d["smtpHost"], "smtp.qq.com");
    assert_eq!(d["smtpPort"], 465);
    assert_eq!(d["recommendedAuth"], "appPassword");
    assert_eq!(d["requiresRfc2971Id"], false);
    assert_eq!(d["maxConcurrentConnections"], 2);
    assert!(d["setupHint"].as_str().is_some_and(|s| !s.is_empty()));

    // 2. create_account -> encrypts secret, returns camelCase AccountSummaryDto
    //    with zero plaintext leak
    let secret = "qq-auth-code-never-appear-in-json-or-sqlite-445566";
    let create_raw = client
        .call_raw(
            "create_account",
            serde_json::to_value(CreateAccountRequest {
                email: "ops@qq.com".to_owned(),
                display_name: "Ops QQ".to_owned(),
                provider_id: None,
                auth_mode: AuthMode::AppPassword,
                imap_host: None,
                imap_port: None,
                smtp_host: None,
                smtp_port: None,
                secret: secret.to_owned(),
            })
            .expect("serialize"),
        )
        .expect("create account");
    assert!(create_raw.ok, "create_account failed: {create_raw:?}");
    let create_json_str = serde_json::to_string(&create_raw).expect("json");
    assert!(!create_json_str.contains(secret));
    let account_val = create_raw.result.expect("account");
    let account_id = account_val["id"].as_str().expect("id").to_owned();
    assert_eq!(account_val["displayName"], "Ops QQ");
    assert_eq!(account_val["providerId"], "qq");

    // 3. trigger_account_sync -> camelCase TriggerSyncResponseDto
    let sync_raw = client
        .call_raw(
            "trigger_account_sync",
            serde_json::json!({ "accountId": account_id }),
        )
        .expect("sync raw");
    assert!(sync_raw.ok);
    let sync_val = sync_raw.result.expect("sync result");
    assert_eq!(sync_val["syncedAccounts"], 1);
    assert_eq!(sync_val["fetchedMessages"], 2);
    assert_eq!(sync_val["errors"].as_array().map(Vec::len), Some(0));

    // 4. list_messages -> { items, total, hasMore }
    let list_raw = client
        .call_raw(
            "list_messages",
            serde_json::to_value(ListMessagesRequest {
                account_id: Some(account_id.clone()),
                category_id: None,
                folder_role: None,
                unread_only: Some(false),
                limit: Some(1),
                offset: Some(0),
                cursor: None,
                group_by_thread: None,
            })
            .expect("serialize"),
        )
        .expect("list raw");
    assert!(list_raw.ok);
    let list_val = list_raw.result.expect("list result");
    assert_eq!(list_val["total"], 2);
    assert_eq!(list_val["hasMore"], true);
    assert_eq!(list_val["items"].as_array().map(Vec::len), Some(1));
    assert!(list_val["items"][0].get("fromEmail").is_some());
    assert!(list_val["items"][0].get("hasAttachments").is_some());
    assert!(list_val["items"][0].get("receivedAt").is_some());

    // Fetch all unread messages to grab the Stripe invoice ID.
    let unread = client
        .list_messages(&ListMessagesRequest {
            account_id: Some(account_id.clone()),
            category_id: None,
            folder_role: None,
            unread_only: Some(true),
            limit: Some(10),
            offset: Some(0),
            cursor: None,
            group_by_thread: None,
        })
        .expect("unread list");
    assert_eq!(unread.total, 1);
    let invoice_id = unread.items[0].id.clone();

    // 5. search_messages -> FTS5 + short-query fallback
    let search_raw = client
        .call_raw(
            "search_messages",
            serde_json::to_value(SearchMessagesRequest {
                query: "发票".to_owned(),
                account_id: Some(account_id),
                category_id: None,
                folder_role: None,
                limit: Some(10),
            })
            .expect("serialize"),
        )
        .expect("search raw");
    assert!(search_raw.ok);
    let hits = search_raw.result.expect("hits");
    assert_eq!(hits.as_array().map(Vec::len), Some(1));
    assert_eq!(hits[0]["id"], invoice_id);
    assert!(hits[0].get("matchedSnippet").is_some());
    assert!(hits[0].get("score").is_some());

    // 6. get_message_detail -> camelCase MessageDetailDto
    let detail_raw = client
        .call_raw(
            "get_message_detail",
            serde_json::json!({ "messageId": invoice_id }),
        )
        .expect("detail raw");
    assert!(detail_raw.ok);
    let detail = detail_raw.result.expect("detail");
    assert_eq!(
        detail["sanitizedHtmlUrl"],
        format!("tuulik-mail://localhost/message/{invoice_id}?remoteImages=0")
    );
    assert_eq!(detail["hasRemoteImages"], true);
    assert_eq!(detail["remoteImageCount"], 1);
    assert_eq!(detail["toEmails"][0], "ops@qq.com");
    assert_eq!(detail["ccEmails"][0], "cfo@qq.com");
    assert_eq!(detail["attachments"][0]["filename"], "2026-12-发票.pdf");
    assert_eq!(detail["attachments"][0]["mimeType"], "application/pdf");
    assert_eq!(detail["attachments"][0]["sizeBytes"], 8192);

    // 7. mark_message_read -> { updated: true }
    let mark_raw = client
        .call_raw(
            "mark_message_read",
            serde_json::json!({ "messageId": invoice_id, "isRead": true }),
        )
        .expect("mark raw");
    assert!(mark_raw.ok);
    assert_eq!(mark_raw.result.expect("res")["updated"], true);

    drop(client);
    server.shutdown();

    // Verify plaintext secret never leaked into SQLite or encrypted bundle.
    for file_name in [
        "tuulik.db",
        "tuulik.db-wal",
        "tuulik.db-shm",
        CREDENTIALS_FILE_NAME,
    ] {
        let path = data_dir.join(file_name);
        if path.exists() {
            let bytes = std::fs::read(&path).expect("read artifact");
            assert!(
                !contains_subsequence(&bytes, secret.as_bytes()),
                "plaintext account secret leaked into {file_name}"
            );
        }
    }
}
