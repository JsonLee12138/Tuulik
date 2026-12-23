//! End-to-end tests for `tuulik-core` MCP stdio JSON-RPC 2.0 server,
//! L1/L2/L3 tool contracts, 4-state atomic `undo_audit_action`, and
//! `approval_exec.rs` fail-closed guards (`JSO-392`).

use std::io::{BufReader, Cursor};

use serde_json::{Value, json};
use tempfile::TempDir;
use tuulik_core::{
    ApprovalDecisionDto, ApprovalKind, ApprovalSource, AuthMode,
    BatchApprovalResultStatus, BatchedApprovalPolicy, CoreError,
    DigestBufferItem, DistillationStatus, DistillationTier, FolderRole,
    ListAuditLogsRequest, MAX_LINE, McpAccessMode, McpArchiveMessagesRequest,
    McpServer, MutationAction, NewAccount, NewApprovalProposal,
    NewDistillationRun, NewMessageRecord, NewWhitelistEntry, OsAuthChallenge,
    OsAuthVerifier, PROTOCOL_VERSION, PlatformAdapters,
    ResolveApprovalBatchRequest, ServiceMcpBackend, ServiceRuntimeInfo,
    Storage, SyncStatus, TriageSource, TuulikService, Urgency,
    WhitelistMatchType,
};

fn insert_test_account(storage: &Storage, now: i64) {
    storage
        .insert_account(&NewAccount {
            id: "acc-1".to_owned(),
            email: "alice@example.com".to_owned(),
            display_name: "Alice".to_owned(),
            provider_id: "gmail".to_owned(),
            auth_mode: AuthMode::Oauth2Pkce,
            credential_ref: "secret-credential-ref-never-exposed".to_owned(),
            imap_host: "imap.example.com".to_owned(),
            imap_port: 993,
            smtp_host: "smtp.example.com".to_owned(),
            smtp_port: 465,
            sync_status: SyncStatus::Idle,
            last_sync_at: None,
            created_at: now - 86_400,
        })
        .expect("insert account");
}

#[expect(
    clippy::too_many_arguments,
    reason = "integration test fixture helper for seeding diverse messages"
)]
fn insert_test_msg(
    storage: &Storage,
    db_path: &std::path::Path,
    id: &str,
    uid: i64,
    cat: &str,
    urg: Urgency,
    from: &str,
    subj: &str,
    body: &str,
    otp: Option<&str>,
    starred: bool,
    folder_role: FolderRole,
    folder_name: &str,
    now: i64,
) {
    storage
        .upsert_message_record(&NewMessageRecord {
            id: id.to_owned(),
            account_id: "acc-1".to_owned(),
            remote_uid: uid,
            thread_id: format!("thr-{id}"),
            rfc_message_id: Some(format!("<{id}@example.com>")),
            reply_to_email: None,
            in_reply_to: None,
            references_header: None,
            from_name: Some("Sender".to_owned()),
            from_email: from.to_owned(),
            from_domain: from
                .split('@')
                .nth(1)
                .unwrap_or("example.com")
                .to_owned(),
            to_emails: vec!["alice@example.com".to_owned()],
            cc_emails: vec![],
            subject: subj.to_owned(),
            snippet: body.chars().take(40).collect(),
            body_text: body.to_owned(),
            body_html: Some("<p>Hello</p><script>alert(1)</script>".to_owned()),
            attachments: vec![],
            list_id: None,
            list_unsubscribe: None,
            list_unsub_post: None,
            folder_role: Some(folder_role),
            remote_msg_id: None,
            body_truncated: false,
            category_id: cat.to_owned(),
            urgency: urg,
            triage_source: TriageSource::L1Decision,
            is_read: false,
            is_starred: starred,
            received_at: now - 120,
        })
        .expect("upsert msg");

    let conn = rusqlite::Connection::open(db_path).expect("raw sqlite");
    conn.execute(
        "UPDATE messages
         SET remote_folder = ?2,
             remote_uid_valid = 1,
             extracted_otp = ?3,
             ai_summary = ?4
         WHERE id = ?1",
        rusqlite::params![id, folder_name, otp, format!("Summary for {subj}")],
    )
    .expect("update metadata");
}

fn seed_rich_service()
-> (TempDir, std::path::PathBuf, std::sync::Arc<TuulikService>) {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("tuulik.db");
    let storage = Storage::open(&db_path).expect("open storage");
    let now = 1_760_000_000_i64;

    insert_test_account(&storage, now);
    insert_test_msg(
        &storage,
        &db_path,
        "msg-otp",
        101,
        "verification",
        Urgency::Instant,
        "security@bank.com",
        "Login alert notification",
        &format!("Redacted security notice body. {}", "x".repeat(600)),
        Some("482910"),
        false,
        FolderRole::Inbox,
        "INBOX",
        now,
    );
    insert_test_msg(
        &storage,
        &db_path,
        "msg-star",
        102,
        "finance",
        Urgency::Instant,
        "vip@important.com",
        "Starred quarterly tax receipt",
        "Important starred document.",
        None,
        true,
        FolderRole::Inbox,
        "INBOX",
        now,
    );
    insert_test_msg(
        &storage,
        &db_path,
        "msg-wl",
        103,
        "collab",
        Urgency::Instant,
        "boss@trusted.org",
        "Board sync agenda",
        "From whitelisted sender.",
        None,
        false,
        FolderRole::Inbox,
        "INBOX",
        now,
    );
    insert_test_msg(
        &storage,
        &db_path,
        "msg-promo",
        104,
        "promo",
        Urgency::Digest,
        "deals@shop.test",
        "Weekly catalog sale",
        "Promo catalog item",
        None,
        false,
        FolderRole::Inbox,
        "INBOX",
        now,
    );
    insert_test_msg(
        &storage,
        &db_path,
        "msg-arch",
        105,
        "promo",
        Urgency::Digest,
        "old@shop.test",
        "Archived catalog sale",
        "Already archived item",
        None,
        false,
        FolderRole::Archive,
        "Archive",
        now,
    );

    storage
        .upsert_whitelist_entry(&NewWhitelistEntry {
            id: "wl-1".to_owned(),
            match_type: WhitelistMatchType::Sender,
            match_value: "boss@trusted.org".to_owned(),
            note: "VIP".to_owned(),
            created_at: now - 500,
        })
        .expect("whitelist");

    storage
        .enqueue_digest_item(&DigestBufferItem {
            id: "db-1".to_owned(),
            message_id: "msg-promo".to_owned(),
            account_id: "acc-1".to_owned(),
            category_id: "promo".to_owned(),
            category_name: "Promotions".to_owned(),
            from_email: "deals@shop.test".to_owned(),
            subject: "Weekly catalog sale".to_owned(),
            ai_summary: Some("Catalog summary".to_owned()),
            enqueued_at: now - 300,
        })
        .expect("enqueue digest");

    storage
        .insert_distillation_run(&NewDistillationRun {
            id: "run-1".to_owned(),
            tier: DistillationTier::Daily,
            window_start: now - 86_400,
            window_end: now,
            status: DistillationStatus::Completed,
            stats_json: "{}".to_owned(),
            started_at: now - 600,
            finished_at: Some(now - 590),
        })
        .expect("distill run");

    let service = TuulikService::new(
        storage,
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    )
    .into_shared();
    (dir, db_path, service)
}

fn send_lines(
    server: &mut McpServer<ServiceMcpBackend>,
    lines: &[&str],
) -> Vec<Value> {
    let joined = format!("{}\n", lines.join("\n"));
    let mut reader = BufReader::new(Cursor::new(joined.into_bytes()));
    let mut out = Vec::new();
    server.run_stdio(&mut reader, &mut out).expect("run_stdio");
    let text = String::from_utf8(out).expect("utf8 stdout");
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str::<Value>(l).expect("valid jsonrpc frame"))
        .collect()
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "test helper accepts owned serde_json::Value directly from json!() macro"
)]
fn call_tool(
    server: &mut McpServer<ServiceMcpBackend>,
    id: u64,
    name: &str,
    arguments: Value,
) -> Value {
    let req = json!({
        "jsonrpc": "2.0",
        "id": id,
        "method": "tools/call",
        "params": {
            "name": name,
            "arguments": arguments,
        }
    })
    .to_string();
    let resps = send_lines(server, &[&req]);
    assert_eq!(resps.len(), 1);
    resps.into_iter().next().expect("response")
}

#[test]
fn stdio_protocol_framing_errors_notifications_and_oversized_line_recovery() {
    let (_dir, _db_path, service) = seed_rich_service();
    let backend =
        ServiceMcpBackend::new(service, McpAccessMode::ReadOnly, false);
    let mut server = McpServer::new(backend);

    let oversize = format!(
        "{{\"jsonrpc\":\"2.0\",\"id\":99,\"method\":\"ping\",\"pad\":\"{}\"}}",
        "a".repeat(MAX_LINE + 64)
    );
    let ping_after = r#"{"jsonrpc":"2.0","id":100,"method":"ping"}"#;
    let init = r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#;
    let notif = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
    let bad_json = "{not valid json";
    let bad_ver = r#"{"jsonrpc":"1.0","id":2,"method":"ping"}"#;
    let unknown_method = r#"{"jsonrpc":"2.0","id":3,"method":"unknown/op"}"#;
    let bad_call_params = r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"arguments":"bad"}}"#;

    let resps = send_lines(
        &mut server,
        &[
            init,
            notif,
            bad_json,
            bad_ver,
            unknown_method,
            bad_call_params,
            &oversize,
            ping_after,
        ],
    );

    assert_eq!(resps.len(), 7);
    assert_eq!(resps[0]["id"], 1);
    assert_eq!(resps[0]["result"]["protocolVersion"], PROTOCOL_VERSION);
    assert!(
        resps[0]["result"]["instructions"]
            .as_str()
            .expect("instructions")
            .contains("--read-only")
    );
    assert_eq!(resps[1]["error"]["code"], -32700);
    assert_eq!(resps[2]["error"]["code"], -32600);
    assert_eq!(resps[3]["error"]["code"], -32601);
    assert_eq!(resps[4]["error"]["code"], -32602);
    assert_eq!(resps[5]["error"]["code"], -32600);
    assert_eq!(resps[6]["id"], 100);
    assert_eq!(resps[6]["result"], json!({}));
}

#[test]
fn read_only_mode_exposes_9_l1_tools_and_blocks_all_l2_and_l3_writes() {
    let (_dir, _db_path, service) = seed_rich_service();
    let backend =
        ServiceMcpBackend::new(service.clone(), McpAccessMode::ReadOnly, false);
    let mut server = McpServer::new(backend);

    let list_req = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
    let list_resp = send_lines(&mut server, &[list_req]);
    let tools = list_resp[0]["result"]["tools"]
        .as_array()
        .expect("tools array");
    assert_eq!(tools.len(), 9);
    for t in tools {
        assert_eq!(t["annotations"]["readOnlyHint"], true);
    }

    let accs = call_tool(&mut server, 2, "list_accounts", json!({}));
    assert_eq!(accs["result"]["isError"], false);
    let accs_text = accs.to_string();
    assert!(!accs_text.contains("secret-credential-ref-never-exposed"));
    assert!(accs_text.contains("alice@example.com"));
    assert!(!accs_text.contains("password"));

    let cats = call_tool(&mut server, 3, "list_categories", json!({}));
    assert_eq!(cats["result"]["isError"], false);
    assert!(
        !cats["result"]["structuredContent"]["categories"]
            .as_array()
            .expect("cats")
            .is_empty()
    );

    let search = call_tool(
        &mut server,
        4,
        "search_messages",
        json!({ "query": "catalog", "folderRole": "archive", "limit": 10 }),
    );
    assert_eq!(search["result"]["isError"], false);
    assert_eq!(search["result"]["structuredContent"]["totalReturned"], 1);
    assert_eq!(
        search["result"]["structuredContent"]["hits"][0]["id"],
        "msg-arch"
    );

    let detail = call_tool(
        &mut server,
        5,
        "get_message",
        json!({ "messageId": "msg-otp", "maxBodyChars": 256 }),
    );
    assert_eq!(detail["result"]["isError"], false);
    let detail_sc = &detail["result"]["structuredContent"];
    assert_eq!(detail_sc["hasOtp"], true);
    assert_eq!(detail_sc["bodyTruncated"], true);
    assert!(
        detail_sc["bodyText"]
            .as_str()
            .expect("body")
            .chars()
            .count()
            <= 256
    );
    assert!(!detail.to_string().contains("482910"));
    assert!(!detail.to_string().contains("<script>"));

    let digest = call_tool(
        &mut server,
        6,
        "get_digest_summary",
        json!({ "windowHours": 168, "includeFlushed": false }),
    );
    assert_eq!(digest["result"]["isError"], false);
    assert!(digest["result"]["structuredContent"]["groups"].is_array());

    let rules = call_tool(
        &mut server,
        7,
        "list_rules",
        json!({ "enabledOnly": true, "includeMemories": true, "includePendingProposals": true }),
    );
    assert_eq!(rules["result"]["isError"], false);

    let stats = call_tool(
        &mut server,
        8,
        "get_analysis_stats",
        json!({ "windowDays": 30 }),
    );
    assert_eq!(stats["result"]["isError"], false);

    let plan = call_tool(
        &mut server,
        9,
        "plan_cleanup",
        json!({ "scope": "selectedMessages", "action": "trash", "messageIds": ["msg-otp", "msg-star", "msg-wl"] }),
    );
    assert_eq!(plan["result"]["isError"], false);
    assert_eq!(plan["result"]["structuredContent"]["eligibleCount"], 1);
    assert_eq!(
        plan["result"]["structuredContent"]["excludedStarredCount"],
        1
    );
    assert_eq!(
        plan["result"]["structuredContent"]["excludedWhitelistCount"],
        1
    );

    let pending = call_tool(
        &mut server,
        10,
        "list_pending_approvals",
        json!({ "includeExpired": false }),
    );
    assert_eq!(pending["result"]["isError"], false);

    let blocked_calls = [
        (
            "create_category",
            json!({ "name": "Bad", "descriptionPrompt": "No", "defaultUrgency": "digest" }),
        ),
        (
            "update_category",
            json!({ "categoryId": "promo", "name": "No" }),
        ),
        ("delete_category", json!({ "categoryId": "promo" })),
        (
            "classify_messages",
            json!({ "messageIds": ["msg-otp"], "categoryId": "promo" }),
        ),
        (
            "mark_rule",
            json!({ "matchType": "sender", "matchValue": "a@b.c", "targetCategoryId": "promo" }),
        ),
        ("archive_messages", json!({ "messageIds": ["msg-otp"] })),
        ("trash_messages", json!({ "messageIds": ["msg-otp"] })),
        ("expunge_messages", json!({ "messageIds": ["msg-otp"] })),
        (
            "bulk_cross_category_delete",
            json!({ "messageIds": ["msg-otp"] }),
        ),
        ("high_risk_unsubscribe", json!({ "messageId": "msg-otp" })),
    ];
    for (idx, (tool, args)) in blocked_calls.iter().enumerate() {
        let resp = call_tool(&mut server, 100 + idx as u64, tool, args.clone());
        assert_eq!(
            resp["result"]["isError"], true,
            "expected isError on {tool}"
        );
        assert_eq!(resp["result"]["code"], "READ_ONLY_MODE");
    }

    let audits = service
        .list_audit_logs(&ListAuditLogsRequest::default())
        .expect("audit logs");
    assert!(audits.items.is_empty());
}

#[test]
fn read_write_exposes_18_tools_executes_l2_audit_undo_and_l3_queue() {
    let (_dir, db_path, service) = seed_rich_service();
    let backend =
        ServiceMcpBackend::new(service.clone(), McpAccessMode::ReadWrite, true);
    let mut server = McpServer::new(backend);

    let list_resp = send_lines(
        &mut server,
        &[r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#],
    );
    assert_eq!(
        list_resp[0]["result"]["tools"]
            .as_array()
            .expect("tools")
            .len(),
        20
    );

    // 1. create_category + conflict guard + undo
    let create_res = call_tool(
        &mut server,
        2,
        "create_category",
        json!({
            "id": "custom_dev",
            "name": "Custom Dev",
            "descriptionPrompt": "Build alerts",
            "defaultUrgency": "digest"
        }),
    );
    assert_eq!(create_res["result"]["isError"], false);
    let create_token = create_res["result"]["structuredContent"]["undoToken"]
        .as_str()
        .expect("undoToken")
        .to_owned();

    let overwrite = call_tool(
        &mut server,
        3,
        "create_category",
        json!({
            "id": "custom_dev",
            "name": "Dup",
            "descriptionPrompt": "No",
            "defaultUrgency": "digest"
        }),
    );
    assert_eq!(overwrite["result"]["isError"], true);
    assert_eq!(overwrite["result"]["code"], "CONFLICT");

    // 2. update_category & delete_category queue in approval_queue (L3) and
    //    execute on human confirmation without requiring OS biometric auth
    let upd_res = call_tool(
        &mut server,
        4,
        "update_category",
        json!({ "categoryId": "custom_dev", "name": "Renamed Dev" }),
    );
    assert_eq!(upd_res["result"]["isError"], false);
    let upd_prop_id = upd_res["result"]["structuredContent"]["proposalId"]
        .as_str()
        .expect("upd proposalId")
        .to_owned();
    assert_eq!(upd_res["result"]["structuredContent"]["queued"], true);
    assert_eq!(
        upd_res["result"]["structuredContent"]["kind"],
        "updateCategory"
    );

    // Before approval, category name must still be unchanged.
    assert_eq!(
        service
            .list_categories()
            .expect("list categories")
            .into_iter()
            .find(|c| c.id == "custom_dev")
            .expect("custom_dev exists")
            .name,
        "Custom Dev"
    );

    let upd_exec = service
        .resolve_approval_batch(&ResolveApprovalBatchRequest {
            decisions: vec![ApprovalDecisionDto {
                proposal_id: upd_prop_id,
                approved: true,
                reviewer_note: Some("confirm rename".to_owned()),
            }],
        })
        .expect("resolve update category");
    assert_eq!(
        upd_exec.results[0].status,
        BatchApprovalResultStatus::Executed
    );
    assert!(!upd_exec.results[0].os_auth_verified);
    assert_eq!(
        service
            .list_categories()
            .expect("list categories")
            .into_iter()
            .find(|c| c.id == "custom_dev")
            .expect("custom_dev exists")
            .name,
        "Renamed Dev"
    );

    let del_res = call_tool(
        &mut server,
        40,
        "delete_category",
        json!({ "categoryId": "custom_dev", "fallbackCategoryId": "work" }),
    );
    assert_eq!(del_res["result"]["isError"], false);
    let del_prop_id = del_res["result"]["structuredContent"]["proposalId"]
        .as_str()
        .expect("del proposalId")
        .to_owned();
    assert_eq!(del_res["result"]["structuredContent"]["queued"], true);
    assert_eq!(
        del_res["result"]["structuredContent"]["kind"],
        "deleteCategory"
    );
    let del_exec = service
        .resolve_approval_batch(&ResolveApprovalBatchRequest {
            decisions: vec![ApprovalDecisionDto {
                proposal_id: del_prop_id,
                approved: true,
                reviewer_note: None,
            }],
        })
        .expect("resolve delete category");
    assert_eq!(
        del_exec.results[0].status,
        BatchApprovalResultStatus::Executed
    );
    assert!(
        !service
            .list_categories()
            .expect("list categories")
            .into_iter()
            .any(|c| c.id == "custom_dev")
    );

    // Undo create_category only works when unreferenced (custom_dev already deleted,
    // verify AlreadyUndone or clean behavior on a fresh L2 category).
    let fresh_cat = call_tool(
        &mut server,
        41,
        "create_category",
        json!({
            "id": "custom_undo_only",
            "name": "Undo Only",
            "descriptionPrompt": "Test",
            "defaultUrgency": "digest"
        }),
    );
    let fresh_token = fresh_cat["result"]["structuredContent"]["undoToken"]
        .as_str()
        .expect("fresh token")
        .to_owned();
    service
        .undo_audit_action(&fresh_token)
        .expect("undo create");
    assert!(matches!(
        service.undo_audit_action(&fresh_token),
        Err(CoreError::AlreadyUndone(_))
    ));
    let _ = create_token;

    // 3. classify_messages + undo
    let cls = call_tool(
        &mut server,
        5,
        "classify_messages",
        json!({ "messageIds": ["msg-promo"], "categoryId": "finance", "urgency": "instant" }),
    );
    assert_eq!(cls["result"]["isError"], false);
    let cls_token = cls["result"]["structuredContent"]["undoToken"]
        .as_str()
        .expect("cls token")
        .to_owned();
    assert_eq!(
        service
            .get_message_detail("msg-promo")
            .expect("detail")
            .category_id,
        "finance"
    );
    service
        .undo_audit_action(&cls_token)
        .expect("undo classify");
    assert_eq!(
        service
            .get_message_detail("msg-promo")
            .expect("detail")
            .category_id,
        "promo"
    );

    // 4. mark_rule protects user pinned = 1 rules
    let mark = call_tool(
        &mut server,
        6,
        "mark_rule",
        json!({
            "matchType": "sender",
            "matchValue": "pinned@user.org",
            "targetCategoryId": "promo",
            "pinned": true
        }),
    );
    assert_eq!(mark["result"]["isError"], false);
    let mark_token = mark["result"]["structuredContent"]["undoToken"]
        .as_str()
        .expect("mark token")
        .to_owned();

    let raw = rusqlite::Connection::open(&db_path).expect("raw sqlite");
    raw.execute(
        "INSERT INTO rules (id, match_type, match_value, target_category_id, source, pinned, priority, enabled, created_at, updated_at)
         VALUES ('rule-user-pin', 'sender', 'lock@user.org', 'finance', 'user_mark', 1, 200, 1, 100, 100);",
        [],
    )
    .expect("seed user pin");

    let blocked_pin = call_tool(
        &mut server,
        7,
        "mark_rule",
        json!({
            "matchType": "sender",
            "matchValue": "lock@user.org",
            "targetCategoryId": "promo"
        }),
    );
    assert_eq!(blocked_pin["result"]["isError"], true);
    assert_eq!(blocked_pin["result"]["code"], "CONFLICT");
    service.undo_audit_action(&mark_token).expect("undo mark");

    // 5. L3 tools queue safely in `approval_queue` (downgrade urgentInteractive = true)
    let exp = call_tool(
        &mut server,
        8,
        "expunge_messages",
        json!({ "messageIds": ["msg-otp", "msg-star"], "urgentInteractive": true, "reason": "test" }),
    );
    assert_eq!(exp["result"]["isError"], false);
    let exp_sc = &exp["result"]["structuredContent"];
    assert_eq!(exp_sc["queued"], true);
    assert_eq!(exp_sc["status"], "queuedForReview");
    assert_eq!(exp_sc["downgradedUrgentInteractive"], true);
    assert_eq!(exp_sc["affectedCount"], 1);
    assert!(exp_sc["scheduledWindow"].is_string());

    let bulk = call_tool(
        &mut server,
        9,
        "bulk_cross_category_delete",
        json!({ "messageIds": ["msg-otp", "msg-promo"], "action": "trash" }),
    );
    assert_eq!(bulk["result"]["isError"], false);
    assert_eq!(bulk["result"]["structuredContent"]["queued"], true);

    let unsub = call_tool(
        &mut server,
        10,
        "high_risk_unsubscribe",
        json!({ "messageId": "msg-promo", "urgentInteractive": true }),
    );
    assert_eq!(unsub["result"]["isError"], false);
    assert_eq!(unsub["result"]["structuredContent"]["queued"], true);
    assert_eq!(
        unsub["result"]["structuredContent"]["downgradedUrgentInteractive"],
        true
    );

    let audits = service
        .list_audit_logs(&ListAuditLogsRequest {
            actor: Some("mcp_client".to_owned()),
            ..ListAuditLogsRequest::default()
        })
        .expect("list audits");
    assert!(audits.items.len() >= 6);
}

#[test]
fn trash_messages_auto_escalates_on_cross_category_and_volume_thresholds() {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("t.db");
    let storage = Storage::open(&db_path).expect("open");
    let now = 1_760_000_000_i64;
    insert_test_account(&storage, now);

    let mut cross_ids = Vec::new();
    for i in 0..21 {
        let id = format!("m-cross-{i}");
        let cat = if i < 11 { "promo" } else { "finance" };
        insert_test_msg(
            &storage,
            &db_path,
            &id,
            100 + i64::from(i),
            cat,
            Urgency::Digest,
            &format!("s{i}@test.com"),
            &format!("Sub {i}"),
            "b",
            None,
            false,
            FolderRole::Inbox,
            "INBOX",
            now,
        );
        cross_ids.push(id);
    }

    let svc = TuulikService::new(
        storage,
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    )
    .into_shared();
    let backend =
        ServiceMcpBackend::new(svc.clone(), McpAccessMode::ReadWrite, false);
    let mut server = McpServer::new(backend);

    let res = call_tool(
        &mut server,
        1,
        "trash_messages",
        json!({ "messageIds": cross_ids, "reason": "bulk test" }),
    );
    assert_eq!(res["result"]["isError"], false);
    let sc = &res["result"]["structuredContent"];
    assert_eq!(sc["escalatedToApproval"], true);
    assert_eq!(sc["status"], "queuedForReview");
    assert_eq!(sc["affectedCount"], 0);
    assert!(sc["undoToken"].is_null());

    assert_eq!(
        svc.get_message_detail("m-cross-0").expect("d").folder_role,
        "inbox"
    );

    // Single-category volume threshold: 50 eligible stays L2 reversible;
    // 51 eligible in the same category auto-escalates to `bulk_cross_category_delete`.
    let dir_vol = TempDir::new().expect("vol tempdir");
    let db_vol = dir_vol.path().join("vol.db");
    let vol_storage = Storage::open(&db_vol).expect("open vol");
    insert_test_account(&vol_storage, now);
    let mut single_50 = Vec::new();
    let mut single_51 = Vec::new();
    for i in 0..51 {
        let id = format!("m-vol-{i}");
        insert_test_msg(
            &vol_storage,
            &db_vol,
            &id,
            500 + i64::from(i),
            "promo",
            Urgency::Digest,
            &format!("v{i}@shop.test"),
            &format!("Vol {i}"),
            "b",
            None,
            false,
            FolderRole::Inbox,
            "INBOX",
            now,
        );
        if i < 50 {
            single_50.push(id.clone());
        }
        single_51.push(id);
    }
    let vol_svc = TuulikService::new(
        vol_storage,
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    )
    .into_shared();
    let mut vol_server = McpServer::new(ServiceMcpBackend::new(
        vol_svc.clone(),
        McpAccessMode::ReadWrite,
        false,
    ));

    // > 50 (51 in a single category) auto-escalates before mutating.
    let esc_51 = call_tool(
        &mut vol_server,
        2,
        "trash_messages",
        json!({ "messageIds": single_51, "reason": "single-cat over 50" }),
    );
    assert_eq!(esc_51["result"]["isError"], false);
    assert_eq!(
        esc_51["result"]["structuredContent"]["escalatedToApproval"],
        true
    );
    assert_eq!(
        esc_51["result"]["structuredContent"]["status"],
        "queuedForReview"
    );
    assert_eq!(
        vol_svc
            .get_message_detail("m-vol-0")
            .expect("d")
            .folder_role,
        "inbox"
    );
    let pending_vol = vol_svc.list_pending_approvals().expect("pending");
    assert_eq!(pending_vol.len(), 1);
    assert_eq!(pending_vol[0].kind, ApprovalKind::BulkCrossCategoryDelete);

    // == 50 stays L2 reversible with undoToken.
    let ok_50 = call_tool(
        &mut vol_server,
        3,
        "trash_messages",
        json!({ "messageIds": single_50, "reason": "within 50 cap" }),
    );
    assert_eq!(ok_50["result"]["isError"], false);
    assert_eq!(
        ok_50["result"]["structuredContent"]["escalatedToApproval"],
        false
    );
    assert_eq!(ok_50["result"]["structuredContent"]["affectedCount"], 50);
    assert!(ok_50["result"]["structuredContent"]["undoToken"].is_string());
}

#[test]
fn undo_audit_action_rolls_back_multi_row_partial_failure_without_side_effects()
{
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("multi.db");
    let mut storage = Storage::open(&db_path).expect("open");
    let now = 1_760_000_000_i64;
    insert_test_account(&storage, now);
    insert_test_msg(
        &storage,
        &db_path,
        "m-multi-a",
        101,
        "promo",
        Urgency::Digest,
        "a@test.com",
        "Folder A",
        "b",
        None,
        false,
        FolderRole::Inbox,
        "INBOX",
        now,
    );
    insert_test_msg(
        &storage,
        &db_path,
        "m-multi-b",
        102,
        "promo",
        Urgency::Digest,
        "b@test.com",
        "Folder B",
        "b",
        None,
        false,
        FolderRole::Inbox,
        "Updates",
        now,
    );

    let res = storage
        .mcp_archive_messages(
            &McpArchiveMessagesRequest {
                message_ids: vec![
                    "m-multi-a".to_owned(),
                    "m-multi-b".to_owned(),
                ],
                reason: Some("multi folder".to_owned()),
            },
            true,
            now,
        )
        .expect("archive two folders");
    assert_eq!(res.queued_mutation_ids.len(), 2);
    let mut_pending_id = &res.queued_mutation_ids[0];
    let mut_second_id = &res.queued_mutation_ids[1];
    let undo_token = res.undo_token.expect("undo_token");

    let raw = rusqlite::Connection::open(&db_path).expect("raw sqlite");

    // Case A: row 1 pending + row 2 in_flight -> entire transaction rolls back.
    raw.execute(
        "UPDATE mutation_queue SET status = 'in_flight' WHERE id = ?1",
        rusqlite::params![mut_second_id],
    )
    .expect("mark row2 in_flight");
    let err_flight = storage.undo_audit_action(&undo_token, now + 10);
    assert!(matches!(
        err_flight,
        Err(CoreError::UndoConflictInFlight(_))
    ));

    let status1: String = raw
        .query_row(
            "SELECT status FROM mutation_queue WHERE id = ?1",
            rusqlite::params![mut_pending_id],
            |r| r.get(0),
        )
        .expect("row1 still pending");
    assert_eq!(status1, "pending");
    assert_eq!(
        storage
            .get_message_detail("m-multi-a")
            .expect("d")
            .expect("m")
            .folder_role,
        "archive"
    );
    let undone_at_a: Option<i64> = raw
        .query_row(
            "SELECT undone_at FROM audit_logs WHERE undo_token = ?1",
            rusqlite::params![&undo_token],
            |r| r.get(0),
        )
        .expect("audit");
    assert!(undone_at_a.is_none());

    // Case B: row 1 pending + row 2 completed without remote_uid_valid -> entire rollback.
    raw.execute(
        "UPDATE mutation_queue SET status = 'completed' WHERE id = ?1",
        rusqlite::params![mut_second_id],
    )
    .expect("mark row2 completed without uid refresh");
    let err_sync = storage.undo_audit_action(&undo_token, now + 20);
    assert!(matches!(err_sync, Err(CoreError::UndoRequiresSync(_))));

    let status1_b: String = raw
        .query_row(
            "SELECT status FROM mutation_queue WHERE id = ?1",
            rusqlite::params![mut_pending_id],
            |r| r.get(0),
        )
        .expect("row1 still pending");
    assert_eq!(status1_b, "pending");
    assert_eq!(
        storage
            .get_message_detail("m-multi-a")
            .expect("d")
            .expect("m")
            .folder_role,
        "archive"
    );
    let undone_at_b: Option<i64> = raw
        .query_row(
            "SELECT undone_at FROM audit_logs WHERE undo_token = ?1",
            rusqlite::params![&undo_token],
            |r| r.get(0),
        )
        .expect("audit");
    assert!(undone_at_b.is_none());
}

#[test]
fn undo_audit_action_enforces_4_state_mutation_queue_lifecycle() {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("undo.db");
    let mut storage = Storage::open(&db_path).expect("open");
    let now = 1_760_000_000_i64;
    insert_test_account(&storage, now);

    for (id, uid, folder) in [
        ("m-pend", 11_i64, "INBOX"),
        ("m-inflight", 12_i64, "INBOX"),
        ("m-dead", 13_i64, "Updates"),
        ("m-comp", 14_i64, "Updates"),
    ] {
        insert_test_msg(
            &storage,
            &db_path,
            id,
            uid,
            "promo",
            Urgency::Digest,
            "s@test.com",
            id,
            "b",
            None,
            false,
            FolderRole::Inbox,
            folder,
            now,
        );
    }

    let raw = rusqlite::Connection::open(&db_path).expect("raw");

    // State 1: pending -> deleted cleanly + re-archive succeeds
    let res_p = storage
        .mcp_archive_messages(
            &McpArchiveMessagesRequest {
                message_ids: vec!["m-pend".to_owned()],
                reason: None,
            },
            false,
            now,
        )
        .expect("archive pending");
    assert_eq!(res_p.sync_state, "queuedForOutbox");
    let tok_p = res_p.undo_token.expect("tok_p");
    let undo_p = storage
        .undo_audit_action(&tok_p, now + 10)
        .expect("undo pending");
    assert_eq!(undo_p.cancelled_pending_mutation_ids.len(), 1);
    assert_eq!(
        storage
            .get_message_detail("m-pend")
            .expect("d")
            .expect("m")
            .folder_role,
        "inbox"
    );
    storage
        .mcp_archive_messages(
            &McpArchiveMessagesRequest {
                message_ids: vec!["m-pend".to_owned()],
                reason: None,
            },
            false,
            now + 20,
        )
        .expect("re-archive after undo");

    // State 2: in_flight -> UNDO_CONFLICT_IN_FLIGHT + complete rollback
    let res_f = storage
        .mcp_archive_messages(
            &McpArchiveMessagesRequest {
                message_ids: vec!["m-inflight".to_owned()],
                reason: None,
            },
            true,
            now + 30,
        )
        .expect("archive inflight");
    let tok_f = res_f.undo_token.expect("tok_f");
    raw.execute(
        "UPDATE mutation_queue SET status = 'in_flight' WHERE id = ?1",
        rusqlite::params![res_f.queued_mutation_ids[0]],
    )
    .expect("mark in_flight");
    let err_f = storage.undo_audit_action(&tok_f, now + 35);
    assert!(matches!(err_f, Err(CoreError::UndoConflictInFlight(_))));
    assert_eq!(
        storage
            .get_message_detail("m-inflight")
            .expect("d")
            .expect("m")
            .folder_role,
        "archive"
    );

    // State 3: dead_letter -> restores local fields only
    let res_d = storage
        .mcp_archive_messages(
            &McpArchiveMessagesRequest {
                message_ids: vec!["m-dead".to_owned()],
                reason: None,
            },
            false,
            now + 40,
        )
        .expect("archive dead");
    let tok_d = res_d.undo_token.expect("tok_d");
    raw.execute(
        "UPDATE mutation_queue SET status = 'dead_letter' WHERE id = ?1",
        rusqlite::params![res_d.queued_mutation_ids[0]],
    )
    .expect("mark dead_letter");
    let undo_d = storage
        .undo_audit_action(&tok_d, now + 45)
        .expect("undo dead");
    assert!(undo_d.queued_restore_mutation_ids.is_empty());
    assert_eq!(
        storage
            .get_message_detail("m-dead")
            .expect("d")
            .expect("m")
            .folder_role,
        "inbox"
    );

    // State 4: completed without valid UID -> UNDO_REQUIRES_SYNC; once valid -> queues Restore
    let res_c = storage
        .mcp_archive_messages(
            &McpArchiveMessagesRequest {
                message_ids: vec!["m-comp".to_owned()],
                reason: None,
            },
            true,
            now + 50,
        )
        .expect("archive comp");
    let tok_c = res_c.undo_token.expect("tok_c");
    raw.execute(
        "UPDATE mutation_queue SET status = 'completed' WHERE id = ?1",
        rusqlite::params![res_c.queued_mutation_ids[0]],
    )
    .expect("mark completed without uid");
    let err_sync = storage.undo_audit_action(&tok_c, now + 55);
    assert!(matches!(err_sync, Err(CoreError::UndoRequiresSync(_))));

    storage
        .record_remote_folder_move(
            "acc-1",
            &["m-comp".to_owned()],
            &[14],
            "Archive",
            &std::collections::BTreeMap::from([(14, 214)]),
        )
        .expect("record COPYUID move");
    let undo_c = storage
        .undo_audit_action(&tok_c, now + 60)
        .expect("undo comp");
    assert_eq!(undo_c.queued_restore_mutation_ids.len(), 1);

    let (action, source, target, uids_json): (
        String,
        String,
        Option<String>,
        String,
    ) = raw
        .query_row(
            "SELECT action, source_folder, target_folder, remote_uids_json
             FROM mutation_queue WHERE id = ?1",
            rusqlite::params![undo_c.queued_restore_mutation_ids[0]],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .expect("restore row");
    assert_eq!(action, MutationAction::Restore.as_str());
    assert_eq!(source, "Archive");
    assert_eq!(target.as_deref(), Some("Updates"));
    assert_eq!(uids_json, "[214]");
}

struct AllowOsAuth;

impl OsAuthVerifier for AllowOsAuth {
    fn verify(&self, _challenge: &OsAuthChallenge) -> Result<bool, CoreError> {
        Ok(true)
    }
}

#[test]
fn approval_exec_fails_closed_on_corrupted_payload_and_respects_bulk_delete_action()
 {
    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("exec.db");
    let storage = Storage::open(&db_path).expect("open");
    let now = 1_760_000_000_i64;
    insert_test_account(&storage, now);
    insert_test_msg(
        &storage,
        &db_path,
        "m-1",
        99,
        "promo",
        Urgency::Digest,
        "s@test.com",
        "Sub",
        "b",
        None,
        false,
        FolderRole::Inbox,
        "INBOX",
        now,
    );

    storage
        .enqueue_approval(&NewApprovalProposal {
            id: "prop-corrupt".to_owned(),
            kind: ApprovalKind::ExpungeMessages,
            title: "Corrupt".to_owned(),
            affected_count: 1,
            source: ApprovalSource::McpClient,
            payload_json: "{invalid-json".to_owned(),
            urgent_interactive: false,
            created_at: "2026-12-07T00:00:00Z".to_owned(),
            scheduled_window: Some("18:30".to_owned()),
        })
        .expect("enqueue corrupt");
    storage
        .enqueue_approval(&NewApprovalProposal {
            id: "prop-distill-corrupt".to_owned(),
            kind: ApprovalKind::HighRiskRuleChange,
            title: "Corrupt distill".to_owned(),
            affected_count: 1,
            source: ApprovalSource::McpClient,
            payload_json: "{bad-distill".to_owned(),
            urgent_interactive: false,
            created_at: "2026-12-07T00:00:00Z".to_owned(),
            scheduled_window: Some("18:30".to_owned()),
        })
        .expect("enqueue corrupt distill");
    storage
        .enqueue_approval(&NewApprovalProposal {
            id: "prop-unsub-unknown".to_owned(),
            kind: ApprovalKind::HighRiskUnsubscribe,
            title: "Unknown unsub".to_owned(),
            affected_count: 1,
            source: ApprovalSource::McpClient,
            payload_json: serde_json::json!({ "unexpected": true }).to_string(),
            urgent_interactive: false,
            created_at: "2026-12-07T00:00:00Z".to_owned(),
            scheduled_window: Some("18:30".to_owned()),
        })
        .expect("enqueue unknown unsub");
    storage
        .enqueue_approval(&NewApprovalProposal {
            id: "prop-bulk-missing-action".to_owned(),
            kind: ApprovalKind::BulkCrossCategoryDelete,
            title: "Bulk missing action".to_owned(),
            affected_count: 1,
            source: ApprovalSource::McpClient,
            payload_json: serde_json::json!({ "messageIds": ["m-1"] })
                .to_string(),
            urgent_interactive: false,
            created_at: "2026-12-07T00:00:00Z".to_owned(),
            scheduled_window: Some("18:30".to_owned()),
        })
        .expect("enqueue bulk missing action");
    storage
        .enqueue_approval(&NewApprovalProposal {
            id: "prop-bulk-trash".to_owned(),
            kind: ApprovalKind::BulkCrossCategoryDelete,
            title: "Bulk trash".to_owned(),
            affected_count: 1,
            source: ApprovalSource::McpClient,
            payload_json: serde_json::json!({
                "messageIds": ["m-1"],
                "action": "trash",
                "reason": "safe trash"
            })
            .to_string(),
            urgent_interactive: false,
            created_at: "2026-12-07T00:00:00Z".to_owned(),
            scheduled_window: Some("18:30".to_owned()),
        })
        .expect("enqueue bulk trash");

    let mut adapters = PlatformAdapters::headless_default();
    adapters.os_auth_verifier = std::sync::Arc::new(AllowOsAuth);
    let svc = TuulikService::new(
        storage,
        adapters,
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    );

    let corrupt_res = svc
        .resolve_approval_batch(&ResolveApprovalBatchRequest {
            decisions: vec![
                ApprovalDecisionDto {
                    proposal_id: "prop-corrupt".to_owned(),
                    approved: true,
                    reviewer_note: None,
                },
                ApprovalDecisionDto {
                    proposal_id: "prop-distill-corrupt".to_owned(),
                    approved: true,
                    reviewer_note: None,
                },
                ApprovalDecisionDto {
                    proposal_id: "prop-unsub-unknown".to_owned(),
                    approved: true,
                    reviewer_note: None,
                },
                ApprovalDecisionDto {
                    proposal_id: "prop-bulk-missing-action".to_owned(),
                    approved: true,
                    reviewer_note: None,
                },
            ],
        })
        .expect("resolve corrupt");
    for item in &corrupt_res.results {
        assert_eq!(item.status, BatchApprovalResultStatus::Failed);
    }
    assert_eq!(svc.list_pending_approvals().expect("p").len(), 5);

    let bulk_res = svc
        .resolve_approval_batch(&ResolveApprovalBatchRequest {
            decisions: vec![ApprovalDecisionDto {
                proposal_id: "prop-bulk-trash".to_owned(),
                approved: true,
                reviewer_note: None,
            }],
        })
        .expect("resolve bulk");
    assert_eq!(
        bulk_res.results[0].status,
        BatchApprovalResultStatus::Executed
    );
    assert_eq!(
        svc.get_message_detail("m-1").expect("d").folder_role,
        "trash"
    );
}

/// [TC-001] `ReadWrite` `tools/list` exposes `send_email` and single-account
/// calls enqueue `send_email` into `approval_queue` as L3.
#[test]
fn tc_001_send_email_exposed_and_single_account_queues_l3_approval() {
    let (_dir, _db_path, service) = seed_rich_service();
    let backend =
        ServiceMcpBackend::new(service.clone(), McpAccessMode::ReadWrite, true);
    let mut server = McpServer::new(backend);

    let list_req = r#"{"jsonrpc":"2.0","id":1,"method":"tools/list"}"#;
    let list_resp = send_lines(&mut server, &[list_req]);
    let tools = list_resp[0]["result"]["tools"]
        .as_array()
        .expect("tools array");
    let send_spec = tools
        .iter()
        .find(|t| t["name"] == "send_email")
        .expect("tools/list must include send_email");
    assert_eq!(send_spec["annotations"]["destructiveHint"], true);
    let props = &send_spec["inputSchema"]["properties"];
    for key in [
        "to",
        "subject",
        "bodyText",
        "bodyHtml",
        "cc",
        "bcc",
        "accountId",
        "reason",
        "urgentInteractive",
    ] {
        assert!(props.get(key).is_some(), "missing schema property `{key}`");
    }

    let resp = call_tool(
        &mut server,
        2,
        "send_email",
        json!({
            "to": ["bob@example.com"],
            "subject": "Quarterly Sync",
            "bodyText": "Let's meet tomorrow at 10am."
        }),
    );
    assert_eq!(resp["result"]["isError"], false, "unexpected error: {resp}");
    let sc = &resp["result"]["structuredContent"];
    assert_eq!(sc["queued"], true);
    assert_eq!(sc["kind"], "sendEmail");
    assert!(matches!(
        sc["status"].as_str(),
        Some("urgentReviewPrompted" | "queuedForReview")
    ));
    let proposal_id = sc["proposalId"].as_str().expect("proposalId");
    let pending = service.list_pending_approvals().expect("pending");
    assert!(
        pending.iter().any(|p| p.id == proposal_id),
        "approval_queue must contain queued send_email proposal"
    );
}

/// [TC-003] `--read-only` rejects `send_email` and invalid/ambiguous inputs
/// fail closed without inserting approval rows.
#[test]
fn tc_003_send_email_read_only_and_validation_guards() {
    let (_dir, db_path, service) = seed_rich_service();
    // Add a second account so omitting accountId is ambiguous.
    Storage::open(&db_path)
        .expect("open db")
        .insert_account(&NewAccount {
            id: "acc-2".to_owned(),
            email: "second@example.com".to_owned(),
            display_name: "Second".to_owned(),
            provider_id: "gmail".to_owned(),
            auth_mode: AuthMode::AppPassword,
            credential_ref: "cred-ref-2".to_owned(),
            imap_host: "imap.example.com".to_owned(),
            imap_port: 993,
            smtp_host: "smtp.example.com".to_owned(),
            smtp_port: 465,
            sync_status: SyncStatus::Idle,
            last_sync_at: None,
            created_at: 1_760_000_000,
        })
        .expect("insert second account");

    let ro_backend =
        ServiceMcpBackend::new(service.clone(), McpAccessMode::ReadOnly, true);
    let mut ro_server = McpServer::new(ro_backend);
    let ro_resp = call_tool(
        &mut ro_server,
        1,
        "send_email",
        json!({
            "accountId": "acc-1",
            "to": ["bob@example.com"],
            "subject": "Hi",
            "bodyText": "Body"
        }),
    );
    assert_eq!(ro_resp["result"]["isError"], true);
    assert_eq!(ro_resp["result"]["code"], "READ_ONLY_MODE");

    let rw_backend =
        ServiceMcpBackend::new(service.clone(), McpAccessMode::ReadWrite, true);
    let mut rw_server = McpServer::new(rw_backend);

    let cases = [
        // Missing accountId with 2 accounts
        json!({
            "to": ["bob@example.com"],
            "subject": "Hi",
            "bodyText": "Body"
        }),
        // Empty recipients
        json!({
            "accountId": "acc-1",
            "to": [],
            "subject": "Hi",
            "bodyText": "Body"
        }),
        // Malformed email
        json!({
            "accountId": "acc-1",
            "to": ["not-an-email"],
            "subject": "Hi",
            "bodyText": "Body"
        }),
        // Empty subject
        json!({
            "accountId": "acc-1",
            "to": ["bob@example.com"],
            "subject": "   ",
            "bodyText": "Body"
        }),
        // Empty bodyText and bodyHtml
        json!({
            "accountId": "acc-1",
            "to": ["bob@example.com"],
            "subject": "Hi",
            "bodyText": "  ",
            "bodyHtml": ""
        }),
    ];

    for (idx, args) in cases.into_iter().enumerate() {
        let resp =
            call_tool(&mut rw_server, (idx as u64) + 10, "send_email", args);
        assert_eq!(resp["result"]["isError"], true);
        assert_eq!(resp["result"]["code"], "INVALID_PARAMS");
    }

    assert!(
        service
            .list_pending_approvals()
            .expect("pending")
            .is_empty(),
        "invalid send_email requests must not enqueue approval rows"
    );
}

/// [TC-004] Header-injection (`\r`/`\n`) in `to`/`cc`/`bcc`/`subject` is
/// rejected at enqueue time with zero `approval_queue` rows created.
#[test]
fn tc_004_send_email_rejects_header_injection_crlf() {
    let (_dir, _db_path, service) = seed_rich_service();
    let backend =
        ServiceMcpBackend::new(service.clone(), McpAccessMode::ReadWrite, true);
    let mut server = McpServer::new(backend);

    let cases = [
        json!({
            "to": ["bob@example.com\r\nBcc: evil@example.com"],
            "subject": "Hi",
            "bodyText": "Body"
        }),
        json!({
            "to": ["bob@example.com"],
            "cc": ["cc@example.com\nInjected: 1"],
            "subject": "Hi",
            "bodyText": "Body"
        }),
        json!({
            "to": ["bob@example.com"],
            "bcc": ["bcc@example.com\rInjected: 1"],
            "subject": "Hi",
            "bodyText": "Body"
        }),
        json!({
            "to": ["bob@example.com"],
            "subject": "Hello\r\nBcc: evil@example.com",
            "bodyText": "Body"
        }),
    ];

    for (idx, args) in cases.into_iter().enumerate() {
        let resp = call_tool(&mut server, (idx as u64) + 1, "send_email", args);
        assert_eq!(resp["result"]["isError"], true);
        assert_eq!(resp["result"]["code"], "INVALID_PARAMS");
    }

    assert!(
        service
            .list_pending_approvals()
            .expect("pending")
            .is_empty(),
        "CRLF header injection payloads must not enter approval_queue"
    );
}
