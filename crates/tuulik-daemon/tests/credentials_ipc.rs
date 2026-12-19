//! Integration tests for JSO-376: Day-2 Credentials Contract over real
//! authenticated Local IPC, daemon restart persistence, and zero-plaintext
//! security assertions across `SQLite`, ciphertext files, IPC responses, and
//! captured `tracing` logs.

#![expect(
    clippy::expect_used,
    reason = "clippy.toml allow-expect-in-tests does not cover non-#[test] helpers in integration test crates"
)]

use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use serde_json::Value;
use tempfile::TempDir;
use tracing_subscriber::fmt::MakeWriter;
use tuulik_core::{
    AI_CREDENTIAL_SERVICE, CREDENTIALS_FILE_NAME, CredentialKind,
    MAIL_CREDENTIAL_SERVICE, SaveCredentialRequest,
};
use tuulik_daemon::{DaemonConfig, DaemonServer, IpcClient};

#[derive(Clone, Default)]
struct SharedLogBuffer(Arc<Mutex<Vec<u8>>>);

impl SharedLogBuffer {
    fn contents(&self) -> String {
        let guard = self.0.lock().expect("lock log buffer");
        String::from_utf8_lossy(&guard).into_owned()
    }
}

struct BufferWriter(Arc<Mutex<Vec<u8>>>);

impl Write for BufferWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0
            .lock()
            .expect("lock log buffer")
            .extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for SharedLogBuffer {
    type Writer = BufferWriter;

    fn make_writer(&'a self) -> Self::Writer {
        BufferWriter(self.0.clone())
    }
}

fn contains_subsequence(haystack: &[u8], needle: &[u8]) -> bool {
    if needle.is_empty() {
        return false;
    }
    haystack.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn credentials_ipc_roundtrip_restart_persistence_and_zero_plaintext() {
    let log_buf = SharedLogBuffer::default();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .with_ansi(false)
        .with_writer(log_buf.clone())
        .finish();
    tracing::subscriber::set_global_default(subscriber)
        .expect("install global test tracing subscriber");

    let dir = TempDir::new().expect("tempdir");
    let data_dir = dir.path().to_path_buf();

    let ai_secret = "sk-live-tuulik-zero-leak-ai-948271635";
    let mail_secret = "app-pass-tuulik-zero-leak-mail-11223344";

    // Phase 1: Start daemon #1 with opt-in file root keystore and execute
    // authenticated save + list + aliases.
    let server1 = DaemonServer::start(
        DaemonConfig::for_data_dir(data_dir.clone()).with_file_root_key(),
    )
    .expect("start daemon #1");

    let mut client1 = IpcClient::connect_from_data_dir(
        server1.endpoint(),
        server1.data_dir(),
        "credentials-test-1",
    )
    .expect("connect daemon #1");

    // Empty initial list.
    assert!(
        client1
            .list_credentials()
            .expect("initial list_credentials")
            .is_empty()
    );

    // Invalid input rejected cleanly via RPC error.
    let bad_req = SaveCredentialRequest {
        id: "   ".to_owned(),
        label: "Bad".to_owned(),
        kind: CredentialKind::AiApiKey,
        account_or_provider: "openai".to_owned(),
        secret: "not-saved".to_owned(),
    };
    assert!(client1.save_credential(&bad_req).is_err());

    // Save AI API key via primary `save_credential` RPC.
    let save_ai_resp = client1
        .call_raw(
            "save_credential",
            serde_json::to_value(SaveCredentialRequest {
                id: "openai-prod".to_owned(),
                label: "OpenAI Production".to_owned(),
                kind: CredentialKind::AiApiKey,
                account_or_provider: "openai".to_owned(),
                secret: ai_secret.to_owned(),
            })
            .expect("serialize ai req"),
        )
        .expect("call save_credential");
    assert!(save_ai_resp.ok, "save_credential failed: {save_ai_resp:?}");
    let save_ai_json = serde_json::to_string(&save_ai_resp).expect("json");
    assert!(!save_ai_json.contains(ai_secret));
    let saved_ai_result = save_ai_resp.result.expect("result");
    assert_eq!(saved_ai_result["id"], "openai-prod");
    assert_eq!(saved_ai_result["kind"], "aiApiKey");
    assert_eq!(saved_ai_result["accountOrProvider"], "openai");
    assert_eq!(saved_ai_result["configured"], true);

    // Save Mail app password via compatibility alias `credential.set`.
    let save_mail_resp = client1
        .call_raw(
            "credential.set",
            serde_json::to_value(SaveCredentialRequest {
                id: "netease-work".to_owned(),
                label: "NetEase 163 Work".to_owned(),
                kind: CredentialKind::MailPassword,
                account_or_provider: "alex@163.com".to_owned(),
                secret: mail_secret.to_owned(),
            })
            .expect("serialize mail req"),
        )
        .expect("call credential.set");
    assert!(save_mail_resp.ok);
    let save_mail_json = serde_json::to_string(&save_mail_resp).expect("json");
    assert!(!save_mail_json.contains(mail_secret));

    // Verify `list_credentials` & `credential.exists` / `credential.list_refs`.
    let list_raw = client1
        .call_raw("list_credentials", Value::Null)
        .expect("call list_credentials");
    assert!(list_raw.ok);
    let list_raw_json = serde_json::to_string(&list_raw).expect("json");
    assert!(!list_raw_json.contains(ai_secret));
    assert!(!list_raw_json.contains(mail_secret));

    let listed = client1.list_credentials().expect("list credentials");
    assert_eq!(listed.len(), 2);
    assert!(listed.iter().all(|item| item.configured));

    let exists_val: Value = client1
        .call(
            "credential.exists",
            serde_json::json!({ "id": "openai-prod" }),
        )
        .expect("credential.exists");
    assert_eq!(exists_val["exists"], true);

    let refs_val: Value = client1
        .call("credential.list_refs", Value::Null)
        .expect("credential.list_refs");
    assert_eq!(refs_val.as_array().map(Vec::len), Some(2));

    // Drop client and gracefully stop daemon #1.
    drop(client1);
    server1.shutdown();

    // Phase 2: Restart daemon #2 against the SAME data_dir and verify
    // persistence + LazyCredentialStore decryption.
    let server2 = DaemonServer::start(
        DaemonConfig::for_data_dir(data_dir.clone()).with_file_root_key(),
    )
    .expect("start daemon #2");

    let mut client2 = IpcClient::connect_from_data_dir(
        server2.endpoint(),
        server2.data_dir(),
        "credentials-test-2",
    )
    .expect("connect daemon #2");

    let persisted = client2
        .list_credentials()
        .expect("list_credentials after restart");
    assert_eq!(persisted.len(), 2);
    assert!(
        persisted
            .iter()
            .any(|c| c.id == "openai-prod" && c.configured)
    );
    assert!(
        persisted
            .iter()
            .any(|c| c.id == "netease-work" && c.configured)
    );

    // Underlying LazyCredentialStore decrypts both secrets after restart.
    let store = server2
        .service()
        .credential_store()
        .expect("daemon credential store configured");
    let loaded_ai = store
        .get(AI_CREDENTIAL_SERVICE, "openai-prod")
        .expect("decrypt ai")
        .expect("ai secret present");
    assert_eq!(loaded_ai.expose(), ai_secret);
    let loaded_mail = store
        .get(MAIL_CREDENTIAL_SERVICE, "netease-work")
        .expect("decrypt mail")
        .expect("mail secret present");
    assert_eq!(loaded_mail.expose(), mail_secret);

    // Delete via `delete_credential` and verify idempotency.
    let del_first = client2
        .delete_credential("openai-prod")
        .expect("delete openai-prod");
    assert!(del_first.deleted);

    let del_second = client2
        .delete_credential("openai-prod")
        .expect("idempotent second delete");
    assert!(!del_second.deleted);

    let remaining = client2.list_credentials().expect("remaining list");
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, "netease-work");
    assert_eq!(
        store
            .get(AI_CREDENTIAL_SERVICE, "openai-prod")
            .expect("get deleted"),
        None
    );

    // Audit logs recorded save (2) + delete (2) = 4 entries.
    assert_eq!(
        server2.service().count_audit_logs().expect("audit count"),
        4
    );

    drop(client2);
    server2.shutdown();

    // Phase 3: Zero-plaintext security assertions across SQLite files,
    // encrypted bundle, and captured tracing logs.
    for file_name in [
        "tuulik.db",
        "tuulik.db-wal",
        "tuulik.db-shm",
        CREDENTIALS_FILE_NAME,
    ] {
        let path = data_dir.join(file_name);
        if path.exists() {
            let bytes = std::fs::read(&path).expect("read artifact file");
            assert!(
                !contains_subsequence(&bytes, ai_secret.as_bytes()),
                "plaintext ai_secret leaked into {file_name}"
            );
            assert!(
                !contains_subsequence(&bytes, mail_secret.as_bytes()),
                "plaintext mail_secret leaked into {file_name}"
            );
        }
    }

    let captured_logs = log_buf.contents();
    assert!(
        captured_logs.contains("saved encrypted credential metadata"),
        "expected daemon credential logs to be captured, got: {captured_logs}"
    );
    assert!(
        !captured_logs.contains(ai_secret),
        "plaintext ai_secret leaked into tracing logs"
    );
    assert!(
        !captured_logs.contains(mail_secret),
        "plaintext mail_secret leaked into tracing logs"
    );

    // Direct SQLite inspection confirms metadata & audit tables exist and
    // contain zero plaintext secret material.
    let reopened_storage =
        tuulik_core::Storage::open(&data_dir.join("tuulik.db"))
            .expect("reopen sqlite db");
    let meta_rows = reopened_storage
        .list_credential_metadata()
        .expect("query credential_metadata");
    assert_eq!(meta_rows.len(), 1);
    let meta_debug = format!("{meta_rows:?}");
    assert!(!meta_debug.contains(ai_secret));
    assert!(!meta_debug.contains(mail_secret));
}
