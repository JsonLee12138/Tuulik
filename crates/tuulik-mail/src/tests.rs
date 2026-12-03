use tuulik_core::AuthMode;

use crate::error::MailError;
use crate::provider::{
    CanonicalFolderRole, ProviderRegistry, build_rfc2971_id_command,
};
use crate::transport::{
    BasicSyncEngine, FetchedEnvelope, IdleKeepalivePolicy, MailTransport,
    MockMailTransport, ProtocolKind, SessionState, SyncCheckpoint, SyncEngine,
};

#[test]
fn detects_overseas_and_domestic_providers_with_quirk_flags() {
    // Gmail
    let gmail = ProviderRegistry::detect_by_email("Alice@Gmail.com")
        .expect("valid email")
        .expect("gmail profile");
    assert_eq!(gmail.id, "gmail");
    assert!(gmail.use_gmail_extensions);
    assert!(gmail.auth_modes.contains(&AuthMode::Oauth2Pkce));
    assert!(!gmail.requires_rfc2971_id);

    // Outlook / M365
    let outlook = ProviderRegistry::detect_by_email("bob@hotmail.com")
        .expect("valid email")
        .expect("outlook profile");
    assert_eq!(outlook.id, "outlook");
    assert_eq!(outlook.auth_modes, &[AuthMode::Oauth2Pkce]);
    assert_eq!(outlook.imap_host, "outlook.office365.com");

    // iCloud
    let icloud = ProviderRegistry::detect_by_domain("icloud.com")
        .expect("icloud profile");
    assert_eq!(icloud.id, "icloud");

    // Fastmail (JMAP ready)
    let fastmail = ProviderRegistry::detect_by_email("user@fastmail.com")
        .expect("valid")
        .expect("fastmail");
    assert_eq!(fastmail.id, "fastmail");
    assert!(fastmail.supports_jmap);

    // NetEase 163 / 126 / Yeah / Qiye (RFC 2971 required)
    for (email, expected_id, expected_imap, expected_smtp) in [
        ("dev@163.com", "netease_163", "imap.163.com", "smtp.163.com"),
        ("dev@126.com", "netease_126", "imap.126.com", "smtp.126.com"),
        (
            "user@yeah.net",
            "netease_yeah",
            "imap.yeah.net",
            "smtp.yeah.net",
        ),
        (
            "ops@qiye.163.com",
            "netease_qiye",
            "imaphz.qiye.163.com",
            "smtphz.qiye.163.com",
        ),
    ] {
        let profile = ProviderRegistry::detect_by_email(email)
            .expect("valid email")
            .expect("netease profile");
        assert_eq!(profile.id, expected_id);
        assert_eq!(profile.imap_host, expected_imap);
        assert_eq!(profile.smtp_host, expected_smtp);
        assert!(
            profile.requires_rfc2971_id,
            "{expected_id} must send RFC 2971 IMAP ID"
        );
    }

    // QQ / Tencent Exmail (concurrency limit == 2 + Modified UTF-7)
    for (email, expected_id) in [
        ("12345@qq.com", "qq"),
        ("name@foxmail.com", "qq"),
        ("staff@exmail.qq.com", "tencent_exmail"),
    ] {
        let profile = ProviderRegistry::detect_by_email(email)
            .expect("valid email")
            .expect("qq profile");
        assert_eq!(profile.id, expected_id);
        assert_eq!(profile.max_concurrent_conns, 2);
        assert!(profile.uses_modified_utf7_folders);
    }

    // Aliyun personal vs Alibaba Enterprise / DingTalk vs Feishu vs Lark
    let aliyun = ProviderRegistry::detect_by_email("user@aliyun.com")
        .expect("valid")
        .expect("aliyun personal");
    assert_eq!(aliyun.id, "aliyun_personal");
    assert_eq!(aliyun.imap_host, "imap.aliyun.com");
    assert_eq!(aliyun.smtp_host, "smtp.aliyun.com");

    let dingtalk = ProviderRegistry::detect_by_email("ops@dingtalk.com")
        .expect("valid")
        .expect("dingtalk");
    assert_eq!(dingtalk.id, "alimail_qiye");
    assert_eq!(dingtalk.imap_host, "imap.qiye.aliyun.com");
    assert_eq!(dingtalk.smtp_host, "smtp.qiye.aliyun.com");

    let feishu = ProviderRegistry::detect_by_email("user@feishu.cn")
        .expect("valid")
        .expect("feishu");
    assert_eq!(feishu.id, "feishu");
    assert_eq!(feishu.imap_host, "imap.feishu.cn");
    assert_eq!(feishu.smtp_host, "smtp.feishu.cn");

    let lark = ProviderRegistry::detect_by_email("user@larksuite.com")
        .expect("valid")
        .expect("lark");
    assert_eq!(lark.id, "lark");
    assert_eq!(lark.imap_host, "imap.larksuite.com");
    assert_eq!(lark.smtp_host, "smtp.larksuite.com");

    // Sina & 139 (GB18030 fallback)
    for (email, expected_id) in [
        ("old@sina.com", "sina"),
        ("13800138000@139.com", "mail_139"),
    ] {
        let profile = ProviderRegistry::detect_by_email(email)
            .expect("valid")
            .expect("legacy cn profile");
        assert_eq!(profile.id, expected_id);
        assert_eq!(profile.fallback_charset, Some("GB18030"));
    }
}

#[test]
fn detects_enterprise_domains_by_mx_and_rejects_invalid_emails() {
    assert_eq!(
        ProviderRegistry::detect_by_mx_host("mxbiz1.qq.com.")
            .expect("exmail mx")
            .id,
        "tencent_exmail"
    );
    assert_eq!(
        ProviderRegistry::detect_by_mx_host("aspmx.l.google.com")
            .expect("google mx")
            .id,
        "gmail"
    );
    assert_eq!(
        ProviderRegistry::detect_by_mx_host("mxn.mxhichina.com")
            .expect("alimail mx")
            .id,
        "alimail_qiye"
    );

    assert!(matches!(
        ProviderRegistry::detect_by_email("not-an-email"),
        Err(MailError::InvalidEmail(_))
    ));
    assert_eq!(
        ProviderRegistry::detect_by_email("selfhosted@custom-org.invalid")
            .expect("valid syntax"),
        None
    );
}

#[test]
fn rfc2971_command_folder_mapping_and_mock_sync_engine() {
    let cmd = build_rfc2971_id_command("0.1.0").expect("valid rfc2971 id");
    assert!(cmd.starts_with("ID (\"name\" \"Tuulik\""));
    assert!(cmd.contains("\"version\" \"0.1.0\""));

    // Reject IMAP injection payloads in version string.
    for bad in ["", "0.1.0\" INJECT", "0.1.0\\bad", "0.1.0\r\nA2 LOGOUT"] {
        assert!(
            build_rfc2971_id_command(bad).is_err(),
            "expected forbidden version `{bad:?}` to fail"
        );
    }

    let qq = ProviderRegistry::by_id("qq").expect("qq");
    assert_eq!(
        ProviderRegistry::map_folder_role(qq, "已发送"),
        CanonicalFolderRole::Sent
    );
    assert_eq!(
        ProviderRegistry::map_folder_role(qq, "垃圾邮件"),
        CanonicalFolderRole::Spam
    );

    let netease = ProviderRegistry::by_id("netease_163").expect("163");
    let keepalive = IdleKeepalivePolicy::from_profile(netease);
    assert!(keepalive.send_rfc2971_id);
    assert_eq!(keepalive.renew_interval_secs, 360);

    let transport = MockMailTransport {
        protocol: Some(ProtocolKind::ImapSmtp),
        pending_messages: vec![
            FetchedEnvelope {
                remote_uid: 10,
                message_id: Some("<10@test>".to_owned()),
                from_email: "a@example.com".to_owned(),
                subject: "First".to_owned(),
                body_text: "Hello".to_owned(),
                received_at: 100,
            },
            FetchedEnvelope {
                remote_uid: 11,
                message_id: Some("<11@test>".to_owned()),
                from_email: "b@example.com".to_owned(),
                subject: "Second".to_owned(),
                body_text: "World".to_owned(),
                received_at: 200,
            },
        ],
    };
    assert_eq!(transport.protocol_kind(), ProtocolKind::ImapSmtp);

    let mut engine = BasicSyncEngine::new(transport);
    assert_eq!(engine.state(), SessionState::Disconnected);

    let batch = engine
        .run_once(&SyncCheckpoint {
            folder: "INBOX".to_owned(),
            uid_validity: Some(1),
            highest_modseq: Some(5),
            last_seen_uid: 10,
        })
        .expect("sync");
    assert_eq!(engine.state(), SessionState::Idling);
    assert_eq!(batch.messages.len(), 1);
    assert_eq!(batch.messages[0].remote_uid, 11);
    assert_eq!(batch.next_checkpoint.last_seen_uid, 11);
}
