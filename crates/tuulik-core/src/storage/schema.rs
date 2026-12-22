//! Schema DDL, built-in category seeds, and idempotent `SQLite` migrations.

use rusqlite::{OptionalExtension, params};

use super::Storage;
use crate::domain::Urgency;
use crate::error::CoreError;

const SCHEMA_VERSION_1: i64 = 1;
const SCHEMA_VERSION_2: i64 = 2;
const SCHEMA_VERSION_3: i64 = 3;
const SCHEMA_VERSION_4: i64 = 4;
const SCHEMA_VERSION_5: i64 = 5;
const SCHEMA_VERSION_6: i64 = 6;
const SCHEMA_VERSION_7: i64 = 7;
const SCHEMA_VERSION_8: i64 = 8;
const SCHEMA_VERSION_9: i64 = 9;
const SCHEMA_VERSION_10: i64 = 10;
const SCHEMA_VERSION_11: i64 = 11;
const SCHEMA_VERSION_12: i64 = 12;
const SCHEMA_VERSION_13: i64 = 13;
const SCHEMA_VERSION_14: i64 = 14;
const SCHEMA_VERSION_15: i64 = 15;
const SCHEMA_VERSION_16: i64 = 16;
const SCHEMA_VERSION_17: i64 = 17;
const SCHEMA_VERSION_18: i64 = 18;
const SCHEMA_VERSION_19: i64 = 19;
const SCHEMA_VERSION_20: i64 = 20;
const SCHEMA_VERSION_21: i64 = 21;
const SCHEMA_VERSION_22: i64 = 22;
const SCHEMA_VERSION_23: i64 = 23;

const MIGRATION_V15_REBUILD_ACCOUNTS_SQL: &str = r"
DROP TABLE IF EXISTS accounts_v15;

CREATE TABLE accounts_v15 (
    id              TEXT PRIMARY KEY,
    email           TEXT NOT NULL,
    display_name    TEXT NOT NULL,
    provider_id     TEXT NOT NULL,
    auth_mode       TEXT NOT NULL,
    credential_ref  TEXT NOT NULL,
    imap_host       TEXT NOT NULL,
    imap_port       INTEGER NOT NULL,
    smtp_host       TEXT NOT NULL,
    smtp_port       INTEGER NOT NULL,
    max_concurrency INTEGER NOT NULL DEFAULT 2,
    idle_renew_secs INTEGER NOT NULL DEFAULT 360,
    sync_status     TEXT NOT NULL DEFAULT 'idle',
    last_sync_at    TEXT,
    last_error      TEXT,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL,
    UNIQUE(email, provider_id, imap_host)
);

INSERT INTO accounts_v15 (
    id, email, display_name, provider_id, auth_mode,
    credential_ref, imap_host, imap_port, smtp_host, smtp_port,
    max_concurrency, idle_renew_secs, sync_status, last_sync_at,
    last_error, created_at, updated_at
)
SELECT
    id, email, display_name, LOWER(TRIM(provider_id)), auth_mode,
    credential_ref, LOWER(TRIM(imap_host)), imap_port, smtp_host, smtp_port,
    max_concurrency, idle_renew_secs, sync_status, last_sync_at,
    last_error, created_at, updated_at
FROM accounts;

DROP TABLE accounts;
ALTER TABLE accounts_v15 RENAME TO accounts;
";

const MIGRATION_V14_SQL: &str = r"
CREATE TABLE IF NOT EXISTS compose_drafts (
    id               TEXT PRIMARY KEY,
    account_id       TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    to_json          TEXT NOT NULL DEFAULT '[]',
    cc_json          TEXT NOT NULL DEFAULT '[]',
    bcc_json         TEXT NOT NULL DEFAULT '[]',
    subject          TEXT NOT NULL DEFAULT '',
    body_html        TEXT NOT NULL DEFAULT '',
    body_text        TEXT NOT NULL DEFAULT '',
    attachments_json TEXT NOT NULL DEFAULT '[]',
    updated_at       INTEGER NOT NULL,
    created_at       INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_compose_drafts_updated
    ON compose_drafts(updated_at DESC, id ASC);
";

const MIGRATION_V13_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS acp_config (
    id                             INTEGER PRIMARY KEY CHECK (id = 1),
    enabled                        INTEGER NOT NULL DEFAULT 0,
    agent_preset                   TEXT NOT NULL DEFAULT 'agy',
    command                        TEXT NOT NULL DEFAULT 'agy',
    args_json                      TEXT NOT NULL DEFAULT '["acp"]',
    working_dir                    TEXT,
    system_prompt                  TEXT NOT NULL DEFAULT '',
    forward_analyzed_notifications INTEGER NOT NULL DEFAULT 1,
    forward_every_message_update   INTEGER NOT NULL DEFAULT 0,
    allow_verification_codes       INTEGER NOT NULL DEFAULT 0,
    updated_at                     INTEGER NOT NULL DEFAULT 0
);

INSERT OR IGNORE INTO acp_config (id) VALUES (1);
"#;

const MIGRATION_V12_COLUMNS: &[(&str, &str, &str)] = &[
    (
        "audit_logs",
        "undo_token",
        "ALTER TABLE audit_logs ADD COLUMN undo_token TEXT;",
    ),
    (
        "audit_logs",
        "undo_payload_json",
        "ALTER TABLE audit_logs ADD COLUMN undo_payload_json TEXT;",
    ),
    (
        "audit_logs",
        "undone_at",
        "ALTER TABLE audit_logs ADD COLUMN undone_at INTEGER;",
    ),
    (
        "approval_queue",
        "expires_at",
        "ALTER TABLE approval_queue ADD COLUMN expires_at INTEGER;",
    ),
    (
        "mutation_queue",
        "target_folder",
        "ALTER TABLE mutation_queue ADD COLUMN target_folder TEXT;",
    ),
];

const MIGRATION_V12_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS approval_policy (
    id                          INTEGER PRIMARY KEY CHECK (id = 1),
    review_windows_json         TEXT NOT NULL DEFAULT '["12:30","18:30"]',
    batch_threshold             INTEGER NOT NULL DEFAULT 5,
    allow_urgent_interactive    INTEGER NOT NULL DEFAULT 0,
    urgent_cooldown_secs        INTEGER NOT NULL DEFAULT 300,
    threshold_cooldown_secs     INTEGER NOT NULL DEFAULT 1800,
    proposal_ttl_secs           INTEGER NOT NULL DEFAULT 259200,
    last_urgent_prompt_epoch    INTEGER,
    last_triggered_window_key   TEXT,
    last_threshold_prompt_epoch INTEGER,
    updated_at                  INTEGER NOT NULL DEFAULT 0
);

INSERT OR IGNORE INTO approval_policy (id) VALUES (1);

CREATE UNIQUE INDEX IF NOT EXISTS idx_audit_logs_undo_token
    ON audit_logs (undo_token)
    WHERE undo_token IS NOT NULL;

CREATE INDEX IF NOT EXISTS idx_approval_queue_status_expires
    ON approval_queue (status, expires_at);
"#;

const MIGRATION_V11_SYNC_CHECKPOINT_COLUMNS: &[(&str, &str)] = &[
    (
        "initial_sync_completed",
        "ALTER TABLE sync_checkpoints ADD COLUMN initial_sync_completed INTEGER NOT NULL DEFAULT 0;",
    ),
    (
        "backfill_oldest_uid",
        "ALTER TABLE sync_checkpoints ADD COLUMN backfill_oldest_uid INTEGER;",
    ),
    (
        "backfill_target_uid",
        "ALTER TABLE sync_checkpoints ADD COLUMN backfill_target_uid INTEGER;",
    ),
];

const MIGRATION_V11_CREATE_MESSAGES_SQL: &str = r"
DROP TABLE IF EXISTS messages_v11;

CREATE TABLE messages_v11 (
    id                  TEXT PRIMARY KEY,
    account_id          TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    remote_uid          INTEGER NOT NULL,
    thread_id           TEXT NOT NULL,
    from_name           TEXT,
    from_email          TEXT NOT NULL,
    from_domain         TEXT NOT NULL,
    subject             TEXT NOT NULL DEFAULT '',
    snippet             TEXT NOT NULL DEFAULT '',
    body_text           TEXT NOT NULL DEFAULT '',
    body_html_sanitized TEXT,
    extracted_otp       TEXT,
    is_read             INTEGER NOT NULL DEFAULT 0,
    is_starred          INTEGER NOT NULL DEFAULT 0,
    is_deleted_local    INTEGER NOT NULL DEFAULT 0,
    category_id         TEXT NOT NULL REFERENCES categories(id),
    urgency             TEXT NOT NULL,
    triage_source       TEXT NOT NULL,
    ai_summary          TEXT,
    received_at         INTEGER NOT NULL,
    opened_at           INTEGER,
    cleaned_at          INTEGER,
    created_at          INTEGER NOT NULL,
    to_json             TEXT NOT NULL DEFAULT '[]',
    cc_json             TEXT NOT NULL DEFAULT '[]',
    attachments_json    TEXT NOT NULL DEFAULT '[]',
    has_remote_images   INTEGER NOT NULL DEFAULT 0,
    remote_image_count  INTEGER NOT NULL DEFAULT 0,
    list_id             TEXT,
    subject_fingerprint TEXT NOT NULL DEFAULT '',
    triage_confidence   REAL NOT NULL DEFAULT 0.0,
    merge_eligible      INTEGER NOT NULL DEFAULT 1,
    list_unsubscribe    TEXT,
    list_unsub_post     TEXT,
    folder_role         TEXT NOT NULL DEFAULT 'inbox',
    remote_folder       TEXT NOT NULL DEFAULT 'INBOX',
    remote_uid_valid    INTEGER NOT NULL DEFAULT 1,
    rfc_message_id      TEXT,
    reply_to_email      TEXT,
    in_reply_to         TEXT,
    references_header   TEXT,
    remote_msg_id       TEXT,
    body_truncated      INTEGER NOT NULL DEFAULT 0,
    UNIQUE(account_id, remote_folder, remote_uid)
);

INSERT INTO messages_v11 (
    id, account_id, remote_uid, thread_id, from_name, from_email, from_domain,
    subject, snippet, body_text, body_html_sanitized, extracted_otp, is_read,
    is_starred, is_deleted_local, category_id, urgency, triage_source,
    ai_summary, received_at, opened_at, cleaned_at, created_at, to_json,
    cc_json, attachments_json, has_remote_images, remote_image_count, list_id,
    subject_fingerprint, triage_confidence, merge_eligible, list_unsubscribe,
    list_unsub_post, folder_role, remote_folder, remote_uid_valid,
    rfc_message_id, reply_to_email, in_reply_to, references_header,
    remote_msg_id, body_truncated
)
SELECT
    id, account_id, remote_uid, thread_id, from_name, from_email, from_domain,
    subject, snippet, body_text, body_html_sanitized, extracted_otp, is_read,
    is_starred, is_deleted_local, category_id, urgency, triage_source,
    ai_summary, received_at, opened_at, cleaned_at, created_at, to_json,
    cc_json, attachments_json, has_remote_images, remote_image_count, list_id,
    subject_fingerprint, triage_confidence, merge_eligible, list_unsubscribe,
    list_unsub_post, folder_role, remote_folder, remote_uid_valid,
    rfc_message_id, reply_to_email, in_reply_to, references_header,
    NULL, 0
FROM messages;

DROP TABLE messages;
ALTER TABLE messages_v11 RENAME TO messages;
";

const MIGRATION_V11_INDEXES_AND_TRIGGERS_SQL: &str = r"
CREATE INDEX IF NOT EXISTS idx_messages_unified
    ON messages (received_at DESC, is_deleted_local);
CREATE INDEX IF NOT EXISTS idx_messages_cat_time
    ON messages (category_id, received_at DESC, is_read, is_starred);
CREATE INDEX IF NOT EXISTS idx_messages_thread
    ON messages (thread_id, received_at ASC);
CREATE INDEX IF NOT EXISTS idx_messages_account_time
    ON messages (account_id, received_at DESC, is_deleted_local);
CREATE INDEX IF NOT EXISTS idx_messages_sender_cat_time
    ON messages (from_email, category_id, received_at DESC);
CREATE INDEX IF NOT EXISTS idx_messages_cleanup
    ON messages (folder_role, is_deleted_local, is_starred, received_at ASC);
CREATE INDEX IF NOT EXISTS idx_messages_folder_list
    ON messages (is_deleted_local, folder_role, received_at DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_messages_starred
    ON messages (is_deleted_local, is_starred, folder_role, received_at DESC);
CREATE INDEX IF NOT EXISTS idx_messages_account_folder_list
    ON messages (is_deleted_local, account_id, folder_role, received_at DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_messages_starred_keyset
    ON messages (is_deleted_local, is_starred, received_at DESC, id DESC, folder_role);
CREATE INDEX IF NOT EXISTS idx_messages_rfc_message_id
    ON messages (account_id, rfc_message_id);
CREATE INDEX IF NOT EXISTS idx_messages_account_remote_msg_id
    ON messages (account_id, remote_msg_id);

CREATE TRIGGER IF NOT EXISTS messages_fts_ai
AFTER INSERT ON messages BEGIN
    INSERT INTO messages_fts (
        message_id, subject, from_name, from_email, body_text, ai_summary
    ) VALUES (
        new.id, new.subject, COALESCE(new.from_name, ''),
        new.from_email, new.body_text, COALESCE(new.ai_summary, '')
    );
END;

CREATE TRIGGER IF NOT EXISTS messages_fts_ad
AFTER DELETE ON messages BEGIN
    DELETE FROM messages_fts WHERE message_id = old.id;
END;

CREATE TRIGGER IF NOT EXISTS messages_fts_au
AFTER UPDATE OF subject, from_name, from_email, body_text, ai_summary ON messages BEGIN
    DELETE FROM messages_fts WHERE message_id = old.id;
    INSERT INTO messages_fts (
        message_id, subject, from_name, from_email, body_text, ai_summary
    ) VALUES (
        new.id, new.subject, COALESCE(new.from_name, ''),
        new.from_email, new.body_text, COALESCE(new.ai_summary, '')
    );
END;
";

const MIGRATION_V10_COLUMNS: &[(&str, &str, &str)] = &[
    (
        "messages",
        "rfc_message_id",
        "ALTER TABLE messages ADD COLUMN rfc_message_id TEXT;",
    ),
    (
        "messages",
        "reply_to_email",
        "ALTER TABLE messages ADD COLUMN reply_to_email TEXT;",
    ),
    (
        "messages",
        "in_reply_to",
        "ALTER TABLE messages ADD COLUMN in_reply_to TEXT;",
    ),
    (
        "messages",
        "references_header",
        "ALTER TABLE messages ADD COLUMN references_header TEXT;",
    ),
    (
        "digest_buffer",
        "flush_batch_id",
        "ALTER TABLE digest_buffer ADD COLUMN flush_batch_id TEXT;",
    ),
    (
        "notification_policy",
        "digest_delivery_mode",
        "ALTER TABLE notification_policy ADD COLUMN digest_delivery_mode TEXT NOT NULL DEFAULT 'nativeThreadStack';",
    ),
];

const MIGRATION_V10_SQL: &str = r"
CREATE TABLE IF NOT EXISTS outbound_replies (
    id                TEXT PRIMARY KEY,
    idempotency_key   TEXT NOT NULL UNIQUE,
    account_id        TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    parent_message_id TEXT NOT NULL,
    recipient_email   TEXT NOT NULL,
    subject           TEXT NOT NULL,
    body_text         TEXT NOT NULL,
    rfc_message_id    TEXT NOT NULL,
    status            TEXT NOT NULL,
    smtp_response     TEXT,
    error_message     TEXT,
    created_at        INTEGER NOT NULL,
    sent_at           INTEGER
);

CREATE INDEX IF NOT EXISTS idx_messages_rfc_message_id
    ON messages (account_id, rfc_message_id);
CREATE INDEX IF NOT EXISTS idx_digest_buffer_batch
    ON digest_buffer (flush_batch_id, enqueued_at DESC);
CREATE INDEX IF NOT EXISTS idx_outbound_replies_parent_created
    ON outbound_replies (parent_message_id, created_at DESC);
";

const MIGRATION_V9_SQL: &str = r"
CREATE INDEX IF NOT EXISTS idx_messages_account_folder_list
    ON messages (is_deleted_local, account_id, folder_role, received_at DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_messages_starred_keyset
    ON messages (is_deleted_local, is_starred, received_at DESC, id DESC, folder_role);
";

const MIGRATION_V8_SQL: &str = r"
UPDATE messages
SET is_deleted_local = 0
WHERE folder_role = 'trash' AND is_deleted_local = 1;

CREATE INDEX IF NOT EXISTS idx_messages_folder_list
    ON messages (is_deleted_local, folder_role, received_at DESC, id DESC);
CREATE INDEX IF NOT EXISTS idx_messages_starred
    ON messages (is_deleted_local, is_starred, folder_role, received_at DESC);
";

const MIGRATION_V7_SQL: &str = r"
ALTER TABLE messages ADD COLUMN remote_folder TEXT NOT NULL DEFAULT 'INBOX';
ALTER TABLE messages ADD COLUMN remote_uid_valid INTEGER NOT NULL DEFAULT 1;
ALTER TABLE mutation_queue ADD COLUMN source_folder TEXT NOT NULL DEFAULT 'INBOX';
";

const MIGRATION_V6_SQL: &str = r"
ALTER TABLE messages ADD COLUMN list_unsubscribe TEXT;
ALTER TABLE messages ADD COLUMN list_unsub_post TEXT;
ALTER TABLE messages ADD COLUMN folder_role TEXT NOT NULL DEFAULT 'inbox';

ALTER TABLE analysis_records ADD COLUMN list_id TEXT;
ALTER TABLE analysis_records ADD COLUMN opened_at INTEGER;
ALTER TABLE analysis_records ADD COLUMN cleaned_at INTEGER;

ALTER TABLE distillation_runs ADD COLUMN records_analyzed INTEGER NOT NULL DEFAULT 0;
ALTER TABLE distillation_runs ADD COLUMN rules_created INTEGER NOT NULL DEFAULT 0;
ALTER TABLE distillation_runs ADD COLUMN rules_disabled INTEGER NOT NULL DEFAULT 0;
ALTER TABLE distillation_runs ADD COLUMN proposals_queued INTEGER NOT NULL DEFAULT 0;
ALTER TABLE distillation_runs ADD COLUMN summary TEXT NOT NULL DEFAULT '';
ALTER TABLE distillation_runs ADD COLUMN rollback_json TEXT;
ALTER TABLE distillation_runs ADD COLUMN rolled_back_at TEXT;

ALTER TABLE user_profile_prompts ADD COLUMN token_count INTEGER NOT NULL DEFAULT 0;

CREATE TABLE IF NOT EXISTS message_behaviors (
    id         TEXT PRIMARY KEY,
    message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    action     TEXT NOT NULL,
    created_at INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS analysis_records_archive (
    id                  TEXT PRIMARY KEY,
    message_id          TEXT NOT NULL,
    account_id          TEXT NOT NULL,
    from_email          TEXT NOT NULL,
    from_domain         TEXT NOT NULL,
    list_id             TEXT,
    subject_fingerprint TEXT NOT NULL,
    source              TEXT NOT NULL,
    rule_id             TEXT,
    model_id            TEXT,
    predicted_category  TEXT NOT NULL,
    predicted_urgency   TEXT NOT NULL,
    confidence          REAL NOT NULL,
    was_corrected       INTEGER NOT NULL DEFAULT 0,
    corrected_category  TEXT,
    corrected_urgency   TEXT,
    latency_ms          INTEGER NOT NULL DEFAULT 0,
    prompt_tokens       INTEGER NOT NULL DEFAULT 0,
    completion_tokens   INTEGER NOT NULL DEFAULT 0,
    opened_at           INTEGER,
    cleaned_at          INTEGER,
    created_at          INTEGER NOT NULL,
    archived_at         INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS distillation_proposals (
    id            TEXT PRIMARY KEY,
    run_id        TEXT NOT NULL REFERENCES distillation_runs(id) ON DELETE CASCADE,
    tier          TEXT NOT NULL,
    action_type   TEXT NOT NULL,
    summary       TEXT NOT NULL,
    payload_json  TEXT NOT NULL,
    rollback_json TEXT,
    status        TEXT NOT NULL DEFAULT 'pending',
    approval_id   TEXT REFERENCES approval_queue(id),
    created_at    INTEGER NOT NULL,
    resolved_at   INTEGER
);

CREATE TABLE IF NOT EXISTS whitelist_entries (
    id          TEXT PRIMARY KEY,
    match_type  TEXT NOT NULL,
    match_value TEXT NOT NULL,
    note        TEXT NOT NULL DEFAULT '',
    created_at  INTEGER NOT NULL,
    UNIQUE(match_type, match_value)
);

CREATE TABLE IF NOT EXISTS mutation_queue (
    id               TEXT PRIMARY KEY,
    idempotency_key  TEXT NOT NULL UNIQUE,
    account_id       TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    action           TEXT NOT NULL,
    message_ids_json TEXT NOT NULL,
    remote_uids_json TEXT NOT NULL,
    status           TEXT NOT NULL DEFAULT 'pending',
    retry_count      INTEGER NOT NULL DEFAULT 0,
    max_retries      INTEGER NOT NULL DEFAULT 5,
    next_attempt_at  INTEGER NOT NULL,
    last_error       TEXT,
    audit_id         TEXT,
    created_at       INTEGER NOT NULL,
    updated_at       INTEGER NOT NULL,
    completed_at     INTEGER
);

CREATE INDEX IF NOT EXISTS idx_message_behaviors_msg
    ON message_behaviors (message_id, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_distillation_proposals_run
    ON distillation_proposals (run_id, status);
CREATE INDEX IF NOT EXISTS idx_whitelist_lookup
    ON whitelist_entries (match_type, match_value);
CREATE INDEX IF NOT EXISTS idx_mutation_queue_account_status
    ON mutation_queue (account_id, status, next_attempt_at ASC, created_at ASC);
CREATE INDEX IF NOT EXISTS idx_messages_cleanup
    ON messages (folder_role, is_deleted_local, is_starred, received_at ASC);
";

const MIGRATION_V5_SQL: &str = r#"
ALTER TABLE messages ADD COLUMN list_id TEXT;
ALTER TABLE messages ADD COLUMN subject_fingerprint TEXT NOT NULL DEFAULT '';
ALTER TABLE messages ADD COLUMN triage_confidence REAL NOT NULL DEFAULT 0.0;
ALTER TABLE messages ADD COLUMN merge_eligible INTEGER NOT NULL DEFAULT 1;

CREATE TABLE IF NOT EXISTS ai_config (
    id                       INTEGER PRIMARY KEY CHECK (id = 1),
    decision_enabled         INTEGER NOT NULL DEFAULT 0,
    decision_provider        TEXT NOT NULL DEFAULT 'layaLocal',
    decision_endpoint        TEXT NOT NULL DEFAULT 'http://127.0.0.1:18421',
    decision_model           TEXT NOT NULL DEFAULT 'laya-modernbert-email-v1',
    decision_credential_id   TEXT,
    confidence_threshold     REAL NOT NULL DEFAULT 0.85,
    generative_provider      TEXT NOT NULL DEFAULT 'localLlm',
    generative_endpoint      TEXT NOT NULL DEFAULT 'http://127.0.0.1:18422/v1',
    generative_model         TEXT NOT NULL DEFAULT 'qwen3.5-2b-q4_k_m',
    generative_credential_id TEXT,
    cli_preset               TEXT,
    cli_command              TEXT,
    cli_extra_args_json      TEXT NOT NULL DEFAULT '[]',
    global_preference_prompt TEXT NOT NULL DEFAULT '',
    otp_bypass_silent        INTEGER NOT NULL DEFAULT 1,
    updated_at               INTEGER NOT NULL DEFAULT 0
);

INSERT OR IGNORE INTO ai_config (id) VALUES (1);

CREATE TABLE IF NOT EXISTS notification_policy (
    id                      INTEGER PRIMARY KEY CHECK (id = 1),
    digest_interval_minutes INTEGER NOT NULL DEFAULT 30,
    digest_fixed_times_json TEXT NOT NULL DEFAULT '["09:00","14:00","18:00"]',
    quiet_hours_enabled     INTEGER NOT NULL DEFAULT 0,
    quiet_hours_start       TEXT NOT NULL DEFAULT '22:00',
    quiet_hours_end         TEXT NOT NULL DEFAULT '08:00',
    otp_bypass_quiet_hours  INTEGER NOT NULL DEFAULT 1,
    otp_bypass_silent       INTEGER NOT NULL DEFAULT 1,
    updated_at              INTEGER NOT NULL DEFAULT 0
);

INSERT OR IGNORE INTO notification_policy (id) VALUES (1);

CREATE TABLE IF NOT EXISTS digest_buffer (
    id            TEXT PRIMARY KEY,
    message_id    TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    account_id    TEXT NOT NULL,
    category_id   TEXT NOT NULL,
    category_name TEXT NOT NULL,
    from_email    TEXT NOT NULL,
    subject       TEXT NOT NULL,
    ai_summary    TEXT,
    enqueued_at   INTEGER NOT NULL,
    flushed_at    INTEGER
);

CREATE INDEX IF NOT EXISTS idx_analysis_message_id
    ON analysis_records (message_id, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_correction_memory_recall
    ON correction_memory (active, from_domain, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_digest_buffer_pending
    ON digest_buffer (flushed_at, enqueued_at ASC);
CREATE INDEX IF NOT EXISTS idx_messages_sender_cat_time
    ON messages (from_email, category_id, received_at DESC);
"#;

const MIGRATION_V4_SQL: &str = r"
CREATE TABLE IF NOT EXISTS mail_events (
    id             TEXT PRIMARY KEY,
    account_id     TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    folder         TEXT NOT NULL,
    event_type     TEXT NOT NULL,
    new_count      INTEGER NOT NULL DEFAULT 0,
    expunged_count INTEGER NOT NULL DEFAULT 0,
    payload_json   TEXT NOT NULL,
    created_at     INTEGER NOT NULL,
    consumed_at    INTEGER
);

CREATE INDEX IF NOT EXISTS idx_mail_events_unconsumed
    ON mail_events (consumed_at, created_at ASC);
";

const MIGRATION_V3_SQL: &str = r"
ALTER TABLE messages ADD COLUMN to_json TEXT NOT NULL DEFAULT '[]';
ALTER TABLE messages ADD COLUMN cc_json TEXT NOT NULL DEFAULT '[]';
ALTER TABLE messages ADD COLUMN attachments_json TEXT NOT NULL DEFAULT '[]';
ALTER TABLE messages ADD COLUMN has_remote_images INTEGER NOT NULL DEFAULT 0;
ALTER TABLE messages ADD COLUMN remote_image_count INTEGER NOT NULL DEFAULT 0;

CREATE TABLE IF NOT EXISTS sync_checkpoints (
    account_id     TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    folder         TEXT NOT NULL,
    uid_validity   INTEGER,
    highest_modseq INTEGER,
    last_seen_uid  INTEGER NOT NULL DEFAULT 0,
    updated_at     INTEGER NOT NULL,
    PRIMARY KEY (account_id, folder)
);

CREATE INDEX IF NOT EXISTS idx_messages_account_time
    ON messages (account_id, received_at DESC, is_deleted_local);
";

const MIGRATION_V2_SQL: &str = r"
CREATE TABLE IF NOT EXISTS credential_metadata (
    id                  TEXT PRIMARY KEY,
    label               TEXT NOT NULL,
    kind                TEXT NOT NULL,
    account_or_provider TEXT NOT NULL,
    service_namespace   TEXT NOT NULL,
    credential_ref      TEXT NOT NULL UNIQUE,
    updated_at          TEXT NOT NULL,
    created_at          TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_credential_metadata_updated
    ON credential_metadata (updated_at DESC, id ASC);
";

const MIGRATION_V1_SQL: &str = r"
CREATE TABLE IF NOT EXISTS accounts (
    id              TEXT PRIMARY KEY,
    email           TEXT NOT NULL UNIQUE,
    display_name    TEXT NOT NULL,
    provider_id     TEXT NOT NULL,
    auth_mode       TEXT NOT NULL,
    credential_ref  TEXT NOT NULL,
    imap_host       TEXT NOT NULL,
    imap_port       INTEGER NOT NULL,
    smtp_host       TEXT NOT NULL,
    smtp_port       INTEGER NOT NULL,
    max_concurrency INTEGER NOT NULL DEFAULT 2,
    idle_renew_secs INTEGER NOT NULL DEFAULT 360,
    sync_status     TEXT NOT NULL DEFAULT 'idle',
    last_sync_at    TEXT,
    last_error      TEXT,
    created_at      INTEGER NOT NULL,
    updated_at      INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS categories (
    id                 TEXT PRIMARY KEY,
    name               TEXT NOT NULL,
    description_prompt TEXT NOT NULL,
    default_urgency    TEXT NOT NULL,
    default_merge      INTEGER NOT NULL DEFAULT 1,
    color_token        TEXT NOT NULL,
    is_builtin         INTEGER NOT NULL DEFAULT 0,
    sort_order         INTEGER NOT NULL DEFAULT 100
);

CREATE TABLE IF NOT EXISTS messages (
    id                  TEXT PRIMARY KEY,
    account_id          TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    remote_uid          INTEGER NOT NULL,
    thread_id           TEXT NOT NULL,
    from_name           TEXT,
    from_email          TEXT NOT NULL,
    from_domain         TEXT NOT NULL,
    subject             TEXT NOT NULL DEFAULT '',
    snippet             TEXT NOT NULL DEFAULT '',
    body_text           TEXT NOT NULL DEFAULT '',
    body_html_sanitized TEXT,
    extracted_otp       TEXT,
    is_read             INTEGER NOT NULL DEFAULT 0,
    is_starred          INTEGER NOT NULL DEFAULT 0,
    is_deleted_local    INTEGER NOT NULL DEFAULT 0,
    category_id         TEXT NOT NULL REFERENCES categories(id),
    urgency             TEXT NOT NULL,
    triage_source       TEXT NOT NULL,
    ai_summary          TEXT,
    received_at         INTEGER NOT NULL,
    opened_at           INTEGER,
    cleaned_at          INTEGER,
    created_at          INTEGER NOT NULL,
    UNIQUE(account_id, remote_uid)
);

CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
    message_id UNINDEXED,
    subject,
    from_name,
    from_email,
    body_text,
    ai_summary,
    tokenize = 'trigram'
);

CREATE TRIGGER IF NOT EXISTS messages_fts_ai
AFTER INSERT ON messages BEGIN
    INSERT INTO messages_fts (
        message_id, subject, from_name, from_email, body_text, ai_summary
    ) VALUES (
        new.id, new.subject, COALESCE(new.from_name, ''),
        new.from_email, new.body_text, COALESCE(new.ai_summary, '')
    );
END;

CREATE TRIGGER IF NOT EXISTS messages_fts_ad
AFTER DELETE ON messages BEGIN
    DELETE FROM messages_fts WHERE message_id = old.id;
END;

CREATE TRIGGER IF NOT EXISTS messages_fts_au
AFTER UPDATE OF subject, from_name, from_email, body_text, ai_summary ON messages BEGIN
    DELETE FROM messages_fts WHERE message_id = old.id;
    INSERT INTO messages_fts (
        message_id, subject, from_name, from_email, body_text, ai_summary
    ) VALUES (
        new.id, new.subject, COALESCE(new.from_name, ''),
        new.from_email, new.body_text, COALESCE(new.ai_summary, '')
    );
END;

CREATE TABLE IF NOT EXISTS rules (
    id                 TEXT PRIMARY KEY,
    match_type         TEXT NOT NULL,
    match_value        TEXT NOT NULL,
    account_scope      TEXT,
    target_category_id TEXT NOT NULL REFERENCES categories(id),
    urgency_override   TEXT,
    source             TEXT NOT NULL,
    pinned             INTEGER NOT NULL DEFAULT 0,
    priority           INTEGER NOT NULL DEFAULT 100,
    hit_count          INTEGER NOT NULL DEFAULT 0,
    correction_count   INTEGER NOT NULL DEFAULT 0,
    enabled            INTEGER NOT NULL DEFAULT 1,
    distill_run_id     TEXT,
    created_at         INTEGER NOT NULL,
    updated_at         INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS analysis_records (
    id                  TEXT PRIMARY KEY,
    message_id          TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    account_id          TEXT NOT NULL,
    from_email          TEXT NOT NULL,
    from_domain         TEXT NOT NULL,
    subject_fingerprint TEXT NOT NULL,
    source              TEXT NOT NULL,
    rule_id             TEXT,
    model_id            TEXT,
    predicted_category  TEXT NOT NULL,
    predicted_urgency   TEXT NOT NULL,
    confidence          REAL NOT NULL,
    was_corrected       INTEGER NOT NULL DEFAULT 0,
    corrected_category  TEXT,
    corrected_urgency   TEXT,
    latency_ms          INTEGER NOT NULL DEFAULT 0,
    prompt_tokens       INTEGER NOT NULL DEFAULT 0,
    completion_tokens   INTEGER NOT NULL DEFAULT 0,
    created_at          INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS correction_memory (
    id                  TEXT PRIMARY KEY,
    from_email          TEXT,
    from_domain         TEXT NOT NULL,
    subject_fingerprint TEXT NOT NULL,
    user_reason         TEXT NOT NULL,
    prev_category_id    TEXT,
    target_category_id  TEXT NOT NULL REFERENCES categories(id),
    target_urgency      TEXT,
    weight              REAL NOT NULL DEFAULT 1.0,
    compacted_into_id   TEXT,
    active              INTEGER NOT NULL DEFAULT 1,
    created_at          INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS distillation_runs (
    id           TEXT PRIMARY KEY,
    tier         TEXT NOT NULL,
    window_start INTEGER NOT NULL,
    window_end   INTEGER NOT NULL,
    status       TEXT NOT NULL,
    stats_json   TEXT NOT NULL,
    started_at   INTEGER NOT NULL,
    finished_at  INTEGER
);

CREATE TABLE IF NOT EXISTS user_profile_prompts (
    version        INTEGER PRIMARY KEY AUTOINCREMENT,
    prompt_text    TEXT NOT NULL,
    distill_run_id TEXT REFERENCES distillation_runs(id),
    is_active      INTEGER NOT NULL DEFAULT 0,
    created_at     INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS approval_queue (
    id                 TEXT PRIMARY KEY,
    kind               TEXT NOT NULL,
    title              TEXT NOT NULL,
    affected_count     INTEGER NOT NULL DEFAULT 0,
    source             TEXT NOT NULL,
    payload_json       TEXT NOT NULL,
    status             TEXT NOT NULL DEFAULT 'pending_batch_review',
    urgent_interactive INTEGER NOT NULL DEFAULT 0,
    created_at         TEXT NOT NULL,
    scheduled_window   TEXT,
    resolved_at        TEXT,
    reviewer_note      TEXT
);

CREATE TABLE IF NOT EXISTS audit_logs (
    id               TEXT PRIMARY KEY,
    actor            TEXT NOT NULL,
    action           TEXT NOT NULL,
    affected_count   INTEGER NOT NULL DEFAULT 0,
    os_auth_verified INTEGER NOT NULL DEFAULT 0,
    detail_json      TEXT NOT NULL,
    created_at       INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_messages_unified
    ON messages (received_at DESC, is_deleted_local);
CREATE INDEX IF NOT EXISTS idx_messages_cat_time
    ON messages (category_id, received_at DESC, is_read, is_starred);
CREATE INDEX IF NOT EXISTS idx_messages_thread
    ON messages (thread_id, received_at ASC);
CREATE INDEX IF NOT EXISTS idx_rules_lookup
    ON rules (enabled, match_type, match_value, priority DESC);
CREATE INDEX IF NOT EXISTS idx_analysis_distill
    ON analysis_records (created_at, from_domain, from_email, source);
CREATE INDEX IF NOT EXISTS idx_approval_queue_status
    ON approval_queue (status, created_at ASC);
CREATE INDEX IF NOT EXISTS idx_audit_logs_created
    ON audit_logs (created_at DESC);
";

const DEFAULT_CATEGORIES: &[(&str, &str, &str, Urgency, &str, i32)] = &[
    (
        "verification",
        "Verification & Security",
        "One-time passcodes, login/2FA codes, account activation links, password resets, and suspicious-login security alerts",
        Urgency::Instant,
        "amber",
        10,
    ),
    (
        "work",
        "Work & Priority",
        "Direct human work correspondence, actionable business requests, and urgent operational incidents (exclude bulk marketing or newsletters)",
        Urgency::Instant,
        "blue",
        20,
    ),
    (
        "finance",
        "Finance & Billing",
        "Invoices, bank/card statements, payment receipts, tax documents, and billing/renewal notices (exclude credit-card promos or upsells)",
        Urgency::Digest,
        "emerald",
        30,
    ),
    (
        "collab",
        "Collaboration",
        "Concrete code, PR, issue, comment, review, CI/CD, and project-task updates (exclude platform marketing, surveys, or billing notices)",
        Urgency::Digest,
        "violet",
        40,
    ),
    (
        "order",
        "Orders & Shipping",
        "E-commerce order confirmations, shipping/parcel tracking, delivery, and refund updates (exclude store promotions or recommendations)",
        Urgency::Digest,
        "cyan",
        50,
    ),
    (
        "newsletter",
        "Newsletters",
        "Subscribed digests, editorial essays, release notes, and periodic content updates",
        Urgency::Silent,
        "slate",
        60,
    ),
    (
        "promo",
        "Promotions",
        "Marketing campaigns, discounts, product recommendations, surveys, event invites, and re-engagement emails even from known services",
        Urgency::Silent,
        "rose",
        70,
    ),
    (
        "spam",
        "Spam & Junk",
        "Unsolicited junk mail, phishing/scam attempts, and low-value automated noise",
        Urgency::Silent,
        "zinc",
        80,
    ),
];

const V1_TO_V16_CATEGORY_PROMPT_UPDATES: &[(&str, &str, &str)] = &[
    (
        "verification",
        "One-time passwords, login codes, account activation, security alerts",
        "One-time passcodes, login/2FA codes, account activation links, password resets, and suspicious-login security alerts",
    ),
    (
        "work",
        "Direct human work correspondence and urgent operational updates",
        "Direct human work correspondence, actionable business requests, and urgent operational incidents (exclude bulk marketing or newsletters)",
    ),
    (
        "finance",
        "Invoices, bank statements, payment receipts, billing notices",
        "Invoices, bank/card statements, payment receipts, tax documents, and billing/renewal notices (exclude credit-card promos or upsells)",
    ),
    (
        "collab",
        "GitHub, Linear, Jira, issue and pull request notifications",
        "Concrete code, PR, issue, comment, review, CI/CD, and project-task updates (exclude platform marketing, surveys, or billing notices)",
    ),
    (
        "order",
        "E-commerce order confirmations and parcel tracking updates",
        "E-commerce order confirmations, shipping/parcel tracking, delivery, and refund updates (exclude store promotions or recommendations)",
    ),
    (
        "newsletter",
        "Subscribed digests, essays, and periodic editorial updates",
        "Subscribed digests, editorial essays, release notes, and periodic content updates",
    ),
    (
        "promo",
        "Marketing campaigns, discounts, and promotional announcements",
        "Marketing campaigns, discounts, product recommendations, surveys, event invites, and re-engagement emails even from known services",
    ),
    (
        "spam",
        "Unsolicited junk mail and low-value automated noise",
        "Unsolicited junk mail, phishing/scam attempts, and low-value automated noise",
    ),
];

impl Storage {
    pub(super) fn migrate_up_to(
        &mut self,
        max_version: i64,
    ) -> Result<(), CoreError> {
        self.conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS schema_migrations (
                version    INTEGER PRIMARY KEY,
                applied_at INTEGER NOT NULL
            );",
        )?;

        let current_version: i64 = self.conn.query_row(
            "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
            [],
            |row| row.get(0),
        )?;

        if current_version < SCHEMA_VERSION_1 {
            let tx = self.conn.transaction()?;
            tx.execute_batch(MIGRATION_V1_SQL)?;

            for &(id, name, prompt, urgency, color_token, sort_order) in
                DEFAULT_CATEGORIES
            {
                tx.execute(
                    "INSERT OR IGNORE INTO categories (
                        id, name, description_prompt, default_urgency,
                        default_merge, color_token, is_builtin, sort_order
                    ) VALUES (?1, ?2, ?3, ?4, 1, ?5, 1, ?6)",
                    params![
                        id,
                        name,
                        prompt,
                        urgency.as_str(),
                        color_token,
                        sort_order
                    ],
                )?;
            }

            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at)
                 VALUES (?1, strftime('%s', 'now'))",
                params![SCHEMA_VERSION_1],
            )?;
            tx.commit()?;
        }

        if current_version < SCHEMA_VERSION_2 {
            let tx = self.conn.transaction()?;
            tx.execute_batch(MIGRATION_V2_SQL)?;
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at)
                 VALUES (?1, strftime('%s', 'now'))",
                params![SCHEMA_VERSION_2],
            )?;
            tx.commit()?;
        }

        if current_version < SCHEMA_VERSION_3 {
            let tx = self.conn.transaction()?;
            tx.execute_batch(MIGRATION_V3_SQL)?;
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at)
                 VALUES (?1, strftime('%s', 'now'))",
                params![SCHEMA_VERSION_3],
            )?;
            tx.commit()?;
        }

        if current_version < SCHEMA_VERSION_4 {
            let tx = self.conn.transaction()?;
            tx.execute_batch(MIGRATION_V4_SQL)?;
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at)
                 VALUES (?1, strftime('%s', 'now'))",
                params![SCHEMA_VERSION_4],
            )?;
            tx.commit()?;
        }

        if current_version < SCHEMA_VERSION_5 {
            let tx = self.conn.transaction()?;
            tx.execute_batch(MIGRATION_V5_SQL)?;
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at)
                 VALUES (?1, strftime('%s', 'now'))",
                params![SCHEMA_VERSION_5],
            )?;
            tx.commit()?;
        }

        if current_version < SCHEMA_VERSION_6 {
            let tx = self.conn.transaction()?;
            tx.execute_batch(MIGRATION_V6_SQL)?;
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at)
                 VALUES (?1, strftime('%s', 'now'))",
                params![SCHEMA_VERSION_6],
            )?;
            tx.commit()?;
        }

        if current_version < SCHEMA_VERSION_7 {
            let tx = self.conn.transaction()?;
            tx.execute_batch(MIGRATION_V7_SQL)?;
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at)
                 VALUES (?1, strftime('%s', 'now'))",
                params![SCHEMA_VERSION_7],
            )?;
            tx.commit()?;
        }

        if current_version < SCHEMA_VERSION_8 {
            let tx = self.conn.transaction()?;
            tx.execute_batch(MIGRATION_V8_SQL)?;
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at)
                 VALUES (?1, strftime('%s', 'now'))",
                params![SCHEMA_VERSION_8],
            )?;
            tx.commit()?;
        }

        if current_version < SCHEMA_VERSION_9 {
            let tx = self.conn.transaction()?;
            tx.execute_batch(MIGRATION_V9_SQL)?;
            tx.execute(
                "INSERT INTO schema_migrations (version, applied_at)
                 VALUES (?1, strftime('%s', 'now'))",
                params![SCHEMA_VERSION_9],
            )?;
            tx.commit()?;
        }

        if current_version < SCHEMA_VERSION_10 {
            let tx = self.conn.transaction()?;
            for &(table, column, alter_sql) in MIGRATION_V10_COLUMNS {
                if !table_has_column(&tx, table, column)? {
                    tx.execute_batch(alter_sql)?;
                }
            }
            tx.execute_batch(MIGRATION_V10_SQL)?;
            tx.execute(
                "INSERT OR IGNORE INTO schema_migrations (version, applied_at)
                 VALUES (?1, strftime('%s', 'now'))",
                params![SCHEMA_VERSION_10],
            )?;
            tx.commit()?;
        }

        if current_version < SCHEMA_VERSION_11 {
            // `PRAGMA foreign_keys` cannot be changed inside an active
            // transaction; toggle it outside `migrate_v11_inner` and restore
            // `ON` unconditionally regardless of success or error.
            self.conn.execute_batch("PRAGMA foreign_keys = OFF;")?;
            let migration_res = self.migrate_v11_inner();
            let restore_res =
                self.conn.execute_batch("PRAGMA foreign_keys = ON;");
            migration_res?;
            restore_res?;
        }

        if current_version < SCHEMA_VERSION_12 {
            let tx = self.conn.transaction()?;
            for &(table, column, alter_sql) in MIGRATION_V12_COLUMNS {
                if !table_has_column(&tx, table, column)? {
                    tx.execute_batch(alter_sql)?;
                }
            }
            tx.execute_batch(MIGRATION_V12_SQL)?;
            tx.execute(
                "INSERT OR IGNORE INTO schema_migrations (version, applied_at)
                 VALUES (?1, strftime('%s', 'now'))",
                params![SCHEMA_VERSION_12],
            )?;
            tx.commit()?;
        }

        if current_version < SCHEMA_VERSION_13 {
            let tx = self.conn.transaction()?;
            if !table_has_column(&tx, "credential_metadata", "masked_preview")?
            {
                tx.execute_batch(
                    "ALTER TABLE credential_metadata ADD COLUMN masked_preview TEXT;",
                )?;
            }
            tx.execute_batch(MIGRATION_V13_SQL)?;
            tx.execute(
                "INSERT OR IGNORE INTO schema_migrations (version, applied_at)
                 VALUES (?1, strftime('%s', 'now'))",
                params![SCHEMA_VERSION_13],
            )?;
            tx.commit()?;
        }

        if current_version < SCHEMA_VERSION_14 {
            let tx = self.conn.transaction()?;
            tx.execute_batch(MIGRATION_V14_SQL)?;
            tx.execute(
                "INSERT OR IGNORE INTO schema_migrations (version, applied_at)
                 VALUES (?1, strftime('%s', 'now'))",
                params![SCHEMA_VERSION_14],
            )?;
            tx.commit()?;
        }

        if current_version < SCHEMA_VERSION_15 {
            // `PRAGMA foreign_keys` cannot be changed inside an active
            // transaction; toggle it outside `migrate_v15_inner` so child
            // rows referencing `accounts(id) ON DELETE CASCADE` are preserved.
            self.conn.execute_batch("PRAGMA foreign_keys = OFF;")?;
            let migration_res = self.migrate_v15_inner();
            let restore_res =
                self.conn.execute_batch("PRAGMA foreign_keys = ON;");
            migration_res?;
            restore_res?;
        }

        if current_version < SCHEMA_VERSION_16 {
            let tx = self.conn.transaction()?;
            for &(id, old_prompt, new_prompt) in
                V1_TO_V16_CATEGORY_PROMPT_UPDATES
            {
                tx.execute(
                    "UPDATE categories
                     SET description_prompt = ?3
                     WHERE id = ?1
                       AND is_builtin = 1
                       AND description_prompt = ?2",
                    params![id, old_prompt, new_prompt],
                )?;
            }

            let active_profile: Option<String> = tx
                .query_row(
                    "SELECT prompt_text
                     FROM user_profile_prompts
                     WHERE is_active = 1
                     ORDER BY version DESC
                     LIMIT 1",
                    [],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(profile_text) = active_profile
                && !profile_text.trim().is_empty()
            {
                tx.execute(
                    "UPDATE ai_config
                     SET global_preference_prompt = ?1
                     WHERE id = 1
                       AND TRIM(global_preference_prompt) = ''",
                    params![profile_text],
                )?;
            }

            let candidate_rules: Vec<(String, String, String)> = {
                let mut stmt = tx.prepare(
                    "SELECT id, match_type, match_value
                     FROM rules
                     WHERE enabled = 1
                       AND pinned = 0
                       AND source IN ('daily_distill', 'weekly_distill')
                       AND match_type IN ('domain', 'sender')",
                )?;
                let rows = stmt.query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                })?;
                rows.collect::<Result<Vec<_>, _>>()?
            };
            for (rule_id, match_type, match_value) in candidate_rules {
                let should_disable = match_type == "domain"
                    || crate::distillation::is_multipurpose_automated_sender(
                        &match_value,
                    );
                if should_disable {
                    tx.execute(
                        "UPDATE rules SET enabled = 0 WHERE id = ?1",
                        params![rule_id],
                    )?;
                }
            }

            tx.execute(
                "INSERT OR IGNORE INTO schema_migrations (version, applied_at)
                 VALUES (?1, strftime('%s', 'now'))",
                params![SCHEMA_VERSION_16],
            )?;
            tx.commit()?;
        }

        if current_version < SCHEMA_VERSION_17 {
            let tx = self.conn.transaction()?;
            if !table_has_column(&tx, "messages", "triage_body_clean")? {
                tx.execute_batch(
                    "ALTER TABLE messages ADD COLUMN triage_body_clean TEXT;",
                )?;
            }
            if !table_has_column(&tx, "messages", "triage_clean_version")? {
                tx.execute_batch(
                    "ALTER TABLE messages
                     ADD COLUMN triage_clean_version INTEGER NOT NULL DEFAULT 0;",
                )?;
            }
            tx.execute(
                "INSERT OR IGNORE INTO schema_migrations (version, applied_at)
                 VALUES (?1, strftime('%s', 'now'))",
                params![SCHEMA_VERSION_17],
            )?;
            tx.commit()?;
        }

        if current_version < SCHEMA_VERSION_18
            && max_version >= SCHEMA_VERSION_18
        {
            let tx = self.conn.transaction()?;
            // One-time cache invalidation so already-synced messages re-fetch
            // sanitized `<style>` and parse-time `cid:` inline images cleanly
            // while preserving `__absent__:` folder sentinels.
            tx.execute(
                "DELETE FROM sync_checkpoints WHERE folder NOT LIKE '__absent__:%'",
                [],
            )?;
            tx.execute(
                "INSERT OR IGNORE INTO schema_migrations (version, applied_at)
                 VALUES (?1, strftime('%s', 'now'))",
                params![SCHEMA_VERSION_18],
            )?;
            tx.commit()?;
        }

        if current_version < SCHEMA_VERSION_19
            && max_version >= SCHEMA_VERSION_19
        {
            let tx = self.conn.transaction()?;
            if !table_has_column(&tx, "acp_config", "model")? {
                tx.execute_batch(
                    "ALTER TABLE acp_config ADD COLUMN model TEXT;",
                )?;
            }
            if !table_has_column(&tx, "acp_config", "permission_policy")? {
                tx.execute_batch(
                    "ALTER TABLE acp_config
                     ADD COLUMN permission_policy TEXT NOT NULL DEFAULT 'denyAll';",
                )?;
            }
            tx.execute(
                "INSERT OR IGNORE INTO schema_migrations (version, applied_at)
                 VALUES (?1, strftime('%s', 'now'))",
                params![SCHEMA_VERSION_19],
            )?;
            tx.commit()?;
        }

        if current_version < SCHEMA_VERSION_20
            && max_version >= SCHEMA_VERSION_20
        {
            let tx = self.conn.transaction()?;
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS update_settings (
                    id                   INTEGER PRIMARY KEY CHECK (id = 1),
                    auto_check           INTEGER NOT NULL DEFAULT 1,
                    include_beta         INTEGER NOT NULL DEFAULT 0,
                    skipped_version      TEXT,
                    last_checked_at_secs INTEGER,
                    client_id            TEXT NOT NULL,
                    updated_at           INTEGER NOT NULL
                );",
            )?;
            tx.execute(
                "INSERT OR IGNORE INTO schema_migrations (version, applied_at)
                 VALUES (?1, strftime('%s', 'now'))",
                params![SCHEMA_VERSION_20],
            )?;
            tx.commit()?;
        }

        if current_version < SCHEMA_VERSION_21
            && max_version >= SCHEMA_VERSION_21
        {
            let tx = self.conn.transaction()?;
            tx.execute_batch(
                "CREATE TABLE IF NOT EXISTS message_translations (
                    message_id                TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
                    target_lang               TEXT NOT NULL,
                    source_hash               TEXT NOT NULL,
                    translated_subject        TEXT NOT NULL,
                    translated_body_text      TEXT NOT NULL,
                    translated_html_sanitized TEXT,
                    provider                  TEXT NOT NULL DEFAULT '',
                    model                     TEXT NOT NULL DEFAULT '',
                    created_at                INTEGER NOT NULL,
                    updated_at                INTEGER NOT NULL,
                    PRIMARY KEY (message_id, target_lang)
                );

                CREATE TABLE IF NOT EXISTS assistant_threads (
                    id                 TEXT PRIMARY KEY,
                    title              TEXT NOT NULL,
                    bound_message_id   TEXT,
                    bound_thread_id    TEXT,
                    created_at         INTEGER NOT NULL,
                    updated_at         INTEGER NOT NULL
                );

                CREATE INDEX IF NOT EXISTS idx_assistant_threads_updated
                    ON assistant_threads(updated_at DESC, id ASC);

                CREATE TABLE IF NOT EXISTS assistant_messages (
                    id                 TEXT PRIMARY KEY,
                    thread_id          TEXT NOT NULL REFERENCES assistant_threads(id) ON DELETE CASCADE,
                    role               TEXT NOT NULL,
                    content_text       TEXT NOT NULL DEFAULT '',
                    blocks_json        TEXT NOT NULL DEFAULT '[]',
                    status             TEXT NOT NULL DEFAULT 'completed',
                    context_json       TEXT,
                    error_message      TEXT,
                    created_at         INTEGER NOT NULL
                );

                CREATE INDEX IF NOT EXISTS idx_assistant_messages_thread
                    ON assistant_messages(thread_id, created_at ASC, id ASC);

                CREATE TABLE IF NOT EXISTS privacy_settings (
                    id                  INTEGER PRIMARY KEY CHECK (id = 1),
                    mask_otp_in_display INTEGER NOT NULL DEFAULT 0,
                    updated_at          INTEGER NOT NULL DEFAULT 0
                );

                INSERT OR IGNORE INTO privacy_settings (id, mask_otp_in_display, updated_at)
                    VALUES (1, 0, 0);

                CREATE INDEX IF NOT EXISTS idx_messages_account_rfc_id
                    ON messages(account_id, rfc_message_id)
                    WHERE rfc_message_id IS NOT NULL;",
            )?;
            super::messages::backfill_rfc5322_threads_on_tx(&tx)?;
            tx.execute(
                "INSERT OR IGNORE INTO schema_migrations (version, applied_at)
                 VALUES (?1, strftime('%s', 'now'))",
                params![SCHEMA_VERSION_21],
            )?;
            tx.commit()?;
        }

        if current_version < SCHEMA_VERSION_22
            && max_version >= SCHEMA_VERSION_22
        {
            let tx = self.conn.transaction()?;
            if !table_has_column(&tx, "assistant_messages", "reverted_at")? {
                tx.execute_batch(
                    "ALTER TABLE assistant_messages ADD COLUMN reverted_at INTEGER;",
                )?;
            }
            tx.execute_batch(
                "CREATE INDEX IF NOT EXISTS idx_assistant_messages_thread_active
                    ON assistant_messages(thread_id, created_at ASC, id ASC)
                    WHERE reverted_at IS NULL;",
            )?;
            tx.execute(
                "INSERT OR IGNORE INTO schema_migrations (version, applied_at)
                 VALUES (?1, strftime('%s', 'now'))",
                params![SCHEMA_VERSION_22],
            )?;
            tx.commit()?;
        }

        if current_version < SCHEMA_VERSION_23
            && max_version >= SCHEMA_VERSION_23
        {
            let tx = self.conn.transaction()?;
            if !table_has_column(
                &tx,
                "privacy_settings",
                "diagnostics_enabled",
            )? {
                tx.execute_batch(
                    "ALTER TABLE privacy_settings
                     ADD COLUMN diagnostics_enabled INTEGER NOT NULL DEFAULT 1;",
                )?;
            }
            tx.execute(
                "INSERT OR IGNORE INTO schema_migrations (version, applied_at)
                 VALUES (?1, strftime('%s', 'now'))",
                params![SCHEMA_VERSION_23],
            )?;
            tx.commit()?;
        }

        Ok(())
    }

    fn migrate_v15_inner(&mut self) -> Result<(), CoreError> {
        let tx = self.conn.transaction()?;
        tx.execute_batch(MIGRATION_V15_REBUILD_ACCOUNTS_SQL)?;

        {
            let mut fk_stmt = tx.prepare("PRAGMA foreign_key_check")?;
            let mut fk_rows = fk_stmt.query([])?;
            if let Some(row) = fk_rows.next()? {
                let table: String = row.get(0)?;
                let rowid: i64 = row.get(1)?;
                let parent: String = row.get(2)?;
                let fkid: i64 = row.get(3)?;
                return Err(CoreError::Adapter(format!(
                    "schema v15 foreign_key_check failed: table={table} rowid={rowid} parent={parent} fkid={fkid}"
                )));
            }
        }

        tx.execute(
            "INSERT OR IGNORE INTO schema_migrations (version, applied_at)
             VALUES (?1, strftime('%s', 'now'))",
            params![SCHEMA_VERSION_15],
        )?;
        tx.commit()?;
        Ok(())
    }

    fn migrate_v11_inner(&mut self) -> Result<(), CoreError> {
        let tx = self.conn.transaction()?;

        let mut added_initial_sync_completed = false;
        for &(column, alter_sql) in MIGRATION_V11_SYNC_CHECKPOINT_COLUMNS {
            if !table_has_column(&tx, "sync_checkpoints", column)? {
                tx.execute_batch(alter_sql)?;
                if column == "initial_sync_completed" {
                    added_initial_sync_completed = true;
                }
            }
        }
        if added_initial_sync_completed {
            tx.execute(
                "UPDATE sync_checkpoints
                 SET initial_sync_completed = 1,
                     backfill_target_uid = 0
                 WHERE last_seen_uid > 0",
                [],
            )?;
        }

        let needs_messages_rebuild =
            !table_has_column(&tx, "messages", "remote_msg_id")?
                || !table_has_column(&tx, "messages", "body_truncated")?;
        if needs_messages_rebuild {
            tx.execute_batch(MIGRATION_V11_CREATE_MESSAGES_SQL)?;
        }
        tx.execute_batch(MIGRATION_V11_INDEXES_AND_TRIGGERS_SQL)?;

        {
            let mut fk_stmt = tx.prepare("PRAGMA foreign_key_check")?;
            let mut fk_rows = fk_stmt.query([])?;
            if let Some(row) = fk_rows.next()? {
                let table: String = row.get(0)?;
                let rowid: i64 = row.get(1)?;
                let parent: String = row.get(2)?;
                let fkid: i64 = row.get(3)?;
                return Err(CoreError::Adapter(format!(
                    "schema v11 foreign_key_check failed: table={table} rowid={rowid} parent={parent} fkid={fkid}"
                )));
            }
        }

        tx.execute(
            "INSERT OR IGNORE INTO schema_migrations (version, applied_at)
             VALUES (?1, strftime('%s', 'now'))",
            params![SCHEMA_VERSION_11],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Return current applied schema migration version.
    pub fn schema_version(&self) -> Result<i64, CoreError> {
        self.conn
            .query_row(
                "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
                [],
                |row| row.get(0),
            )
            .map_err(CoreError::from)
    }

    /// List all user table names present in the `SQLite` database.
    pub fn list_table_names(&self) -> Result<Vec<String>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT name FROM sqlite_master
             WHERE type = 'table' AND name NOT LIKE 'sqlite_%'
             ORDER BY name ASC",
        )?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }
}

fn table_has_column(
    tx: &rusqlite::Transaction<'_>,
    table: &str,
    column: &str,
) -> Result<bool, CoreError> {
    let pragma = format!("PRAGMA table_info({table})");
    let mut stmt = tx.prepare(&pragma)?;
    let mut rows = stmt.query([])?;
    while let Some(row) = rows.next()? {
        let name: String = row.get(1)?;
        if name == column {
            return Ok(true);
        }
    }
    Ok(false)
}
