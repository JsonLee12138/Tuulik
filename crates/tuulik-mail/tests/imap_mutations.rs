//! Integration tests for IMAP `UID MOVE`, legacy `UID COPY` + `EXPUNGE`
//! fallbacks, and RFC 4315 `COPYUID` parsing.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tuulik_mail::{ImapMoveOutcome, ImapSession, RemoteMutation};

async fn spawn_mock_imap_server(
    capabilities: &'static str,
) -> (SocketAddr, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind loopback imap");
    let addr = listener.local_addr().expect("local addr");
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let recorded_bg = Arc::clone(&recorded);

    tokio::spawn(async move {
        let Ok((stream, _)) = listener.accept().await else {
            return;
        };
        let mut reader = BufReader::new(stream);
        let greeting =
            format!("* OK [CAPABILITY {capabilities}] Mock ready\r\n");
        let _ = reader.get_mut().write_all(greeting.as_bytes()).await;

        let mut line = String::new();
        loop {
            line.clear();
            let Ok(n) = reader.read_line(&mut line).await else {
                break;
            };
            if n == 0 {
                break;
            }
            let trimmed = line.trim_end_matches(['\r', '\n']).trim();
            let Some((tag, rest)) = trimmed.split_once(' ') else {
                continue;
            };
            recorded_bg
                .lock()
                .expect("commands mutex")
                .push(rest.to_owned());

            let upper = rest.to_ascii_uppercase();
            if upper == "CAPABILITY" {
                let resp =
                    format!("* CAPABILITY {capabilities}\r\n{tag} OK\r\n");
                let _ = reader.get_mut().write_all(resp.as_bytes()).await;
            } else if upper == "LOGOUT" {
                let _ = reader
                    .get_mut()
                    .write_all(
                        format!("* BYE logging out\r\n{tag} OK\r\n").as_bytes(),
                    )
                    .await;
                break;
            } else {
                let _ = reader
                    .get_mut()
                    .write_all(format!("{tag} OK done\r\n").as_bytes())
                    .await;
            }
        }
    });

    (addr, recorded)
}

#[tokio::test]
async fn imap_move_and_uidplus_mutation_wire_commands() {
    let (addr, commands) =
        spawn_mock_imap_server("IMAP4rev1 MOVE UIDPLUS").await;
    let stream = TcpStream::connect(addr).await.expect("connect");
    let mut session =
        ImapSession::from_stream_with_timeout(stream, Duration::from_secs(5))
            .await
            .expect("greeting");
    session.capability().await.expect("cap");

    session
        .uid_move(&[3, 1, 2], "Archive")
        .await
        .expect("uid_move");
    session
        .apply_remote_mutation(
            &RemoteMutation::SetRead {
                remote_uid: 5,
                read: true,
            },
            "Archive",
            "Trash",
        )
        .await
        .expect("set read");
    session
        .apply_remote_mutation(
            &RemoteMutation::SetStarred {
                remote_uid: 6,
                starred: false,
            },
            "Archive",
            "Trash",
        )
        .await
        .expect("set starred");
    session
        .apply_remote_mutation(
            &RemoteMutation::MoveToTrash { remote_uid: 7 },
            "Archive",
            "Trash",
        )
        .await
        .expect("move to trash");
    session
        .apply_remote_mutation(
            &RemoteMutation::Expunge {
                remote_uids: vec![9, 8],
            },
            "Archive",
            "Trash",
        )
        .await
        .expect("expunge");
    session.logout().await.expect("logout");

    let log = commands.lock().expect("commands").clone();
    assert!(log.iter().any(|c| c == "UID MOVE 1:3 \"Archive\""));
    assert!(
        log.iter()
            .any(|c| c == "UID STORE 5 +FLAGS.SILENT (\\Seen)")
    );
    assert!(
        log.iter()
            .any(|c| c == "UID STORE 6 -FLAGS.SILENT (\\Flagged)")
    );
    assert!(log.iter().any(|c| c == "UID MOVE 7 \"Trash\""));
    assert!(
        log.iter()
            .any(|c| c == "UID STORE 8:9 +FLAGS.SILENT (\\Deleted)")
    );
    assert!(log.iter().any(|c| c == "UID EXPUNGE 8:9"));
}

#[tokio::test]
async fn imap_legacy_copy_and_plain_expunge_fallbacks_without_move_or_uidplus()
{
    let (addr, commands) = spawn_mock_imap_server("IMAP4rev1").await;
    let stream = TcpStream::connect(addr).await.expect("connect");
    let mut session =
        ImapSession::from_stream_with_timeout(stream, Duration::from_secs(5))
            .await
            .expect("greeting");
    session.capability().await.expect("cap");

    session
        .uid_move(&[8, 7], "Trash")
        .await
        .expect("fallback copy+delete+expunge");
    session.logout().await.expect("logout");

    let log = commands.lock().expect("commands").clone();
    let copy_idx = log
        .iter()
        .position(|c| c == "UID COPY 7:8 \"Trash\"")
        .expect("UID COPY issued");
    let store_idx = log
        .iter()
        .position(|c| c == "UID STORE 7:8 +FLAGS.SILENT (\\Deleted)")
        .expect("UID STORE \\Deleted issued");
    let expunge_idx = log
        .iter()
        .position(|c| c == "EXPUNGE")
        .expect("plain EXPUNGE fallback issued");
    assert!(copy_idx < store_idx && store_idx < expunge_idx);
    assert!(!log.iter().any(|c| c.starts_with("UID MOVE")));
    assert!(!log.iter().any(|c| c.starts_with("UID EXPUNGE")));
}

#[tokio::test]
async fn imap_uid_move_and_copy_parse_rfc4315_copyuid_and_handle_omission() {
    // Server 1: MOVE + untagged `* OK [COPYUID 999 1:3 101:103] Moved`.
    let listener1 = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr1 = listener1.local_addr().expect("addr");
    tokio::spawn(async move {
        let Ok((stream, _)) = listener1.accept().await else {
            return;
        };
        let mut reader = BufReader::new(stream);
        let _ = reader
            .get_mut()
            .write_all(b"* OK [CAPABILITY IMAP4rev1 MOVE UIDPLUS] ready\r\n")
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
            let Some((tag, rest)) = line.trim().split_once(' ') else {
                continue;
            };
            let upper = rest.to_ascii_uppercase();
            if upper == "CAPABILITY" {
                let _ = reader
                    .get_mut()
                    .write_all(
                        format!(
                            "* CAPABILITY IMAP4rev1 MOVE UIDPLUS\r\n{tag} OK\r\n"
                        )
                        .as_bytes(),
                    )
                    .await;
            } else if upper.starts_with("UID MOVE ") {
                let _ = reader
                    .get_mut()
                    .write_all(
                        format!(
                            "* OK [COPYUID 999 1:3 101:103] Moved\r\n{tag} OK Done\r\n"
                        )
                        .as_bytes(),
                    )
                    .await;
            } else if upper == "LOGOUT" {
                let _ = reader
                    .get_mut()
                    .write_all(format!("* BYE\r\n{tag} OK\r\n").as_bytes())
                    .await;
                break;
            } else {
                let _ = reader
                    .get_mut()
                    .write_all(format!("{tag} OK\r\n").as_bytes())
                    .await;
            }
        }
    });

    let mut session1 = ImapSession::from_stream_with_timeout(
        TcpStream::connect(addr1).await.expect("connect"),
        Duration::from_secs(5),
    )
    .await
    .expect("session");
    session1.capability().await.expect("cap");
    let outcome1: ImapMoveOutcome = session1
        .uid_move(&[3, 1, 2], "Archive")
        .await
        .expect("uid_move");
    assert_eq!(outcome1.dest_folder, "Archive");
    assert_eq!(outcome1.dest_uid_validity, Some(999));
    assert_eq!(
        outcome1.copied_uids,
        BTreeMap::from([(1, 101), (2, 102), (3, 103)])
    );
    session1.logout().await.expect("logout");

    // Server 2: Legacy UID COPY returning tagged `OK [COPYUID 777 7,8 500:501]`.
    let listener2 = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let addr2 = listener2.local_addr().expect("addr");
    tokio::spawn(async move {
        let Ok((stream, _)) = listener2.accept().await else {
            return;
        };
        let mut reader = BufReader::new(stream);
        let _ = reader
            .get_mut()
            .write_all(b"* OK [CAPABILITY IMAP4rev1 UIDPLUS] ready\r\n")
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
            let Some((tag, rest)) = line.trim().split_once(' ') else {
                continue;
            };
            let upper = rest.to_ascii_uppercase();
            if upper == "CAPABILITY" {
                let _ = reader
                    .get_mut()
                    .write_all(
                        format!(
                            "* CAPABILITY IMAP4rev1 UIDPLUS\r\n{tag} OK\r\n"
                        )
                        .as_bytes(),
                    )
                    .await;
            } else if upper.starts_with("UID COPY ") {
                let _ = reader
                    .get_mut()
                    .write_all(
                        format!(
                            "{tag} OK [COPYUID 777 7,8 500:501] Copied\r\n"
                        )
                        .as_bytes(),
                    )
                    .await;
            } else if upper == "LOGOUT" {
                let _ = reader
                    .get_mut()
                    .write_all(format!("* BYE\r\n{tag} OK\r\n").as_bytes())
                    .await;
                break;
            } else {
                let _ = reader
                    .get_mut()
                    .write_all(format!("{tag} OK\r\n").as_bytes())
                    .await;
            }
        }
    });

    let mut session2 = ImapSession::from_stream_with_timeout(
        TcpStream::connect(addr2).await.expect("connect"),
        Duration::from_secs(5),
    )
    .await
    .expect("session");
    session2.capability().await.expect("cap");
    let outcome2 = session2
        .apply_remote_mutation(
            &RemoteMutation::MoveToTrash { remote_uid: 7 },
            "Archive",
            "Trash",
        )
        .await
        .expect("move")
        .expect("move outcome");
    assert_eq!(outcome2.dest_folder, "Trash");
    assert_eq!(outcome2.dest_uid_validity, Some(777));
    assert_eq!(outcome2.copied_uids, BTreeMap::from([(7, 500), (8, 501)]));
    session2.logout().await.expect("logout");

    // Server 3: Omits COPYUID -> copied_uids stays empty so callers fail closed.
    let (addr3, _) = spawn_mock_imap_server("IMAP4rev1 MOVE").await;
    let mut session3 = ImapSession::from_stream_with_timeout(
        TcpStream::connect(addr3).await.expect("connect"),
        Duration::from_secs(5),
    )
    .await
    .expect("session");
    session3.capability().await.expect("cap");
    let outcome3 = session3.uid_move(&[12], "Trash").await.expect("uid_move");
    assert!(outcome3.copied_uids.is_empty());
    assert_eq!(outcome3.dest_uid_validity, None);
    session3.logout().await.expect("logout");
}
