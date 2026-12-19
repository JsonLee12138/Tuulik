//! Deterministic protocol and MIME replay test suite for `JSO-379` (China
//! mainstream mail providers compatibility strategies).
//!
//! Runs 100% locally using loopback Mock IMAP servers and raw byte-stream
//! replays — zero external network accounts required.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use encoding_rs::{BIG5, GB18030};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::timeout;
use tuulik_core::{ProviderRegion, SecretString};
use tuulik_mail::{
    AccountConcurrencyLimiter, CanonicalFolderRole, CnProviderFamily,
    ImapCredentials, ImapSession, ProviderRegistry, SyncCheckpoint,
    decode_bytes_with_charset, decode_mutf7, decode_mutf7_lossy,
    decode_rfc2231_filename, encode_mutf7, normalize_cn_folder_role,
    parse_cn_tolerant_message, resolve_cn_policy_by_email, sync_cn_imap_stream,
};

async fn spawn_netease_mock_imap(
    raw_message: Vec<u8>,
    id_received_flag: Arc<AtomicBool>,
) -> std::net::SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback");
    let addr = listener.local_addr().expect("local addr");

    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let msg = raw_message.clone();
            let flag = id_received_flag.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(stream);
                let _ = reader
                    .get_mut()
                    .write_all(
                        b"* OK Coremail System IMap Server Ready(163com)\r\n",
                    )
                    .await;
                let mut sent_id = false;
                let mut line = String::new();
                loop {
                    line.clear();
                    let Ok(n) = reader.read_line(&mut line).await else {
                        break;
                    };
                    if n == 0 {
                        break;
                    }
                    let trimmed = line.trim();
                    let mut parts = trimmed.splitn(2, ' ');
                    let tag = parts.next().unwrap_or("A0").to_owned();
                    let cmd = parts.next().unwrap_or("").to_owned();
                    let upper = cmd.to_ascii_uppercase();

                    if upper == "CAPABILITY" {
                        let resp = format!(
                            "* CAPABILITY IMAP4rev1 ID IDLE\r\n{tag} OK CAPABILITY completed\r\n"
                        );
                        let _ =
                            reader.get_mut().write_all(resp.as_bytes()).await;
                    } else if upper.starts_with("LOGIN ") {
                        let resp = format!("{tag} OK LOGIN completed\r\n");
                        let _ =
                            reader.get_mut().write_all(resp.as_bytes()).await;
                    } else if upper.starts_with("ID (") {
                        if cmd.contains("\"name\" \"Tuulik\"") {
                            sent_id = true;
                            flag.store(true, Ordering::SeqCst);
                            let resp = format!(
                                "* ID (\"name\" \"Coremail\" \"version\" \"1.0\")\r\n{tag} OK ID completed\r\n"
                            );
                            let _ = reader
                                .get_mut()
                                .write_all(resp.as_bytes())
                                .await;
                        } else {
                            let resp = format!("{tag} NO Invalid ID\r\n");
                            let _ = reader
                                .get_mut()
                                .write_all(resp.as_bytes())
                                .await;
                        }
                    } else if upper.starts_with("SELECT ") {
                        if sent_id {
                            let resp = format!(
                                "* 1 EXISTS\r\n\
                                 * OK [UIDVALIDITY 163001] UIDs valid\r\n\
                                 * OK [UIDNEXT 2] Next\r\n\
                                 {tag} OK [READ-WRITE] SELECT completed\r\n"
                            );
                            let _ = reader
                                .get_mut()
                                .write_all(resp.as_bytes())
                                .await;
                        } else {
                            let resp = format!(
                                "{tag} NO SELECT Unsafe Login. Please contact kefu@188.com for help\r\n"
                            );
                            let _ = reader
                                .get_mut()
                                .write_all(resp.as_bytes())
                                .await;
                        }
                    } else if upper.starts_with("FETCH ")
                        && upper.contains("(UID)")
                    {
                        let resp = format!(
                            "* 1 FETCH (UID 1)\r\n{tag} OK FETCH completed\r\n"
                        );
                        let _ =
                            reader.get_mut().write_all(resp.as_bytes()).await;
                    } else if upper.starts_with("UID FETCH ") {
                        let head = format!(
                            "* 1 FETCH (UID 1 FLAGS () BODY[] {{{}}}\r\n",
                            msg.len()
                        );
                        let _ =
                            reader.get_mut().write_all(head.as_bytes()).await;
                        let _ = reader.get_mut().write_all(&msg).await;
                        let _ = reader.get_mut().write_all(b")\r\n").await;
                        let done = format!("{tag} OK UID FETCH completed\r\n");
                        let _ =
                            reader.get_mut().write_all(done.as_bytes()).await;
                    } else if upper == "LOGOUT" {
                        let resp =
                            format!("* BYE\r\n{tag} OK LOGOUT completed\r\n");
                        let _ =
                            reader.get_mut().write_all(resp.as_bytes()).await;
                        break;
                    } else {
                        let resp = format!("{tag} BAD Unsupported\r\n");
                        let _ =
                            reader.get_mut().write_all(resp.as_bytes()).await;
                    }
                }
            });
        }
    });

    addr
}

#[tokio::test]
async fn replay_1_netease_rejects_without_rfc2971_id_and_succeeds_with_policy()
{
    let raw_mail = b"From: kefulist@163.com\r\n\
                     To: dev@163.com\r\n\
                     Subject: =?UTF-8?B?572R5piT6YKu566x5rWL6K+V?=\r\n\
                     Content-Type: text/plain; charset=utf-8\r\n\r\n\
                     RFC 2971 ID handshake verified.";
    let id_seen = Arc::new(AtomicBool::new(false));
    let addr =
        spawn_netease_mock_imap(raw_mail.to_vec(), id_seen.clone()).await;

    let creds = ImapCredentials::Password {
        username: "dev@163.com".to_owned(),
        password: SecretString::new("netease-auth-code"),
    };

    // 1. Without sending RFC 2971 ID, NetEase rejects SELECT with Unsafe Login.
    {
        let stream = TcpStream::connect(addr).await.expect("connect raw");
        let mut session =
            ImapSession::from_stream(stream).await.expect("greeting");
        session.capability().await.expect("cap");
        session.authenticate(&creds).await.expect("login");
        let err = session
            .select_folder("INBOX", false)
            .await
            .expect_err("must fail with Unsafe Login");
        assert!(
            err.to_string().contains("Unsafe Login"),
            "expected NetEase Unsafe Login rejection, got: {err}"
        );
    }
    assert!(!id_seen.load(Ordering::SeqCst));

    // 2. With NetEase policy enabled, sync_cn_imap_stream automatically sends
    //    RFC 2971 ID after LOGIN and fetches the message cleanly.
    let policy = resolve_cn_policy_by_email("dev@163.com")
        .expect("valid email")
        .expect("netease policy");
    assert_eq!(policy.family, CnProviderFamily::NetEase);
    assert!(policy.requires_rfc2971_id);

    let limiter = AccountConcurrencyLimiter::new();
    let stream = TcpStream::connect(addr).await.expect("connect policy");
    let batch = sync_cn_imap_stream(
        stream,
        "acc-163",
        &policy,
        &creds,
        &SyncCheckpoint {
            folder: "INBOX".to_owned(),
            uid_validity: None,
            highest_modseq: None,
            last_seen_uid: 0,
            ..SyncCheckpoint::default()
        },
        &limiter,
    )
    .await
    .expect("sync succeeds after RFC 2971 ID");

    assert!(id_seen.load(Ordering::SeqCst));
    assert_eq!(batch.messages.len(), 1);
    assert_eq!(batch.messages[0].subject, "网易邮箱测试");
    assert!(batch.messages[0].body_text.contains("RFC 2971 ID"));
}

#[tokio::test]
async fn replay_2_qq_mail_enforces_max_two_concurrent_connections_and_mutf7_folders()
 {
    for email in ["123456@qq.com", "alice@foxmail.com", "staff@exmail.qq.com"] {
        let policy = resolve_cn_policy_by_email(email)
            .expect("valid")
            .expect("qq policy");
        assert_eq!(policy.family, CnProviderFamily::TencentQq);
        assert_eq!(policy.max_concurrent_connections, 2);
        assert!(policy.uses_modified_utf7);
    }

    let qq_policy = resolve_cn_policy_by_email("123456@qq.com")
        .expect("valid")
        .expect("qq");
    let limiter = Arc::new(AccountConcurrencyLimiter::new());

    // Acquire 2 permits concurrently (reaches QQ ceiling == 2) and prove a 3rd
    // waiter blocks until one permit is released.
    {
        let permit1 = limiter
            .acquire("acc-qq-1", qq_policy.max_concurrent_connections)
            .await
            .expect("permit 1");
        let permit2 = limiter
            .acquire("acc-qq-1", qq_policy.max_concurrent_connections)
            .await
            .expect("permit 2");
        assert_eq!(limiter.available_permits("acc-qq-1").await, Some(0));

        let (acquired_tx, mut acquired_rx) = tokio::sync::oneshot::channel();
        let (release_tx, release_rx) = tokio::sync::oneshot::channel::<()>();
        let limiter_for_third = limiter.clone();
        let third_handle = tokio::spawn(async move {
            let permit3 = limiter_for_third
                .acquire("acc-qq-1", qq_policy.max_concurrent_connections)
                .await
                .expect("permit 3");
            let _ = acquired_tx.send(());
            let _ = release_rx.await;
            drop(permit3);
        });

        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(
            acquired_rx.try_recv().is_err(),
            "3rd concurrent QQ connection must block while 2 permits are held"
        );

        drop(permit1);
        timeout(Duration::from_secs(1), acquired_rx)
            .await
            .expect("3rd permit unblocks promptly")
            .expect("acquired signal");
        assert_eq!(limiter.available_permits("acc-qq-1").await, Some(0));

        drop(permit2);
        let _ = release_tx.send(());
        third_handle.await.expect("third task joined");
    }
    assert_eq!(limiter.available_permits("acc-qq-1").await, Some(2));

    // Verify QQ LIST Modified UTF-7 folder decoding through Mock IMAP Server.
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind qq mock");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        if let Ok((stream, _)) = listener.accept().await {
            let mut reader = BufReader::new(stream);
            let _ = reader.get_mut().write_all(b"* OK QQMail IMAP\r\n").await;
            let mut line = String::new();
            while reader.read_line(&mut line).await.unwrap_or(0) > 0 {
                let trimmed = line.trim().to_owned();
                line.clear();
                let mut parts = trimmed.splitn(2, ' ');
                let tag = parts.next().unwrap_or("A0");
                let cmd = parts.next().unwrap_or("").to_ascii_uppercase();
                if cmd.starts_with("LIST ") {
                    let sent = encode_mutf7("已发送");
                    let drafts = encode_mutf7("草稿箱");
                    let trash = encode_mutf7("已删除");
                    let spam = encode_mutf7("垃圾邮件");
                    let resp = format!(
                        "* LIST (\\HasNoChildren) \"/\" \"INBOX\"\r\n\
                         * LIST (\\HasNoChildren) \"/\" \"{sent}\"\r\n\
                         * LIST (\\HasNoChildren) \"/\" \"{drafts}\"\r\n\
                         * LIST (\\HasNoChildren) \"/\" \"{trash}\"\r\n\
                         * LIST (\\HasNoChildren) \"/\" \"{spam}\"\r\n\
                         {tag} OK LIST completed\r\n"
                    );
                    let _ = reader.get_mut().write_all(resp.as_bytes()).await;
                } else if cmd == "LOGOUT" {
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!("* BYE\r\n{tag} OK LOGOUT\r\n").as_bytes(),
                        )
                        .await;
                    break;
                } else {
                    let _ = reader
                        .get_mut()
                        .write_all(format!("{tag} OK\r\n").as_bytes())
                        .await;
                }
            }
        }
    });

    let stream = TcpStream::connect(addr).await.expect("connect qq");
    let mut session = ImapSession::from_stream(stream).await.expect("greeting");
    let folders = session
        .list_folders(qq_policy.profile, decode_mutf7_lossy)
        .await
        .expect("list qq folders");
    assert_eq!(folders.len(), 5);
    assert_eq!(folders[0].role, CanonicalFolderRole::Inbox);
    assert_eq!(folders[1].display_name, "已发送");
    assert_eq!(folders[1].role, CanonicalFolderRole::Sent);
    assert_eq!(folders[2].display_name, "草稿箱");
    assert_eq!(folders[2].role, CanonicalFolderRole::Drafts);
    assert_eq!(folders[3].display_name, "已删除");
    assert_eq!(folders[3].role, CanonicalFolderRole::Trash);
    assert_eq!(folders[4].display_name, "垃圾邮件");
    assert_eq!(folders[4].role, CanonicalFolderRole::Spam);
}

#[test]
fn replay_3_modified_utf7_roundtrip_surrogates_validation_and_folder_mapping() {
    // RFC 3501 §5.1.3 standard vectors + Chinese + ampersand + emoji surrogate pair.
    assert_eq!(encode_mutf7("INBOX"), "INBOX");
    assert_eq!(encode_mutf7("R&D"), "R&-D");
    assert_eq!(decode_mutf7("R&-D").expect("decode &-"), "R&D");
    assert_eq!(
        encode_mutf7("~peter/mail/台北/日本語"),
        "~peter/mail/&U,BTFw-/&ZeVnLIqe-"
    );
    assert_eq!(
        decode_mutf7("~peter/mail/&U,BTFw-/&ZeVnLIqe-").expect("rfc vector"),
        "~peter/mail/台北/日本語"
    );

    let samples = [
        "收件箱",
        "已发送",
        "已发送邮件",
        "草稿箱",
        "草稿",
        "已删除",
        "垃圾箱",
        "垃圾邮件",
        "归档",
        "QQ邮件订阅",
        "Work/2026&周报",
        "📌置顶邮件",
    ];
    for sample in samples {
        let encoded = encode_mutf7(sample);
        assert!(
            encoded.is_ascii(),
            "Modified UTF-7 output must be pure ASCII: {encoded}"
        );
        assert!(
            !encoded.contains('='),
            "Modified UTF-7 must not contain `=` padding: {encoded}"
        );
        let decoded = decode_mutf7(&encoded).expect("roundtrip decode");
        assert_eq!(decoded, sample);
    }

    // Invalid inputs must return Err.
    for invalid in [
        "&unterminated",
        "&U/BTFw-",  // `/` is illegal in Modified UTF-7 (must be `,`)
        "&U,BTFw=-", // `=` padding is forbidden
        "&A-",       // invalid base64 length (mod 4 == 1)
        "&2AA-",     // lone UTF-16 high surrogate (0xD800)
    ] {
        assert!(
            decode_mutf7(invalid).is_err(),
            "expected malformed Modified UTF-7 `{invalid}` to be rejected"
        );
    }

    // Complete Chinese & English system folder mapping.
    let role_cases = [
        ("INBOX", CanonicalFolderRole::Inbox),
        ("收件箱", CanonicalFolderRole::Inbox),
        ("Sent", CanonicalFolderRole::Sent),
        ("已发送", CanonicalFolderRole::Sent),
        ("已发送邮件", CanonicalFolderRole::Sent),
        ("Sent Messages", CanonicalFolderRole::Sent),
        ("Drafts", CanonicalFolderRole::Drafts),
        ("草稿箱", CanonicalFolderRole::Drafts),
        ("草稿", CanonicalFolderRole::Drafts),
        ("Trash", CanonicalFolderRole::Trash),
        ("已删除", CanonicalFolderRole::Trash),
        ("垃圾箱", CanonicalFolderRole::Trash),
        ("Deleted Messages", CanonicalFolderRole::Trash),
        ("Deleted Items", CanonicalFolderRole::Trash),
        ("Junk", CanonicalFolderRole::Spam),
        ("垃圾邮件", CanonicalFolderRole::Spam),
        ("Spam", CanonicalFolderRole::Spam),
        ("Archive", CanonicalFolderRole::Archive),
        ("归档", CanonicalFolderRole::Archive),
    ];
    for (name, expected_role) in role_cases {
        let encoded = encode_mutf7(name);
        assert_eq!(
            normalize_cn_folder_role(&encoded),
            expected_role,
            "folder `{name}` (encoded `{encoded}`) mapped incorrectly"
        );
    }
}

#[test]
fn replay_4_alibaba_dingtalk_feishu_and_lark_endpoints_and_aliases() {
    let aliyun = resolve_cn_policy_by_email("user@aliyun.com")
        .expect("valid")
        .expect("aliyun");
    assert_eq!(aliyun.family, CnProviderFamily::AlibabaDingTalk);
    assert_eq!(aliyun.profile.imap_host, "imap.aliyun.com");
    assert_eq!(aliyun.profile.imap_port, 993);
    assert_eq!(aliyun.profile.smtp_host, "smtp.aliyun.com");
    assert_eq!(aliyun.profile.smtp_port, 465);

    let dingtalk = resolve_cn_policy_by_email("ops@dingtalk.com")
        .expect("valid")
        .expect("dingtalk");
    assert_eq!(dingtalk.family, CnProviderFamily::AlibabaDingTalk);
    assert_eq!(dingtalk.profile.imap_host, "imap.qiye.aliyun.com");
    assert_eq!(dingtalk.profile.smtp_host, "smtp.qiye.aliyun.com");
    assert_eq!(
        ProviderRegistry::detect_by_mx_host("mxn.mxhichina.com")
            .expect("alimail mx")
            .id,
        "alimail_qiye"
    );

    // Feishu (domestic China) vs Lark (overseas).
    let feishu = resolve_cn_policy_by_email("eng@feishu.cn")
        .expect("valid")
        .expect("feishu");
    assert_eq!(feishu.family, CnProviderFamily::FeishuDomestic);
    assert_eq!(feishu.profile.region, ProviderRegion::China);
    assert_eq!(feishu.profile.imap_host, "imap.feishu.cn");
    assert_eq!(feishu.profile.imap_port, 993);
    assert_eq!(feishu.profile.smtp_host, "smtp.feishu.cn");
    assert_eq!(feishu.profile.smtp_port, 465);

    let lark = resolve_cn_policy_by_email("eng@larksuite.com")
        .expect("valid")
        .expect("lark");
    assert_eq!(lark.family, CnProviderFamily::LarkOverseas);
    assert_eq!(lark.profile.region, ProviderRegion::Overseas);
    assert_eq!(lark.profile.imap_host, "imap.larksuite.com");
    assert_eq!(lark.profile.imap_port, 993);
    assert_eq!(lark.profile.smtp_host, "smtp.larksuite.com");
    assert_eq!(lark.profile.smtp_port, 465);

    assert_eq!(
        feishu.normalize_folder("已发送邮件").1,
        CanonicalFolderRole::Sent
    );
    assert_eq!(
        lark.normalize_folder("Deleted Items").1,
        CanonicalFolderRole::Trash
    );
}

#[test]
fn replay_5_sina_sohu_139_gb18030_gbk_big5_hz_bare_headers_and_rfc2231() {
    // 1. Bare unencoded GB18030/GBK Subject & From headers + GB18030 body +
    //    multi-line folded RFC 2231 attachment filename (`filename*0*` + `filename*1*`).
    let (gb_from_name, _, _) = GB18030.encode("财务部门");
    let (gb_subject, _, _) = GB18030.encode("2026年第四季度对账单（请查收）");
    let (gb_body, _, _) =
        GB18030.encode("您好，请查收附件中的财务报表，金额已核对无误。");
    let (gb_att_part1, _, _) = GB18030.encode("财务");
    let (gb_att_part2, _, _) = GB18030.encode("报表2026.xlsx");

    let pct = |bytes: &[u8]| -> String {
        use std::fmt::Write as _;
        let mut s = String::new();
        for &b in bytes {
            let _ = write!(&mut s, "%{b:02X}");
        }
        s
    };

    let mut raw_gb_mail = Vec::new();
    raw_gb_mail.extend_from_slice(b"From: ");
    raw_gb_mail.extend_from_slice(&gb_from_name);
    raw_gb_mail.extend_from_slice(b" <billing@sina.com>\r\n");
    raw_gb_mail.extend_from_slice(b"To: finance@139.com\r\n");
    raw_gb_mail.extend_from_slice(b"Subject: ");
    raw_gb_mail.extend_from_slice(&gb_subject);
    raw_gb_mail.extend_from_slice(
        b"\r\nMIME-Version: 1.0\r\n\
          Content-Type: multipart/mixed; boundary=\"----CN_BOUNDARY\"\r\n\r\n\
          ------CN_BOUNDARY\r\n\
          Content-Type: text/plain; charset=gb18030\r\n\r\n",
    );
    raw_gb_mail.extend_from_slice(&gb_body);
    raw_gb_mail.extend_from_slice(
        format!(
            "\r\n------CN_BOUNDARY\r\n\
             Content-Type: application/vnd.openxmlformats-officedocument.spreadsheetml.sheet\r\n\
             Content-Disposition: attachment;\r\n\
             \tfilename*0*=gb18030''{};\r\n\
             \tfilename*1*={}\r\n\
             Content-Transfer-Encoding: base64\r\n\r\n\
             U0FNUExF\r\n\
             ------CN_BOUNDARY--\r\n",
            pct(&gb_att_part1),
            pct(&gb_att_part2),
        )
        .as_bytes(),
    );

    let parsed_gb = parse_cn_tolerant_message(&raw_gb_mail, Some("GB18030"));
    assert_eq!(parsed_gb.from_name.as_deref(), Some("财务部门"));
    assert_eq!(parsed_gb.from_email, "billing@sina.com");
    assert_eq!(parsed_gb.subject, "2026年第四季度对账单（请查收）");
    assert!(parsed_gb.body_text.contains("财务报表"));
    assert_eq!(parsed_gb.attachments.len(), 1);
    assert_eq!(parsed_gb.attachments[0].filename, "财务报表2026.xlsx");

    // 2. Big5 encoded body & bare header.
    let (big5_subject, _, _) = BIG5.encode("繁體中文系統通知");
    let (big5_body, _, _) = BIG5.encode("歡迎使用風鈴郵件客戶端");
    let mut raw_big5_mail = Vec::new();
    raw_big5_mail.extend_from_slice(b"From: info@sohu.com\r\nSubject: ");
    raw_big5_mail.extend_from_slice(&big5_subject);
    raw_big5_mail.extend_from_slice(
        b"\r\nContent-Type: text/plain; charset=big5\r\n\r\n",
    );
    raw_big5_mail.extend_from_slice(&big5_body);

    let parsed_big5 = parse_cn_tolerant_message(&raw_big5_mail, Some("Big5"));
    assert_eq!(parsed_big5.subject, "繁體中文系統通知");
    assert!(parsed_big5.body_text.contains("歡迎使用風鈴郵件客戶端"));

    // 3. HZ-GB-2312 (RFC 1843) subject & body replay (`~{...~}` shift mode).
    // "你好" in GB2312 is 0xC4 0xE3 0xBA 0xC3 -> masked 0x44 0x63 0x3A 0x43 = "Dc:C".
    // "风铃" in GB2312: let's derive deterministically via GB18030 encoding.
    let hz_encode = |text: &str| -> String {
        let (gb, _, _) = GB18030.encode(text);
        let mut s = String::from("~{");
        for &b in gb.as_ref() {
            s.push(char::from(b & 0x7f));
        }
        s.push_str("~}");
        s
    };
    let hz_subject = hz_encode("系统通知");
    let hz_body = format!("Hello {} ~~ 100%", hz_encode("风铃邮件"));
    let raw_hz_mail = format!(
        "From: notice@139.com\r\n\
         Subject: {hz_subject}\r\n\
         Content-Type: text/plain; charset=HZ-GB-2312\r\n\r\n\
         {hz_body}"
    );

    let parsed_hz =
        parse_cn_tolerant_message(raw_hz_mail.as_bytes(), Some("HZ-GB-2312"));
    assert_eq!(parsed_hz.subject, "系统通知");
    assert_eq!(parsed_hz.body_text, "Hello 风铃邮件 ~ 100%");
    assert_eq!(
        decode_bytes_with_charset(b"~{Dc:C~}", Some("HZ-GB-2312")),
        "你好"
    );

    // 4. Multi-line UTF-8 RFC 2231 continuation direct unit verification.
    let raw_cd = b"attachment;\r\n \
        filename*0*=utf-8''%E9%A1%B9%E7%9B%AE;\r\n \
        filename*1*=%E8%BF%9B%E5%BA%A6%E6%8A%A5%E5%91%8A.pdf";
    assert_eq!(
        decode_rfc2231_filename(raw_cd, None).as_deref(),
        Some("项目进度报告.pdf")
    );

    // 5. Path separators in RFC 2231 filenames are stripped safely.
    let traversal_cd =
        b"attachment; filename*=utf-8''..%2F..%2Fetc%5Creport.pdf";
    let clean_name =
        decode_rfc2231_filename(traversal_cd, None).expect("sanitized");
    assert!(!clean_name.contains('/'));
    assert!(!clean_name.contains('\\'));
    assert!(clean_name.ends_with("report.pdf"));

    // 6. Bare UTF-8 Chinese headers under China provider `GB18030` fallback
    //    MUST preserve UTF-8 without misdecoding as GB18030 mojibake.
    let raw_bare_utf8 = "From: 风铃测试 <utf8@163.com>\r\n\
                         To: dev@163.com\r\n\
                         Subject: 测试\r\n\
                         Content-Type: text/plain; charset=utf-8\r\n\r\n\
                         正文内容测试"
        .as_bytes();
    let parsed_utf8 = parse_cn_tolerant_message(raw_bare_utf8, Some("GB18030"));
    assert_eq!(parsed_utf8.subject, "测试");
    assert_eq!(parsed_utf8.from_name.as_deref(), Some("风铃测试"));
    assert_eq!(parsed_utf8.from_email, "utf8@163.com");
    assert!(parsed_utf8.body_text.contains("正文内容测试"));
}
