use std::sync::Arc;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use mail_parser::MessageParser;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::time::Instant;
use tuulik_core::SecretString;

use super::*;
use crate::error::MailError;
use crate::net::tests::test_tls_acceptor_and_connector;
use crate::net::{
    ProxyMode, ProxyTargetKind, SmtpSecurityMode,
    connect_smtp_stream_with_mode_and_connector_and_env_and_deadline,
    imap_rustls_client_config, resolve_proxy, resolve_smtp_security_mode,
    smtp_rustls_client_config,
};

#[test]
fn smtp_rustls_config_and_proxy_precedence_are_isolated() {
    let smtp_cfg = smtp_rustls_client_config().expect("smtp config");
    let imap_cfg = imap_rustls_client_config().expect("imap config");
    assert!(
        !Arc::ptr_eq(&smtp_cfg, &imap_cfg),
        "SMTP and IMAP must not share a global ClientConfig"
    );

    let env_smtp_wins = |key: &str| match key {
        "TUULIK_SMTP_PROXY" => Some("http://127.0.0.1:8081".to_owned()),
        "TUULIK_IMAP_PROXY" => Some("http://127.0.0.1:8082".to_owned()),
        "ALL_PROXY" => Some("socks5h://127.0.0.1:1080".to_owned()),
        _ => None,
    };
    let p1 = resolve_proxy(
        ProxyTargetKind::Smtp,
        "smtp.gmail.com",
        465,
        &env_smtp_wins,
    )
    .expect("resolve")
    .expect("proxy");
    assert_eq!(p1.port, 8081);
    assert_eq!(p1.mode(), ProxyMode::HttpConnect);

    let env_imap_fallback = |key: &str| match key {
        "TUULIK_IMAP_PROXY" => Some("http://127.0.0.1:8082".to_owned()),
        "ALL_PROXY" => Some("socks5h://127.0.0.1:1080".to_owned()),
        _ => None,
    };
    let p2 = resolve_proxy(
        ProxyTargetKind::Smtp,
        "smtp.gmail.com",
        465,
        &env_imap_fallback,
    )
    .expect("resolve")
    .expect("proxy");
    assert_eq!(p2.port, 8082);

    let env_no_proxy = |key: &str| match key {
        "TUULIK_SMTP_PROXY" => Some("http://127.0.0.1:8081".to_owned()),
        "NO_PROXY" => Some("smtp.gmail.com,*.example.com".to_owned()),
        _ => None,
    };
    assert!(
        resolve_proxy(
            ProxyTargetKind::Smtp,
            "smtp.gmail.com",
            465,
            &env_no_proxy
        )
        .expect("resolve")
        .is_none()
    );

    assert_eq!(
        resolve_smtp_security_mode(465).expect("465"),
        SmtpSecurityMode::ImplicitTls
    );
    assert_eq!(
        resolve_smtp_security_mode(587).expect("587"),
        SmtpSecurityMode::StartTls
    );
    assert_eq!(
        resolve_smtp_security_mode(2525).expect("2525"),
        SmtpSecurityMode::StartTls
    );
    assert!(resolve_smtp_security_mode(0).is_err());
}

#[test]
fn rfc5322_builder_enforces_single_recipient_anti_loop_injection_and_references()
 {
    // 1. Reply-To takes priority over From, and Cc/Bcc are absent.
    let rcpt = resolve_quick_reply_recipient(
        "me@example.com",
        "sender@example.com",
        Some("replyto@example.com"),
    )
    .expect("resolve reply-to");
    assert_eq!(rcpt, "replyto@example.com");

    // 2. Self-send loop is hard-rejected.
    assert!(
        resolve_quick_reply_recipient(
            "Me@Example.com",
            "me@example.com",
            None,
        )
        .is_err()
    );
    assert!(
        resolve_quick_reply_recipient(
            "me@example.com",
            "sender@example.com",
            Some("ME@example.com"),
        )
        .is_err()
    );

    // 3. Multi-recipient or angle-bracket injection is rejected.
    assert!(
        resolve_quick_reply_recipient(
            "me@example.com",
            "a@example.com, b@example.com",
            None,
        )
        .is_err()
    );

    // 4. Header injection `\r`, `\n`, `\0` rejected.
    for bad in ["Hello\r\nBcc: evil@attacker.test", "Hello\nX", "Hello\0X"] {
        let err = build_quick_reply_rfc5322(&QuickReplyMimeInput {
            account_email: "me@example.com".to_owned(),
            from_display_name: Some("Alex".to_owned()),
            recipient_email: "peer@example.com".to_owned(),
            subject: bad.to_owned(),
            body_text: "Reply".to_owned(),
            parent_rfc_message_id: None,
            parent_references_header: None,
            rfc_message_id: None,
            sent_at_unix: Some(1_796_400_000),
        })
        .expect_err("must reject header injection");
        assert!(matches!(err, MailError::Protocol(_)));
    }

    // 5. References dedup & truncation to max 20 (root + latest 19).
    let refs_in: String = (0..25)
        .map(|i| format!("<m-{i}@example.com>"))
        .collect::<Vec<_>>()
        .join(" ");
    let built = build_quick_reply_rfc5322(&QuickReplyMimeInput {
        account_email: "me@example.com".to_owned(),
        from_display_name: Some("李明".to_owned()),
        recipient_email: "peer@example.com".to_owned(),
        subject: "Re: RE: 测试主题".to_owned(),
        body_text: "收到，马上处理！\n第二行".to_owned(),
        parent_rfc_message_id: Some("<parent-25@example.com>".to_owned()),
        parent_references_header: Some(refs_in),
        rfc_message_id: None,
        sent_at_unix: Some(1_796_400_000),
    })
    .expect("build mime");

    assert_eq!(built.mail_from, "me@example.com");
    assert_eq!(built.rcpt_to, "peer@example.com");
    assert_eq!(built.subject, "Re: 测试主题");
    assert!(built.rfc_message_id.starts_with("<tuulik-"));
    assert!(built.rfc_message_id.ends_with("@example.com>"));
    let refs_vec: Vec<&str> = built
        .references_header
        .as_deref()
        .expect("refs")
        .split_whitespace()
        .collect();
    assert_eq!(refs_vec.len(), MAX_REFERENCES_IDS);
    assert_eq!(refs_vec[0], "<m-0@example.com>");
    assert_eq!(refs_vec[19], "<parent-25@example.com>");

    let parsed = MessageParser::default()
        .parse(built.raw_rfc5322.as_bytes())
        .expect("parse built RFC 5322");
    assert_eq!(parsed.subject(), Some("Re: 测试主题"));
    assert_eq!(
        parsed.body_text(0).as_deref(),
        Some("收到，马上处理！\r\n第二行")
    );
    assert!(parsed.cc().is_none());
    assert!(parsed.bcc().is_none());

    // 6. Dot-stuffing check.
    let wire =
        dot_stuff_smtp_data("From: a@b.com\r\n\r\n.leadingdot\r\nnormal");
    let wire_str = String::from_utf8_lossy(&wire);
    assert!(wire_str.contains("\r\n..leadingdot\r\n"));
    assert!(wire_str.ends_with("\r\n.\r\n"));
}

#[tokio::test]
async fn loopback_smtp_implicit_tls_465_and_auth_plain_succeeds() {
    let (acceptor, connector) = test_tls_acceptor_and_connector();
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    let server_task = tokio::spawn(async move {
        let (sock, _) = listener.accept().await.expect("accept");
        let tls = acceptor.accept(sock).await.expect("tls accept");
        let mut reader = BufReader::new(tls);
        reader
            .get_mut()
            .write_all(b"220 smtp.mock.local ESMTP ready\r\n")
            .await
            .expect("greeting");

        let mut line = String::new();
        let mut seen_data = false;
        let mut captured_body = String::new();
        loop {
            line.clear();
            let n = reader.read_line(&mut line).await.expect("read");
            if n == 0 {
                break;
            }
            if seen_data {
                if line == ".\r\n" {
                    seen_data = false;
                    reader
                        .get_mut()
                        .write_all(b"250 2.0.0 OK id=msg-465\r\n")
                        .await
                        .expect("250");
                } else {
                    captured_body.push_str(&line);
                }
                continue;
            }
            let upper = line.trim_end().to_ascii_uppercase();
            if upper.starts_with("EHLO ") {
                reader
                    .get_mut()
                    .write_all(
                        b"250-smtp.mock.local\r\n250 AUTH PLAIN LOGIN\r\n",
                    )
                    .await
                    .expect("ehlo");
            } else if upper.starts_with("AUTH PLAIN ") {
                let b64 = line.trim_end()[11..].trim();
                let decoded = STANDARD.decode(b64).expect("b64");
                assert_eq!(decoded, b"\0user@qq.com\0app-secret-123");
                reader
                    .get_mut()
                    .write_all(b"235 2.7.0 Authentication successful\r\n")
                    .await
                    .expect("235");
            } else if upper.starts_with("MAIL FROM:<USER@QQ.COM>") {
                reader
                    .get_mut()
                    .write_all(b"250 2.1.0 Ok\r\n")
                    .await
                    .expect("mail");
            } else if upper.starts_with("RCPT TO:<PEER@EXAMPLE.COM>") {
                reader
                    .get_mut()
                    .write_all(b"250 2.1.5 Ok\r\n")
                    .await
                    .expect("rcpt");
            } else if upper == "DATA" {
                seen_data = true;
                reader
                    .get_mut()
                    .write_all(b"354 End data with <CR><LF>.<CR><LF>\r\n")
                    .await
                    .expect("354");
            } else if upper == "QUIT" {
                reader
                    .get_mut()
                    .write_all(b"221 Bye\r\n")
                    .await
                    .expect("221");
                break;
            } else {
                panic!("unexpected SMTP command: {line}");
            }
        }
        captured_body
    });

    let deadline = Instant::now() + Duration::from_secs(5);
    let connected =
        connect_smtp_stream_with_mode_and_connector_and_env_and_deadline(
            "127.0.0.1",
            addr.port(),
            SmtpSecurityMode::ImplicitTls,
            "qq.com",
            deadline,
            &connector,
            &|_| None,
        )
        .await
        .expect("connect implicit tls");

    let mime = build_quick_reply_rfc5322(&QuickReplyMimeInput {
        account_email: "user@qq.com".to_owned(),
        from_display_name: Some("Tester".to_owned()),
        recipient_email: "peer@example.com".to_owned(),
        subject: "Re: 讨论".to_owned(),
        body_text: "收到，谢谢！".to_owned(),
        parent_rfc_message_id: Some("<orig@example.com>".to_owned()),
        parent_references_header: None,
        rfc_message_id: None,
        sent_at_unix: Some(1_796_400_000),
    })
    .expect("mime");

    let outcome = send_smtp_on_connected_stream(
        connected,
        &SmtpSendRequest {
            host: "127.0.0.1".to_owned(),
            port: addr.port(),
            provider_id: "qq".to_owned(),
            credentials: SmtpCredentials::Password {
                username: "user@qq.com".to_owned(),
                password: SecretString::new("app-secret-123"),
            },
            mail_from: mime.mail_from.clone(),
            rcpt_to: mime.rcpt_to.clone(),
            raw_rfc5322: mime.raw_rfc5322.clone(),
        },
        deadline,
    )
    .await
    .expect("send smtp");

    assert!(outcome.smtp_response.contains("250"));
    let body = server_task.await.expect("server join");
    assert!(body.contains("In-Reply-To: <orig@example.com>"));
}

#[tokio::test]
async fn loopback_smtp_587_starttls_via_http_connect_proxy_and_auth_login() {
    let (acceptor, connector) = test_tls_acceptor_and_connector();
    let smtp_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let smtp_addr = smtp_listener.local_addr().expect("addr");

    let proxy_listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let proxy_addr = proxy_listener.local_addr().expect("addr");

    // Simulated HTTP CONNECT proxy forwarding to loopback SMTP server (tests
    // `server_speaks_first = true` path where proxy must NOT wait for client bytes).
    tokio::spawn(async move {
        let (mut client, _) =
            proxy_listener.accept().await.expect("proxy accept");
        let mut req = Vec::new();
        let mut byte = [0_u8; 1];
        while !req.ends_with(b"\r\n\r\n") {
            let n = client.read(&mut byte).await.expect("read proxy req");
            if n == 0 {
                break;
            }
            req.push(byte[0]);
        }
        let upstream = tokio::net::TcpStream::connect(smtp_addr)
            .await
            .expect("upstream");
        client
            .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
            .await
            .expect("200");
        let (mut cr, mut cw) = client.into_split();
        let (mut ur, mut uw) = upstream.into_split();
        let c2u = tokio::io::copy(&mut cr, &mut uw);
        let u2c = tokio::io::copy(&mut ur, &mut cw);
        let _ = tokio::join!(c2u, u2c);
    });

    tokio::spawn(async move {
        let (sock, _) = smtp_listener.accept().await.expect("smtp accept");
        let mut reader = BufReader::new(sock);
        reader
            .get_mut()
            .write_all(b"220 smtp.163.local ESMTP\r\n")
            .await
            .expect("220");
        let mut line = String::new();
        reader.read_line(&mut line).await.expect("ehlo 1");
        assert!(line.to_ascii_uppercase().starts_with("EHLO "));
        reader
            .get_mut()
            .write_all(b"250-smtp.163.local\r\n250 STARTTLS\r\n")
            .await
            .expect("ehlo 1 reply");

        line.clear();
        reader.read_line(&mut line).await.expect("starttls");
        assert_eq!(line.trim_end().to_ascii_uppercase(), "STARTTLS");
        reader
            .get_mut()
            .write_all(b"220 Ready to start TLS\r\n")
            .await
            .expect("220 starttls");

        let tls = acceptor
            .accept(reader.into_inner())
            .await
            .expect("tls upgrade");
        let mut tls_reader = BufReader::new(tls);

        line.clear();
        tls_reader.read_line(&mut line).await.expect("re-ehlo");
        assert!(line.to_ascii_uppercase().starts_with("EHLO "));
        tls_reader
            .get_mut()
            .write_all(b"250-smtp.163.local\r\n250 AUTH LOGIN\r\n")
            .await
            .expect("re-ehlo reply");

        line.clear();
        tls_reader.read_line(&mut line).await.expect("auth login");
        assert_eq!(line.trim_end().to_ascii_uppercase(), "AUTH LOGIN");
        tls_reader
            .get_mut()
            .write_all(b"334 VXNlcm5hbWU6\r\n")
            .await
            .expect("334 user");

        line.clear();
        tls_reader.read_line(&mut line).await.expect("user");
        assert_eq!(
            STANDARD.decode(line.trim()).expect("user b64"),
            b"u@163.com"
        );
        tls_reader
            .get_mut()
            .write_all(b"334 UGFzc3dvcmQ6\r\n")
            .await
            .expect("334 pass");

        line.clear();
        tls_reader.read_line(&mut line).await.expect("pass");
        assert_eq!(
            STANDARD.decode(line.trim()).expect("pass b64"),
            b"auth-code-99"
        );
        tls_reader
            .get_mut()
            .write_all(b"235 Authentication succeeded\r\n")
            .await
            .expect("235");

        for expected_reply in
            [b"250 OK\r\n".as_slice(), b"250 OK\r\n", b"354 Go ahead\r\n"]
        {
            line.clear();
            tls_reader.read_line(&mut line).await.expect("tx cmd");
            tls_reader
                .get_mut()
                .write_all(expected_reply)
                .await
                .expect("tx reply");
        }
        loop {
            line.clear();
            tls_reader.read_line(&mut line).await.expect("data line");
            if line == ".\r\n" {
                tls_reader
                    .get_mut()
                    .write_all(b"250 Mail queued\r\n")
                    .await
                    .expect("250");
                break;
            }
        }
        line.clear();
        let _ = tls_reader.read_line(&mut line).await;
    });

    let deadline = Instant::now() + Duration::from_secs(5);
    let connected =
        connect_smtp_stream_with_mode_and_connector_and_env_and_deadline(
            "127.0.0.1",
            587,
            SmtpSecurityMode::StartTls,
            "163.com",
            deadline,
            &connector,
            &|k| {
                (k == "TUULIK_SMTP_PROXY")
                    .then(|| format!("http://127.0.0.1:{}", proxy_addr.port()))
            },
        )
        .await
        .expect("connect 587 STARTTLS via HTTP CONNECT");

    let mime = build_quick_reply_rfc5322(&QuickReplyMimeInput {
        account_email: "u@163.com".to_owned(),
        from_display_name: None,
        recipient_email: "peer@example.com".to_owned(),
        subject: "Ping".to_owned(),
        body_text: "Hello via STARTTLS".to_owned(),
        parent_rfc_message_id: None,
        parent_references_header: None,
        rfc_message_id: None,
        sent_at_unix: Some(1_796_400_000),
    })
    .expect("mime");

    let outcome = send_smtp_on_connected_stream(
        connected,
        &SmtpSendRequest {
            host: "127.0.0.1".to_owned(),
            port: 587,
            provider_id: "163".to_owned(),
            credentials: SmtpCredentials::Password {
                username: "u@163.com".to_owned(),
                password: SecretString::new("auth-code-99"),
            },
            mail_from: mime.mail_from.clone(),
            rcpt_to: mime.rcpt_to.clone(),
            raw_rfc5322: mime.raw_rfc5322.clone(),
        },
        deadline,
    )
    .await
    .expect("send via STARTTLS");
    assert!(outcome.smtp_response.contains("Mail queued"));
}

#[tokio::test]
async fn starttls_missing_capability_fails_closed_and_smuggled_bytes_rejected()
{
    let (_acceptor, connector) = test_tls_acceptor_and_connector();

    // 1. Plaintext server without STARTTLS must fail closed.
    let listener1 = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr1 = listener1.local_addr().expect("addr");
    tokio::spawn(async move {
        let (sock, _) = listener1.accept().await.expect("accept");
        let mut reader = BufReader::new(sock);
        reader
            .get_mut()
            .write_all(b"220 plain.local ESMTP\r\n")
            .await
            .expect("220");
        let mut line = String::new();
        reader.read_line(&mut line).await.expect("ehlo");
        reader
            .get_mut()
            .write_all(b"250-plain.local\r\n250 AUTH PLAIN\r\n")
            .await
            .expect("ehlo no starttls");
    });

    let err1 =
        connect_smtp_stream_with_mode_and_connector_and_env_and_deadline(
            "127.0.0.1",
            addr1.port(),
            SmtpSecurityMode::StartTls,
            "tuulik.local",
            Instant::now() + Duration::from_secs(5),
            &connector,
            &|_| None,
        )
        .await
        .expect_err("must fail closed without STARTTLS");
    assert!(err1.to_string().contains("STARTTLS"));

    // 2. Smuggled trailing plaintext bytes after `220 Ready` must abort before TLS upgrade.
    let listener2 = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr2 = listener2.local_addr().expect("addr");
    tokio::spawn(async move {
        let (sock, _) = listener2.accept().await.expect("accept");
        let mut reader = BufReader::new(sock);
        reader
            .get_mut()
            .write_all(b"220 smuggle.local ESMTP\r\n")
            .await
            .expect("220");
        let mut line = String::new();
        reader.read_line(&mut line).await.expect("ehlo");
        reader
            .get_mut()
            .write_all(b"250-smuggle.local\r\n250 STARTTLS\r\n")
            .await
            .expect("250");
        line.clear();
        reader.read_line(&mut line).await.expect("starttls");
        reader
            .get_mut()
            .write_all(b"220 Go ahead\r\n500 SMUGGLED_LINE\r\n")
            .await
            .expect("smuggled");
    });

    let err2 =
        connect_smtp_stream_with_mode_and_connector_and_env_and_deadline(
            "127.0.0.1",
            addr2.port(),
            SmtpSecurityMode::StartTls,
            "tuulik.local",
            Instant::now() + Duration::from_secs(5),
            &connector,
            &|_| None,
        )
        .await
        .expect_err("must abort on smuggled buffered plaintext");
    assert!(err2.to_string().contains("buffered plaintext bytes"));
}

#[tokio::test]
async fn xoauth2_334_challenge_aborts_before_535_and_separates_scope_vs_expiry()
{
    let (acceptor, connector) = test_tls_acceptor_and_connector();
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    let challenge_b64 = STANDARD.encode(
        r#"{"status":"400","schemes":"Bearer","scope":"https://mail.google.com/"}"#,
    );
    let challenge_line = format!("334 {challenge_b64}\r\n");

    let server_task = tokio::spawn(async move {
        // Conn 1: Gmail 334 challenge -> client sends `\r\n` -> 535 (AuthExpired)
        {
            let (sock, _) = listener.accept().await.expect("accept 1");
            let tls = acceptor.accept(sock).await.expect("tls 1");
            let mut r = BufReader::new(tls);
            r.get_mut().write_all(b"220 gmail.mock\r\n").await.unwrap();
            let mut l = String::new();
            r.read_line(&mut l).await.unwrap();
            r.get_mut()
                .write_all(b"250-gmail.mock\r\n250 AUTH XOAUTH2\r\n")
                .await
                .unwrap();
            l.clear();
            r.read_line(&mut l).await.unwrap();
            assert!(l.starts_with("AUTH XOAUTH2 "));
            r.get_mut()
                .write_all(challenge_line.as_bytes())
                .await
                .unwrap();
            l.clear();
            r.read_line(&mut l).await.unwrap();
            assert_eq!(l, "\r\n", "client MUST abort 334 challenge with CRLF");
            r.get_mut()
                .write_all(b"535-5.7.8 Username and Password not accepted.\r\n535 5.7.8 Invalid credentials\r\n")
                .await
                .unwrap();
        }
        // Conn 2: Outlook SmtpClientAuthentication disabled -> SmtpScopeInsufficient
        {
            let (sock, _) = listener.accept().await.expect("accept 2");
            let tls = acceptor.accept(sock).await.expect("tls 2");
            let mut r = BufReader::new(tls);
            r.get_mut()
                .write_all(b"220 outlook.mock\r\n")
                .await
                .unwrap();
            let mut l = String::new();
            r.read_line(&mut l).await.unwrap();
            r.get_mut()
                .write_all(b"250-outlook.mock\r\n250 AUTH XOAUTH2\r\n")
                .await
                .unwrap();
            l.clear();
            r.read_line(&mut l).await.unwrap();
            r.get_mut()
                .write_all(b"535 5.7.139 Authentication unsuccessful, SmtpClientAuthentication is disabled for the Tenant.\r\n")
                .await
                .unwrap();
        }
    });

    let deadline = Instant::now() + Duration::from_secs(5);
    let conn1 =
        connect_smtp_stream_with_mode_and_connector_and_env_and_deadline(
            "127.0.0.1",
            addr.port(),
            SmtpSecurityMode::ImplicitTls,
            "gmail.com",
            deadline,
            &connector,
            &|_| None,
        )
        .await
        .expect("conn1");
    let err1 = send_smtp_on_connected_stream(
        conn1,
        &SmtpSendRequest {
            host: "127.0.0.1".to_owned(),
            port: addr.port(),
            provider_id: "gmail".to_owned(),
            credentials: SmtpCredentials::XOAuth2 {
                email: "u@gmail.com".to_owned(),
                access_token: SecretString::new("expired-tok"),
            },
            mail_from: "u@gmail.com".to_owned(),
            rcpt_to: "peer@example.com".to_owned(),
            raw_rfc5322: "From: <u@gmail.com>\r\n\r\nHi".to_owned(),
        },
        deadline,
    )
    .await
    .expect_err("334->535 expired token");
    assert!(matches!(err1, MailError::AuthExpired(_)));

    let conn2 =
        connect_smtp_stream_with_mode_and_connector_and_env_and_deadline(
            "127.0.0.1",
            addr.port(),
            SmtpSecurityMode::ImplicitTls,
            "outlook.com",
            deadline,
            &connector,
            &|_| None,
        )
        .await
        .expect("conn2");
    let err2 = send_smtp_on_connected_stream(
        conn2,
        &SmtpSendRequest {
            host: "127.0.0.1".to_owned(),
            port: addr.port(),
            provider_id: "outlook".to_owned(),
            credentials: SmtpCredentials::XOAuth2 {
                email: "u@outlook.com".to_owned(),
                access_token: SecretString::new("valid-tok-no-smtp"),
            },
            mail_from: "u@outlook.com".to_owned(),
            rcpt_to: "peer@example.com".to_owned(),
            raw_rfc5322: "From: <u@outlook.com>\r\n\r\nHi".to_owned(),
        },
        deadline,
    )
    .await
    .expect_err("disabled smtp auth must be SmtpScopeInsufficient");
    assert!(matches!(err2, MailError::SmtpScopeInsufficient(_)));

    server_task.await.expect("server join");
}

#[tokio::test]
async fn data_terminator_eof_returns_smtp_uncertain() {
    let (acceptor, connector) = test_tls_acceptor_and_connector();
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr = listener.local_addr().expect("addr");

    let server_task = tokio::spawn(async move {
        let (sock, _) = listener.accept().await.expect("accept");
        let tls = acceptor.accept(sock).await.expect("tls");
        let mut r = BufReader::new(tls);
        r.get_mut().write_all(b"220 eof.mock\r\n").await.unwrap();
        let mut l = String::new();
        r.read_line(&mut l).await.unwrap();
        r.get_mut()
            .write_all(b"250-eof.mock\r\n250 AUTH PLAIN\r\n")
            .await
            .unwrap();
        for reply in [
            b"235 OK\r\n".as_slice(),
            b"250 OK\r\n",
            b"250 OK\r\n",
            b"354 DATA\r\n",
        ] {
            l.clear();
            r.read_line(&mut l).await.unwrap();
            r.get_mut().write_all(reply).await.unwrap();
        }
        loop {
            l.clear();
            r.read_line(&mut l).await.unwrap();
            if l == ".\r\n" {
                // Drop connection right after receiving `\r\n.\r\n` without 250 ACK.
                break;
            }
        }
    });

    let deadline = Instant::now() + Duration::from_secs(5);
    let conn =
        connect_smtp_stream_with_mode_and_connector_and_env_and_deadline(
            "127.0.0.1",
            addr.port(),
            SmtpSecurityMode::ImplicitTls,
            "example.com",
            deadline,
            &connector,
            &|_| None,
        )
        .await
        .expect("connect");

    let err = send_smtp_on_connected_stream(
        conn,
        &SmtpSendRequest {
            host: "127.0.0.1".to_owned(),
            port: addr.port(),
            provider_id: "gmail".to_owned(),
            credentials: SmtpCredentials::Password {
                username: "u@example.com".to_owned(),
                password: SecretString::new("secret"),
            },
            mail_from: "u@example.com".to_owned(),
            rcpt_to: "peer@example.com".to_owned(),
            raw_rfc5322: "From: <u@example.com>\r\n\r\nBody".to_owned(),
        },
        deadline,
    )
    .await
    .expect_err("EOF after DATA terminator must be SmtpUncertain");

    assert!(
        matches!(err, MailError::SmtpUncertain(_)),
        "expected SmtpUncertain, got {err:?}"
    );
    server_task.await.expect("server join");
}

#[test]
fn imap_parser_extracts_reply_headers_and_feishu_oauth_returns_scope_insufficient()
 {
    let raw = concat!(
        "From: \"Alice\" <alice@example.com>\r\n",
        "Reply-To: \"Alice Support\" <support@example.com>\r\n",
        "To: me@example.com\r\n",
        "Subject: Project Update\r\n",
        "Message-ID: <msg-root-1@example.com>\r\n",
        "In-Reply-To: <prev-0@example.com>\r\n",
        "References: <root-0@example.com> <prev-0@example.com>\r\n",
        "\r\n",
        "Hello!\r\n"
    );
    let env = crate::parse_rfc5322_message(raw.as_bytes(), None);
    assert_eq!(env.message_id.as_deref(), Some("<msg-root-1@example.com>"));
    assert_eq!(env.reply_to_email.as_deref(), Some("support@example.com"));
    assert_eq!(env.in_reply_to.as_deref(), Some("<prev-0@example.com>"));
    assert_eq!(
        env.references_header.as_deref(),
        Some("<root-0@example.com> <prev-0@example.com>")
    );

    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("rt");
    let feishu_err = rt
        .block_on(send_smtp_message_with_deadline(
            &SmtpSendRequest {
                host: "smtp.feishu.cn".to_owned(),
                port: 465,
                provider_id: "feishu".to_owned(),
                credentials: SmtpCredentials::XOAuth2 {
                    email: "u@feishu.cn".to_owned(),
                    access_token: SecretString::new("feishu-secret-token"),
                },
                mail_from: "u@feishu.cn".to_owned(),
                rcpt_to: "peer@example.com".to_owned(),
                raw_rfc5322: "From: <u@feishu.cn>\r\n\r\nHi".to_owned(),
            },
            Instant::now() + Duration::from_secs(5),
        ))
        .expect_err("feishu OAuth2 readonly must return SmtpScopeInsufficient");
    assert!(matches!(feishu_err, MailError::SmtpScopeInsufficient(_)));
    assert!(!feishu_err.to_string().contains("feishu-secret-token"));
}

#[test]
fn folded_htab_headers_and_malformed_parent_message_id_do_not_block_reply() {
    let raw = concat!(
        "From: \"Alice\tDev\" <alice@example.com>\r\n",
        "To: me@example.com\r\n",
        "Subject: Re:\tFolded\tSubject Line\r\n",
        "Message-ID: <bad message id with spaces@example.com>\r\n",
        "References: <root-0@example.com>\r\n\t<prev-0@example.com>\r\n",
        "\r\n",
        "Folded email\r\n"
    );
    let env = crate::parse_rfc5322_message(raw.as_bytes(), None);
    assert_eq!(env.message_id, None);
    assert_eq!(
        env.references_header.as_deref(),
        Some("<root-0@example.com> <prev-0@example.com>")
    );

    let recipient_email = resolve_quick_reply_recipient(
        "me@example.com",
        &env.from_email,
        env.reply_to_email.as_deref(),
    )
    .expect("recipient");
    let built = build_quick_reply_rfc5322(&QuickReplyMimeInput {
        account_email: "me@example.com".to_owned(),
        from_display_name: Some("My\tTeam".to_owned()),
        recipient_email,
        subject: env.subject,
        parent_rfc_message_id: Some("bad id with spaces".to_owned()),
        parent_references_header: env.references_header,
        body_text: "Replying cleanly".to_owned(),
        rfc_message_id: None,
        sent_at_unix: Some(1_796_400_000),
    })
    .expect("folded HTAB headers and malformed parent Message-ID must still build reply");

    assert_eq!(built.subject, "Re: Folded Subject Line");
    assert!(!built.subject.contains('\t'));
    assert!(!built.raw_rfc5322.contains("In-Reply-To:"));
    assert!(
        built.raw_rfc5322.contains(
            "References: <root-0@example.com> <prev-0@example.com>\r\n"
        )
    );
}

#[test]
fn compose_mime_multi_recipient_bcc_omission_and_attachment_roundtrip() {
    let payload_one = b"PDF-binary-payload-123".to_vec();
    let payload_two = vec![0xDE, 0xAD, 0xBE, 0xEF, 0x01, 0x02];
    let built = build_compose_rfc5322(&ComposeMimeInput {
        account_email: "sender@example.com".to_owned(),
        from_display_name: Some("Tuulik Sender".to_owned()),
        to: vec!["alice@example.com".to_owned(), "bob@example.com".to_owned()],
        cc: vec![
            "carol@example.com".to_owned(),
            "ALICE@example.com".to_owned(),
        ],
        bcc: vec!["secret@example.com".to_owned()],
        subject: "季度报告 & 附件".to_owned(),
        body_html: "<p>你好，请查收附件。</p>".to_owned(),
        body_text: "你好，请查收附件。".to_owned(),
        attachments: vec![
            ComposeAttachmentPart {
                filename: "report.pdf".to_owned(),
                mime_type: "application/pdf".to_owned(),
                bytes: payload_one.clone(),
            },
            ComposeAttachmentPart {
                filename: "财务明细.bin".to_owned(),
                mime_type: "application/octet-stream".to_owned(),
                bytes: payload_two.clone(),
            },
        ],
        rfc_message_id: None,
        sent_at_unix: Some(1_796_400_000),
    })
    .expect("build_compose_rfc5322 must succeed");

    assert_eq!(built.mail_from, "sender@example.com");
    assert_eq!(
        built.rcpt_to_list,
        vec![
            "alice@example.com",
            "bob@example.com",
            "carol@example.com",
            "secret@example.com",
        ]
    );
    assert!(
        built
            .raw_rfc5322
            .contains("To: <alice@example.com>, <bob@example.com>\r\n")
    );
    assert!(
        built
            .raw_rfc5322
            .contains("Cc: <carol@example.com>, <ALICE@example.com>\r\n")
    );
    assert!(!built.raw_rfc5322.contains("secret@example.com"));
    assert!(built.raw_rfc5322.contains("multipart/mixed"));
    assert!(built.raw_rfc5322.contains("multipart/alternative"));

    let (name1, mime1, bytes1) = crate::extract_attachment_from_rfc5322(
        built.raw_rfc5322.as_bytes(),
        "att-1",
        None,
    )
    .expect("extract att-1");
    assert_eq!(name1, "report.pdf");
    assert_eq!(mime1, "application/pdf");
    assert_eq!(bytes1, payload_one);

    let (name2, mime2, bytes2) = crate::extract_attachment_from_rfc5322(
        built.raw_rfc5322.as_bytes(),
        "att-2",
        None,
    )
    .expect("extract att-2");
    assert_eq!(name2, "财务明细.bin");
    assert_eq!(mime2, "application/octet-stream");
    assert_eq!(bytes2, payload_two);

    let (_, _, by_hint) = crate::extract_attachment_from_rfc5322(
        built.raw_rfc5322.as_bytes(),
        "att-missing",
        Some("report.pdf"),
    )
    .expect("fallback by filename_hint");
    assert_eq!(by_hint, payload_one);
}

#[test]
fn compose_mime_enforces_25mib_cap_and_rejects_header_injection() {
    let oversize_err = build_compose_rfc5322(&ComposeMimeInput {
        account_email: "sender@example.com".to_owned(),
        from_display_name: None,
        to: vec!["alice@example.com".to_owned()],
        cc: Vec::new(),
        bcc: Vec::new(),
        subject: "Oversize".to_owned(),
        body_html: "<p>hi</p>".to_owned(),
        body_text: "hi".to_owned(),
        attachments: vec![ComposeAttachmentPart {
            filename: "huge.bin".to_owned(),
            mime_type: "application/octet-stream".to_owned(),
            bytes: vec![0_u8; MAX_COMPOSE_ATTACHMENTS_BYTES + 1],
        }],
        rfc_message_id: None,
        sent_at_unix: Some(1_796_400_000),
    })
    .expect_err("oversized attachments must be rejected");
    assert!(oversize_err.to_string().contains("25"));

    let inj_err = build_compose_rfc5322(&ComposeMimeInput {
        account_email: "sender@example.com".to_owned(),
        from_display_name: None,
        to: vec!["alice@example.com".to_owned()],
        cc: Vec::new(),
        bcc: Vec::new(),
        subject: "Bad\r\nBcc: evil@example.com".to_owned(),
        body_html: "<p>hi</p>".to_owned(),
        body_text: "hi".to_owned(),
        attachments: Vec::new(),
        rfc_message_id: None,
        sent_at_unix: Some(1_796_400_000),
    })
    .expect_err("CRLF injection in subject must fail");
    assert!(matches!(inj_err, MailError::Protocol(_)));
}

#[test]
fn tc_001_plain_text_compose_omits_empty_html_part() {
    let built = build_compose_rfc5322(&ComposeMimeInput {
        account_email: "sender@example.com".to_owned(),
        from_display_name: Some("Tuulik Sender".to_owned()),
        to: vec!["alice@example.com".to_owned()],
        cc: Vec::new(),
        bcc: Vec::new(),
        subject: "纯文本测试".to_owned(),
        body_html: String::new(),
        body_text: "你好，这是一封测试邮件，用于验证邮件发送功能。".to_owned(),
        attachments: Vec::new(),
        rfc_message_id: None,
        sent_at_unix: Some(1_796_400_000),
    })
    .expect("plain-text compose must succeed");

    assert!(
        built
            .raw_rfc5322
            .contains("Content-Type: text/plain; charset=UTF-8\r\n")
    );
    assert!(!built.raw_rfc5322.contains("multipart/alternative"));
    assert!(!built.raw_rfc5322.contains("text/html"));
    assert!(!built.raw_rfc5322.contains("<p></p>"));

    let parsed = mail_parser::MessageParser::default()
        .parse(built.raw_rfc5322.as_bytes())
        .expect("parse composed plain-text email");
    assert_eq!(
        parsed.body_text(0).as_deref(),
        Some("你好，这是一封测试邮件，用于验证邮件发送功能。")
    );
    assert!(
        !parsed
            .parts
            .iter()
            .any(|p| matches!(p.body, mail_parser::PartType::Html(_)))
    );
    let env = crate::parse_rfc5322_message(built.raw_rfc5322.as_bytes(), None);
    assert!(env.body_html.is_none());
}

#[test]
fn tc_002_plain_text_with_attachment_and_shell_html_omits_html_part() {
    let pdf_bytes = b"%PDF-1.4\n%tuulik-test\n".to_vec();
    let built = build_compose_rfc5322(&ComposeMimeInput {
        account_email: "sender@example.com".to_owned(),
        from_display_name: None,
        to: vec!["alice@example.com".to_owned()],
        cc: Vec::new(),
        bcc: Vec::new(),
        subject: "附件测试".to_owned(),
        body_html: "<p></p>".to_owned(),
        body_text: "请查收附件。".to_owned(),
        attachments: vec![ComposeAttachmentPart {
            filename: "notice.pdf".to_owned(),
            mime_type: "application/pdf".to_owned(),
            bytes: pdf_bytes.clone(),
        }],
        rfc_message_id: None,
        sent_at_unix: Some(1_796_400_000),
    })
    .expect("plain-text + attachment compose must succeed");

    assert!(built.raw_rfc5322.contains("Content-Type: multipart/mixed;"));
    assert!(!built.raw_rfc5322.contains("multipart/alternative"));
    assert!(!built.raw_rfc5322.contains("text/html"));

    let parsed = mail_parser::MessageParser::default()
        .parse(built.raw_rfc5322.as_bytes())
        .expect("parse multipart/mixed email");
    assert_eq!(parsed.body_text(0).as_deref(), Some("请查收附件。"));
    assert!(
        !parsed
            .parts
            .iter()
            .any(|p| matches!(p.body, mail_parser::PartType::Html(_)))
    );
    let env = crate::parse_rfc5322_message(built.raw_rfc5322.as_bytes(), None);
    assert!(env.body_html.is_none());

    let (name, mime, bytes) = crate::extract_attachment_from_rfc5322(
        built.raw_rfc5322.as_bytes(),
        "att-1",
        None,
    )
    .expect("extract attachment");
    assert_eq!(name, "notice.pdf");
    assert_eq!(mime, "application/pdf");
    assert_eq!(bytes, pdf_bytes);
}

#[test]
fn tc_003_rich_html_compose_preserves_multipart_alternative() {
    for rich_html in [
        "<p>含 <b>加粗</b></p>",
        "<img src=\"cid:logo\" alt=\"Logo\">",
    ] {
        let built = build_compose_rfc5322(&ComposeMimeInput {
            account_email: "sender@example.com".to_owned(),
            from_display_name: None,
            to: vec!["alice@example.com".to_owned()],
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: "富文本测试".to_owned(),
            body_html: rich_html.to_owned(),
            body_text: "纯文本回退".to_owned(),
            attachments: Vec::new(),
            rfc_message_id: None,
            sent_at_unix: Some(1_796_400_000),
        })
        .expect("rich html compose must succeed");

        assert!(built.raw_rfc5322.contains("multipart/alternative"));
        assert!(built.raw_rfc5322.contains("text/plain"));
        assert!(built.raw_rfc5322.contains("text/html"));

        let parsed = mail_parser::MessageParser::default()
            .parse(built.raw_rfc5322.as_bytes())
            .expect("parse rich html email");
        assert_eq!(parsed.body_html(0).as_deref(), Some(rich_html));
    }
}

#[test]
fn tc_006_shell_only_html_with_empty_text_and_no_attachments_rejected() {
    for shell_html in ["<p></p>", "<div><br>&nbsp;</div>", "   "] {
        let err = build_compose_rfc5322(&ComposeMimeInput {
            account_email: "sender@example.com".to_owned(),
            from_display_name: None,
            to: vec!["alice@example.com".to_owned()],
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: "空壳正文".to_owned(),
            body_html: shell_html.to_owned(),
            body_text: String::new(),
            attachments: Vec::new(),
            rfc_message_id: None,
            sent_at_unix: Some(1_796_400_000),
        })
        .expect_err("shell-only HTML without text/attachments must fail");
        assert!(matches!(err, MailError::Encoding(_)));
    }
}

#[test]
fn tc_007_plain_text_special_chars_roundtrip_mime_to_render() {
    let body = "a < b & c > \"d\" <script>alert(1)</script>";
    let built = build_compose_rfc5322(&ComposeMimeInput {
        account_email: "sender@example.com".to_owned(),
        from_display_name: None,
        to: vec!["alice@example.com".to_owned()],
        cc: Vec::new(),
        bcc: Vec::new(),
        subject: "特殊字符往返".to_owned(),
        body_html: String::new(),
        body_text: body.to_owned(),
        attachments: Vec::new(),
        rfc_message_id: None,
        sent_at_unix: Some(1_796_400_000),
    })
    .expect("build plain-text with special chars");

    let parsed = mail_parser::MessageParser::default()
        .parse(built.raw_rfc5322.as_bytes())
        .expect("parse roundtrip");
    assert!(
        !parsed
            .parts
            .iter()
            .any(|p| matches!(p.body, mail_parser::PartType::Html(_)))
    );
    let env = crate::parse_rfc5322_message(built.raw_rfc5322.as_bytes(), None);
    assert!(env.body_html.is_none());
    assert_eq!(env.body_text, body);

    let storage = tuulik_core::Storage::open_in_memory().expect("db");
    let service = tuulik_core::TuulikService::new(
        storage,
        tuulik_core::PlatformAdapters::headless_default(),
        tuulik_core::BatchedApprovalPolicy::default(),
        tuulik_core::ServiceRuntimeInfo::default(),
    );
    service
        .add_account(&tuulik_core::NewAccount {
            id: "acc-rt".to_owned(),
            email: "alice@example.com".to_owned(),
            display_name: "Alice".to_owned(),
            provider_id: "gmail".to_owned(),
            auth_mode: tuulik_core::AuthMode::AppPassword,
            credential_ref: "tuulik.mail:acc-rt".to_owned(),
            imap_host: "imap.gmail.com".to_owned(),
            imap_port: 993,
            smtp_host: "smtp.gmail.com".to_owned(),
            smtp_port: 465,
            sync_status: tuulik_core::SyncStatus::Idle,
            last_sync_at: None,
            created_at: 1_796_400_000,
        })
        .expect("add account");
    service
        .upsert_message_record(&tuulik_core::NewMessageRecord {
            id: "msg-rt".to_owned(),
            account_id: "acc-rt".to_owned(),
            remote_uid: 1,
            thread_id: "thr-rt".to_owned(),
            rfc_message_id: Some(built.rfc_message_id),
            reply_to_email: None,
            in_reply_to: None,
            references_header: None,
            from_name: None,
            from_email: "sender@example.com".to_owned(),
            from_domain: "example.com".to_owned(),
            to_emails: vec!["alice@example.com".to_owned()],
            cc_emails: Vec::new(),
            subject: "特殊字符往返".to_owned(),
            snippet: env.snippet,
            body_text: env.body_text,
            body_html: env.body_html,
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
        .expect("seed roundtrip message");

    let rendered = service
        .render_message_html_with_options("msg-rt", false, false)
        .expect("render roundtrip");
    assert!(rendered.is_plaintext);
    assert!(rendered.html.contains("&lt;script&gt;"));
    assert!(rendered.html.contains("&amp;"));
    assert!(rendered.html.contains("&gt;"));
    assert!(!rendered.html.contains("<script>"));
}
