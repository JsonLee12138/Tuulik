use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tuulik_core::{AuthMode, ProviderRegion, SecretString, SyncStatus};

use crate::error::MailError;
use crate::imap::{
    AccountConcurrencyLimiter, ImapCredentials, ImapSession,
    probe_imap_connection_stream, sync_imap_stream,
};
use crate::oauth::{
    AccountAuthStateSink, BoxOAuthFuture, BrowserOpener, OAuthCallbackOutcome,
    OAuthCredentialBackend, OAuthHttpClient, OAuthHttpResponse,
    OAuthLoopbackFlowOutcome, OAuthProviderConfig, OAuthTokenSet, PkceSession,
    SingleFlightTokenRefresher, StoredOAuthBundle, build_authorization_url,
    build_xoauth2_sasl_response, compute_s256_challenge,
    exchange_authorization_code, extract_email_from_id_token,
    parse_oauth_callback_request_line, run_oauth_pkce_loopback_with_listener,
    verify_oauth_state,
};
use crate::provider::{
    CanonicalFolderRole, ProviderRegistry, ServerOverrides,
    build_rfc2971_id_command,
};
use crate::transport::{
    BasicSyncEngine, FetchedEnvelope, IdleKeepalivePolicy, MailTransport,
    MockMailTransport, ProtocolKind, SessionState, SyncCheckpoint, SyncEngine,
};

fn sample_envelope(
    uid: u32,
    message_id: &str,
    from: &str,
    subject: &str,
    body: &str,
    received_at: i64,
) -> FetchedEnvelope {
    FetchedEnvelope {
        remote_uid: uid,
        message_id: Some(message_id.to_owned()),
        thread_id: Some(message_id.to_owned()),
        gmail_labels: Vec::new(),
        from_name: None,
        from_email: from.to_owned(),
        to_emails: Vec::new(),
        cc_emails: Vec::new(),
        subject: subject.to_owned(),
        snippet: body.to_owned(),
        body_text: body.to_owned(),
        body_html: None,
        attachments: Vec::new(),
        list_id: None,
        list_unsubscribe: None,
        list_unsub_post: None,
        is_read: false,
        is_starred: false,
        received_at,
    }
}

#[test]
fn detects_overseas_and_domestic_providers_with_quirk_flags() {
    // Gmail
    let gmail = ProviderRegistry::detect_by_email("Alice@Gmail.com")
        .expect("valid email")
        .expect("gmail profile");
    assert_eq!(gmail.id, "gmail");
    assert_eq!(gmail.region, ProviderRegion::Overseas);
    assert!(gmail.use_gmail_extensions);
    assert!(gmail.auth_modes.contains(&AuthMode::Oauth2Pkce));
    assert!(!gmail.requires_rfc2971_id);

    let gmail_dto = ProviderRegistry::detect_provider_dto("Alice@Gmail.com")
        .expect("gmail dto");
    assert_eq!(gmail_dto.provider_id, "gmail");
    assert_eq!(gmail_dto.region, ProviderRegion::Overseas);
    assert_eq!(gmail_dto.recommended_auth, AuthMode::Oauth2Pkce);
    assert!(!gmail_dto.setup_hint.is_empty());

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

    // Yahoo
    let yahoo = ProviderRegistry::detect_by_email("user@yahoo.com")
        .expect("valid")
        .expect("yahoo");
    assert_eq!(yahoo.id, "yahoo");
    assert_eq!(yahoo.imap_host, "imap.mail.yahoo.com");

    // Custom domain fallback + explicit overrides
    let custom = ProviderRegistry::detect_provider_dto_with_hooks(
        "dev@selfhosted.example",
        &[],
        &[],
        Some(&ServerOverrides {
            imap_host: Some("mail.selfhosted.example".to_owned()),
            imap_port: Some(1993),
            smtp_host: Some("smtp.selfhosted.example".to_owned()),
            smtp_port: Some(587),
            auth_mode: Some(AuthMode::AppPassword),
            provider_id: None,
        }),
    )
    .expect("custom dto");
    assert_eq!(custom.provider_id, "custom");
    assert_eq!(custom.region, ProviderRegion::Custom);
    assert_eq!(custom.imap_host, "mail.selfhosted.example");
    assert_eq!(custom.imap_port, 1993);
    assert_eq!(custom.smtp_port, 587);
    assert_eq!(custom.recommended_auth, AuthMode::AppPassword);

    // NetEase 163 / 126 / Yeah / Qiye (RFC 2971 required)
    for (email, expected_id, expected_imap, expected_smtp) in [
        ("dev@163.com", "netease_163", "imap.163.com", "smtp.163.com"),
        (
            "vip@vip.163.com",
            "netease_163",
            "imap.163.com",
            "smtp.163.com",
        ),
        ("vip@188.com", "netease_163", "imap.163.com", "smtp.163.com"),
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
        assert_eq!(profile.region, ProviderRegion::China);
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
    assert_eq!(feishu.region, ProviderRegion::China);
    assert_eq!(feishu.imap_host, "imap.feishu.cn");
    assert_eq!(feishu.smtp_host, "smtp.feishu.cn");

    let lark = ProviderRegistry::detect_by_email("user@larksuite.com")
        .expect("valid")
        .expect("lark");
    assert_eq!(lark.id, "lark");
    assert_eq!(lark.region, ProviderRegion::Overseas);
    assert_eq!(lark.imap_host, "imap.larksuite.com");
    assert_eq!(lark.smtp_host, "smtp.larksuite.com");

    // Sina, Sohu & 139 (GB18030 fallback)
    for (email, expected_id) in [
        ("old@sina.com", "sina"),
        ("old@sohu.com", "sohu"),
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
            sample_envelope(
                10,
                "<10@test>",
                "a@example.com",
                "First",
                "Hello",
                100,
            ),
            sample_envelope(
                11,
                "<11@test>",
                "b@example.com",
                "Second",
                "World",
                200,
            ),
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

#[derive(Default)]
struct MemoryOAuthStore {
    tokens: Mutex<HashMap<String, OAuthTokenSet>>,
    save_calls: AtomicUsize,
}

impl OAuthCredentialBackend for MemoryOAuthStore {
    fn load_token_set(
        &self,
        account_id: &str,
    ) -> Result<Option<OAuthTokenSet>, MailError> {
        let guard = self.tokens.lock().expect("lock memory store");
        Ok(guard.get(account_id).cloned())
    }

    fn save_token_set(
        &self,
        account_id: &str,
        tokens: &OAuthTokenSet,
    ) -> Result<(), MailError> {
        self.save_calls.fetch_add(1, Ordering::SeqCst);
        self.tokens
            .lock()
            .expect("lock memory store")
            .insert(account_id.to_owned(), tokens.clone());
        Ok(())
    }
}

#[derive(Default)]
struct RecordingAuthSink {
    statuses: Mutex<Vec<(String, SyncStatus)>>,
}

impl AccountAuthStateSink for RecordingAuthSink {
    fn mark_auth_status(
        &self,
        account_id: &str,
        status: SyncStatus,
        _reason: Option<&str>,
    ) -> Result<(), MailError> {
        self.statuses
            .lock()
            .expect("lock sink")
            .push((account_id.to_owned(), status));
        Ok(())
    }
}

struct MockOAuthHttp {
    calls: AtomicUsize,
    delay: Duration,
    response: OAuthHttpResponse,
}

impl OAuthHttpClient for MockOAuthHttp {
    fn post_form<'a>(
        &'a self,
        _url: &'a str,
        _form_fields: &'a [(String, String)],
    ) -> BoxOAuthFuture<'a, OAuthHttpResponse> {
        let delay = self.delay;
        let response = self.response.clone();
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            Ok(response)
        })
    }
}

#[tokio::test]
async fn oauth2_pkce_xoauth2_and_single_flight_refresh_coalesce_concurrent_calls()
 {
    let cfg = OAuthProviderConfig::gmail(
        "byo-gmail-client-id",
        "http://127.0.0.1:42100/callback",
    );
    let pkce = PkceSession::generate();
    assert!(format!("{pkce:?}").contains("[REDACTED]"));
    assert!(!format!("{pkce:?}").contains(pkce.code_verifier()));

    let auth_url =
        build_authorization_url(&cfg, &pkce, Some("alice@gmail.com"))
            .expect("auth url");
    assert!(auth_url.contains("code_challenge_method=S256"));
    assert!(auth_url.contains("client_id=byo-gmail-client-id"));
    assert!(auth_url.contains("access_type=offline"));

    verify_oauth_state(pkce.state(), pkce.state()).expect("state matches");
    assert!(verify_oauth_state(pkce.state(), "tampered").is_err());

    // Verify XOAUTH2 SASL exact format.
    let sasl = build_xoauth2_sasl_response("alice@gmail.com", "ya29.token123")
        .expect("xoauth2");
    let decoded = base64::Engine::decode(
        &base64::engine::general_purpose::STANDARD,
        sasl.as_str(),
    )
    .expect("base64 decode");
    assert_eq!(
        decoded,
        b"user=alice@gmail.com\x01auth=Bearer ya29.token123\x01\x01"
    );

    // Code exchange test.
    let exchange_http = MockOAuthHttp {
        calls: AtomicUsize::new(0),
        delay: Duration::ZERO,
        response: OAuthHttpResponse {
            status: 200,
            body: r#"{"access_token":"ya29.init","refresh_token":"1//ref1","expires_in":3600,"token_type":"Bearer"}"#.to_owned(),
        },
    };
    let initial = exchange_authorization_code(
        &exchange_http,
        &cfg,
        &pkce,
        "auth-code-123",
        1_700_000_000,
    )
    .await
    .expect("exchange code");
    assert_eq!(initial.access_token, "ya29.init");
    assert_eq!(initial.refresh_token.as_deref(), Some("1//ref1"));

    // Single-flight refresh: 10 concurrent tasks hit expiring account -> exactly
    // 1 upstream HTTP request and persisted write-back.
    let store = Arc::new(MemoryOAuthStore::default());
    store
        .save_token_set(
            "acc-gmail",
            &OAuthTokenSet {
                access_token: "ya29.stale".to_owned(),
                refresh_token: Some("1//ref1".to_owned()),
                expires_at_epoch: 1_700_000_050,
                token_type: "Bearer".to_owned(),
                scope: None,
            },
        )
        .expect("seed expiring token");
    let initial_saves = store.save_calls.load(Ordering::SeqCst);

    let refresh_http = Arc::new(MockOAuthHttp {
        calls: AtomicUsize::new(0),
        delay: Duration::from_millis(40),
        response: OAuthHttpResponse {
            status: 200,
            body: r#"{"access_token":"ya29.fresh","expires_in":3600,"token_type":"Bearer"}"#.to_owned(),
        },
    });
    let sink = Arc::new(RecordingAuthSink::default());
    let refresher = Arc::new(SingleFlightTokenRefresher::new(
        refresh_http.clone(),
        store.clone(),
        sink.clone(),
    ));

    let mut handles = Vec::new();
    for _ in 0..10 {
        let r = refresher.clone();
        let c = cfg.clone();
        handles.push(tokio::spawn(async move {
            r.get_valid_token("acc-gmail", &c, Some(1_700_000_000))
                .await
        }));
    }
    for h in handles {
        let tok = h.await.expect("join").expect("refreshed token");
        assert_eq!(tok.access_token, "ya29.fresh");
        assert_eq!(tok.refresh_token.as_deref(), Some("1//ref1"));
    }

    assert_eq!(
        refresh_http.calls.load(Ordering::SeqCst),
        1,
        "single-flight must coalesce 10 concurrent refreshes into 1 HTTP call"
    );
    assert_eq!(store.save_calls.load(Ordering::SeqCst), initial_saves + 1);
    let persisted = store
        .load_token_set("acc-gmail")
        .expect("load")
        .expect("present");
    assert_eq!(persisted.access_token, "ya29.fresh");
}

#[tokio::test]
async fn oauth2_invalid_grant_marks_auth_expired_without_retry_loop() {
    let cfg = OAuthProviderConfig::outlook(
        "byo-m365-client-id",
        "http://127.0.0.1:42100/callback",
    );
    let store = Arc::new(MemoryOAuthStore::default());
    store
        .save_token_set(
            "acc-outlook",
            &OAuthTokenSet {
                access_token: "eyJ.expired".to_owned(),
                refresh_token: Some("0.revoked".to_owned()),
                expires_at_epoch: 1_700_000_000,
                token_type: "Bearer".to_owned(),
                scope: None,
            },
        )
        .expect("seed");

    let http = Arc::new(MockOAuthHttp {
        calls: AtomicUsize::new(0),
        delay: Duration::ZERO,
        response: OAuthHttpResponse {
            status: 400,
            body: r#"{"error":"invalid_grant","error_description":"AADSTS70000: refresh token expired"}"#.to_owned(),
        },
    });
    let sink = Arc::new(RecordingAuthSink::default());
    let refresher =
        SingleFlightTokenRefresher::new(http.clone(), store, sink.clone());

    let err1 = refresher
        .get_valid_token("acc-outlook", &cfg, Some(1_700_000_100))
        .await
        .expect_err("must fail with AuthExpired");
    assert!(
        matches!(err1, MailError::AuthExpired(ref id) if id == "acc-outlook")
    );
    assert_eq!(http.calls.load(Ordering::SeqCst), 1);

    // Subsequent calls must short-circuit as AuthExpired without issuing
    // another external HTTP request (zero retry loop).
    let err2 = refresher
        .get_valid_token("acc-outlook", &cfg, Some(1_700_000_200))
        .await
        .expect_err("must stay AuthExpired");
    assert!(matches!(err2, MailError::AuthExpired(_)));
    assert_eq!(http.calls.load(Ordering::SeqCst), 1);

    let recorded = sink.statuses.lock().expect("lock sink").clone();
    assert_eq!(
        recorded,
        vec![("acc-outlook".to_owned(), SyncStatus::AuthExpired)]
    );
}

#[derive(Clone)]
struct MockImapMsg {
    uid: u32,
    modseq: u64,
    flags: String,
    gm_thrid: Option<u64>,
    gm_labels: Vec<String>,
    raw_rfc5322: Vec<u8>,
}

struct MockImapState {
    uid_validity: u32,
    messages: Vec<MockImapMsg>,
    capabilities: Vec<String>,
}

async fn spawn_mock_imap_server(
    state: Arc<Mutex<MockImapState>>,
) -> std::net::SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback");
    let addr = listener.local_addr().expect("local addr");

    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let st = state.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(stream);
                let _ = reader
                    .get_mut()
                    .write_all(b"* OK Tuulik Mock IMAP Ready\r\n")
                    .await;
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
                        let caps =
                            st.lock().expect("lock").capabilities.join(" ");
                        let resp = format!(
                            "* CAPABILITY {caps}\r\n{tag} OK CAPABILITY completed\r\n"
                        );
                        let _ =
                            reader.get_mut().write_all(resp.as_bytes()).await;
                    } else if upper.starts_with("LOGIN ")
                        || upper.starts_with("AUTHENTICATE XOAUTH2 ")
                    {
                        let resp = format!("{tag} OK Authenticated\r\n");
                        let _ =
                            reader.get_mut().write_all(resp.as_bytes()).await;
                    } else if upper.starts_with("LIST ") {
                        let resp = format!(
                            "* LIST (\\HasNoChildren) \"/\" \"INBOX\"\r\n\
                             * LIST (\\HasNoChildren \\Sent) \"/\" \"[Gmail]/Sent Mail\"\r\n\
                             {tag} OK LIST completed\r\n"
                        );
                        let _ =
                            reader.get_mut().write_all(resp.as_bytes()).await;
                    } else if upper.starts_with("SELECT ")
                        || upper.starts_with("EXAMINE ")
                    {
                        let (exists, uidv, uidnext, max_modseq) = {
                            let guard = st.lock().expect("lock");
                            let max_uid = guard
                                .messages
                                .iter()
                                .map(|m| m.uid)
                                .max()
                                .unwrap_or(0);
                            let max_ms = guard
                                .messages
                                .iter()
                                .map(|m| m.modseq)
                                .max()
                                .unwrap_or(1);
                            (
                                guard.messages.len(),
                                guard.uid_validity,
                                max_uid + 1,
                                max_ms,
                            )
                        };
                        let resp = format!(
                            "* {exists} EXISTS\r\n\
                             * OK [UIDVALIDITY {uidv}] UIDs valid\r\n\
                             * OK [UIDNEXT {uidnext}] Predicted next UID\r\n\
                             * OK [HIGHESTMODSEQ {max_modseq}] Highest\r\n\
                             {tag} OK [READ-WRITE] SELECT completed\r\n"
                        );
                        let _ =
                            reader.get_mut().write_all(resp.as_bytes()).await;
                    } else if upper.starts_with("UID FETCH ") {
                        let changed_since: Option<u64> = upper
                            .split("CHANGEDSINCE ")
                            .nth(1)
                            .and_then(|s| s.trim_end_matches(')').parse().ok());
                        let start_uid: u32 = upper
                            .strip_prefix("UID FETCH ")
                            .and_then(|s| s.split(':').next())
                            .and_then(|n| n.parse().ok())
                            .unwrap_or(1);
                        let msgs = st.lock().expect("lock").messages.clone();
                        for (idx, msg) in msgs.iter().enumerate() {
                            let include = if let Some(since) = changed_since {
                                msg.modseq > since
                            } else {
                                msg.uid >= start_uid
                            };
                            if !include {
                                continue;
                            }
                            let mut extra = String::new();
                            if let Some(thrid) = msg.gm_thrid {
                                let _ =
                                    write!(&mut extra, " X-GM-THRID {thrid}");
                            }
                            if !msg.gm_labels.is_empty() {
                                let labels = msg
                                    .gm_labels
                                    .iter()
                                    .map(|l| {
                                        if l.starts_with('\\')
                                            && !l.contains(' ')
                                        {
                                            l.clone()
                                        } else {
                                            let escaped = l
                                                .replace('\\', "\\\\")
                                                .replace('"', "\\\"");
                                            format!("\"{escaped}\"")
                                        }
                                    })
                                    .collect::<Vec<_>>()
                                    .join(" ");
                                let _ = write!(
                                    &mut extra,
                                    " X-GM-LABELS ({labels})"
                                );
                            }
                            let seq = idx + 1;
                            let head = format!(
                                "* {seq} FETCH (UID {} MODSEQ ({}) FLAGS ({}){extra} BODY[] {{{}}}\r\n",
                                msg.uid,
                                msg.modseq,
                                msg.flags,
                                msg.raw_rfc5322.len()
                            );
                            let _ = reader
                                .get_mut()
                                .write_all(head.as_bytes())
                                .await;
                            let _ = reader
                                .get_mut()
                                .write_all(&msg.raw_rfc5322)
                                .await;
                            let _ = reader.get_mut().write_all(b")\r\n").await;
                        }
                        let done = format!("{tag} OK UID FETCH completed\r\n");
                        let _ =
                            reader.get_mut().write_all(done.as_bytes()).await;
                    } else if upper == "LOGOUT" {
                        let resp = format!(
                            "* BYE Closing\r\n{tag} OK LOGOUT completed\r\n"
                        );
                        let _ =
                            reader.get_mut().write_all(resp.as_bytes()).await;
                        break;
                    } else {
                        let resp = format!("{tag} BAD Unsupported command\r\n");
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
async fn imap_sync_handles_initial_incremental_uidvalidity_reset_and_gmail_extensions()
 {
    let raw_msg1 = b"From: Alice <alice@example.com>\r\n\
                     To: bob@gmail.com\r\n\
                     Subject: Phase 2 Sync Test\r\n\
                     Message-ID: <msg1@example.com>\r\n\
                     Date: Thu, 03 Dec 2026 08:00:00 +0000\r\n\
                     Content-Type: text/plain; charset=utf-8\r\n\r\n\
                     Hello from Gmail IMAP!";
    let state = Arc::new(Mutex::new(MockImapState {
        uid_validity: 1001,
        capabilities: vec![
            "IMAP4rev1".to_owned(),
            "AUTH=XOAUTH2".to_owned(),
            "CONDSTORE".to_owned(),
            "X-GM-EXT-1".to_owned(),
        ],
        messages: vec![MockImapMsg {
            uid: 10,
            modseq: 500,
            flags: "\\Seen \\Flagged".to_owned(),
            gm_thrid: Some(1_789_012_345),
            gm_labels: vec!["\\Inbox".to_owned(), "Important".to_owned()],
            raw_rfc5322: raw_msg1.to_vec(),
        }],
    }));

    let addr = spawn_mock_imap_server(state.clone()).await;
    let gmail = ProviderRegistry::by_id("gmail").expect("gmail profile");
    let limiter = AccountConcurrencyLimiter::new();
    let creds = ImapCredentials::XOAuth2 {
        email: "bob@gmail.com".to_owned(),
        access_token: SecretString::new("ya29.mock-access-token"),
    };

    // Verify LIST + folder role normalization.
    {
        let stream =
            tokio::net::TcpStream::connect(addr).await.expect("connect");
        let mut session =
            ImapSession::from_stream(stream).await.expect("greeting");
        session.capability().await.expect("cap");
        assert!(session.has_capability("X-GM-EXT-1"));
        session.authenticate(&creds).await.expect("xoauth2");
        let folders = session
            .list_folders(gmail, str::to_owned)
            .await
            .expect("list");
        assert_eq!(folders.len(), 2);
        assert_eq!(folders[0].role, CanonicalFolderRole::Inbox);
        assert_eq!(folders[1].role, CanonicalFolderRole::Sent);
        session.logout().await.expect("logout");
    }

    // 1. Initial sync fetches UID 10 with Gmail X-GM-THRID and X-GM-LABELS.
    let stream1 = tokio::net::TcpStream::connect(addr)
        .await
        .expect("connect 1");
    let batch1 = sync_imap_stream(
        stream1,
        "acc-gmail",
        gmail,
        &creds,
        &SyncCheckpoint {
            folder: "INBOX".to_owned(),
            uid_validity: None,
            highest_modseq: None,
            last_seen_uid: 0,
        },
        &limiter,
        None,
    )
    .await
    .expect("initial sync");

    assert!(!batch1.uid_validity_reset);
    assert_eq!(batch1.messages.len(), 1);
    assert_eq!(batch1.messages[0].remote_uid, 10);
    assert_eq!(
        batch1.messages[0].thread_id.as_deref(),
        Some("gm-1789012345")
    );
    assert_eq!(
        batch1.messages[0].gmail_labels,
        vec!["\\Inbox", "Important"]
    );
    assert!(batch1.messages[0].is_read);
    assert!(batch1.messages[0].is_starred);
    assert_eq!(batch1.next_checkpoint.uid_validity, Some(1001));
    assert_eq!(batch1.next_checkpoint.last_seen_uid, 10);
    assert_eq!(batch1.next_checkpoint.highest_modseq, Some(500));

    // 2. Incremental sync catches up only newly arrived UID 11 via CONDSTORE.
    let raw_msg2 = b"From: Carol <carol@example.com>\r\n\
                     To: bob@gmail.com\r\n\
                     Subject: Delta Mail\r\n\
                     Message-ID: <msg2@example.com>\r\n\
                     Content-Type: text/plain; charset=utf-8\r\n\r\n\
                     Incremental body.";
    state.lock().expect("lock").messages.push(MockImapMsg {
        uid: 11,
        modseq: 510,
        flags: String::new(),
        gm_thrid: Some(1_789_012_346),
        gm_labels: vec!["\\Inbox".to_owned()],
        raw_rfc5322: raw_msg2.to_vec(),
    });

    let stream2 = tokio::net::TcpStream::connect(addr)
        .await
        .expect("connect 2");
    let batch2 = sync_imap_stream(
        stream2,
        "acc-gmail",
        gmail,
        &creds,
        &batch1.next_checkpoint,
        &limiter,
        None,
    )
    .await
    .expect("incremental sync");
    assert!(!batch2.uid_validity_reset);
    assert_eq!(batch2.messages.len(), 1);
    assert_eq!(batch2.messages[0].remote_uid, 11);
    assert_eq!(batch2.next_checkpoint.last_seen_uid, 11);
    assert_eq!(batch2.next_checkpoint.highest_modseq, Some(510));

    // 3. UIDVALIDITY change triggers automatic cursor reset and full rebuild.
    {
        let mut guard = state.lock().expect("lock");
        guard.uid_validity = 2002;
        guard.messages = vec![MockImapMsg {
            uid: 1,
            modseq: 10,
            flags: String::new(),
            gm_thrid: Some(9_000_000_001),
            gm_labels: vec!["\\Inbox".to_owned()],
            raw_rfc5322: raw_msg2.to_vec(),
        }];
    }

    let stream3 = tokio::net::TcpStream::connect(addr)
        .await
        .expect("connect 3");
    let batch3 = sync_imap_stream(
        stream3,
        "acc-gmail",
        gmail,
        &creds,
        &batch2.next_checkpoint,
        &limiter,
        None,
    )
    .await
    .expect("uidvalidity rebuild");
    assert!(batch3.uid_validity_reset);
    assert_eq!(batch3.messages.len(), 1);
    assert_eq!(batch3.messages[0].remote_uid, 1);
    assert_eq!(batch3.next_checkpoint.uid_validity, Some(2002));
    assert_eq!(batch3.next_checkpoint.last_seen_uid, 1);
}

#[tokio::test]
async fn oauth2_single_flight_recovers_after_leader_cancellation() {
    struct CancelOnceHttp {
        calls: AtomicUsize,
        started: Arc<Mutex<Option<tokio::sync::oneshot::Sender<()>>>>,
    }

    impl OAuthHttpClient for CancelOnceHttp {
        fn post_form<'a>(
            &'a self,
            _url: &'a str,
            _form_fields: &'a [(String, String)],
        ) -> BoxOAuthFuture<'a, OAuthHttpResponse> {
            Box::pin(async move {
                let n = self.calls.fetch_add(1, Ordering::SeqCst);
                if n == 0 {
                    let tx = self.started.lock().expect("lock").take();
                    if let Some(tx) = tx {
                        let _ = tx.send(());
                    }
                    // Simulate a stalled leader HTTP request that gets aborted.
                    tokio::time::sleep(Duration::from_secs(30)).await;
                }
                Ok(OAuthHttpResponse {
                    status: 200,
                    body: r#"{"access_token":"ya29.recovered","expires_in":3600,"token_type":"Bearer"}"#.to_owned(),
                })
            })
        }
    }

    let cfg = OAuthProviderConfig::gmail(
        "byo-client",
        "http://127.0.0.1:42100/callback",
    );
    let store = Arc::new(MemoryOAuthStore::default());
    store
        .save_token_set(
            "acc-cancel",
            &OAuthTokenSet {
                access_token: "ya29.stale".to_owned(),
                refresh_token: Some("1//ref-cancel".to_owned()),
                expires_at_epoch: 1_700_000_010,
                token_type: "Bearer".to_owned(),
                scope: None,
            },
        )
        .expect("seed");

    let (started_tx, started_rx) = tokio::sync::oneshot::channel::<()>();
    let started_slot = Arc::new(Mutex::new(Some(started_tx)));

    let http = Arc::new(CancelOnceHttp {
        calls: AtomicUsize::new(0),
        started: started_slot,
    });
    let sink = Arc::new(RecordingAuthSink::default());
    let refresher =
        Arc::new(SingleFlightTokenRefresher::new(http.clone(), store, sink));

    let r1 = refresher.clone();
    let c1 = cfg.clone();
    let leader_handle = tokio::spawn(async move {
        r1.get_valid_token("acc-cancel", &c1, Some(1_700_000_000))
            .await
    });

    started_rx.await.expect("leader entered HTTP call");
    // Cancel/abort leader mid-flight; Drop guard must clear `in_flight`.
    leader_handle.abort();
    let _ = leader_handle.await;

    // Next caller must elect a fresh leader and complete successfully (never
    // poisoned or hanging).
    let recovered = tokio::time::timeout(
        Duration::from_secs(1),
        refresher.get_valid_token("acc-cancel", &cfg, Some(1_700_000_000)),
    )
    .await
    .expect("must not hang after cancelled leader")
    .expect("recovery refresh succeeds");
    assert_eq!(recovered.access_token, "ya29.recovered");
    assert_eq!(http.calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn imap_session_handles_status_braces_trailing_label_literals_windows_and_timeouts()
 {
    // 1. Status line ending in `{123}`, trailing non-ASCII X-GM-LABELS literal
    //    AFTER BODY[] literal, and multi-window UID FETCH (7 msgs, window=3).
    let fetch_ranges = Arc::new(Mutex::new(Vec::<String>::new()));
    let ranges_server = fetch_ranges.clone();

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback");
    let addr = listener.local_addr().expect("local addr");

    tokio::spawn(async move {
        if let Ok((stream, _)) = listener.accept().await {
            let mut reader = BufReader::new(stream);
            let _ = reader.get_mut().write_all(b"* OK Welcome {123}\r\n").await;
            let mut line = String::new();
            while reader.read_line(&mut line).await.unwrap_or(0) > 0 {
                let trimmed = line.trim().to_owned();
                line.clear();
                let mut parts = trimmed.splitn(2, ' ');
                let tag = parts.next().unwrap_or("T0").to_owned();
                let cmd = parts.next().unwrap_or("").to_owned();
                let upper = cmd.to_ascii_uppercase();

                if upper == "CAPABILITY" {
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!(
                                "* OK Status with braces {{999}}\r\n\
                                 * CAPABILITY IMAP4rev1 X-GM-EXT-1\r\n\
                                 {tag} OK CAPABILITY completed\r\n"
                            )
                            .as_bytes(),
                        )
                        .await;
                } else if upper.starts_with("LOGIN ") {
                    let _ = reader
                        .get_mut()
                        .write_all(format!("{tag} OK LOGIN ok\r\n").as_bytes())
                        .await;
                } else if upper.starts_with("SELECT ") {
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!(
                                "* 7 EXISTS\r\n\
                                 * OK [UIDVALIDITY 777] Valid {{42}}\r\n\
                                 * OK [UIDNEXT 8] Next\r\n\
                                 {tag} OK SELECT completed\r\n"
                            )
                            .as_bytes(),
                        )
                        .await;
                } else if upper.starts_with("UID SEARCH ") {
                    let start_uid: u32 = upper
                        .split("UID ")
                        .last()
                        .and_then(|s| s.split(':').next())
                        .and_then(|n| n.parse().ok())
                        .unwrap_or(1);
                    let list: String = (start_uid..=7)
                        .map(|u| u.to_string())
                        .collect::<Vec<_>>()
                        .join(" ");
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!(
                                "* SEARCH {list}\r\n{tag} OK UID SEARCH completed\r\n"
                            )
                            .as_bytes(),
                        )
                        .await;
                } else if upper.starts_with("UID FETCH ") {
                    let range_tok = cmd
                        .strip_prefix("UID FETCH ")
                        .and_then(|s| s.split_whitespace().next())
                        .unwrap_or("")
                        .to_owned();
                    ranges_server.lock().expect("lock").push(range_tok.clone());
                    let mut uids_to_send = Vec::new();
                    for part in range_tok.split(',') {
                        if let Some((a, b)) = part.split_once(':') {
                            let s = a.parse::<u32>().unwrap_or(1);
                            let e = b.parse::<u32>().unwrap_or(s);
                            uids_to_send.extend(s..=e);
                        } else if let Ok(single) = part.parse::<u32>() {
                            uids_to_send.push(single);
                        }
                    }
                    let label_bytes = "重要标签".as_bytes();
                    for uid in uids_to_send {
                        let raw_mail = format!(
                            "From: sender{uid}@example.com\r\n\
                             Subject: Msg #{uid}\r\n\
                             Content-Type: text/plain; charset=utf-8\r\n\r\n\
                             Body for UID {uid}"
                        );
                        // Send BODY[] literal FIRST, then non-ASCII X-GM-LABELS
                        // literal AFTER it to prove attribute-associated
                        // literal extraction!
                        let head = format!(
                            "* {uid} FETCH (UID {uid} FLAGS () BODY[] {{{}}}\r\n",
                            raw_mail.len()
                        );
                        let _ =
                            reader.get_mut().write_all(head.as_bytes()).await;
                        let _ = reader
                            .get_mut()
                            .write_all(raw_mail.as_bytes())
                            .await;
                        let tail = format!(
                            " X-GM-THRID {} X-GM-LABELS (\\Inbox {{{}}}\r\n",
                            9000 + u64::from(uid),
                            label_bytes.len()
                        );
                        let _ =
                            reader.get_mut().write_all(tail.as_bytes()).await;
                        let _ = reader.get_mut().write_all(label_bytes).await;
                        let _ = reader.get_mut().write_all(b"))\r\n").await;
                    }
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!("{tag} OK UID FETCH completed\r\n")
                                .as_bytes(),
                        )
                        .await;
                } else if upper == "LOGOUT" {
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!("* BYE\r\n{tag} OK LOGOUT\r\n").as_bytes(),
                        )
                        .await;
                    break;
                }
            }
        }
    });

    let gmail = ProviderRegistry::by_id("gmail").expect("gmail");
    let stream = tokio::net::TcpStream::connect(addr).await.expect("connect");
    let mut session =
        ImapSession::from_stream_with_timeout(stream, Duration::from_secs(2))
            .await
            .expect("greeting with braces");
    session.set_fetch_window_size(3);
    session.capability().await.expect("cap with braces");
    session
        .authenticate(&ImapCredentials::Password {
            username: "u@gmail.com".to_owned(),
            password: SecretString::new("pass"),
        })
        .await
        .expect("login");

    let batch = session
        .sync_folder(
            gmail,
            &SyncCheckpoint {
                folder: "INBOX".to_owned(),
                uid_validity: None,
                highest_modseq: None,
                last_seen_uid: 0,
            },
            None,
        )
        .await
        .expect("windowed sync");
    assert_eq!(*fetch_ranges.lock().expect("lock"), vec!["1:3", "4:6", "7"]);
    assert_eq!(batch.messages.len(), 7);
    assert_eq!(batch.messages[0].subject, "Msg #1");
    assert!(batch.messages[0].body_text.contains("Body for UID 1"));
    assert_eq!(batch.messages[0].gmail_labels, vec!["\\Inbox", "重要标签"]);
    assert_eq!(batch.next_checkpoint.last_seen_uid, 7);

    // 2. Hung IMAP server triggers bounded I/O timeout and releases permit.
    let hang_listener =
        TcpListener::bind("127.0.0.1:0").await.expect("bind hang");
    let hang_addr = hang_listener.local_addr().expect("hang addr");
    tokio::spawn(async move {
        if let Ok((_stream, _)) = hang_listener.accept().await {
            // Never send greeting; hold connection open.
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
    });

    let limiter = AccountConcurrencyLimiter::new();
    let permit = limiter.acquire("acc-hang", 2).await.expect("permit");
    let hang_stream = tokio::net::TcpStream::connect(hang_addr)
        .await
        .expect("connect hang");
    let timeout_res = ImapSession::from_stream_with_timeout(
        hang_stream,
        Duration::from_millis(60),
    )
    .await;
    drop(permit);
    assert!(matches!(timeout_res, Err(MailError::Transport(_))));
    assert_eq!(limiter.available_permits("acc-hang").await, Some(2));
}

#[tokio::test]
async fn imap_auth_distinguishes_transient_and_rate_limit_from_auth_expired() {
    for (server_reply, expect_kind) in [
        ("NO [UNAVAILABLE] Temporary backend outage", "transport"),
        ("NO Too many simultaneous connections", "transport"),
        ("BAD Unrecognized command syntax", "protocol"),
        (
            "NO [AUTHENTICATIONFAILED] Invalid credentials",
            "auth_expired",
        ),
    ] {
        let reply = server_reply.to_owned();
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind auth mock");
        let addr = listener.local_addr().expect("addr");

        tokio::spawn(async move {
            if let Ok((stream, _)) = listener.accept().await {
                let mut reader = BufReader::new(stream);
                let _ = reader.get_mut().write_all(b"* OK Ready\r\n").await;
                let mut line = String::new();
                if reader.read_line(&mut line).await.unwrap_or(0) > 0 {
                    let tag = line.split_whitespace().next().unwrap_or("T0001");
                    let _ = reader
                        .get_mut()
                        .write_all(format!("{tag} {reply}\r\n").as_bytes())
                        .await;
                }
            }
        });

        let stream =
            tokio::net::TcpStream::connect(addr).await.expect("connect");
        let mut session = ImapSession::from_stream_with_timeout(
            stream,
            Duration::from_secs(2),
        )
        .await
        .expect("greeting");
        let err = session
            .authenticate(&ImapCredentials::Password {
                username: "user@example.com".to_owned(),
                password: SecretString::new("secret"),
            })
            .await
            .expect_err("auth must fail");

        match expect_kind {
            "transport" => assert!(
                matches!(err, MailError::Transport(_)),
                "expected Transport for `{server_reply}`, got {err:?}"
            ),
            "protocol" => assert!(
                matches!(err, MailError::Protocol(_)),
                "expected Protocol for `{server_reply}`, got {err:?}"
            ),
            "auth_expired" => assert!(
                matches!(err, MailError::AuthExpired(_)),
                "expected AuthExpired for `{server_reply}`, got {err:?}"
            ),
            _ => unreachable!(),
        }
    }
}

#[tokio::test]
async fn sparse_large_uidnext_mailbox_uses_uid_search_to_avoid_empty_windows() {
    let search_cmds = Arc::new(Mutex::new(Vec::<String>::new()));
    let fetch_sets = Arc::new(Mutex::new(Vec::<String>::new()));
    let search_srv = search_cmds.clone();
    let fetch_srv = fetch_sets.clone();

    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind sparse mock");
    let addr = listener.local_addr().expect("addr");

    tokio::spawn(async move {
        if let Ok((stream, _)) = listener.accept().await {
            let mut reader = BufReader::new(stream);
            let _ = reader.get_mut().write_all(b"* OK Sparse IMAP\r\n").await;
            let mut line = String::new();
            while reader.read_line(&mut line).await.unwrap_or(0) > 0 {
                let trimmed = line.trim().to_owned();
                line.clear();
                let mut parts = trimmed.splitn(2, ' ');
                let tag = parts.next().unwrap_or("T0").to_owned();
                let cmd = parts.next().unwrap_or("").to_owned();
                let upper = cmd.to_ascii_uppercase();

                if upper == "CAPABILITY" {
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!(
                                "* CAPABILITY IMAP4rev1 IDLE\r\n\
                                 {tag} OK CAPABILITY completed\r\n"
                            )
                            .as_bytes(),
                        )
                        .await;
                } else if upper.starts_with("LOGIN ") {
                    let _ = reader
                        .get_mut()
                        .write_all(format!("{tag} OK LOGIN ok\r\n").as_bytes())
                        .await;
                } else if upper.starts_with("SELECT ") {
                    // Sparse mailbox: UIDNEXT is 1,000,000 but only 4 messages
                    // actually exist!
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!(
                                "* 4 EXISTS\r\n\
                                 * OK [UIDVALIDITY 8888] Valid\r\n\
                                 * OK [UIDNEXT 1000000] Next\r\n\
                                 {tag} OK SELECT completed\r\n"
                            )
                            .as_bytes(),
                        )
                        .await;
                } else if upper.starts_with("UID SEARCH ") {
                    search_srv.lock().expect("lock").push(cmd.clone());
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!(
                                "* SEARCH 42 500000 500001 999999\r\n\
                                 {tag} OK UID SEARCH completed\r\n"
                            )
                            .as_bytes(),
                        )
                        .await;
                } else if upper.starts_with("UID FETCH ") {
                    let seq_set = cmd
                        .strip_prefix("UID FETCH ")
                        .and_then(|s| s.split_whitespace().next())
                        .unwrap_or("")
                        .to_owned();
                    fetch_srv.lock().expect("lock").push(seq_set.clone());
                    let mut uids = Vec::new();
                    for part in seq_set.split(',') {
                        if let Some((a, b)) = part.split_once(':') {
                            let s = a.parse::<u32>().unwrap_or(0);
                            let e = b.parse::<u32>().unwrap_or(s);
                            uids.extend(s..=e);
                        } else if let Ok(single) = part.parse::<u32>() {
                            uids.push(single);
                        }
                    }
                    for (idx, uid) in uids.into_iter().enumerate() {
                        let raw = format!(
                            "From: sparse{uid}@example.com\r\n\
                             Subject: Sparse UID {uid}\r\n\
                             Content-Type: text/plain; charset=utf-8\r\n\r\n\
                             Body {uid}"
                        );
                        let head = format!(
                            "* {} FETCH (UID {uid} FLAGS () BODY[] {{{}}}\r\n",
                            idx + 1,
                            raw.len()
                        );
                        let _ =
                            reader.get_mut().write_all(head.as_bytes()).await;
                        let _ =
                            reader.get_mut().write_all(raw.as_bytes()).await;
                        let _ = reader.get_mut().write_all(b")\r\n").await;
                    }
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!("{tag} OK UID FETCH completed\r\n")
                                .as_bytes(),
                        )
                        .await;
                } else if upper == "LOGOUT" {
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!("* BYE\r\n{tag} OK LOGOUT\r\n").as_bytes(),
                        )
                        .await;
                    break;
                }
            }
        }
    });

    let gmail = ProviderRegistry::by_id("gmail").expect("gmail");
    let stream = tokio::net::TcpStream::connect(addr).await.expect("connect");
    let mut session =
        ImapSession::from_stream_with_timeout(stream, Duration::from_secs(2))
            .await
            .expect("greeting");
    session.set_fetch_window_size(3);
    session.capability().await.expect("cap");
    session
        .authenticate(&ImapCredentials::Password {
            username: "sparse@gmail.com".to_owned(),
            password: SecretString::new("pass"),
        })
        .await
        .expect("login");

    let batch = session
        .sync_folder(
            gmail,
            &SyncCheckpoint {
                folder: "INBOX".to_owned(),
                uid_validity: None,
                highest_modseq: None,
                last_seen_uid: 0,
            },
            None,
        )
        .await
        .expect("sparse sync");

    assert_eq!(
        *search_cmds.lock().expect("lock"),
        vec!["UID SEARCH UID 1:*"]
    );
    // Window size 3 splits 4 sparse UIDs into 2 compressed sequence sets,
    // instead of ~333,333 empty arithmetic windows!
    assert_eq!(
        *fetch_sets.lock().expect("lock"),
        vec!["42,500000:500001", "999999"]
    );
    assert_eq!(batch.messages.len(), 4);
    assert_eq!(
        batch
            .messages
            .iter()
            .map(|m| m.remote_uid)
            .collect::<Vec<_>>(),
        vec![42, 500_000, 500_001, 999_999]
    );
    assert_eq!(batch.next_checkpoint.last_seen_uid, 999_999);
}

#[tokio::test]
async fn imap_single_command_literal_budget_fails_closed_before_allocation() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    tokio::spawn(async move {
        if let Ok((stream, _)) = listener.accept().await {
            let mut reader = BufReader::new(stream);
            let _ = reader.get_mut().write_all(b"* OK Ready\r\n").await;
            let mut line = String::new();
            while reader.read_line(&mut line).await.unwrap_or(0) > 0 {
                let tag =
                    line.split_whitespace().next().unwrap_or("T0").to_owned();
                let upper = line.to_ascii_uppercase();
                line.clear();
                if upper.contains("CAPABILITY") {
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!("* CAPABILITY IMAP4rev1\r\n{tag} OK\r\n")
                                .as_bytes(),
                        )
                        .await;
                } else if upper.contains("SELECT ") {
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!(
                                "* 3 EXISTS\r\n* OK [UIDVALIDITY 1]\r\n* OK [UIDNEXT 4]\r\n{tag} OK\r\n"
                            )
                            .as_bytes(),
                        )
                        .await;
                } else if upper.contains("UID SEARCH") {
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!("* SEARCH 1 2 3\r\n{tag} OK\r\n")
                                .as_bytes(),
                        )
                        .await;
                } else if upper.contains("UID FETCH") {
                    // Send two 25 MiB payloads (50 MiB total <= 64 MiB), then
                    // advertise a 3rd 20 MiB literal (70 MiB > 64 MiB) WITHOUT
                    // writing its bytes. Pre-allocation budget enforcement MUST
                    // reject immediately with `MailError::Protocol` instead of
                    // allocating or blocking for 20 MiB.
                    let chunk = vec![b'a'; 25 * 1024 * 1024];
                    for uid in [1_u32, 2_u32] {
                        let hdr = format!(
                            "* {uid} FETCH (UID {uid} FLAGS () BODY[] {{{}}}\r\n",
                            chunk.len()
                        );
                        if reader
                            .get_mut()
                            .write_all(hdr.as_bytes())
                            .await
                            .is_err()
                            || reader.get_mut().write_all(&chunk).await.is_err()
                            || reader
                                .get_mut()
                                .write_all(b")\r\n")
                                .await
                                .is_err()
                        {
                            break;
                        }
                    }
                    let over = format!(
                        "* 3 FETCH (UID 3 FLAGS () BODY[] {{{}}}\r\n",
                        20 * 1024 * 1024
                    );
                    let _ = reader.get_mut().write_all(over.as_bytes()).await;
                    let _ = reader.get_mut().flush().await;
                    tokio::time::sleep(Duration::from_secs(2)).await;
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

    let gmail = ProviderRegistry::by_id("gmail").expect("gmail");
    let stream = tokio::net::TcpStream::connect(addr).await.expect("connect");
    let mut session =
        ImapSession::from_stream_with_timeout(stream, Duration::from_secs(5))
            .await
            .expect("greeting");
    session.capability().await.expect("cap");

    let err = session
        .sync_folder(
            gmail,
            &SyncCheckpoint {
                folder: "INBOX".to_owned(),
                uid_validity: None,
                highest_modseq: None,
                last_seen_uid: 0,
            },
            None,
        )
        .await
        .expect_err(
            "exceeding 64 MiB single-command literal budget must fail closed",
        );
    assert!(
        matches!(
            err,
            MailError::Protocol(ref msg)
                if msg.contains("exceeded") && msg.contains("ceiling")
        ),
        "expected Protocol budget ceiling error before allocation, got {err:?}"
    );
}

#[tokio::test]
async fn imap_condstore_uses_uid_search_modseq_and_oversized_search_falls_back()
{
    // Part 1: Verify CONDSTORE uses `UID SEARCH MODSEQ <modseq+1>` (not `1:*`).
    let search_cmds = Arc::new(Mutex::new(Vec::<String>::new()));
    let search_srv = search_cmds.clone();

    let listener1 = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr1 = listener1.local_addr().expect("addr");
    tokio::spawn(async move {
        if let Ok((stream, _)) = listener1.accept().await {
            let mut reader = BufReader::new(stream);
            let _ = reader.get_mut().write_all(b"* OK Ready\r\n").await;
            let mut line = String::new();
            while reader.read_line(&mut line).await.unwrap_or(0) > 0 {
                let trimmed = line.trim().to_owned();
                line.clear();
                let mut parts = trimmed.splitn(2, ' ');
                let tag = parts.next().unwrap_or("T0").to_owned();
                let cmd = parts.next().unwrap_or("").to_owned();
                let upper = cmd.to_ascii_uppercase();
                if upper == "CAPABILITY" {
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!(
                                "* CAPABILITY IMAP4rev1 CONDSTORE\r\n{tag} OK\r\n"
                            )
                            .as_bytes(),
                        )
                        .await;
                } else if upper.starts_with("SELECT ") {
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!(
                                "* 5 EXISTS\r\n* OK [UIDVALIDITY 7]\r\n* OK [UIDNEXT 10]\r\n* OK [HIGHESTMODSEQ 55]\r\n{tag} OK\r\n"
                            )
                            .as_bytes(),
                        )
                        .await;
                } else if upper.starts_with("UID SEARCH ") {
                    search_srv.lock().expect("lock").push(cmd);
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!("* SEARCH 9\r\n{tag} OK\r\n").as_bytes(),
                        )
                        .await;
                } else if upper.starts_with("UID FETCH ") {
                    let raw =
                        "From: a@example.com\r\nSubject: Modseq\r\n\r\nHi";
                    let resp = format!(
                        "* 5 FETCH (UID 9 MODSEQ (55) FLAGS () BODY[] {{{}}}\r\n{raw})\r\n{tag} OK\r\n",
                        raw.len()
                    );
                    let _ = reader.get_mut().write_all(resp.as_bytes()).await;
                } else {
                    let _ = reader
                        .get_mut()
                        .write_all(format!("{tag} OK\r\n").as_bytes())
                        .await;
                }
            }
        }
    });

    let gmail = ProviderRegistry::by_id("gmail").expect("gmail");
    let mut sess1 = ImapSession::from_stream_with_timeout(
        tokio::net::TcpStream::connect(addr1).await.expect("c1"),
        Duration::from_secs(2),
    )
    .await
    .expect("g1");
    sess1.capability().await.expect("cap1");
    let batch1 = sess1
        .sync_folder(
            gmail,
            &SyncCheckpoint {
                folder: "INBOX".to_owned(),
                uid_validity: Some(7),
                highest_modseq: Some(50),
                last_seen_uid: 8,
            },
            None,
        )
        .await
        .expect("condstore sync");
    assert_eq!(
        *search_cmds.lock().expect("lock"),
        vec!["UID SEARCH MODSEQ 51"]
    );
    assert_eq!(batch1.messages.len(), 1);
    assert_eq!(batch1.messages[0].remote_uid, 9);

    // Part 2: Oversized (> 1 MiB) `* SEARCH` response drains cleanly and falls
    // back to UIDNEXT-windowed `UID FETCH` without stream corruption.
    let listener2 = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr2 = listener2.local_addr().expect("addr");
    tokio::spawn(async move {
        if let Ok((stream, _)) = listener2.accept().await {
            let mut reader = BufReader::new(stream);
            let _ = reader.get_mut().write_all(b"* OK Ready\r\n").await;
            let mut line = String::new();
            while reader.read_line(&mut line).await.unwrap_or(0) > 0 {
                let trimmed = line.trim().to_owned();
                line.clear();
                let mut parts = trimmed.splitn(2, ' ');
                let tag = parts.next().unwrap_or("T0").to_owned();
                let cmd = parts.next().unwrap_or("").to_owned();
                let upper = cmd.to_ascii_uppercase();
                if upper == "CAPABILITY" {
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!("* CAPABILITY IMAP4rev1\r\n{tag} OK\r\n")
                                .as_bytes(),
                        )
                        .await;
                } else if upper.starts_with("SELECT ") {
                    let _ = reader
                        .get_mut()
                        .write_all(
                            format!(
                                "* 1 EXISTS\r\n* OK [UIDVALIDITY 9]\r\n* OK [UIDNEXT 3]\r\n{tag} OK\r\n"
                            )
                            .as_bytes(),
                        )
                        .await;
                } else if upper.starts_with("UID SEARCH ") {
                    // Emit a > 1 MiB `* SEARCH` line followed by tagged OK.
                    let mut giant = String::from("* SEARCH");
                    while giant.len() <= 1_100_000 {
                        giant.push_str(" 123456");
                    }
                    giant.push_str("\r\n");
                    let _ = reader.get_mut().write_all(giant.as_bytes()).await;
                    let _ = reader
                        .get_mut()
                        .write_all(format!("{tag} OK SEARCH\r\n").as_bytes())
                        .await;
                } else if upper.starts_with("UID FETCH ") {
                    let raw = "From: fallback@example.com\r\nSubject: Fallback\r\n\r\nOK";
                    let resp = format!(
                        "* 1 FETCH (UID 2 FLAGS () BODY[] {{{}}}\r\n{raw})\r\n{tag} OK\r\n",
                        raw.len()
                    );
                    let _ = reader.get_mut().write_all(resp.as_bytes()).await;
                } else {
                    let _ = reader
                        .get_mut()
                        .write_all(format!("{tag} OK\r\n").as_bytes())
                        .await;
                }
            }
        }
    });

    let mut sess2 = ImapSession::from_stream_with_timeout(
        tokio::net::TcpStream::connect(addr2).await.expect("c2"),
        Duration::from_secs(5),
    )
    .await
    .expect("g2");
    sess2.capability().await.expect("cap2");
    let batch2 = sess2
        .sync_folder(
            gmail,
            &SyncCheckpoint {
                folder: "INBOX".to_owned(),
                uid_validity: Some(9),
                highest_modseq: None,
                last_seen_uid: 1,
            },
            None,
        )
        .await
        .expect("oversized SEARCH must fall back cleanly to UID FETCH");
    assert_eq!(batch2.messages.len(), 1);
    assert_eq!(batch2.messages[0].remote_uid, 2);
}

#[test]
fn all_builtin_and_custom_providers_expose_auth_modes_and_help_urls() {
    let all = ProviderRegistry::all();
    assert_eq!(
        all.len(),
        18,
        "all 18 built-in providers must be registered"
    );

    for profile in all {
        let dto = profile.to_detection_dto();
        assert!(
            !dto.supported_auth_modes.is_empty(),
            "{} must expose supported_auth_modes",
            profile.id
        );
        assert_eq!(dto.supported_auth_modes, profile.auth_modes);
        assert_eq!(
            dto.oauth_supported,
            profile.auth_modes.contains(&AuthMode::Oauth2Pkce),
            "{} oauth_supported mismatch",
            profile.id
        );
        let help = dto
            .auth_help_url
            .as_deref()
            .expect("built-in provider must include official auth_help_url");
        assert!(
            help.starts_with("https://"),
            "{} auth_help_url must use https: {help}",
            profile.id
        );
    }

    let custom =
        ProviderRegistry::detect_provider_dto("alice@unknown-corp.example")
            .expect("custom detection");
    assert_eq!(custom.provider_id, "custom");
    assert_eq!(
        custom.supported_auth_modes,
        vec![AuthMode::AppPassword, AuthMode::BasicTls]
    );
    assert!(!custom.oauth_supported);
    assert!(custom.auth_help_url.is_none());
}

#[tokio::test]
async fn probe_imap_connection_stream_verifies_capabilities_and_redacts_secrets()
 {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    let seen_id = Arc::new(Mutex::new(false));
    let seen_id_srv = seen_id.clone();

    tokio::spawn(async move {
        for attempt in 0..3 {
            let Ok((sock, _)) = listener.accept().await else {
                break;
            };
            let seen_flag = seen_id_srv.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(sock);
                if attempt == 2 {
                    let _ = reader
                        .get_mut()
                        .write_all(b"* BAD server unavailable\r\n")
                        .await;
                    return;
                }
                let _ = reader
                    .get_mut()
                    .write_all(b"* OK [CAPABILITY IMAP4rev1 AUTH=PLAIN] Mock IMAP ready\r\n")
                    .await;
                let mut line = String::new();
                loop {
                    line.clear();
                    let n = reader.read_line(&mut line).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    let mut parts = line.trim_end().splitn(2, ' ');
                    let tag = parts.next().unwrap_or("");
                    let cmd = parts.next().unwrap_or("");
                    let upper = cmd.to_ascii_uppercase();
                    if upper == "CAPABILITY" {
                        let caps = if attempt == 0 {
                            "* CAPABILITY IMAP4rev1 IDLE CONDSTORE\r\n"
                        } else {
                            "* CAPABILITY IMAP4rev1\r\n"
                        };
                        let _ =
                            reader.get_mut().write_all(caps.as_bytes()).await;
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!("{tag} OK CAPABILITY completed\r\n")
                                    .as_bytes(),
                            )
                            .await;
                    } else if upper.starts_with("LOGIN ") {
                        if attempt == 0 {
                            let _ = reader
                                .get_mut()
                                .write_all(format!("{tag} OK [CAPABILITY IMAP4rev1 IDLE CONDSTORE MOVE] Logged in\r\n").as_bytes())
                                .await;
                        } else {
                            let _ = reader
                                .get_mut()
                                .write_all(format!("{tag} NO [AUTHENTICATIONFAILED] Invalid credentials\r\n").as_bytes())
                                .await;
                        }
                    } else if upper.starts_with("ID ") {
                        *seen_flag.lock().expect("lock") = true;
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!("{tag} OK ID completed\r\n").as_bytes(),
                            )
                            .await;
                    } else if upper == "LOGOUT" {
                        let _ = reader
                            .get_mut()
                            .write_all(
                                format!("* BYE closing\r\n{tag} OK LOGOUT\r\n")
                                    .as_bytes(),
                            )
                            .await;
                        break;
                    }
                }
            });
        }
    });

    let netease = ProviderRegistry::by_id("netease_163").expect("163");
    let creds = ImapCredentials::Password {
        username: "alice@163.com".to_owned(),
        password: SecretString::new("super-secret-auth-code-99"),
    };
    let stream1 = tokio::net::TcpStream::connect(addr)
        .await
        .expect("connect 1");
    let caps = probe_imap_connection_stream(
        stream1,
        netease,
        &creds,
        Duration::from_secs(5),
    )
    .await
    .expect("probe should succeed");
    assert!(
        *seen_id.lock().expect("lock"),
        "RFC 2971 ID must be sent for 163"
    );
    assert!(caps.contains(&"IMAP4REV1".to_owned()));
    assert!(caps.contains(&"CONDSTORE".to_owned()));
    assert!(caps.contains(&"MOVE".to_owned()));

    let stream2 = tokio::net::TcpStream::connect(addr)
        .await
        .expect("connect 2");
    let err = probe_imap_connection_stream(
        stream2,
        netease,
        &creds,
        Duration::from_secs(5),
    )
    .await
    .expect_err("bad creds must fail");
    assert!(
        !err.to_string().contains("super-secret-auth-code-99"),
        "IMAP error must never leak secret password"
    );

    let stream3 = tokio::net::TcpStream::connect(addr)
        .await
        .expect("connect 3");
    let bad_greeting_err = probe_imap_connection_stream(
        stream3,
        netease,
        &creds,
        Duration::from_secs(5),
    )
    .await
    .expect_err("bad greeting must fail");
    assert!(
        bad_greeting_err
            .to_string()
            .contains("unexpected IMAP greeting")
    );
}

#[test]
fn oauth_pkce_s256_client_secret_redaction_and_id_token_extraction() {
    // RFC 7636 Appendix B test vector.
    let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
    let expected_challenge = "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM";
    assert_eq!(compute_s256_challenge(verifier), expected_challenge);
    let pkce = PkceSession::from_parts(verifier, "state-123").expect("pkce");
    assert_eq!(pkce.code_challenge(), expected_challenge);

    for provider in ["gmail", "outlook", "yahoo", "feishu", "lark"] {
        let cfg = OAuthProviderConfig::for_provider(
            provider,
            "client-id-abc",
            Some("top-secret-client-val".to_owned()),
            "http://127.0.0.1:4100/oauth/callback",
        )
        .expect("oauth provider config");
        let debug_cfg = format!("{cfg:?}");
        assert!(debug_cfg.contains("[REDACTED]"));
        assert!(!debug_cfg.contains("top-secret-client-val"));

        let bundle = StoredOAuthBundle {
            tokens: OAuthTokenSet {
                access_token: "acc-1".to_owned(),
                refresh_token: Some("ref-1".to_owned()),
                expires_at_epoch: 1_800_000_000,
                token_type: "Bearer".to_owned(),
                scope: None,
            },
            client_id: Some("client-id-abc".to_owned()),
            client_secret: Some("top-secret-bundle-val".to_owned()),
            token_url: None,
            redirect_uri: Some(
                "http://127.0.0.1:4100/oauth/callback".to_owned(),
            ),
            provider_id: Some(provider.to_owned()),
        };
        let debug_bundle = format!("{bundle:?}");
        assert!(!debug_bundle.contains("top-secret-bundle-val"));
        let resolved = bundle
            .resolve_provider_config(provider)
            .expect("resolve config");
        assert_eq!(
            resolved.client_secret.as_deref(),
            Some("top-secret-bundle-val")
        );
    }

    let b64_payload = base64::Engine::encode(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD,
        br#"{"sub":"123","email":"oauth-user@gmail.com"}"#,
    );
    let fake_jwt = format!("eyJhbGciOiJSUzI1NiJ9.{b64_payload}.sig");
    assert_eq!(
        extract_email_from_id_token(&fake_jwt).as_deref(),
        Some("oauth-user@gmail.com")
    );
    let b64_upn = base64::Engine::encode(
        &base64::engine::general_purpose::URL_SAFE_NO_PAD,
        br#"{"preferred_username":"ms-user@outlook.com"}"#,
    );
    let ms_jwt = format!("eyJ.{b64_upn}.sig");
    assert_eq!(
        extract_email_from_id_token(&ms_jwt).as_deref(),
        Some("ms-user@outlook.com")
    );
    assert!(extract_email_from_id_token("not-a-jwt").is_none());
}

#[test]
fn oauth_callback_parser_handles_favicon_csrf_state_and_denial() {
    assert_eq!(
        parse_oauth_callback_request_line("GET /favicon.ico HTTP/1.1")
            .expect("favicon ignored"),
        None
    );
    assert_eq!(
        parse_oauth_callback_request_line(
            "GET /oauth/callback?code=code123&state=st456 HTTP/1.1"
        )
        .expect("code"),
        Some(OAuthCallbackOutcome::Code {
            code: "code123".to_owned(),
            state: "st456".to_owned(),
        })
    );
    assert_eq!(
        parse_oauth_callback_request_line(
            "GET /oauth/callback?error=access_denied&state=st456&error_description=User+denied HTTP/1.1"
        )
        .expect("denied"),
        Some(OAuthCallbackOutcome::AccessDenied {
            state: Some("st456".to_owned()),
            description: Some("User denied".to_owned()),
        })
    );
    assert!(
        parse_oauth_callback_request_line(
            "GET @evil.com/oauth/callback?code=c&state=s HTTP/1.1"
        )
        .is_err()
    );
    assert!(
        parse_oauth_callback_request_line(
            "GET //evil.com/oauth/callback?code=c&state=s HTTP/1.1"
        )
        .is_err()
    );
    assert!(
        parse_oauth_callback_request_line(
            "GET http://evil.com/oauth/callback?code=c&state=s HTTP/1.1"
        )
        .is_err()
    );
    assert!(verify_oauth_state("expected-csrf", "expected-csrf").is_ok());
    assert!(verify_oauth_state("expected-csrf", "tampered-csrf").is_err());
}

struct RecordingBrowserOpener {
    urls: Mutex<Vec<String>>,
    notify: tokio::sync::Notify,
}

impl RecordingBrowserOpener {
    fn new() -> Self {
        Self {
            urls: Mutex::new(Vec::new()),
            notify: tokio::sync::Notify::new(),
        }
    }
}

impl BrowserOpener for RecordingBrowserOpener {
    fn open_url(&self, url: &str) -> Result<(), MailError> {
        self.urls.lock().expect("lock").push(url.to_owned());
        self.notify.notify_one();
        Ok(())
    }
}

struct LoopbackPlainHttpOAuthClient;

impl OAuthHttpClient for LoopbackPlainHttpOAuthClient {
    fn post_form<'a>(
        &'a self,
        url: &'a str,
        form_fields: &'a [(String, String)],
    ) -> BoxOAuthFuture<'a, OAuthHttpResponse> {
        Box::pin(async move {
            let parsed = url::Url::parse(url).expect("token url");
            let addr = format!(
                "{}:{}",
                parsed.host_str().expect("host"),
                parsed.port_or_known_default().expect("port")
            );
            let mut stream = tokio::net::TcpStream::connect(&addr)
                .await
                .expect("connect mock http");
            let body = {
                let mut ser =
                    url::form_urlencoded::Serializer::new(String::new());
                for (k, v) in form_fields {
                    ser.append_pair(k, v);
                }
                ser.finish()
            };
            let req = format!(
                "POST {} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                parsed.path(),
                body.len()
            );
            stream.write_all(req.as_bytes()).await.expect("write req");
            stream.flush().await.expect("flush req");
            let mut raw = String::new();
            tokio::io::AsyncReadExt::read_to_string(&mut stream, &mut raw)
                .await
                .expect("read resp");
            let (head, resp_body) =
                raw.split_once("\r\n\r\n").expect("http split");
            let status: u16 = head
                .lines()
                .next()
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|s| s.parse().ok())
                .unwrap_or(500);
            Ok(OAuthHttpResponse {
                status,
                body: resp_body.to_owned(),
            })
        })
    }
}

#[tokio::test]
async fn oauth_loopback_flow_end_to_end_and_security_cases() {
    // Spin up a real loopback HTTP token server to verify exact POST body
    // (`code`, `code_verifier`, `client_secret`, `redirect_uri`) and ID token
    // email decoding.
    let token_listener =
        TcpListener::bind(("127.0.0.1", 0)).await.expect("bind");
    let token_addr = token_listener.local_addr().expect("token addr");
    let captured_form = Arc::new(Mutex::new(HashMap::<String, String>::new()));
    let captured_form_srv = captured_form.clone();

    tokio::spawn(async move {
        if let Ok((mut sock, _)) = token_listener.accept().await {
            let mut buf = vec![0_u8; 4096];
            let n = tokio::io::AsyncReadExt::read(&mut sock, &mut buf)
                .await
                .unwrap_or(0);
            let raw = String::from_utf8_lossy(&buf[..n]).into_owned();
            if let Some((_, body)) = raw.split_once("\r\n\r\n") {
                let mut map = captured_form_srv.lock().expect("lock");
                for (k, v) in url::form_urlencoded::parse(body.as_bytes()) {
                    map.insert(k.into_owned(), v.into_owned());
                }
            }
            let payload_b64 = base64::Engine::encode(
                &base64::engine::general_purpose::URL_SAFE_NO_PAD,
                br#"{"email":"verified-oauth@gmail.com"}"#,
            );
            let json = format!(
                r#"{{"access_token":"ya29.loopback","refresh_token":"1//ref-loop","expires_in":3600,"token_type":"Bearer","id_token":"eyJ.{payload_b64}.sig"}}"#
            );
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{json}",
                json.len()
            );
            let _ = sock.write_all(resp.as_bytes()).await;
            let _ = sock.flush().await;
        }
    });

    // 1. Full success with preconnect EOF + `/favicon.ico` noise before callback.
    let cb_listener =
        TcpListener::bind(("127.0.0.1", 0)).await.expect("cb bind");
    let cb_port = cb_listener.local_addr().expect("cb addr").port();
    let redirect_uri = format!("http://127.0.0.1:{cb_port}/oauth/callback");
    let mut cfg = OAuthProviderConfig::gmail("client-e2e", &redirect_uri)
        .with_client_secret(Some("secret-e2e".to_owned()));
    cfg.token_url = format!("http://{token_addr}/token");
    let opener = Arc::new(RecordingBrowserOpener::new());
    let http = LoopbackPlainHttpOAuthClient;

    let opener_wait = opener.clone();
    tokio::spawn(async move {
        opener_wait.notify.notified().await;
        let auth_url = opener_wait.urls.lock().expect("lock")[0].clone();
        let parsed = url::Url::parse(&auth_url).expect("auth url");
        let state = parsed
            .query_pairs()
            .find_map(|(k, v)| (k == "state").then(|| v.into_owned()))
            .expect("state in auth url");

        // Speculative empty preconnect socket dropped immediately.
        let preconnect = tokio::net::TcpStream::connect(("127.0.0.1", cb_port))
            .await
            .expect("preconnect");
        drop(preconnect);

        // Browser /favicon.ico side request gets 404 without breaking wait.
        let mut fav = tokio::net::TcpStream::connect(("127.0.0.1", cb_port))
            .await
            .expect("favicon");
        fav.write_all(b"GET /favicon.ico HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .await
            .expect("write fav");
        let mut fav_resp = String::new();
        let _ =
            tokio::io::AsyncReadExt::read_to_string(&mut fav, &mut fav_resp)
                .await;
        assert!(fav_resp.starts_with("HTTP/1.1 404"));

        // Actual OAuth callback redirect.
        let mut cb = tokio::net::TcpStream::connect(("127.0.0.1", cb_port))
            .await
            .expect("cb");
        let req = format!(
            "GET /oauth/callback?code=auth-code-e2e&state={state} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"
        );
        cb.write_all(req.as_bytes()).await.expect("write cb");
        let mut cb_resp = String::new();
        let _ = tokio::io::AsyncReadExt::read_to_string(&mut cb, &mut cb_resp)
            .await;
        assert!(cb_resp.starts_with("HTTP/1.1 200 OK"));
    });

    let outcome = run_oauth_pkce_loopback_with_listener(
        cb_listener,
        &cfg,
        &http,
        opener.as_ref(),
        Some("hint@gmail.com"),
        Duration::from_secs(5),
    )
    .await;
    match outcome {
        OAuthLoopbackFlowOutcome::Authorized {
            tokens,
            email,
            redirect_uri: ruri,
        } => {
            assert_eq!(tokens.access_token, "ya29.loopback");
            assert_eq!(tokens.refresh_token.as_deref(), Some("1//ref-loop"));
            assert_eq!(email.as_deref(), Some("verified-oauth@gmail.com"));
            assert_eq!(ruri, redirect_uri);
        }
        other => panic!("expected Authorized, got {other:?}"),
    }
    let form = captured_form.lock().expect("lock").clone();
    assert_eq!(form.get("code").map(String::as_str), Some("auth-code-e2e"));
    assert_eq!(
        form.get("client_secret").map(String::as_str),
        Some("secret-e2e")
    );
    assert!(
        form.get("code_verifier").is_some_and(|v| v.len() >= 43),
        "code_verifier must be posted in token exchange"
    );

    // 2. CSRF state mismatch rejects cleanly with Failed + HTTP 400.
    let cb_csrf = TcpListener::bind(("127.0.0.1", 0)).await.expect("csrf");
    let csrf_port = cb_csrf.local_addr().expect("addr").port();
    let cfg_csrf = OAuthProviderConfig::gmail(
        "client-e2e",
        format!("http://127.0.0.1:{csrf_port}/oauth/callback"),
    );
    let opener_csrf = Arc::new(RecordingBrowserOpener::new());
    let opener_csrf_wait = opener_csrf.clone();
    tokio::spawn(async move {
        opener_csrf_wait.notify.notified().await;
        let mut cb = tokio::net::TcpStream::connect(("127.0.0.1", csrf_port))
            .await
            .expect("cb");
        cb.write_all(
            b"GET /oauth/callback?code=c&state=wrong-state HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        )
        .await
        .expect("write");
        let mut resp = String::new();
        let _ =
            tokio::io::AsyncReadExt::read_to_string(&mut cb, &mut resp).await;
        assert!(resp.starts_with("HTTP/1.1 400"));
    });
    let csrf_outcome = run_oauth_pkce_loopback_with_listener(
        cb_csrf,
        &cfg_csrf,
        &http,
        opener_csrf.as_ref(),
        None,
        Duration::from_secs(5),
    )
    .await;
    assert!(matches!(
        csrf_outcome,
        OAuthLoopbackFlowOutcome::Failed { .. }
    ));

    // 3a. Forged access_denied or provider error with mismatched CSRF state
    //     rejects cleanly with Failed + HTTP 400.
    let cb_forged_err = TcpListener::bind(("127.0.0.1", 0))
        .await
        .expect("forged err");
    let forged_port = cb_forged_err.local_addr().expect("addr").port();
    let cfg_forged = OAuthProviderConfig::gmail(
        "client-e2e",
        format!("http://127.0.0.1:{forged_port}/oauth/callback"),
    );
    let opener_forged = Arc::new(RecordingBrowserOpener::new());
    let opener_forged_wait = opener_forged.clone();
    tokio::spawn(async move {
        opener_forged_wait.notify.notified().await;
        let mut cb = tokio::net::TcpStream::connect(("127.0.0.1", forged_port))
            .await
            .expect("cb");
        cb.write_all(
            b"GET /oauth/callback?error=access_denied&state=forged-state HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        )
        .await
        .expect("write");
        let mut resp = String::new();
        let _ =
            tokio::io::AsyncReadExt::read_to_string(&mut cb, &mut resp).await;
        assert!(resp.starts_with("HTTP/1.1 400"));
    });
    let forged_outcome = run_oauth_pkce_loopback_with_listener(
        cb_forged_err,
        &cfg_forged,
        &http,
        opener_forged.as_ref(),
        None,
        Duration::from_secs(5),
    )
    .await;
    assert!(matches!(
        forged_outcome,
        OAuthLoopbackFlowOutcome::Failed { .. }
    ));

    // 3b. Valid access_denied with matching state returns Cancelled.
    let cb_deny = TcpListener::bind(("127.0.0.1", 0)).await.expect("deny");
    let deny_port = cb_deny.local_addr().expect("addr").port();
    let cfg_deny = OAuthProviderConfig::gmail(
        "client-e2e",
        format!("http://127.0.0.1:{deny_port}/oauth/callback"),
    );
    let opener_deny = Arc::new(RecordingBrowserOpener::new());
    let opener_deny_wait = opener_deny.clone();
    tokio::spawn(async move {
        opener_deny_wait.notify.notified().await;
        let auth_url = opener_deny_wait.urls.lock().expect("lock")[0].clone();
        let parsed = url::Url::parse(&auth_url).expect("auth url");
        let state = parsed
            .query_pairs()
            .find_map(|(k, v)| (k == "state").then(|| v.into_owned()))
            .expect("state");
        let mut cb = tokio::net::TcpStream::connect(("127.0.0.1", deny_port))
            .await
            .expect("cb");
        let req = format!(
            "GET /oauth/callback?error=access_denied&state={state} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"
        );
        cb.write_all(req.as_bytes()).await.expect("write");
    });
    let deny_outcome = run_oauth_pkce_loopback_with_listener(
        cb_deny,
        &cfg_deny,
        &http,
        opener_deny.as_ref(),
        None,
        Duration::from_secs(5),
    )
    .await;
    assert!(matches!(
        deny_outcome,
        OAuthLoopbackFlowOutcome::Cancelled { .. }
    ));

    // 4. Callback timeout returns Cancelled.
    let cb_timeout = TcpListener::bind(("127.0.0.1", 0)).await.expect("to");
    let to_port = cb_timeout.local_addr().expect("addr").port();
    let cfg_to = OAuthProviderConfig::gmail(
        "client-e2e",
        format!("http://127.0.0.1:{to_port}/oauth/callback"),
    );
    let opener_to = RecordingBrowserOpener::new();
    let to_outcome = run_oauth_pkce_loopback_with_listener(
        cb_timeout,
        &cfg_to,
        &http,
        &opener_to,
        None,
        Duration::from_millis(60),
    )
    .await;
    assert!(matches!(
        to_outcome,
        OAuthLoopbackFlowOutcome::Cancelled { .. }
    ));
}
