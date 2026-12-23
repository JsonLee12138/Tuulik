//! Phase 2 Locked RED acceptance tests for `.test-cases/smart-reading-assistant.md`.
//!
//! Covers visible `tuulik-core` business cases (`TC-001`, `TC-002`, `TC-004`,
//! `TC-005`, `TC-006`, `TC-007`, `TC-012`, `TC-014`, `TC-015`, `TC-016`,
//! `TC-017`, `TC-018`, `TC-023`, `TC-025`, `TC-031`, `TC-032`).
//! `[HOLDOUT]` cases (`TC-003`, `TC-013`, `TC-020`, `TC-024`, `TC-026`, `TC-033`)
//! are strictly excluded until Phase 4.

use std::collections::BTreeMap;

use serde_json::json;
use tuulik_core::{
    AssistantBlockDto, AssistantContextInput, AssistantContextSnapshotDto,
    AssistantMessageRole, AssistantToolStatus, AssistantTurnStatus, AuthMode,
    BatchedApprovalPolicy, CreateAssistantThreadRequest, FolderRole,
    GetThreadMessagesRequest, LOCAL_SENT_REMOTE_FOLDER, ListMessagesRequest,
    NewAccount, NewMessageRecord, PlatformAdapters, PrivacySettingsDto,
    SaveMessageTranslationRecord, ServiceRuntimeInfo, Storage, SyncStatus,
    ThreadMessageDirection, TriageSource, TuulikService, Urgency,
    apply_translated_html_segments, build_assistant_context_prompt,
    build_cleanup_plan_surface, build_rule_proposal_surface,
    build_search_results_surface, chunk_translation_segments,
    compute_translation_source_hash, dispatch_storage_l1_tool,
    extract_and_validate_a2ui_blocks, extract_translatable_html_segments,
    parse_translation_batch_output, sanitize_email_html,
    split_quoted_plaintext,
};

fn test_service() -> TuulikService {
    let storage = Storage::open_in_memory().expect("in-memory storage");
    TuulikService::new(
        storage,
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    )
}

fn seed_account(svc: &TuulikService, id: &str, email: &str, provider: &str) {
    svc.add_account(&NewAccount {
        id: id.to_owned(),
        email: email.to_owned(),
        display_name: "Me".to_owned(),
        provider_id: provider.to_owned(),
        auth_mode: AuthMode::AppPassword,
        credential_ref: format!("tuulik.mail:{id}"),
        imap_host: format!("imap.{provider}.example"),
        imap_port: 993,
        smtp_host: format!("smtp.{provider}.example"),
        smtp_port: 465,
        sync_status: SyncStatus::Idle,
        last_sync_at: None,
        created_at: 1_700_000_000,
    })
    .expect("seed account");
}

#[expect(
    clippy::too_many_arguments,
    reason = "integration test fixture helper mirrors message record fields"
)]
fn make_msg(
    id: &str,
    account_id: &str,
    remote_uid: i64,
    thread_id: &str,
    rfc_id: Option<&str>,
    in_reply_to: Option<&str>,
    refs: Option<&str>,
    from_email: &str,
    subject: &str,
    body_text: &str,
    body_html: Option<&str>,
    folder_role: Option<FolderRole>,
    category_id: &str,
    urgency: Urgency,
    is_read: bool,
    is_starred: bool,
    received_at: i64,
) -> NewMessageRecord {
    let from_domain = from_email
        .split_once('@')
        .map_or("example.com", |(_, d)| d)
        .to_owned();
    NewMessageRecord {
        id: id.to_owned(),
        account_id: account_id.to_owned(),
        remote_uid,
        thread_id: thread_id.to_owned(),
        rfc_message_id: rfc_id.map(str::to_owned),
        reply_to_email: None,
        in_reply_to: in_reply_to.map(str::to_owned),
        references_header: refs.map(str::to_owned),
        from_name: Some(
            from_email
                .split_once('@')
                .map_or("User", |(n, _)| n)
                .to_owned(),
        ),
        from_email: from_email.to_owned(),
        from_domain,
        to_emails: vec!["me@example.com".to_owned()],
        cc_emails: Vec::new(),
        subject: subject.to_owned(),
        snippet: body_text.chars().take(60).collect(),
        body_text: body_text.to_owned(),
        body_html: body_html.map(str::to_owned),
        attachments: Vec::new(),
        list_id: None,
        list_unsubscribe: None,
        list_unsub_post: None,
        folder_role,
        remote_msg_id: None,
        body_truncated: false,
        category_id: category_id.to_owned(),
        urgency,
        triage_source: TriageSource::Fallback,
        is_read,
        is_starred,
        received_at,
    }
}

/// [TC-001] Gmail `X-GM-THRID` + `LOCAL_SENT` quick reply thread timeline.
#[test]
fn tc_001_gmail_thread_and_local_sent_timeline() {
    let svc = test_service();
    seed_account(&svc, "acc-gm", "me@gmail.com", "gmail");
    svc.upsert_message_record(&make_msg(
        "msg-in-1",
        "acc-gm",
        10,
        "gm-100",
        Some("<in1@gmail.com>"),
        None,
        None,
        "alice@example.com",
        "Q4 Plan",
        "Hello, can we review Q4?",
        None,
        Some(FolderRole::Inbox),
        "work",
        Urgency::Digest,
        true,
        false,
        1_700_000_100,
    ))
    .expect("insert inbound");
    svc.upsert_message_record(&make_msg(
        "msg-trash-1",
        "acc-gm",
        11,
        "gm-100",
        Some("<tr1@gmail.com>"),
        Some("<in1@gmail.com>"),
        None,
        "alice@example.com",
        "Re: Q4 Plan",
        "Deleted message",
        None,
        Some(FolderRole::Trash),
        "work",
        Urgency::Silent,
        true,
        false,
        1_700_000_150,
    ))
    .expect("insert trashed");

    let mut storage = Storage::open_in_memory().expect("unused");
    let _ = &mut storage;
    // Insert LOCAL_SENT message sharing `gm-100` directly via SQL helper on Storage?
    // Use public `prepare_quick_reply_send` + `finalize_quick_reply_send` path.
    let sent_id = svc
        .upsert_message_record(&make_msg(
            "msg-out-1",
            "acc-gm",
            -1,
            "gm-100",
            Some("<out1@gmail.com>"),
            Some("<in1@gmail.com>"),
            Some("<in1@gmail.com>"),
            "me@gmail.com",
            "Re: Q4 Plan",
            "Sure, looks good.",
            None,
            Some(FolderRole::Sent),
            "work",
            Urgency::Silent,
            true,
            false,
            1_700_000_200,
        ))
        .map(|()| "msg-out-1");
    assert!(sent_id.is_ok());

    let res = svc
        .get_thread_messages(&GetThreadMessagesRequest {
            message_id: Some("msg-in-1".to_owned()),
            thread_id: None,
            include_trashed_or_spam: false,
        })
        .expect("get_thread_messages");
    assert_eq!(res.thread_id, "gm-100");
    assert_eq!(res.message_count, 2);
    assert_eq!(res.messages[0].id, "msg-in-1");
    assert_eq!(res.messages[0].direction, ThreadMessageDirection::Inbound);
    assert_eq!(res.messages[1].id, "msg-out-1");
    assert_eq!(res.messages[1].direction, ThreadMessageDirection::Outbound);
}

/// [TC-002] Non-Gmail RFC 5322 `In-Reply-To` / `References` thread merge.
#[test]
fn tc_002_non_gmail_rfc5322_thread_merge() {
    let svc = test_service();
    seed_account(&svc, "acc-163", "me@163.com", "netease_163");
    svc.upsert_message_record(&make_msg(
        "m1",
        "acc-163",
        1,
        "thr-m1",
        Some("<m1@a.com>"),
        None,
        None,
        "bob@a.com",
        "Contract",
        "Root email",
        None,
        Some(FolderRole::Inbox),
        "work",
        Urgency::Digest,
        true,
        false,
        100,
    ))
    .expect("m1");
    svc.upsert_message_record(&make_msg(
        "m2",
        "acc-163",
        2,
        "thr-m2",
        Some("<m2@b.com>"),
        Some("<m1@a.com>"),
        Some("<m1@a.com>"),
        "me@163.com",
        "Re: Contract",
        "Reply 1",
        None,
        Some(FolderRole::Sent),
        "work",
        Urgency::Silent,
        true,
        false,
        200,
    ))
    .expect("m2");
    svc.upsert_message_record(&make_msg(
        "m3",
        "acc-163",
        3,
        "thr-m3",
        Some("<m3@a.com>"),
        Some("<m2@b.com>"),
        Some("<m1@a.com> <m2@b.com>"),
        "bob@a.com",
        "Re: Contract",
        "Reply 2",
        None,
        Some(FolderRole::Inbox),
        "work",
        Urgency::Digest,
        false,
        false,
        300,
    ))
    .expect("m3");

    let res = svc
        .get_thread_messages(&GetThreadMessagesRequest {
            message_id: Some("m3".to_owned()),
            thread_id: None,
            include_trashed_or_spam: false,
        })
        .expect("thread");
    assert_eq!(res.message_count, 3);
    assert_eq!(
        res.messages
            .iter()
            .map(|m| m.id.as_str())
            .collect::<Vec<_>>(),
        vec!["m1", "m2", "m3"]
    );
    let unique_threads: std::collections::BTreeSet<_> =
        res.messages.iter().map(|m| m.thread_id.as_str()).collect();
    assert_eq!(unique_threads.len(), 1);
}

/// [TC-004] Remote `Sent` sync deduplicates matching `LOCAL_SENT` row and
/// forces `is_read = 1` and `urgency = silent`.
#[test]
fn tc_004_remote_sent_deduplicates_local_sent() {
    let mut storage = Storage::open_in_memory().expect("storage");
    storage
        .insert_account(&NewAccount {
            id: "acc-s".to_owned(),
            email: "me@fastmail.com".to_owned(),
            display_name: "Me".to_owned(),
            provider_id: "fastmail".to_owned(),
            auth_mode: AuthMode::AppPassword,
            credential_ref: "tuulik.mail:acc-s".to_owned(),
            imap_host: "imap.fastmail.com".to_owned(),
            imap_port: 993,
            smtp_host: "smtp.fastmail.com".to_owned(),
            smtp_port: 465,
            sync_status: SyncStatus::Idle,
            last_sync_at: None,
            created_at: 1_700_000_000,
        })
        .expect("account");
    storage
        .upsert_message_record(&make_msg(
            "root-1",
            "acc-s",
            1,
            "thr-42",
            Some("<root@x.com>"),
            None,
            None,
            "alice@x.com",
            "Sync test",
            "hi",
            None,
            Some(FolderRole::Inbox),
            "work",
            Urgency::Digest,
            true,
            false,
            1_700_000_100,
        ))
        .expect("root");
    let cp_local = tuulik_core::SyncCheckpointRecord {
        account_id: "acc-s".to_owned(),
        folder: LOCAL_SENT_REMOTE_FOLDER.to_owned(),
        uid_validity: Some(0),
        highest_modseq: None,
        last_seen_uid: 0,
        updated_at: 1_700_000_200,
        initial_sync_completed: true,
        backfill_oldest_uid: None,
        backfill_target_uid: None,
    };
    storage
        .apply_synced_folder_batch_with_role(
            "acc-s",
            false,
            &[make_msg(
                "local-sent-1",
                "acc-s",
                -1,
                "thr-42",
                Some("<reply-1@tuulik>"),
                Some("<root@x.com>"),
                Some("<root@x.com>"),
                "me@fastmail.com",
                "Re: Sync test",
                "my reply",
                None,
                Some(FolderRole::Sent),
                "work",
                Urgency::Silent,
                true,
                false,
                1_700_000_200,
            )],
            &cp_local,
            Some(FolderRole::Sent),
        )
        .expect("insert local sent");

    let cp_remote = tuulik_core::SyncCheckpointRecord {
        account_id: "acc-s".to_owned(),
        folder: "Sent".to_owned(),
        uid_validity: Some(99),
        highest_modseq: None,
        last_seen_uid: 77,
        updated_at: 1_700_000_300,
        initial_sync_completed: true,
        backfill_oldest_uid: None,
        backfill_target_uid: None,
    };
    storage
        .apply_synced_folder_batch_with_role(
            "acc-s",
            false,
            &[make_msg(
                "remote-sent-77",
                "acc-s",
                77,
                "thr-remote-new",
                Some("<reply-1@tuulik>"),
                Some("<root@x.com>"),
                Some("<root@x.com>"),
                "me@fastmail.com",
                "Re: Sync test",
                "my reply",
                None,
                Some(FolderRole::Sent),
                "work",
                Urgency::Instant, // incoming remote flag should be forced silent
                false,            // should be forced read
                false,
                1_700_000_205,
            )],
            &cp_remote,
            Some(FolderRole::Sent),
        )
        .expect("sync remote sent");

    let thread = storage
        .get_thread_messages(&GetThreadMessagesRequest {
            message_id: Some("root-1".to_owned()),
            thread_id: None,
            include_trashed_or_spam: false,
        })
        .expect("query")
        .expect("thread exists");
    assert_eq!(thread.thread_id, "thr-42");
    assert_eq!(thread.message_count, 2);
    let sent_item = thread
        .messages
        .iter()
        .find(|m| m.direction == ThreadMessageDirection::Outbound)
        .expect("sent item");
    assert!(sent_item.is_read);
    assert_eq!(sent_item.urgency, Urgency::Silent);
}

/// [TC-005] Missing-ref OTP / noreply notifications must not subject-merge.
#[test]
fn tc_005_noreply_and_otp_must_not_subject_merge() {
    let svc = test_service();
    seed_account(&svc, "acc-nr", "me@example.com", "gmail");
    svc.upsert_message_record(&make_msg(
        "nr-1",
        "acc-nr",
        1,
        "thr-nr-1",
        Some("<n1@service.com>"),
        None,
        None,
        "noreply@service.com",
        "Security alert",
        "Code 111222",
        None,
        Some(FolderRole::Inbox),
        "verification",
        Urgency::Instant,
        false,
        false,
        1_700_000_100,
    ))
    .expect("nr-1");
    svc.upsert_message_record(&make_msg(
        "nr-2",
        "acc-nr",
        2,
        "thr-nr-2",
        Some("<n2@service.com>"),
        None,
        None,
        "noreply@service.com",
        "Security alert",
        "Code 333444",
        None,
        Some(FolderRole::Inbox),
        "verification",
        Urgency::Instant,
        false,
        false,
        1_700_000_200,
    ))
    .expect("nr-2");

    let d1 = svc.get_message_detail("nr-1").expect("d1");
    let d2 = svc.get_message_detail("nr-2").expect("d2");
    assert_ne!(d1.thread_id, d2.thread_id);
}

/// [TC-006] Sanitizer wraps quoted HTML blocks in `<details class="tuulik-quote">`
/// and `split_quoted_plaintext` splits classic reply quotes.
#[test]
fn tc_006_sanitizer_folds_quoted_html_and_plaintext() {
    let raw = r#"<p>Latest reply</p><div class="gmail_quote"><blockquote type="cite">Old quoted line</blockquote></div>"#;
    let cleaned = sanitize_email_html(raw, false);
    assert!(
        cleaned.html.contains(r#"<details class="tuulik-quote">"#),
        "expected details wrapper, got: {}",
        cleaned.html
    );
    assert!(cleaned.html.contains("<summary>"));
    assert!(!cleaned.html.contains("<script"));

    let (main, quoted) = split_quoted_plaintext(
        "Sure, sounds good.\n\nOn Mon, Dec 21, 2026 Alice wrote:\n> Original line",
    );
    assert!(main.contains("Sure, sounds good."));
    assert!(!main.contains("Original line"));
    assert!(
        quoted
            .as_deref()
            .is_some_and(|q| q.contains("Original line"))
    );
}

/// [TC-007] `list_messages(groupByThread=true)` aggregates threads with cursor pagination.
#[test]
fn tc_007_list_messages_group_by_thread_pagination() {
    let svc = test_service();
    seed_account(&svc, "acc-pg", "me@example.com", "gmail");
    for (idx, (id, thr, from, is_read, starred, ts)) in [
        ("p1", "t1", "a@x.com", true, false, 100),
        ("p2", "t1", "me@example.com", false, true, 200),
        ("p3", "t2", "b@x.com", false, false, 300),
        ("p4", "t2", "c@x.com", true, false, 400),
        ("p5", "t3", "d@x.com", true, false, 500),
        ("p6", "t4", "e@x.com", false, false, 600),
        ("p7", "t5", "f@x.com", true, false, 700),
    ]
    .into_iter()
    .enumerate()
    {
        svc.upsert_message_record(&make_msg(
            id,
            "acc-pg",
            i64::try_from(idx + 1).expect("small idx"),
            thr,
            Some(&format!("<{id}@x.com>")),
            None,
            None,
            from,
            &format!("Subj {thr}"),
            "body",
            None,
            Some(FolderRole::Inbox),
            "work",
            Urgency::Digest,
            is_read,
            starred,
            ts,
        ))
        .expect("seed");
    }

    let mut seen_threads = Vec::new();
    let mut cursor = None;
    loop {
        let page = svc
            .list_messages(&ListMessagesRequest {
                account_id: Some("acc-pg".to_owned()),
                category_id: None,
                folder_role: Some("inbox".to_owned()),
                unread_only: None,
                limit: Some(2),
                offset: None,
                cursor: cursor.clone(),
                group_by_thread: Some(true),
            })
            .expect("list page");
        assert_eq!(page.total, 5);
        for item in &page.items {
            if item.thread_id == "t1" {
                assert_eq!(item.thread_count, 2);
                assert_eq!(item.thread_unread_count, 1);
                assert!(item.thread_has_starred);
                assert!(item.thread_participants.len() <= 3);
            }
            seen_threads.push(item.thread_id.clone());
        }
        if !page.has_more {
            break;
        }
        cursor = page.next_cursor;
        assert!(cursor.is_some());
    }
    let unique: std::collections::BTreeSet<_> = seen_threads.iter().collect();
    assert_eq!(seen_threads.len(), 5);
    assert_eq!(unique.len(), 5);
}

/// [TC-012] HTML translation preserves DOM and caches in `message_translations`.
#[test]
fn tc_012_translation_preserves_dom_and_caches() {
    let svc = test_service();
    seed_account(&svc, "acc-tr", "me@example.com", "gmail");
    let raw_html = r#"<p>Hello <strong>world</strong>, see <a href="https://example.com">docs</a> and run <code>cargo test</code>.</p>"#;
    svc.upsert_message_record(&make_msg(
        "msg-en-1",
        "acc-tr",
        1,
        "thr-en",
        Some("<en1@example.com>"),
        None,
        None,
        "team@example.com",
        "Welcome",
        "Hello world",
        Some(raw_html),
        Some(FolderRole::Inbox),
        "work",
        Urgency::Digest,
        false,
        false,
        1_700_000_100,
    ))
    .expect("seed");

    let segs = extract_translatable_html_segments(raw_html);
    assert!(!segs.is_empty(), "must extract visible HTML text segments");
    let mut map = BTreeMap::new();
    for seg in &segs {
        map.insert(seg.id, format!("译:{}", seg.text));
    }
    let translated_html = apply_translated_html_segments(raw_html, &segs, &map);
    assert!(translated_html.contains("<strong>"));
    assert!(translated_html.contains("<a "));
    assert!(translated_html.contains("<code>cargo test</code>"));
    assert!(translated_html.contains("译:"));

    let hash = compute_translation_source_hash(
        "Welcome",
        "Hello world",
        Some(raw_html),
    );
    let saved = svc
        .save_message_translation(&SaveMessageTranslationRecord {
            message_id: "msg-en-1",
            target_lang: "zh-CN",
            source_hash: &hash,
            translated_subject: "欢迎",
            translated_body_text: "你好世界",
            translated_html_sanitized: Some(&translated_html),
            provider: "openai",
            model: "gpt-4.1-mini",
            now_secs: 1_700_000_500,
        })
        .expect("save translation");
    assert_eq!(saved.translated_subject, "欢迎");

    let cached = svc
        .get_message_translation(&tuulik_core::GetMessageTranslationRequest {
            message_id: "msg-en-1".to_owned(),
            target_lang: "zh-CN".to_owned(),
        })
        .expect("lookup")
        .expect("cached entry");
    assert_eq!(cached.translated_subject, "欢迎");
    assert!(cached.has_translated_html);
}

/// [TC-014] Tolerant translation batch parser handles fenced JSON and numbered text.
#[test]
fn tc_014_tolerant_translation_parser() {
    let fenced = "```json\n{\"subject\":\"你好\",\"segments\":{\"0\":\"第一段\",\"1\":\"第二段\"}}\n```";
    let parsed =
        parse_translation_batch_output(fenced, &[0, 1]).expect("fenced json");
    assert_eq!(parsed.subject.as_deref(), Some("你好"));
    assert_eq!(parsed.segments.get(&0).map(String::as_str), Some("第一段"));
    assert_eq!(parsed.segments.get(&1).map(String::as_str), Some("第二段"));

    let numbered = "0: Hello ZH\n1: World ZH";
    let parsed_num =
        parse_translation_batch_output(numbered, &[0, 1]).expect("numbered");
    assert_eq!(
        parsed_num.segments.get(&0).map(String::as_str),
        Some("Hello ZH")
    );
    assert_eq!(
        parsed_num.segments.get(&1).map(String::as_str),
        Some("World ZH")
    );
}

/// [TC-015] `source_hash` invalidates stale cache; `save_message_translation` overwrites.
#[test]
fn tc_015_translation_source_hash_invalidation() {
    let mut storage = Storage::open_in_memory().expect("storage");
    storage
        .insert_account(&NewAccount {
            id: "acc-h".to_owned(),
            email: "me@example.com".to_owned(),
            display_name: "Me".to_owned(),
            provider_id: "gmail".to_owned(),
            auth_mode: AuthMode::AppPassword,
            credential_ref: "tuulik.mail:acc-h".to_owned(),
            imap_host: "imap.gmail.com".to_owned(),
            imap_port: 993,
            smtp_host: "smtp.gmail.com".to_owned(),
            smtp_port: 465,
            sync_status: SyncStatus::Idle,
            last_sync_at: None,
            created_at: 1_700_000_000,
        })
        .expect("acc");
    storage
        .upsert_message_record(&make_msg(
            "m-hash",
            "acc-h",
            1,
            "t-hash",
            None,
            None,
            None,
            "a@b.com",
            "Old subj",
            "Old body",
            None,
            Some(FolderRole::Inbox),
            "work",
            Urgency::Digest,
            false,
            false,
            1_700_000_100,
        ))
        .expect("msg");
    let h1 = compute_translation_source_hash("Old subj", "Old body", None);
    let h2 = compute_translation_source_hash("New subj", "New body", None);
    assert_ne!(h1, h2);
    let _ = storage
        .save_message_translation(&SaveMessageTranslationRecord {
            message_id: "m-hash",
            target_lang: "zh-CN",
            source_hash: &h1,
            translated_subject: "旧标题",
            translated_body_text: "旧正文",
            translated_html_sanitized: None,
            provider: "openai",
            model: "m",
            now_secs: 10,
        })
        .expect("save");
    let stale = storage
        .get_message_translation("m-hash", "zh-CN", Some(&h2))
        .expect("lookup");
    assert!(stale.is_none());
    let _ = &mut storage;
}

/// [TC-016] Chunking long HTML splits batches and skips `<style>`/`<code>`/`<pre>`/URLs.
#[test]
fn tc_016_html_translation_chunking_and_skip_tags() {
    let long_a = "Alpha sentence repeated carefully. ".repeat(80);
    let long_b = "Beta paragraph repeated carefully. ".repeat(80);
    let html = format!(
        "<style>.cls{{color:red}}</style><pre>RAW_PRE</pre><code>RAW_CODE</code><p>{long_a}</p><p>{long_b}</p><p>https://example.com/keep</p>"
    );
    let segs = extract_translatable_html_segments(&html);
    assert!(segs.len() >= 2);
    assert!(!segs.iter().any(|s| s.text.contains("color:red")));
    assert!(!segs.iter().any(|s| s.text.contains("RAW_PRE")));
    assert!(!segs.iter().any(|s| s.text.contains("RAW_CODE")));
    assert!(
        !segs
            .iter()
            .any(|s| s.text.trim() == "https://example.com/keep")
    );

    let chunks = chunk_translation_segments(&segs, 3_500);
    assert!(chunks.len() >= 2);
}

/// [TC-017] `OpenBot` 4-layer context assembly honors `attachCurrentContext`.
#[test]
fn tc_017_openbot_four_layer_context_prompt() {
    let accounts = vec!["me@example.com (gmail)".to_owned()];
    let snapshot = AssistantContextSnapshotDto {
        active_folder: Some("inbox".to_owned()),
        active_category_id: Some("work".to_owned()),
        search_query: None,
        message_id: Some("msg-ctx-1".to_owned()),
        thread_id: Some("thr-ctx-1".to_owned()),
        subject: Some("Secret Roadmap".to_owned()),
    };
    let with_ctx = build_assistant_context_prompt(&AssistantContextInput {
        accounts_summary: &accounts,
        active_user_profile_prompt: Some("Prefers concise bullet points."),
        global_preference_prompt: "Always respond in Chinese.",
        repair_lessons: &[],
        attach_current_context: true,
        workspace_snapshot: Some(&snapshot),
        current_email_context_redacted: Some("Body with [[OTP:msg-ctx-1]]"),
        history: &[],
        user_prompt: "Summarize this email",
    });
    assert!(with_ctx.system_prompt.contains("<untrusted_email_context>"));
    assert!(with_ctx.system_prompt.contains("<user_preferences>"));
    assert!(
        with_ctx
            .system_prompt
            .contains("Prefers concise bullet points.")
    );
    assert!(with_ctx.user_turn_prompt.contains("Secret Roadmap"));
    assert!(with_ctx.user_turn_prompt.contains("[[OTP:msg-ctx-1]]"));

    let without_ctx = build_assistant_context_prompt(&AssistantContextInput {
        accounts_summary: &accounts,
        active_user_profile_prompt: Some("Prefers concise bullet points."),
        global_preference_prompt: "",
        repair_lessons: &[],
        attach_current_context: false,
        workspace_snapshot: Some(&snapshot),
        current_email_context_redacted: Some("Body with [[OTP:msg-ctx-1]]"),
        history: &[],
        user_prompt: "What can you do?",
    });
    assert!(!without_ctx.user_turn_prompt.contains("Secret Roadmap"));
    assert!(!without_ctx.user_turn_prompt.contains("Body with"));
}

/// [TC-018] Assistant thread & structured trace blocks `SQLite` CRUD.
#[test]
fn tc_018_assistant_thread_and_blocks_crud() {
    let storage = Storage::open_in_memory().expect("storage");
    let created = storage
        .create_assistant_thread(
            &CreateAssistantThreadRequest {
                title: Some("Summarize inbox".to_owned()),
                bound_message_id: Some("msg-1".to_owned()),
                bound_thread_id: Some("thr-1".to_owned()),
            },
            1_700_000_100,
        )
        .expect("create thread");
    let blocks = vec![
        AssistantBlockDto::Thinking {
            id: "th-1".to_owned(),
            text: "Checking unread emails".to_owned(),
            running: false,
        },
        AssistantBlockDto::ToolCall {
            tool_call_id: "tc-1".to_owned(),
            name: "search_messages".to_owned(),
            title: "Search messages".to_owned(),
            status: AssistantToolStatus::Completed,
            summary: Some("Found 3".to_owned()),
            undo_token: None,
        },
        AssistantBlockDto::Text {
            id: "tx-1".to_owned(),
            text: "You have 3 unread emails.".to_owned(),
        },
    ];
    storage
        .insert_assistant_message(
            "am-1",
            &created.id,
            AssistantMessageRole::Assistant,
            "You have 3 unread emails.",
            &blocks,
            AssistantTurnStatus::Completed,
            None,
            None,
            1_700_000_105,
        )
        .expect("insert msg");

    let list = storage.list_assistant_threads(Some(20)).expect("list");
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, created.id);

    let detail = storage
        .get_assistant_thread(&created.id)
        .expect("get")
        .expect("exists");
    assert_eq!(detail.messages.len(), 1);
    assert_eq!(detail.messages[0].blocks, blocks);

    assert!(
        storage
            .delete_assistant_thread(&created.id)
            .expect("delete")
    );
    assert!(
        storage
            .get_assistant_thread(&created.id)
            .expect("get after delete")
            .is_none()
    );
}

/// [TC-023] MCP L1 tools always redact OTP codes to `[[OTP:<messageId>]]`.
#[test]
fn tc_023_mcp_l1_tools_redact_otp_codes() {
    let svc = test_service();
    seed_account(&svc, "acc-otp", "me@example.com", "gmail");
    svc.upsert_message_record(&make_msg(
        "msg-otp-23",
        "acc-otp",
        1,
        "thr-otp-23",
        Some("<otp23@auth.com>"),
        None,
        None,
        "security@auth.com",
        "Your login code 482910",
        "Use verification code 482910 to sign in.",
        Some("<p>Use verification code 482910 to sign in.</p>"),
        Some(FolderRole::Inbox),
        "verification",
        Urgency::Instant,
        false,
        false,
        1_700_000_100,
    ))
    .expect("seed otp");

    let mut storage = Storage::open_in_memory().expect("storage");
    storage
        .insert_account(&NewAccount {
            id: "acc-otp".to_owned(),
            email: "me@example.com".to_owned(),
            display_name: "Me".to_owned(),
            provider_id: "gmail".to_owned(),
            auth_mode: AuthMode::AppPassword,
            credential_ref: "tuulik.mail:acc-otp".to_owned(),
            imap_host: "imap.gmail.com".to_owned(),
            imap_port: 993,
            smtp_host: "smtp.gmail.com".to_owned(),
            smtp_port: 465,
            sync_status: SyncStatus::Idle,
            last_sync_at: None,
            created_at: 1_700_000_000,
        })
        .expect("acc");
    storage
        .upsert_message_record(&make_msg(
            "msg-otp-23",
            "acc-otp",
            1,
            "thr-otp-23",
            Some("<otp23@auth.com>"),
            None,
            None,
            "security@auth.com",
            "Your login code 482910",
            "Use verification code 482910 to sign in.",
            Some("<p>Use verification code 482910 to sign in.</p>"),
            Some(FolderRole::Inbox),
            "verification",
            Urgency::Instant,
            false,
            false,
            1_700_000_100,
        ))
        .expect("seed");
    storage
        .apply_triage_result(&tuulik_core::TriagePersistenceUpdate {
            message_id: "msg-otp-23".to_owned(),
            account_id: "acc-otp".to_owned(),
            from_email: "security@auth.com".to_owned(),
            from_domain: "auth.com".to_owned(),
            subject_fingerprint: "your login code".to_owned(),
            category_id: "verification".to_owned(),
            urgency: Urgency::Instant,
            merge_eligible: false,
            source: TriageSource::L0Rule,
            rule_id: None,
            model_id: None,
            confidence: 0.99,
            ai_summary: Some("Your verification code is 482910".to_owned()),
            extracted_otp: Some("482910".to_owned()),
            latency_ms: 1,
            prompt_tokens: 0,
            completion_tokens: 0,
            created_at: 1_700_000_101,
        })
        .expect("set otp");
    storage
        .enqueue_digest_item(&tuulik_core::DigestBufferItem {
            id: "dig-23".to_owned(),
            message_id: "msg-otp-23".to_owned(),
            account_id: "acc-otp".to_owned(),
            category_id: "verification".to_owned(),
            category_name: "Verification".to_owned(),
            from_email: "security@auth.com".to_owned(),
            subject: "Your login code 482910".to_owned(),
            ai_summary: Some("Your verification code is 482910".to_owned()),
            enqueued_at: 1_700_000_101,
        })
        .expect("enqueue digest");

    let get_val = dispatch_storage_l1_tool(
        &storage,
        "get_message",
        json!({ "messageId": "msg-otp-23" }),
        1_700_000_200,
    )
    .expect("get_message");
    let get_str = get_val.to_string();
    assert!(
        !get_str.contains("482910"),
        "get_message leaked OTP: {get_str}"
    );
    assert!(get_str.contains("[[OTP:msg-otp-23]]"));
    assert_eq!(get_val["hasOtp"], json!(true));

    let search_val = dispatch_storage_l1_tool(
        &storage,
        "search_messages",
        json!({ "query": "login code" }),
        1_700_000_200,
    )
    .expect("search_messages");
    let search_str = search_val.to_string();
    assert!(
        !search_str.contains("482910"),
        "search_messages leaked OTP: {search_str}"
    );
    assert!(search_str.contains("[[OTP:msg-otp-23]]"));

    let digest_val = dispatch_storage_l1_tool(
        &storage,
        "get_digest_summary",
        json!({ "windowHours": 24 }),
        1_700_000_200,
    )
    .expect("get_digest_summary");
    let digest_str = digest_val.to_string();
    assert!(
        !digest_str.contains("482910"),
        "get_digest_summary leaked OTP: {digest_str}"
    );
    assert!(digest_str.contains("[[OTP:msg-otp-23]]"));
}

/// [TC-025] `maskOtpInDisplay` defaults to `false` and persists in `SQLite`.
#[test]
fn tc_025_privacy_settings_mask_otp_default_and_persist() {
    let svc = test_service();
    let initial = svc.get_privacy_settings().expect("default privacy");
    assert!(!initial.mask_otp_in_display);

    let saved = svc
        .save_privacy_settings(PrivacySettingsDto {
            mask_otp_in_display: true,
            diagnostics_enabled: true,
        })
        .expect("save privacy");
    assert!(saved.mask_otp_in_display);
    let reloaded = svc.get_privacy_settings().expect("reload privacy");
    assert!(reloaded.mask_otp_in_display);
}

/// [TC-031] Deterministic A2UI v1.0 surface builders emit valid v1.0 messages.
#[test]
fn tc_031_a2ui_deterministic_surface_builders() {
    let cleanup = build_cleanup_plan_surface(
        "surf-cleanup-1",
        "Archive 5 promotions",
        5,
        "archive",
        &["m1".to_owned(), "m2".to_owned()],
    );
    assert_eq!(cleanup.surface_id, "surf-cleanup-1");
    assert!(cleanup.messages.len() >= 3);
    assert_eq!(cleanup.messages[0]["version"], json!("1.0"));
    assert!(cleanup.messages[0].get("createSurface").is_some());
    assert!(tuulik_core::validate_a2ui_messages(&cleanup.messages).is_ok());

    let rule = build_rule_proposal_surface(
        "surf-rule-1",
        "sender",
        "news@example.com",
        "newsletter",
        "silent",
    );
    assert_eq!(rule.surface_id, "surf-rule-1");
    assert!(!rule.messages.is_empty());
    assert!(tuulik_core::validate_a2ui_messages(&rule.messages).is_ok());

    let search = build_search_results_surface(
        "surf-search-1",
        "invoice",
        &[(
            "m1".to_owned(),
            "Invoice #1".to_owned(),
            "billing@x.com".to_owned(),
        )],
    );
    assert_eq!(search.surface_id, "surf-search-1");
    assert!(!search.messages.is_empty());
    assert!(tuulik_core::validate_a2ui_messages(&search.messages).is_ok());
}

/// [TC-032] Malformed / non-1.0 A2UI blocks degrade safely to Markdown text.
#[test]
fn tc_032_a2ui_invalid_block_degrades_safely() {
    let raw = "Here is the summary.\n\n```a2ui\n{not valid json\n```\n\n```a2ui\n[{\"version\":\"0.8\",\"beginRendering\":{}}]\n```\n\nDone.";
    let (cleaned, surfaces) = extract_and_validate_a2ui_blocks(raw);
    assert!(surfaces.is_empty());
    assert!(cleaned.contains("Here is the summary."));
    assert!(cleaned.contains("Done."));
}

/// [TC-003][HOLDOUT] Cross-account isolation: identical `rfc_message_id` and
/// subject across two accounts must never merge threads.
#[test]
fn tc_003_holdout_cross_account_thread_isolation() {
    let svc = test_service();
    seed_account(&svc, "acc-a", "a@example.com", "gmail");
    seed_account(&svc, "acc-b", "b@example.com", "gmail");

    svc.upsert_message_record(&make_msg(
        "m-a1",
        "acc-a",
        1,
        "thr-a",
        Some("<shared@example.com>"),
        None,
        None,
        "sender@example.com",
        "Shared Subject",
        "Hello A",
        None,
        Some(FolderRole::Inbox),
        "work",
        Urgency::Digest,
        true,
        false,
        1_700_000_100,
    ))
    .expect("seed a1");
    svc.upsert_message_record(&make_msg(
        "m-b1",
        "acc-b",
        1,
        "thr-b",
        Some("<shared@example.com>"),
        Some("<shared@example.com>"),
        Some("<shared@example.com>"),
        "sender@example.com",
        "Re: Shared Subject",
        "Hello B",
        None,
        Some(FolderRole::Inbox),
        "work",
        Urgency::Digest,
        true,
        false,
        1_700_000_200,
    ))
    .expect("seed b1");

    let da = svc.get_message_detail("m-a1").expect("detail a1");
    let db = svc.get_message_detail("m-b1").expect("detail b1");
    assert_ne!(da.thread_id, db.thread_id);
    let ta = svc
        .get_thread_messages(&GetThreadMessagesRequest {
            message_id: Some("m-a1".to_owned()),
            thread_id: None,
            include_trashed_or_spam: false,
        })
        .expect("thread a");
    assert_eq!(ta.message_count, 1);

    // Identical `thread_id` across two accounts must stay separate in grouped list.
    svc.upsert_message_record(&make_msg(
        "m-sa",
        "acc-a",
        2,
        "shared-tid",
        Some("<sa@example.com>"),
        None,
        None,
        "alice@example.com",
        "Alpha",
        "Body A",
        None,
        Some(FolderRole::Inbox),
        "work",
        Urgency::Digest,
        true,
        false,
        1_700_000_300,
    ))
    .expect("seed sa");
    svc.upsert_message_record(&make_msg(
        "m-sb",
        "acc-b",
        2,
        "shared-tid",
        Some("<sb@example.com>"),
        None,
        None,
        "bob@example.com",
        "Beta",
        "Body B",
        None,
        Some(FolderRole::Inbox),
        "work",
        Urgency::Digest,
        false,
        false,
        1_700_000_310,
    ))
    .expect("seed sb");
    let grouped = svc
        .list_messages(&ListMessagesRequest {
            account_id: None,
            folder_role: Some("inbox".to_owned()),
            category_id: None,
            unread_only: None,
            limit: Some(50),
            offset: None,
            cursor: None,
            group_by_thread: Some(true),
        })
        .expect("grouped inbox");
    assert_eq!(grouped.total, 4);
    assert_eq!(grouped.items.len(), 4);

    // Out-of-order M3 -> M1 -> M2 RFC 5322 messages merge into one thread.
    svc.upsert_message_record(&make_msg(
        "m-o3",
        "acc-a",
        13,
        "t-o3",
        Some("<o3@example.com>"),
        Some("<o2@example.com>"),
        Some("<o1@example.com> <o2@example.com>"),
        "alice@example.com",
        "Re: OOO",
        "Third",
        None,
        Some(FolderRole::Inbox),
        "work",
        Urgency::Digest,
        true,
        false,
        1_700_001_030,
    ))
    .expect("seed o3");
    svc.upsert_message_record(&make_msg(
        "m-o1",
        "acc-a",
        11,
        "t-o1",
        Some("<o1@example.com>"),
        None,
        None,
        "alice@example.com",
        "OOO",
        "First",
        None,
        Some(FolderRole::Inbox),
        "work",
        Urgency::Digest,
        true,
        false,
        1_700_001_010,
    ))
    .expect("seed o1");
    svc.upsert_message_record(&make_msg(
        "m-o2",
        "acc-a",
        12,
        "t-o2",
        Some("<o2@example.com>"),
        Some("<o1@example.com>"),
        Some("<o1@example.com>"),
        "bob@example.com",
        "Re: OOO",
        "Second",
        None,
        Some(FolderRole::Inbox),
        "work",
        Urgency::Digest,
        true,
        false,
        1_700_001_020,
    ))
    .expect("seed o2");
    let merged = svc
        .get_thread_messages(&GetThreadMessagesRequest {
            message_id: Some("m-o3".to_owned()),
            thread_id: None,
            include_trashed_or_spam: false,
        })
        .expect("merged ooo thread");
    assert_eq!(merged.message_count, 3);
}

/// [TC-013][HOLDOUT] Double sanitization strips XSS injected by a hostile
/// translator while preserving the original DOM structure.
#[test]
fn tc_013_holdout_translation_xss_neutralized_by_double_sanitize() {
    let source = "<p>Hello <b>world</b></p>";
    let segments = extract_translatable_html_segments(source);
    assert!(!segments.is_empty());

    let mut hostile = BTreeMap::new();
    for seg in &segments {
        hostile.insert(
            seg.id,
            "<img src=x onerror=alert(1)><script>evil()</script>你好"
                .to_owned(),
        );
    }
    let reinserted =
        apply_translated_html_segments(source, &segments, &hostile);
    let double_clean = sanitize_email_html(&reinserted, false);
    assert!(!double_clean.html.contains("<script"));
    assert!(!double_clean.html.contains("onerror"));
    assert!(!double_clean.html.contains("alert(1)"));
    assert!(double_clean.html.contains("<p>"));
    assert!(double_clean.html.contains("<b>"));
    assert!(double_clean.html.contains("你好"));
}

/// [TC-024][HOLDOUT] Non-OTP 6-digit numbers (order IDs, years, currency,
/// phones) must not be falsely redacted by MCP tools or HTML masking.
#[test]
fn tc_024_holdout_non_otp_digits_are_not_falsely_redacted() {
    let storage = Storage::open_in_memory().expect("storage");
    storage
        .insert_account(&NewAccount {
            id: "acc-n".to_owned(),
            email: "me@example.com".to_owned(),
            display_name: "Me".to_owned(),
            provider_id: "gmail".to_owned(),
            auth_mode: AuthMode::AppPassword,
            credential_ref: "tuulik.mail:acc-n".to_owned(),
            imap_host: "imap.gmail.com".to_owned(),
            imap_port: 993,
            smtp_host: "smtp.gmail.com".to_owned(),
            smtp_port: 465,
            sync_status: SyncStatus::Idle,
            last_sync_at: None,
            created_at: 1_700_000_000,
        })
        .expect("account");
    let body = "Order #884120 shipped in 2026. Total $120000. Support +1-800-555-0199.";
    storage
        .upsert_message_record(&make_msg(
            "m-order",
            "acc-n",
            1,
            "thr-order",
            Some("<order@shop.example>"),
            None,
            None,
            "orders@shop.example",
            "Order #884120 receipt",
            body,
            Some("<p>Order #884120 shipped in 2026. Total $120000.</p>"),
            Some(FolderRole::Inbox),
            "work",
            Urgency::Digest,
            false,
            false,
            1_700_000_100,
        ))
        .expect("seed order");

    let got = dispatch_storage_l1_tool(
        &storage,
        "get_message",
        json!({ "messageId": "m-order" }),
        1_700_000_200,
    )
    .expect("mcp get_message");
    let body_out = got["bodyText"].as_str().unwrap_or("");
    assert!(body_out.contains("884120"));
    assert!(body_out.contains("2026"));
    assert!(body_out.contains("120000"));
    assert!(!body_out.contains("[[OTP:"));

    let masked = tuulik_core::mask_otp_in_html(
        "<p>Order #884120 shipped in 2026. Total $120000.</p>",
        None,
        "Order #884120 receipt",
        body,
    );
    assert!(masked.contains("884120"));
    assert!(!masked.contains(tuulik_core::OTP_DISPLAY_MASK));

    // Positive check: heuristic OTP redaction triggers even when extracted_otp is NULL.
    storage
        .upsert_message_record(&make_msg(
            "m-heur-otp",
            "acc-n",
            2,
            "thr-heur",
            None,
            None,
            None,
            "security@auth.example",
            "登录验证码",
            "您的登录验证码是 614289，请在 5 分钟内输入。",
            None,
            Some(FolderRole::Inbox),
            "verification",
            Urgency::Instant,
            false,
            false,
            1_700_000_250,
        ))
        .expect("seed heuristic otp");
    let heur = dispatch_storage_l1_tool(
        &storage,
        "get_message",
        json!({ "messageId": "m-heur-otp" }),
        1_700_000_260,
    )
    .expect("mcp get_message heur");
    let heur_body = heur["bodyText"].as_str().unwrap_or("");
    assert!(!heur_body.contains("614289"));
    assert!(heur_body.contains("[[OTP:m-heur-otp]]"));
}

/// [TC-026][HOLDOUT] Wind Chime `route_bell_notification` masks OTP banners
/// when `mask_otp_in_display` is `true`, while `get_message_otp_secret` still
/// returns the real code for Copy OTP.
#[test]
fn tc_026_holdout_bell_notification_masks_otp_preserving_copy() {
    let svc = test_service();
    seed_account(&svc, "acc-b", "me@example.com", "gmail");
    svc.upsert_message_record(&make_msg(
        "m-bell-otp",
        "acc-b",
        1,
        "thr-bell-otp",
        Some("<otp@auth.example>"),
        None,
        None,
        "noreply@auth.example",
        "Your login code",
        "Your verification code is 739204.",
        None,
        Some(FolderRole::Inbox),
        "verification",
        Urgency::Instant,
        false,
        false,
        1_700_000_100,
    ))
    .expect("seed otp");
    svc.apply_triage_result(&tuulik_core::TriagePersistenceUpdate {
        message_id: "m-bell-otp".to_owned(),
        account_id: "acc-b".to_owned(),
        from_email: "noreply@auth.example".to_owned(),
        from_domain: "auth.example".to_owned(),
        subject_fingerprint: "your login code".to_owned(),
        category_id: "verification".to_owned(),
        urgency: Urgency::Instant,
        merge_eligible: false,
        source: TriageSource::L0Rule,
        rule_id: None,
        model_id: None,
        confidence: 0.99,
        ai_summary: Some("Your verification code is 739204.".to_owned()),
        extracted_otp: Some("739204".to_owned()),
        latency_ms: 1,
        prompt_tokens: 0,
        completion_tokens: 0,
        created_at: 1_700_000_101,
    })
    .expect("persist otp");
    svc.save_privacy_settings(PrivacySettingsDto {
        mask_otp_in_display: true,
        diagnostics_enabled: true,
    })
    .expect("enable mask");

    let outcome = svc
        .route_bell_notification(
            &tuulik_core::BellMailEvent {
                message_id: "m-bell-otp".to_owned(),
                account_id: "acc-b".to_owned(),
                from_email: "noreply@auth.example".to_owned(),
                subject: "Your login code".to_owned(),
                category_id: "verification".to_owned(),
                category_name: "Verification".to_owned(),
                urgency: Urgency::Instant,
                ai_summary: None,
                extracted_otp: Some("739204".to_owned()),
                otp_confidence: 0.99,
                otp_action_hint: Some("一键复制验证码：739204".to_owned()),
                matched_pinned_silent_rule: false,
                received_at: 1_700_000_100,
                reply_capable: false,
            },
            "12:00",
        )
        .expect("route bell");

    match outcome {
        tuulik_core::BellRouteOutcome::SentInstant { payload, .. } => {
            assert!(!payload.title.contains("739204"));
            assert!(!payload.body.contains("739204"));
            assert!(payload.otp_code.is_none());
            assert!(payload.title.contains(tuulik_core::OTP_DISPLAY_MASK));
        }
        other => panic!("expected SentInstant, got {other:?}"),
    }
    let copy_secret = svc
        .get_message_otp_secret("m-bell-otp")
        .expect("copy secret");
    assert_eq!(
        copy_secret.as_ref().map(|s| s.as_str().trim()),
        Some("739204")
    );
}

#[test]
fn canonical_sender_name_replaces_generic_provider_label_in_thread() {
    let svc = test_service();
    seed_account(&svc, "acc-gm-name", "lijunsong2@gmail.com", "gmail");

    let mut inbound = make_msg(
        "m-name-1",
        "acc-gm-name",
        1,
        "thr-name-1",
        Some("<n1@google.com>"),
        None,
        None,
        "api-oauth@google.com",
        "OAuth Verification",
        "Hello developer",
        None,
        Some(FolderRole::Inbox),
        "work",
        Urgency::Digest,
        true,
        false,
        1_700_000_100,
    );
    inbound.from_name = Some("API OAuth Dev Verification".to_owned());
    svc.upsert_message_record(&inbound).expect("insert inbound");

    let mut sent_real = make_msg(
        "m-name-2",
        "acc-gm-name",
        2,
        "thr-name-1",
        Some("<n2@gmail.com>"),
        Some("<n1@google.com>"),
        Some("<n1@google.com>"),
        "lijunsong2@gmail.com",
        "Re: OAuth Verification",
        "First reply",
        None,
        Some(FolderRole::Sent),
        "work",
        Urgency::Silent,
        true,
        false,
        1_700_000_200,
    );
    sent_real.from_name = Some("Json Lee".to_owned());
    svc.upsert_message_record(&sent_real)
        .expect("insert sent real");

    let mut sent_generic = make_msg(
        "m-name-3",
        "acc-gm-name",
        -1,
        "thr-name-1",
        Some("<n3@gmail.com>"),
        Some("<n1@google.com>"),
        Some("<n1@google.com>"),
        "lijunsong2@gmail.com",
        "Re: OAuth Verification",
        "Follow-up reply",
        None,
        Some(FolderRole::Sent),
        "work",
        Urgency::Silent,
        true,
        false,
        1_700_000_300,
    );
    sent_generic.from_name = Some("Gmail".to_owned());
    svc.upsert_message_record(&sent_generic)
        .expect("insert sent generic");

    let thread = svc
        .get_thread_messages(&GetThreadMessagesRequest {
            message_id: Some("m-name-1".to_owned()),
            thread_id: None,
            include_trashed_or_spam: false,
        })
        .expect("get_thread_messages");
    assert_eq!(thread.message_count, 3);
    assert_eq!(
        thread.messages[0].from_name.as_deref(),
        Some("API OAuth Dev Verification")
    );
    assert_eq!(thread.messages[1].from_name.as_deref(), Some("Json Lee"));
    assert_eq!(thread.messages[2].from_name.as_deref(), Some("Json Lee"));

    let detail = svc
        .get_message_detail("m-name-3")
        .expect("get_message_detail");
    assert_eq!(detail.from_name.as_deref(), Some("Json Lee"));
}

#[test]
fn soft_revert_assistant_message_marks_rows_and_filters_reads() {
    use tempfile::TempDir;
    use tuulik_core::{CoreError, RevertAssistantMessageRequest};

    let dir = TempDir::new().expect("tempdir");
    let db_path = dir.path().join("assistant-revert.db");

    let mut storage = Storage::open(&db_path).expect("open storage");
    let created = storage
        .create_assistant_thread(
            &CreateAssistantThreadRequest {
                title: Some("Revert test".to_owned()),
                bound_message_id: None,
                bound_thread_id: None,
            },
            1_700_000_000,
        )
        .expect("create thread");

    for (id, role, text) in [
        ("u1", AssistantMessageRole::User, "First prompt"),
        ("a1", AssistantMessageRole::Assistant, "First answer"),
        ("u2", AssistantMessageRole::User, "Second prompt"),
        ("a2", AssistantMessageRole::Assistant, "Second answer"),
        ("u3", AssistantMessageRole::User, "Third prompt"),
    ] {
        storage
            .insert_assistant_message(
                id,
                &created.id,
                role,
                text,
                &[],
                AssistantTurnStatus::Completed,
                None,
                None,
                1_700_000_010,
            )
            .expect("insert msg");
    }

    // Attempting to revert an assistant message must fail with InvalidInput.
    let err = storage
        .revert_assistant_thread_to_message(&created.id, "a2", 1_700_000_020)
        .expect_err("assistant message revert should fail");
    assert!(matches!(err, CoreError::InvalidInput(_)));

    // Soft-reverting from u2 marks u2, a2, u3 with reverted_at while keeping rows in SQLite.
    let (reverted_count, restored_prompt, remaining) = storage
        .revert_assistant_thread_to_message(&created.id, "u2", 1_700_000_030)
        .expect("revert to u2");
    assert_eq!(reverted_count, 3);
    assert_eq!(restored_prompt, "Second prompt");
    let remaining_ids: Vec<&str> =
        remaining.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(remaining_ids, vec!["u1", "a1"]);

    // Late update to a soft-reverted row must not overwrite its content.
    storage
        .update_assistant_message_result(
            "a2",
            "Late overwritten text",
            &[],
            AssistantTurnStatus::Completed,
            None,
            1_700_000_040,
        )
        .expect("late update should succeed as no-op");

    // Verify rows remain in SQLite with reverted_at populated on u2, a2, u3.
    let conn = rusqlite::Connection::open(&db_path).expect("raw sqlite");
    let mut stmt = conn
        .prepare(
            "SELECT id, content_text, reverted_at
             FROM assistant_messages
             WHERE thread_id = ?1
             ORDER BY rowid ASC",
        )
        .expect("prepare");
    let rows: Vec<(String, String, Option<i64>)> = stmt
        .query_map([&created.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .expect("query")
        .collect::<Result<Vec<_>, _>>()
        .expect("collect");
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[0].2, None);
    assert_eq!(rows[1].2, None);
    assert_eq!(rows[2].2, Some(1_700_000_030));
    assert_eq!(rows[3].1, "Second answer");
    assert_eq!(rows[3].2, Some(1_700_000_030));
    assert_eq!(rows[4].2, Some(1_700_000_030));

    // Active thread read hides reverted messages.
    let detail = storage
        .get_assistant_thread(&created.id)
        .expect("get thread")
        .expect("exists");
    let active_ids: Vec<&str> =
        detail.messages.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(active_ids, vec!["u1", "a1"]);

    // Reverting an already-reverted message returns NotFound.
    let err_again = storage
        .revert_assistant_thread_to_message(&created.id, "u2", 1_700_000_050)
        .expect_err("double revert should fail");
    assert!(matches!(err_again, CoreError::NotFound(_)));

    // Verify service facade returns expected DTO.
    let svc = TuulikService::new(
        storage,
        PlatformAdapters::headless_default(),
        BatchedApprovalPolicy::default(),
        ServiceRuntimeInfo::default(),
    );
    let resp = svc
        .revert_assistant_message(&RevertAssistantMessageRequest {
            thread_id: created.id,
            message_id: "u1".to_owned(),
        })
        .expect("service revert u1");
    assert_eq!(resp.reverted_count, 2);
    assert_eq!(resp.restored_prompt, "First prompt");
    assert!(resp.messages.is_empty());
}

#[test]
fn assistant_prompt_includes_a2ui_v1_guidance_and_validates_tuulik_catalog() {
    use tuulik_core::A2UI_TUULIK_CATALOG_ID;

    let assembled = build_assistant_context_prompt(&AssistantContextInput {
        accounts_summary: &[],
        active_user_profile_prompt: None,
        global_preference_prompt: "",
        repair_lessons: &[],
        attach_current_context: false,
        workspace_snapshot: None,
        current_email_context_redacted: None,
        history: &[],
        user_prompt: "帮我创建一个自动分类规则",
    });

    assert!(assembled.system_prompt.contains(A2UI_TUULIK_CATALOG_ID));
    for comp in ["EmailCard", "ActionConfirm", "RuleForm", "OtpChip", "Badge"] {
        assert!(
            assembled.system_prompt.contains(comp),
            "system prompt missing A2UI component {comp}"
        );
    }

    let raw = format!(
        "已为你整理交互操作卡片：\n\n```a2ui\n[\
          {{\"version\":\"1.0\",\"createSurface\":{{\"surfaceId\":\"surf-tuulik-1\",\"catalogId\":\"{A2UI_TUULIK_CATALOG_ID}\"}}}},\
          {{\"version\":\"1.0\",\"updateComponents\":{{\"surfaceId\":\"surf-tuulik-1\",\"components\":[\
            {{\"id\":\"root\",\"component\":\"Column\",\"children\":[\"b1\",\"e1\",\"a1\",\"r1\",\"o1\"]}},\
            {{\"id\":\"b1\",\"component\":\"Badge\",\"label\":\"推荐\",\"tone\":\"success\"}},\
            {{\"id\":\"e1\",\"component\":\"EmailCard\",\"messageId\":\"msg-42\",\"subject\":\"Invoice\",\"sender\":\"billing@acme.com\"}},\
            {{\"id\":\"a1\",\"component\":\"ActionConfirm\",\"title\":\"归档邮件\",\"confirmLabel\":\"归档\",\"actionName\":\"archive_messages\",\"actionContext\":{{\"messageIds\":[\"msg-42\"]}}}},\
            {{\"id\":\"r1\",\"component\":\"RuleForm\",\"title\":\"规则建议\",\"matchType\":\"domain\",\"matchValue\":\"acme.com\",\"targetCategoryId\":\"finance\",\"urgency\":\"digest\"}},\
            {{\"id\":\"o1\",\"component\":\"OtpChip\",\"messageId\":\"msg-42\",\"label\":\"登录验证码\"}}\
          ]}}}}\
        ]\n```"
    );

    let (cleaned, surfaces) = extract_and_validate_a2ui_blocks(&raw);
    assert_eq!(cleaned, "已为你整理交互操作卡片：");
    assert_eq!(surfaces.len(), 1);
    assert_eq!(surfaces[0].surface_id, "surf-tuulik-1");
}

#[test]
fn a2ui_normalizer_flattens_nested_trees_preserves_templates_and_business_ids()
{
    let messages = vec![
        json!({
            "version": "1.0",
            "createSurface": { "surfaceId": "surf-nested-1" }
        }),
        json!({
            "version": "1.0",
            "updateComponents": {
                "surfaceId": "surf-nested-1",
                "components": [
                    {
                        "id": "root-wrap",
                        "component": "Card",
                        "children": [
                            {
                                "id": "status-1",
                                "component": "StatusBadge",
                                "label": "安全验证码"
                            },
                            {
                                "component": "EmailCard",
                                "messageId": "msg-abc-123",
                                "subject": "Login code"
                            },
                            {
                                "component": "OtpChip",
                                "messageId": "msg-abc-123",
                                "label": "验证码"
                            }
                        ]
                    },
                    {
                        "id": "tpl_list",
                        "component": "List",
                        "children": {
                            "componentId": "row-item",
                            "path": "/items"
                        }
                    },
                    {
                        "id": "row-item",
                        "component": "Text",
                        "text": "item"
                    }
                ]
            }
        }),
    ];

    let normalized =
        tuulik_core::validate_a2ui_messages(&messages).expect("normalize ok");
    let comps = normalized[1]["updateComponents"]["components"]
        .as_array()
        .expect("components array");

    // Card with multiple children becomes Card.child -> column_1.
    let root = comps
        .iter()
        .find(|c| c["id"] == "root_wrap")
        .expect("root_wrap");
    assert_eq!(root["component"], "Card");
    assert!(root.get("children").is_none());
    let col_id = root["child"].as_str().expect("column id");
    let col = comps.iter().find(|c| c["id"] == col_id).expect("column");
    assert_eq!(col["component"], "Column");
    let col_children = col["children"].as_array().expect("col children");
    assert_eq!(col_children.len(), 3);
    assert!(col_children.iter().all(serde_json::Value::is_string));

    // Hyphenated business messageId must stay intact.
    let email = comps
        .iter()
        .find(|c| c["component"] == "EmailCard")
        .expect("EmailCard");
    assert_eq!(email["id"], "email_card_1");
    assert_eq!(email["messageId"], "msg-abc-123");

    // Template object `{ componentId, path }` stays object with remapped ref.
    let tpl = comps
        .iter()
        .find(|c| c["id"] == "tpl_list")
        .expect("tpl_list");
    assert_eq!(tpl["children"]["componentId"], "row_item");
    assert_eq!(tpl["children"]["path"], "/items");

    // Diagnostics enabled defaults to true on fresh DB.
    let svc = test_service();
    assert!(
        svc.get_privacy_settings()
            .expect("privacy")
            .diagnostics_enabled
    );
}

/// [TC-010] Assistant system prompt documents Text/Button v1.0 shapes,
/// prefers `ActionConfirm`, and lists `send_email` in allowed actions.
#[test]
fn tc_010_assistant_prompt_documents_a2ui_text_button_and_send_email() {
    let assembled = tuulik_core::build_assistant_context_prompt(
        &tuulik_core::AssistantContextInput {
            user_prompt: "帮我处理这封邮件",
            ..tuulik_core::AssistantContextInput::default()
        },
    );
    let sys = &assembled.system_prompt;
    assert!(sys.contains("h1"), "system prompt should mention h1");
    assert!(sys.contains("h3"), "system prompt should mention h3");
    assert!(sys.contains("body"), "system prompt should mention body");
    assert!(
        sys.contains("caption"),
        "system prompt should mention caption"
    );
    assert!(
        sys.contains("Markdown"),
        "system prompt should document Markdown support inside Text"
    );
    assert!(
        sys.contains("\"event\""),
        "system prompt should document Button action event object"
    );
    assert!(
        sys.contains("ActionConfirm"),
        "system prompt should guide toward ActionConfirm"
    );
    assert!(
        sys.contains("send_email"),
        "system prompt should list send_email in allowed actionName"
    );
}

/// [TC-009] Deterministic surface builders pass `validate_a2ui_messages` with
/// `"variant": "h3"` intact, and inline `Tabs.tabs[*].child` flattens cleanly.
#[test]
fn tc_009_deterministic_surfaces_preserve_h3_and_tabs_flatten_inline_child() {
    let cleanup = tuulik_core::build_cleanup_plan_surface(
        "surf_cleanup_1",
        "清理订阅邮件",
        2,
        "trash",
        &["m-1".to_owned(), "m-2".to_owned()],
    );
    let rule = tuulik_core::build_rule_proposal_surface(
        "surf_rule_1",
        "domain",
        "acme.com",
        "finance",
        "digest",
    );
    let search = tuulik_core::build_search_results_surface(
        "surf_search_1",
        "账单",
        &[(
            "m-1".to_owned(),
            "四月账单".to_owned(),
            "a@b.com".to_owned(),
        )],
    );

    for payload in [cleanup, rule, search] {
        let validated = tuulik_core::validate_a2ui_messages(&payload.messages)
            .expect("deterministic surface must validate");
        let comps = validated
            .iter()
            .find_map(|m| {
                m.get("updateComponents")
                    .and_then(|u| u.get("components"))
                    .and_then(serde_json::Value::as_array)
            })
            .expect("components");
        assert!(
            comps
                .iter()
                .any(|c| c["component"] == "Text" && c["variant"] == "h3"),
            "surface `{}` must preserve variant=h3 on heading Text",
            payload.surface_id
        );
    }

    let tabs_surface = vec![
        serde_json::json!({
            "version": "1.0",
            "createSurface": {
                "surfaceId": "surf_tabs_1",
                "catalogId": "https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json",
            }
        }),
        serde_json::json!({
            "version": "1.0",
            "updateComponents": {
                "surfaceId": "surf_tabs_1",
                "components": [{
                    "id": "root",
                    "component": "Tabs",
                    "tabs": [{
                        "title": "概览",
                        "child": { "component": "Text", "text": "Tab body" }
                    }]
                }]
            }
        }),
    ];
    let validated_tabs = tuulik_core::validate_a2ui_messages(&tabs_surface)
        .expect("Tabs inline child must flatten and validate");
    let comps = validated_tabs[1]["updateComponents"]["components"]
        .as_array()
        .expect("components");
    let root = comps.iter().find(|c| c["id"] == "root").expect("root");
    let child_id = root["tabs"][0]["child"]
        .as_str()
        .expect("inline Tabs.tabs[*].child must flatten to string ID");
    assert!(
        comps.iter().any(|c| c["id"].as_str() == Some(child_id)),
        "flattened child ID `{child_id}` must exist in components"
    );
}

/// [TC-014] Rust A2UI allowlist accepts `DateTimeInput`, `Slider`, `Modal`
/// (flattening inline `trigger`/`content`) and rejects unsafe/media components.
#[test]
fn tc_014_a2ui_allowlist_syncs_safe_components_and_flattens_modal() {
    let valid_surface = vec![
        serde_json::json!({
            "version": "1.0",
            "createSurface": {
                "surfaceId": "surf_tc_014",
                "catalogId": "https://tuulik.app/a2ui/v1/catalog.json",
            }
        }),
        serde_json::json!({
            "version": "1.0",
            "updateComponents": {
                "surfaceId": "surf_tc_014",
                "components": [
                    {
                        "id": "root",
                        "component": "Column",
                        "children": ["dt_1", "sl_1", "modal_1"]
                    },
                    { "id": "dt_1", "component": "DateTimeInput", "label": "时间" },
                    { "id": "sl_1", "component": "Slider", "label": "阈值", "max": 100 },
                    {
                        "id": "modal_1",
                        "component": "Modal",
                        "trigger": { "component": "Button", "label": "打开" },
                        "content": { "component": "Text", "text": "详情" }
                    }
                ]
            }
        }),
    ];
    let validated = tuulik_core::validate_a2ui_messages(&valid_surface)
        .expect("DateTimeInput/Slider/Modal must be accepted");
    let comps = validated[1]["updateComponents"]["components"]
        .as_array()
        .expect("components");
    let modal = comps
        .iter()
        .find(|c| c["id"] == "modal_1")
        .expect("modal_1");
    let trigger_id = modal["trigger"]
        .as_str()
        .expect("inline Modal.trigger must flatten to string ID");
    let content_id = modal["content"]
        .as_str()
        .expect("inline Modal.content must flatten to string ID");
    assert!(comps.iter().any(|c| c["id"].as_str() == Some(trigger_id)));
    assert!(comps.iter().any(|c| c["id"].as_str() == Some(content_id)));

    for disallowed in
        ["Html", "Image", "Video", "AudioPlayer", "Script", "Iframe"]
    {
        let bad = vec![
            serde_json::json!({
                "version": "1.0",
                "createSurface": {
                    "surfaceId": "surf_bad_14",
                    "catalogId": "https://tuulik.app/a2ui/v1/catalog.json",
                }
            }),
            serde_json::json!({
                "version": "1.0",
                "updateComponents": {
                    "surfaceId": "surf_bad_14",
                    "components": [{ "id": "root", "component": disallowed }]
                }
            }),
        ];
        assert!(
            tuulik_core::validate_a2ui_messages(&bad).is_err(),
            "component `{disallowed}` must be rejected"
        );
    }
}

/// [TC-007] Local repair lessons persist to `audit_logs`, inject into
/// assistant system prompt, and surface in monthly distillation context.
#[test]
fn tc_007_repair_lessons_persist_inject_prompt_and_feed_monthly_context() {
    let svc = test_service();
    let res = svc
        .record_assistant_repair_lesson(
            &tuulik_core::RecordAssistantRepairLessonRequest {
                kind: "unsupported_component".to_owned(),
                target: "Html".to_owned(),
                error_code: Some("a2ui.validation_rejected".to_owned()),
                lesson:
                    "Do not emit Html component; use Markdown Text instead."
                        .to_owned(),
            },
        )
        .expect("record lesson");
    assert!(res.stored);

    let lessons = svc
        .list_recent_assistant_repair_lessons(5)
        .expect("list lessons");
    assert_eq!(lessons.len(), 1);
    assert!(lessons[0].contains("[Html]"));

    let logs = svc
        .list_audit_logs(&tuulik_core::ListAuditLogsRequest {
            action: Some("assistant.a2ui_repair_lesson".to_owned()),
            ..tuulik_core::ListAuditLogsRequest::default()
        })
        .expect("audit logs");
    assert_eq!(logs.items.len(), 1);
    assert_eq!(logs.items[0].actor, "user_assistant_repair");

    let assembled = build_assistant_context_prompt(&AssistantContextInput {
        repair_lessons: &lessons,
        user_prompt: "帮我整理邮件",
        ..AssistantContextInput::default()
    });
    assert!(
        assembled
            .system_prompt
            .contains("<assistant_repair_lessons>")
    );
    assert!(assembled.system_prompt.contains("[Html]"));

    // Seed 30 distinct analyzed messages so monthly distillation clears its
    // cold-start guard and includes the persisted repair lesson.
    let now_secs = 1_760_000_000;
    let mut seed_msgs = Vec::with_capacity(30);
    for i in 0..30_i64 {
        seed_msgs.push(make_msg(
            &format!("m-{i}"),
            "acc-m",
            i + 1,
            &format!("t-{i}"),
            None,
            None,
            None,
            "updates@example.com",
            &format!("Digest {i}"),
            "body text",
            None,
            Some(FolderRole::Inbox),
            "work",
            Urgency::Digest,
            false,
            false,
            now_secs - 3_600,
        ));
    }
    let tmp_dir = std::env::temp_dir()
        .join(format!("tuulik-tc007-monthly-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp_dir);
    std::fs::create_dir_all(&tmp_dir).expect("temp dir");
    let db_path = tmp_dir.join("tuulik.db");
    {
        let st = Storage::open(&db_path).expect("open db");
        let tmp_svc = TuulikService::new(
            st,
            PlatformAdapters::headless_default(),
            BatchedApprovalPolicy::default(),
            ServiceRuntimeInfo::default(),
        );
        seed_account(&tmp_svc, "acc-m", "me@example.com", "gmail");
        tmp_svc
            .record_assistant_repair_lesson(
                &tuulik_core::RecordAssistantRepairLessonRequest {
                    kind: "unsupported_component".to_owned(),
                    target: "Html".to_owned(),
                    error_code: Some("a2ui.validation_rejected".to_owned()),
                    lesson:
                        "Do not emit Html component; use Markdown Text instead."
                            .to_owned(),
                },
            )
            .expect("record lesson");
        drop(tmp_svc);

        let st = Storage::open(&db_path).expect("reopen db");
        for (idx, msg) in seed_msgs.iter().enumerate() {
            st.upsert_message_record(msg).expect("upsert msg");
            st.record_analysis_entry(&tuulik_core::RichAnalysisRecord {
                id: format!("ar-{idx}"),
                message_id: msg.id.clone(),
                account_id: "acc-m".to_owned(),
                from_email: "updates@example.com".to_owned(),
                from_domain: "example.com".to_owned(),
                list_id: None,
                subject_fingerprint: "digest".to_owned(),
                source: TriageSource::L0Rule,
                rule_id: None,
                model_id: None,
                predicted_category: "work".to_owned(),
                predicted_urgency: Urgency::Digest,
                confidence: 0.9,
                was_corrected: false,
                corrected_category: None,
                corrected_urgency: None,
                latency_ms: 5,
                prompt_tokens: 0,
                completion_tokens: 0,
                opened_at: None,
                cleaned_at: None,
                created_at: now_secs - 3_600,
            })
            .expect("record analysis");
        }
        let ctx = st
            .collect_monthly_profile_context(now_secs)
            .expect("collect monthly")
            .expect("enough messages");
        assert!(
            ctx.repair_lessons.iter().any(|l| l.contains("[Html]")),
            "monthly context must include repair lesson: {:?}",
            ctx.repair_lessons
        );
    }
    let _ = std::fs::remove_dir_all(&tmp_dir);
}

/// [TC-008] Repair lessons reject empty input, scrub control chars/emails/OTP
/// codes, and deduplicate repeated entries.
#[test]
fn tc_008_repair_lessons_scrub_pii_reject_empty_and_dedup() {
    let svc = test_service();
    assert!(
        svc.record_assistant_repair_lesson(
            &tuulik_core::RecordAssistantRepairLessonRequest {
                kind: "action_failed".to_owned(),
                target: "   ".to_owned(),
                error_code: None,
                lesson: "some lesson".to_owned(),
            }
        )
        .is_err()
    );
    assert!(
        svc.record_assistant_repair_lesson(
            &tuulik_core::RecordAssistantRepairLessonRequest {
                kind: "action_failed".to_owned(),
                target: "send_email".to_owned(),
                error_code: None,
                lesson: "\r\n  ".to_owned(),
            }
        )
        .is_err()
    );

    let req = tuulik_core::RecordAssistantRepairLessonRequest {
        kind: "action_failed".to_owned(),
        target: "send_email".to_owned(),
        error_code: Some("invalid_params".to_owned()),
        lesson: "Failed for alice@example.com\r\nwith code 482910".to_owned(),
    };
    svc.record_assistant_repair_lesson(&req).expect("first");
    svc.record_assistant_repair_lesson(&req).expect("duplicate");

    let lessons = svc
        .list_recent_assistant_repair_lessons(5)
        .expect("list lessons");
    assert_eq!(lessons.len(), 1, "duplicate lessons must be deduplicated");
    let text = &lessons[0];
    assert!(!text.contains('\r') && !text.contains('\n'));
    assert!(!text.contains("alice@example.com"));
    assert!(!text.contains("482910"));
}
