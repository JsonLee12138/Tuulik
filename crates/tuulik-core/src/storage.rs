//! `SQLite` (`rusqlite` bundled + FTS5) schema migrations and repository layer.
//!
//! Covers all 10 Tuulik core tables plus the `messages_fts` trigram virtual
//! table for fast Chinese/English substring search.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};

use crate::domain::{
    ApprovalKind, ApprovalSource, ApprovalStatus, CredentialKind, SyncStatus,
    Urgency,
};
use crate::dto::{
    AccountSummaryDto, ApprovalProposalSummaryDto, CategorySummaryDto,
    MessageSearchHitDto, NewAccount, NewAnalysisRecord, NewApprovalProposal,
    NewAuditLog, NewCategory, NewCorrectionMemory, NewDistillationRun,
    NewMessage, NewRule, NewUserProfilePrompt,
};
use crate::error::CoreError;

const SCHEMA_VERSION_1: i64 = 1;
const SCHEMA_VERSION_2: i64 = 2;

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
        "One-time passwords, login codes, account activation, security alerts",
        Urgency::Instant,
        "amber",
        10,
    ),
    (
        "work",
        "Work & Priority",
        "Direct human work correspondence and urgent operational updates",
        Urgency::Instant,
        "blue",
        20,
    ),
    (
        "finance",
        "Finance & Billing",
        "Invoices, bank statements, payment receipts, billing notices",
        Urgency::Digest,
        "emerald",
        30,
    ),
    (
        "collab",
        "Collaboration",
        "GitHub, Linear, Jira, issue and pull request notifications",
        Urgency::Digest,
        "violet",
        40,
    ),
    (
        "order",
        "Orders & Shipping",
        "E-commerce order confirmations and parcel tracking updates",
        Urgency::Digest,
        "cyan",
        50,
    ),
    (
        "newsletter",
        "Newsletters",
        "Subscribed digests, essays, and periodic editorial updates",
        Urgency::Silent,
        "slate",
        60,
    ),
    (
        "promo",
        "Promotions",
        "Marketing campaigns, discounts, and promotional announcements",
        Urgency::Silent,
        "rose",
        70,
    ),
    (
        "spam",
        "Spam & Junk",
        "Unsolicited junk mail and low-value automated noise",
        Urgency::Silent,
        "zinc",
        80,
    ),
];

/// Detailed approval queue row fetched from `SQLite`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApprovalRecord {
    pub summary: ApprovalProposalSummaryDto,
    pub payload_json: String,
    pub status: ApprovalStatus,
    pub urgent_interactive: bool,
}

/// Persisted non-secret credential metadata row in `SQLite`.
///
/// Plaintext secrets are strictly stored in [`crate::LazyCredentialStore`];
/// this record holds only sanitized display metadata and the encrypted ref.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CredentialMetadataRecord {
    pub id: String,
    pub label: String,
    pub kind: CredentialKind,
    pub account_or_provider: String,
    pub service_namespace: String,
    pub credential_ref: String,
    pub updated_at: String,
    pub created_at: String,
}

/// 30-day AI routing telemetry aggregated from `analysis_records`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AiWindowStats {
    pub l0_hit_rate_30d: f64,
    pub ai_calls_30d: u64,
}

/// Cross-platform `SQLite` + FTS5 repository for Tuulik.
pub struct Storage {
    conn: Connection,
}

impl std::fmt::Debug for Storage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Storage").finish_non_exhaustive()
    }
}

impl Storage {
    /// Open or create a file-backed `SQLite` database and run idempotent
    /// migrations.
    pub fn open(path: &Path) -> Result<Self, CoreError> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        Self::init(conn)
    }

    /// Open an isolated in-memory `SQLite` database with full schema and seeds.
    pub fn open_in_memory() -> Result<Self, CoreError> {
        let conn = Connection::open_in_memory()?;
        Self::init(conn)
    }

    fn init(conn: Connection) -> Result<Self, CoreError> {
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA foreign_keys = ON;
             PRAGMA busy_timeout = 5000;
             PRAGMA temp_store = MEMORY;",
        )?;

        let mut storage = Self { conn };
        storage.migrate()?;
        Ok(storage)
    }

    fn migrate(&mut self) -> Result<(), CoreError> {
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

    /// Insert a mail account record.
    pub fn insert_account(
        &self,
        account: &NewAccount,
    ) -> Result<(), CoreError> {
        self.conn.execute(
            "INSERT INTO accounts (
                id, email, display_name, provider_id, auth_mode,
                credential_ref, imap_host, imap_port, smtp_host, smtp_port,
                sync_status, last_sync_at, created_at, updated_at
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?13
            )",
            params![
                account.id,
                account.email,
                account.display_name,
                account.provider_id,
                account.auth_mode.as_str(),
                account.credential_ref,
                account.imap_host,
                i64::from(account.imap_port),
                account.smtp_host,
                i64::from(account.smtp_port),
                account.sync_status.as_str(),
                account.last_sync_at,
                account.created_at,
            ],
        )?;
        Ok(())
    }

    /// List account summaries with derived unread counts and zero credential
    /// fields.
    pub fn list_accounts(&self) -> Result<Vec<AccountSummaryDto>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT
                a.id,
                a.email,
                a.display_name,
                a.provider_id,
                a.sync_status,
                COALESCE(SUM(CASE
                    WHEN m.id IS NOT NULL
                         AND m.is_read = 0
                         AND m.is_deleted_local = 0
                    THEN 1 ELSE 0 END), 0) AS unread_count,
                a.last_sync_at
             FROM accounts a
             LEFT JOIN messages m ON m.account_id = a.id
             GROUP BY a.id
             ORDER BY a.created_at ASC, a.email ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let sync_raw: String = row.get(4)?;
            let unread_i64: i64 = row.get(5)?;
            Ok(AccountSummaryDto {
                id: row.get(0)?,
                email: row.get(1)?,
                display_name: row.get(2)?,
                provider_id: row.get(3)?,
                sync_status: parse_db_enum(4, &sync_raw, SyncStatus::from_db)?,
                unread_count: unread_i64.max(0) as u32,
                last_sync_at: row.get(6)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Count active configured accounts.
    pub fn count_accounts(&self) -> Result<u32, CoreError> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM accounts",
            [],
            |row| row.get(0),
        )?;
        Ok(count.max(0) as u32)
    }

    /// Insert or update a category definition.
    pub fn upsert_category(
        &self,
        category: &NewCategory,
    ) -> Result<(), CoreError> {
        self.conn.execute(
            "INSERT INTO categories (
                id, name, description_prompt, default_urgency,
                color_token, is_builtin, sort_order
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
            ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                description_prompt = excluded.description_prompt,
                default_urgency = excluded.default_urgency,
                color_token = excluded.color_token,
                sort_order = excluded.sort_order",
            params![
                category.id,
                category.name,
                category.description_prompt,
                category.default_urgency.as_str(),
                category.color_token,
                i32::from(category.is_builtin),
                category.sort_order,
            ],
        )?;
        Ok(())
    }

    /// List categories with live total and unread counts.
    pub fn list_categories(
        &self,
    ) -> Result<Vec<CategorySummaryDto>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT
                c.id,
                c.name,
                c.default_urgency,
                COALESCE(SUM(CASE
                    WHEN m.id IS NOT NULL
                         AND m.is_read = 0
                         AND m.is_deleted_local = 0
                    THEN 1 ELSE 0 END), 0) AS unread_count,
                COALESCE(SUM(CASE
                    WHEN m.id IS NOT NULL AND m.is_deleted_local = 0
                    THEN 1 ELSE 0 END), 0) AS total_count,
                c.color_token
             FROM categories c
             LEFT JOIN messages m ON m.category_id = c.id
             GROUP BY c.id
             ORDER BY c.sort_order ASC, c.name ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let urgency_raw: String = row.get(2)?;
            let unread_i64: i64 = row.get(3)?;
            let total_i64: i64 = row.get(4)?;
            Ok(CategorySummaryDto {
                id: row.get(0)?,
                name: row.get(1)?,
                default_urgency: parse_db_enum(
                    2,
                    &urgency_raw,
                    Urgency::from_db,
                )?,
                unread_count: unread_i64.max(0) as u32,
                total_count: total_i64.max(0) as u32,
                color_token: row.get(5)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Insert a message (FTS5 index is updated automatically via trigger).
    pub fn insert_message(&self, msg: &NewMessage) -> Result<(), CoreError> {
        self.conn.execute(
            "INSERT INTO messages (
                id, account_id, remote_uid, thread_id, from_name, from_email,
                from_domain, subject, snippet, body_text, is_read, is_starred,
                category_id, urgency, triage_source, received_at, created_at
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                ?15, ?16, ?16
            )",
            params![
                msg.id,
                msg.account_id,
                msg.remote_uid,
                msg.thread_id,
                msg.from_name,
                msg.from_email,
                msg.from_domain,
                msg.subject,
                msg.snippet,
                msg.body_text,
                i32::from(msg.is_read),
                i32::from(msg.is_starred),
                msg.category_id,
                msg.urgency.as_str(),
                msg.triage_source.as_str(),
                msg.received_at,
            ],
        )?;
        Ok(())
    }

    /// Full-text substring search over `messages_fts` (trigram tokenizer).
    pub fn search_messages_fts(
        &self,
        query: &str,
        limit: u32,
    ) -> Result<Vec<MessageSearchHitDto>, CoreError> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Ok(Vec::new());
        }
        // Quote the search phrase so FTS5 treats punctuation safely.
        let escaped = format!("\"{}\"", trimmed.replace('"', "\"\""));
        let mut stmt = self.conn.prepare(
            "SELECT
                m.id, m.account_id, m.from_email, m.subject, m.snippet,
                m.category_id, m.urgency, m.is_read, m.received_at
             FROM messages_fts f
             JOIN messages m ON m.id = f.message_id
             WHERE messages_fts MATCH ?1 AND m.is_deleted_local = 0
             ORDER BY m.received_at DESC
             LIMIT ?2",
        )?;
        let rows =
            stmt.query_map(params![escaped, i64::from(limit)], |row| {
                let urgency_raw: String = row.get(6)?;
                let is_read_int: i64 = row.get(7)?;
                Ok(MessageSearchHitDto {
                    id: row.get(0)?,
                    account_id: row.get(1)?,
                    from_email: row.get(2)?,
                    subject: row.get(3)?,
                    snippet: row.get(4)?,
                    category_id: row.get(5)?,
                    urgency: parse_db_enum(6, &urgency_raw, Urgency::from_db)?,
                    is_read: is_read_int != 0,
                    received_at: row.get(8)?,
                })
            })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Insert an L0 deterministic rule into `rules`.
    pub fn insert_rule(&self, rule: &NewRule) -> Result<(), CoreError> {
        self.conn.execute(
            "INSERT INTO rules (
                id, match_type, match_value, account_scope, target_category_id,
                urgency_override, source, pinned, priority, created_at,
                updated_at
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10
            )",
            params![
                rule.id,
                rule.match_type.as_str(),
                rule.match_value,
                rule.account_scope,
                rule.target_category_id,
                rule.urgency_override.map(Urgency::as_str),
                rule.source.as_str(),
                i32::from(rule.pinned),
                rule.priority,
                rule.created_at,
            ],
        )?;
        Ok(())
    }

    /// Insert a triage analysis record into `analysis_records`.
    pub fn insert_analysis_record(
        &self,
        record: &NewAnalysisRecord,
    ) -> Result<(), CoreError> {
        self.conn.execute(
            "INSERT INTO analysis_records (
                id, message_id, account_id, from_email, from_domain,
                subject_fingerprint, source, predicted_category,
                predicted_urgency, confidence, latency_ms, prompt_tokens,
                completion_tokens, created_at
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14
            )",
            params![
                record.id,
                record.message_id,
                record.account_id,
                record.from_email,
                record.from_domain,
                record.subject_fingerprint,
                record.source.as_str(),
                record.predicted_category,
                record.predicted_urgency.as_str(),
                record.confidence,
                i64::from(record.latency_ms),
                i64::from(record.prompt_tokens),
                i64::from(record.completion_tokens),
                record.created_at,
            ],
        )?;
        Ok(())
    }

    /// Compute 30-day L0 hit rate and AI call count since `since_epoch_secs`.
    pub fn compute_ai_stats_since(
        &self,
        since_epoch_secs: i64,
    ) -> Result<AiWindowStats, CoreError> {
        let (total, l0_hits, ai_calls): (i64, i64, i64) = self.conn.query_row(
            "SELECT
                COUNT(*) AS total,
                COALESCE(SUM(CASE WHEN source = 'l0_rule' THEN 1 ELSE 0 END), 0),
                COALESCE(SUM(CASE
                    WHEN source IN ('l1_decision', 'l2_llm') THEN 1 ELSE 0
                END), 0)
             FROM analysis_records
             WHERE created_at >= ?1",
            params![since_epoch_secs],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;

        let l0_hit_rate_30d = if total > 0 {
            (l0_hits as f64) / (total as f64)
        } else {
            0.0
        };
        Ok(AiWindowStats {
            l0_hit_rate_30d,
            ai_calls_30d: ai_calls.max(0) as u64,
        })
    }

    /// Insert a semantic correction into `correction_memory`.
    pub fn insert_correction_memory(
        &self,
        memory: &NewCorrectionMemory,
    ) -> Result<(), CoreError> {
        self.conn.execute(
            "INSERT INTO correction_memory (
                id, from_email, from_domain, subject_fingerprint, user_reason,
                target_category_id, target_urgency, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                memory.id,
                memory.from_email,
                memory.from_domain,
                memory.subject_fingerprint,
                memory.user_reason,
                memory.target_category_id,
                memory.target_urgency.map(Urgency::as_str),
                memory.created_at,
            ],
        )?;
        Ok(())
    }

    /// Insert a versioned monthly preference prompt into
    /// `user_profile_prompts`.
    pub fn insert_user_profile_prompt(
        &self,
        prompt: &NewUserProfilePrompt,
    ) -> Result<i64, CoreError> {
        self.conn.execute(
            "INSERT INTO user_profile_prompts (
                prompt_text, distill_run_id, is_active, created_at
            ) VALUES (?1, ?2, ?3, ?4)",
            params![
                prompt.prompt_text,
                prompt.distill_run_id,
                i32::from(prompt.is_active),
                prompt.created_at,
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Insert a distillation execution record into `distillation_runs`.
    pub fn insert_distillation_run(
        &self,
        run: &NewDistillationRun,
    ) -> Result<(), CoreError> {
        self.conn.execute(
            "INSERT INTO distillation_runs (
                id, tier, window_start, window_end, status, stats_json,
                started_at, finished_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                run.id,
                run.tier.as_str(),
                run.window_start,
                run.window_end,
                run.status.as_str(),
                run.stats_json,
                run.started_at,
                run.finished_at,
            ],
        )?;
        Ok(())
    }

    /// Enqueue a high-risk proposal into `approval_queue` with status
    /// `pending_batch_review`.
    pub fn enqueue_approval(
        &self,
        proposal: &NewApprovalProposal,
    ) -> Result<ApprovalProposalSummaryDto, CoreError> {
        self.conn.execute(
            "INSERT INTO approval_queue (
                id, kind, title, affected_count, source, payload_json, status,
                urgent_interactive, created_at, scheduled_window
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                proposal.id,
                proposal.kind.as_str(),
                proposal.title,
                i64::from(proposal.affected_count),
                proposal.source.as_str(),
                proposal.payload_json,
                ApprovalStatus::PendingBatchReview.as_str(),
                i32::from(proposal.urgent_interactive),
                proposal.created_at,
                proposal.scheduled_window,
            ],
        )?;

        Ok(ApprovalProposalSummaryDto {
            id: proposal.id.clone(),
            kind: proposal.kind,
            title: proposal.title.clone(),
            affected_count: proposal.affected_count,
            source: proposal.source,
            created_at: proposal.created_at.clone(),
            scheduled_window: proposal.scheduled_window.clone(),
        })
    }

    /// List all proposals awaiting batched review.
    pub fn list_pending_approvals(
        &self,
    ) -> Result<Vec<ApprovalProposalSummaryDto>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, title, affected_count, source, created_at,
                    scheduled_window
             FROM approval_queue
             WHERE status = ?1
             ORDER BY created_at ASC, id ASC",
        )?;
        let rows = stmt.query_map(
            params![ApprovalStatus::PendingBatchReview.as_str()],
            |row| {
                let kind_raw: String = row.get(1)?;
                let affected_i64: i64 = row.get(3)?;
                let source_raw: String = row.get(4)?;
                Ok(ApprovalProposalSummaryDto {
                    id: row.get(0)?,
                    kind: parse_db_enum(1, &kind_raw, ApprovalKind::from_db)?,
                    title: row.get(2)?,
                    affected_count: affected_i64.max(0) as u32,
                    source: parse_db_enum(
                        4,
                        &source_raw,
                        ApprovalSource::from_db,
                    )?,
                    created_at: row.get(5)?,
                    scheduled_window: row.get(6)?,
                })
            },
        )?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Count proposals currently in `pending_batch_review`.
    pub fn count_pending_approvals(&self) -> Result<u32, CoreError> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM approval_queue WHERE status = ?1",
            params![ApprovalStatus::PendingBatchReview.as_str()],
            |row| row.get(0),
        )?;
        Ok(count.max(0) as u32)
    }

    /// Fetch a single approval queue entry by ID.
    pub fn get_approval(
        &self,
        proposal_id: &str,
    ) -> Result<Option<ApprovalRecord>, CoreError> {
        self.conn
            .query_row(
                "SELECT id, kind, title, affected_count, source, payload_json,
                        status, urgent_interactive, created_at, scheduled_window
                 FROM approval_queue
                 WHERE id = ?1",
                params![proposal_id],
                |row| {
                    let kind_raw: String = row.get(1)?;
                    let affected_i64: i64 = row.get(3)?;
                    let source_raw: String = row.get(4)?;
                    let status_raw: String = row.get(6)?;
                    let urgent_int: i64 = row.get(7)?;
                    Ok(ApprovalRecord {
                        summary: ApprovalProposalSummaryDto {
                            id: row.get(0)?,
                            kind: parse_db_enum(
                                1,
                                &kind_raw,
                                ApprovalKind::from_db,
                            )?,
                            title: row.get(2)?,
                            affected_count: affected_i64.max(0) as u32,
                            source: parse_db_enum(
                                4,
                                &source_raw,
                                ApprovalSource::from_db,
                            )?,
                            created_at: row.get(8)?,
                            scheduled_window: row.get(9)?,
                        },
                        payload_json: row.get(5)?,
                        status: parse_db_enum(
                            6,
                            &status_raw,
                            ApprovalStatus::from_db,
                        )?,
                        urgent_interactive: urgent_int != 0,
                    })
                },
            )
            .optional()
            .map_err(CoreError::from)
    }

    /// Atomically transition a `pending_batch_review` approval proposal and
    /// append its corresponding audit log inside a single `SQLite` transaction.
    ///
    /// Rejects duplicate or concurrent resolutions via a guarded `WHERE status
    /// = 'pending_batch_review'` clause so TOCTOU double-approval is
    /// impossible.
    pub fn resolve_approval_atomic(
        &mut self,
        proposal_id: &str,
        status: ApprovalStatus,
        resolved_at: &str,
        reviewer_note: Option<&str>,
        audit: &NewAuditLog,
    ) -> Result<(), CoreError> {
        let tx = self.conn.transaction()?;
        let affected = tx.execute(
            "UPDATE approval_queue
             SET status = ?2, resolved_at = ?3, reviewer_note = ?4
             WHERE id = ?1 AND status = ?5",
            params![
                proposal_id,
                status.as_str(),
                resolved_at,
                reviewer_note,
                ApprovalStatus::PendingBatchReview.as_str(),
            ],
        )?;
        if affected == 0 {
            let exists: Option<i64> = tx
                .query_row(
                    "SELECT 1 FROM approval_queue WHERE id = ?1",
                    params![proposal_id],
                    |row| row.get(0),
                )
                .optional()?;
            return if exists.is_some() {
                Err(CoreError::InvalidInput(format!(
                    "approval proposal `{proposal_id}` is already resolved"
                )))
            } else {
                Err(CoreError::NotFound(format!(
                    "approval proposal `{proposal_id}`"
                )))
            };
        }

        tx.execute(
            "INSERT INTO audit_logs (
                id, actor, action, affected_count, os_auth_verified,
                detail_json, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                audit.id,
                audit.actor,
                audit.action,
                i64::from(audit.affected_count),
                i32::from(audit.os_auth_verified),
                audit.detail_json,
                audit.created_at,
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Append an audit log record.
    pub fn insert_audit_log(&self, log: &NewAuditLog) -> Result<(), CoreError> {
        self.conn.execute(
            "INSERT INTO audit_logs (
                id, actor, action, affected_count, os_auth_verified,
                detail_json, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                log.id,
                log.actor,
                log.action,
                i64::from(log.affected_count),
                i32::from(log.os_auth_verified),
                log.detail_json,
                log.created_at,
            ],
        )?;
        Ok(())
    }

    /// Count rows in `audit_logs`.
    pub fn count_audit_logs(&self) -> Result<u64, CoreError> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM audit_logs",
            [],
            |row| row.get(0),
        )?;
        Ok(count.max(0) as u64)
    }

    /// Fetch a single sanitized credential metadata record by `id`.
    pub fn get_credential_metadata(
        &self,
        id: &str,
    ) -> Result<Option<CredentialMetadataRecord>, CoreError> {
        self.conn
            .query_row(
                "SELECT id, label, kind, account_or_provider,
                        service_namespace, credential_ref, updated_at,
                        created_at
                 FROM credential_metadata
                 WHERE id = ?1",
                params![id],
                |row| {
                    let kind_raw: String = row.get(2)?;
                    Ok(CredentialMetadataRecord {
                        id: row.get(0)?,
                        label: row.get(1)?,
                        kind: parse_db_enum(
                            2,
                            &kind_raw,
                            CredentialKind::from_db,
                        )?,
                        account_or_provider: row.get(3)?,
                        service_namespace: row.get(4)?,
                        credential_ref: row.get(5)?,
                        updated_at: row.get(6)?,
                        created_at: row.get(7)?,
                    })
                },
            )
            .optional()
            .map_err(CoreError::from)
    }

    /// List all sanitized credential metadata rows ordered by most recently
    /// updated.
    pub fn list_credential_metadata(
        &self,
    ) -> Result<Vec<CredentialMetadataRecord>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, label, kind, account_or_provider, service_namespace,
                    credential_ref, updated_at, created_at
             FROM credential_metadata
             ORDER BY updated_at DESC, id ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let kind_raw: String = row.get(2)?;
            Ok(CredentialMetadataRecord {
                id: row.get(0)?,
                label: row.get(1)?,
                kind: parse_db_enum(2, &kind_raw, CredentialKind::from_db)?,
                account_or_provider: row.get(3)?,
                service_namespace: row.get(4)?,
                credential_ref: row.get(5)?,
                updated_at: row.get(6)?,
                created_at: row.get(7)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    /// Atomically upsert sanitized credential metadata and write its audit log
    /// inside a single `SQLite` transaction.
    pub fn upsert_credential_metadata_with_audit(
        &mut self,
        record: &CredentialMetadataRecord,
        audit: &NewAuditLog,
    ) -> Result<(), CoreError> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO credential_metadata (
                id, label, kind, account_or_provider, service_namespace,
                credential_ref, updated_at, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
            ON CONFLICT(id) DO UPDATE SET
                label = excluded.label,
                kind = excluded.kind,
                account_or_provider = excluded.account_or_provider,
                service_namespace = excluded.service_namespace,
                credential_ref = excluded.credential_ref,
                updated_at = excluded.updated_at",
            params![
                record.id,
                record.label,
                record.kind.as_str(),
                record.account_or_provider,
                record.service_namespace,
                record.credential_ref,
                record.updated_at,
                record.created_at,
            ],
        )?;
        tx.execute(
            "INSERT INTO audit_logs (
                id, actor, action, affected_count, os_auth_verified,
                detail_json, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                audit.id,
                audit.actor,
                audit.action,
                i64::from(audit.affected_count),
                i32::from(audit.os_auth_verified),
                audit.detail_json,
                audit.created_at,
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Atomically delete credential metadata (if present) and append an audit
    /// log entry whose `affected_count` and `deleted` fields reflect the exact
    /// outcome of both `LazyCredentialStore` (`removed_secret`) and `SQLite`.
    pub fn delete_credential_metadata_with_audit(
        &mut self,
        id: &str,
        removed_secret: bool,
        audit_id: &str,
        actor: &str,
        created_at: i64,
    ) -> Result<bool, CoreError> {
        let tx = self.conn.transaction()?;
        let affected = tx.execute(
            "DELETE FROM credential_metadata WHERE id = ?1",
            params![id],
        )?;
        let deleted = affected > 0 || removed_secret;
        let detail_json = serde_json::json!({
            "credentialId": id,
            "deleted": deleted,
        })
        .to_string();
        tx.execute(
            "INSERT INTO audit_logs (
                id, actor, action, affected_count, os_auth_verified,
                detail_json, created_at
            ) VALUES (?1, ?2, ?3, ?4, 0, ?5, ?6)",
            params![
                audit_id,
                actor,
                "credential.delete",
                i64::from(u32::from(deleted)),
                detail_json,
                created_at,
            ],
        )?;
        tx.commit()?;
        Ok(deleted)
    }

    #[cfg(test)]
    pub(crate) fn list_audit_log_details(
        &self,
    ) -> Result<Vec<(String, u32, String)>, CoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT action, affected_count, detail_json
             FROM audit_logs
             ORDER BY rowid ASC",
        )?;
        let rows = stmt.query_map([], |row| {
            let affected: i64 = row.get(1)?;
            Ok((row.get(0)?, affected.max(0) as u32, row.get(2)?))
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    #[cfg(test)]
    pub(crate) fn execute_raw_sql(&self, sql: &str) -> Result<(), CoreError> {
        self.conn.execute_batch(sql)?;
        Ok(())
    }
}

fn parse_db_enum<T>(
    col_idx: usize,
    raw: &str,
    parser: fn(&str) -> Option<T>,
) -> rusqlite::Result<T> {
    parser(raw).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            col_idx,
            rusqlite::types::Type::Text,
            format!("unrecognized database enum value `{raw}`").into(),
        )
    })
}
