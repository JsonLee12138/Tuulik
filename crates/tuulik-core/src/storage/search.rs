//! `SQLite` FTS5 (`trigram`) full-text search with safe short-query (`< 3`
//! characters) `LIKE` fallback, FTS5 syntax injection protection, account/
//! category filters, and relevance ranking.

use rusqlite::{ToSql, params_from_iter};

use super::messages::{
    normalize_optional_account_id, parse_attachments_non_empty,
};
use super::{Storage, parse_db_enum};
use crate::domain::Urgency;
use crate::dto::{MessageSearchHitDto, SearchMessagesRequest};
use crate::error::CoreError;

const DEFAULT_SEARCH_LIMIT: u32 = 50;
const MAX_SEARCH_LIMIT: u32 = 200;
const MAX_LIKE_TOKENS: usize = 16;

impl Storage {
    /// Legacy convenience wrapper for unfiltered FTS5 search.
    pub fn search_messages_fts(
        &self,
        query: &str,
        limit: u32,
    ) -> Result<Vec<MessageSearchHitDto>, CoreError> {
        self.search_messages_filtered(&SearchMessagesRequest {
            query: query.to_owned(),
            account_id: None,
            category_id: None,
            folder_role: None,
            limit: Some(limit),
        })
    }

    /// Full-text search over indexed messages with:
    /// - `FTS5` `trigram` matching when every query token has `>= 3` Unicode
    ///   scalar values (supporting Chinese/English/mixed substrings),
    /// - safe escaped `LIKE` fallback when any token has `< 3` characters,
    /// - strict FTS5 phrase quoting so operator tokens (`AND`, `OR`, `NOT`,
    ///   `NEAR`, `*`, `"`, `:`, `^`, `(`, `)`) never trigger `SQLite` syntax
    ///   errors,
    /// - optional `account_id` and `category_id` filters and bounded `limit`.
    pub fn search_messages_filtered(
        &self,
        req: &SearchMessagesRequest,
    ) -> Result<Vec<MessageSearchHitDto>, CoreError> {
        let tokens: Vec<&str> = req.query.split_whitespace().collect();
        if tokens.is_empty() {
            return Ok(Vec::new());
        }

        let limit = req
            .limit
            .unwrap_or(DEFAULT_SEARCH_LIMIT)
            .clamp(1, MAX_SEARCH_LIMIT);

        let can_use_trigram = tokens.iter().all(|tok| tok.chars().count() >= 3);

        if can_use_trigram {
            self.search_via_fts5_trigram(&tokens, req, limit)
        } else {
            self.search_via_escaped_like(&tokens, req, limit)
        }
    }

    fn search_via_fts5_trigram(
        &self,
        tokens: &[&str],
        req: &SearchMessagesRequest,
        limit: u32,
    ) -> Result<Vec<MessageSearchHitDto>, CoreError> {
        let match_expr = build_safe_fts5_match_query(tokens);
        let mut stmt = self.conn.prepare(
            "SELECT
                m.id, m.account_id, m.thread_id, m.from_name, m.from_email,
                m.subject, m.snippet, m.body_text, m.category_id, m.urgency,
                m.is_read, m.is_starred, m.attachments_json, m.received_at,
                bm25(messages_fts) AS rank
             FROM messages_fts f
             JOIN messages m ON m.id = f.message_id
             WHERE messages_fts MATCH ?1
               AND m.is_deleted_local = 0
               AND (?2 IS NULL OR m.account_id = ?2)
               AND (?3 IS NULL OR m.category_id = ?3)
               AND (?4 IS NULL OR m.folder_role = ?4)
             ORDER BY rank ASC, m.received_at DESC
             LIMIT ?5",
        )?;

        let primary_term = tokens.first().copied().unwrap_or("");
        let scoped_account =
            normalize_optional_account_id(req.account_id.as_deref());
        let scoped_folder_role = req
            .folder_role
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let rows = stmt.query_map(
            rusqlite::params![
                match_expr,
                scoped_account,
                req.category_id,
                scoped_folder_role,
                i64::from(limit),
            ],
            |row| {
                let subject: String = row.get(5)?;
                let snippet: String = row.get(6)?;
                let body_text: String = row.get(7)?;
                let urgency_raw: String = row.get(9)?;
                let is_read_int: i64 = row.get(10)?;
                let is_starred_int: i64 = row.get(11)?;
                let att_json: String = row.get(12)?;
                let bm25_rank: f64 = row.get(14)?;

                let matched_snippet = extract_matched_snippet(
                    &subject,
                    &body_text,
                    &snippet,
                    primary_term,
                );
                let score = if bm25_rank.is_finite() {
                    let rel = (-bm25_rank).max(0.0);
                    rel / (1.0 + rel)
                } else {
                    0.0
                };

                Ok(MessageSearchHitDto {
                    id: row.get(0)?,
                    account_id: row.get(1)?,
                    thread_id: row.get(2)?,
                    from_name: row.get(3)?,
                    from_email: row.get(4)?,
                    subject,
                    snippet,
                    matched_snippet,
                    category_id: row.get(8)?,
                    urgency: parse_db_enum(9, &urgency_raw, Urgency::from_db)?,
                    is_read: is_read_int != 0,
                    is_starred: is_starred_int != 0,
                    has_attachments: parse_attachments_non_empty(&att_json),
                    received_at: row.get(13)?,
                    score,
                })
            },
        )?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }

    fn search_via_escaped_like(
        &self,
        tokens: &[&str],
        req: &SearchMessagesRequest,
        limit: u32,
    ) -> Result<Vec<MessageSearchHitDto>, CoreError> {
        let mut sql = String::from(
            "SELECT
                m.id, m.account_id, m.thread_id, m.from_name, m.from_email,
                m.subject, m.snippet, m.body_text, m.category_id, m.urgency,
                m.is_read, m.is_starred, m.attachments_json, m.received_at
             FROM messages m
             WHERE m.is_deleted_local = 0",
        );

        let mut bound: Vec<Box<dyn ToSql>> = Vec::new();
        if let Some(account_id) =
            normalize_optional_account_id(req.account_id.as_deref())
        {
            sql.push_str(" AND m.account_id = ?");
            bound.push(Box::new(account_id.to_owned()));
        }
        if let Some(category_id) = &req.category_id {
            sql.push_str(" AND m.category_id = ?");
            bound.push(Box::new(category_id.clone()));
        }
        if let Some(folder_role) = req
            .folder_role
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            sql.push_str(" AND m.folder_role = ?");
            bound.push(Box::new(folder_role.to_owned()));
        }

        for tok in tokens.iter().take(MAX_LIKE_TOKENS) {
            let pattern = format!("%{}%", escape_sql_like(tok));
            sql.push_str(
                " AND (
                    m.subject LIKE ? ESCAPE '\\'
                    OR COALESCE(m.from_name, '') LIKE ? ESCAPE '\\'
                    OR m.from_email LIKE ? ESCAPE '\\'
                    OR m.body_text LIKE ? ESCAPE '\\'
                    OR COALESCE(m.ai_summary, '') LIKE ? ESCAPE '\\'
                )",
            );
            for _ in 0..5 {
                bound.push(Box::new(pattern.clone()));
            }
        }

        sql.push_str(" ORDER BY m.received_at DESC, m.id DESC LIMIT ?");
        bound.push(Box::new(i64::from(limit)));

        let primary_term = tokens.first().copied().unwrap_or("");
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(
            params_from_iter(bound.iter().map(AsRef::as_ref)),
            |row| {
                let subject: String = row.get(5)?;
                let snippet: String = row.get(6)?;
                let body_text: String = row.get(7)?;
                let urgency_raw: String = row.get(9)?;
                let is_read_int: i64 = row.get(10)?;
                let is_starred_int: i64 = row.get(11)?;
                let att_json: String = row.get(12)?;

                let matched_snippet = extract_matched_snippet(
                    &subject,
                    &body_text,
                    &snippet,
                    primary_term,
                );

                Ok(MessageSearchHitDto {
                    id: row.get(0)?,
                    account_id: row.get(1)?,
                    thread_id: row.get(2)?,
                    from_name: row.get(3)?,
                    from_email: row.get(4)?,
                    subject,
                    snippet,
                    matched_snippet,
                    category_id: row.get(8)?,
                    urgency: parse_db_enum(9, &urgency_raw, Urgency::from_db)?,
                    is_read: is_read_int != 0,
                    is_starred: is_starred_int != 0,
                    has_attachments: parse_attachments_non_empty(&att_json),
                    received_at: row.get(13)?,
                    score: 1.0,
                })
            },
        )?;
        rows.collect::<Result<Vec<_>, _>>().map_err(CoreError::from)
    }
}

/// Escape user input tokens into a safe FTS5 `MATCH` phrase query.
pub fn build_safe_fts5_match_query(tokens: &[&str]) -> String {
    tokens
        .iter()
        .map(|tok| format!("\"{}\"", tok.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(" AND ")
}

/// Escape SQL `LIKE` wildcard characters (`\`, `%`, `_`) using `\` as the
/// escape character.
pub fn escape_sql_like(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        if matches!(ch, '\\' | '%' | '_') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// Extract a UTF-8 char-boundary-safe excerpt around the first occurrence of
/// `term` in `body_text` or `subject`.
fn extract_matched_snippet(
    subject: &str,
    body_text: &str,
    fallback_snippet: &str,
    term: &str,
) -> String {
    if term.is_empty() {
        return fallback_snippet.to_owned();
    }
    for source in [body_text, subject] {
        if let Some(excerpt) =
            slice_around_match_utf8_safe(source, term, 40, 80)
        {
            return excerpt;
        }
    }
    fallback_snippet.to_owned()
}

fn slice_around_match_utf8_safe(
    source: &str,
    term: &str,
    chars_before: usize,
    chars_after: usize,
) -> Option<String> {
    let chars: Vec<char> = source.chars().collect();
    let needle: Vec<char> = term.to_lowercase().chars().collect();
    if needle.is_empty() || chars.len() < needle.len() {
        return None;
    }

    let lower_chars: Vec<char> = source.to_lowercase().chars().collect();
    // Only use char-window index when lowercasing preserves char count (true
    // for ASCII and CJK); otherwise fall back cleanly to case-sensitive scan.
    let match_pos = if lower_chars.len() == chars.len() {
        lower_chars
            .windows(needle.len())
            .position(|w| w == needle.as_slice())
    } else {
        let raw_needle: Vec<char> = term.chars().collect();
        chars
            .windows(raw_needle.len())
            .position(|w| w == raw_needle.as_slice())
    }?;

    let start = match_pos.saturating_sub(chars_before);
    let end = (match_pos + needle.len() + chars_after).min(chars.len());
    let mut out = String::new();
    if start > 0 {
        out.push('…');
    }
    for &ch in chars.get(start..end)? {
        if ch == '\r' || ch == '\n' {
            out.push(' ');
        } else {
            out.push(ch);
        }
    }
    if end < chars.len() {
        out.push('…');
    }
    Some(out.trim().to_owned())
}

#[cfg(test)]
mod tests {
    use crate::domain::{AuthMode, SyncStatus, TriageSource, Urgency};
    use crate::dto::{
        MessageAttachmentDto, NewAccount, NewMessageRecord,
        SearchMessagesRequest,
    };
    use crate::storage::Storage;

    fn seed_search_db() -> Storage {
        let storage = Storage::open_in_memory().expect("in-memory db");
        for (id, email, provider) in [
            ("acc-1", "alice@163.com", "netease_163"),
            ("acc-2", "bob@gmail.com", "gmail"),
        ] {
            storage
                .insert_account(&NewAccount {
                    id: id.to_owned(),
                    email: email.to_owned(),
                    display_name: id.to_owned(),
                    provider_id: provider.to_owned(),
                    auth_mode: AuthMode::AppPassword,
                    credential_ref: format!("tuulik.mail:{id}"),
                    imap_host: "imap.example.com".to_owned(),
                    imap_port: 993,
                    smtp_host: "smtp.example.com".to_owned(),
                    smtp_port: 465,
                    sync_status: SyncStatus::Idle,
                    last_sync_at: None,
                    created_at: 1_700_000_000,
                })
                .expect("insert account");
        }

        storage
            .upsert_message_record(&NewMessageRecord {
                id: "m-zh-otp".to_owned(),
                account_id: "acc-1".to_owned(),
                remote_uid: 1,
                thread_id: "t-1".to_owned(),
                rfc_message_id: None,
                reply_to_email: None,
                in_reply_to: None,
                references_header: None,
                from_name: Some("阿里云安全".to_owned()),
                from_email: "sec@aliyun.com".to_owned(),
                from_domain: "aliyun.com".to_owned(),
                to_emails: vec!["alice@163.com".to_owned()],
                cc_emails: Vec::new(),
                subject: "登录验证码 593012".to_owned(),
                snippet: "验证码 593012".to_owned(),
                body_text: "您的登录验证码为 593012，请在 5 分钟内输入。"
                    .to_owned(),
                body_html: None,
                attachments: Vec::new(),
                list_id: None,
                list_unsubscribe: None,
                list_unsub_post: None,
                folder_role: None,
                remote_msg_id: None,
                body_truncated: false,
                category_id: "verification".to_owned(),
                urgency: Urgency::Instant,
                triage_source: TriageSource::L0Rule,
                is_read: false,
                is_starred: false,
                received_at: 1_700_000_100,
            })
            .expect("insert zh msg");

        storage
            .upsert_message_record(&NewMessageRecord {
                id: "m-mixed-invoice".to_owned(),
                account_id: "acc-1".to_owned(),
                remote_uid: 2,
                thread_id: "t-2".to_owned(),
                rfc_message_id: None,
                reply_to_email: None,
                in_reply_to: None,
                references_header: None,
                from_name: Some("Stripe Billing".to_owned()),
                from_email: "billing@stripe.com".to_owned(),
                from_domain: "stripe.com".to_owned(),
                to_emails: vec!["alice@163.com".to_owned()],
                cc_emails: Vec::new(),
                subject: "Q4 财务发票 Invoice #INV-2026".to_owned(),
                snippet: "Stripe 财务发票已开具".to_owned(),
                body_text: "Attached is your Q4 财务发票 PDF for Tuulik Cloud."
                    .to_owned(),
                body_html: Some("<p>Invoice attached</p>".to_owned()),
                attachments: vec![MessageAttachmentDto {
                    id: "att-1".to_owned(),
                    filename: "invoice.pdf".to_owned(),
                    mime_type: "application/pdf".to_owned(),
                    size_bytes: 12_345,
                }],
                list_id: None,
                list_unsubscribe: None,
                list_unsub_post: None,
                folder_role: None,
                remote_msg_id: None,
                body_truncated: false,
                category_id: "finance".to_owned(),
                urgency: Urgency::Digest,
                triage_source: TriageSource::L1Decision,
                is_read: false,
                is_starred: true,
                received_at: 1_700_000_200,
            })
            .expect("insert mixed msg");

        storage
            .upsert_message_record(&NewMessageRecord {
                id: "m-en-pr".to_owned(),
                account_id: "acc-2".to_owned(),
                remote_uid: 3,
                thread_id: "t-3".to_owned(),
                rfc_message_id: None,
                reply_to_email: None,
                in_reply_to: None,
                references_header: None,
                from_name: Some("GitHub".to_owned()),
                from_email: "noreply@github.com".to_owned(),
                from_domain: "github.com".to_owned(),
                to_emails: vec!["bob@gmail.com".to_owned()],
                cc_emails: Vec::new(),
                subject: "PR #88: Tuulik Rust workspace".to_owned(),
                snippet: "Pull request approved".to_owned(),
                body_text: "Approved PR #88 for Tuulik Phase 2A mail sync."
                    .to_owned(),
                body_html: None,
                attachments: Vec::new(),
                list_id: None,
                list_unsubscribe: None,
                list_unsub_post: None,
                folder_role: None,
                remote_msg_id: None,
                body_truncated: false,
                category_id: "collab".to_owned(),
                urgency: Urgency::Digest,
                triage_source: TriageSource::L1Decision,
                is_read: true,
                is_starred: false,
                received_at: 1_700_000_300,
            })
            .expect("insert en msg");

        storage
    }

    #[test]
    fn searches_chinese_english_mixed_and_short_queries_safely() {
        let storage = seed_search_db();

        // 1. Chinese 3+ char trigram FTS5 search.
        let zh = storage
            .search_messages_filtered(&SearchMessagesRequest {
                query: "验证码".to_owned(),
                ..SearchMessagesRequest::default()
            })
            .expect("zh search");
        assert_eq!(zh.len(), 1);
        assert_eq!(zh[0].id, "m-zh-otp");
        assert!(zh[0].matched_snippet.contains("验证码"));

        // 2. English 3+ char trigram FTS5 search.
        let en = storage
            .search_messages_filtered(&SearchMessagesRequest {
                query: "workspace".to_owned(),
                ..SearchMessagesRequest::default()
            })
            .expect("en search");
        assert_eq!(en.len(), 1);
        assert_eq!(en[0].id, "m-en-pr");

        // 3. Mixed Chinese + English search.
        let mixed = storage
            .search_messages_filtered(&SearchMessagesRequest {
                query: "Tuulik 财务发票".to_owned(),
                ..SearchMessagesRequest::default()
            })
            .expect("mixed search");
        assert_eq!(mixed.len(), 1);
        assert_eq!(mixed[0].id, "m-mixed-invoice");
        assert!(mixed[0].has_attachments);

        // 4. Short 1-2 char queries gracefully fall back to escaped LIKE.
        let short_zh = storage
            .search_messages_filtered(&SearchMessagesRequest {
                query: "发票".to_owned(),
                ..SearchMessagesRequest::default()
            })
            .expect("short zh");
        assert_eq!(short_zh.len(), 1);
        assert_eq!(short_zh[0].id, "m-mixed-invoice");

        let short_en = storage
            .search_messages_filtered(&SearchMessagesRequest {
                query: "PR".to_owned(),
                ..SearchMessagesRequest::default()
            })
            .expect("short en");
        assert_eq!(short_en.len(), 1);
        assert_eq!(short_en[0].id, "m-en-pr");

        let single_char = storage
            .search_messages_filtered(&SearchMessagesRequest {
                query: "票".to_owned(),
                ..SearchMessagesRequest::default()
            })
            .expect("single char");
        assert_eq!(single_char.len(), 1);
        assert_eq!(single_char[0].id, "m-mixed-invoice");
    }

    #[test]
    fn filters_by_account_category_limit_and_resists_fts5_injection() {
        let storage = seed_search_db();

        // Account filter narrows "Tuulik" (present in acc-1 and acc-2).
        let acc1_only = storage
            .search_messages_filtered(&SearchMessagesRequest {
                query: "Tuulik".to_owned(),
                account_id: Some("acc-1".to_owned()),
                category_id: None,
                folder_role: None,
                limit: Some(10),
            })
            .expect("acc-1 filter");
        assert_eq!(acc1_only.len(), 1);
        assert_eq!(acc1_only[0].id, "m-mixed-invoice");

        // Category filter narrows results accurately.
        let collab_only = storage
            .search_messages_filtered(&SearchMessagesRequest {
                query: "Tuulik".to_owned(),
                account_id: None,
                category_id: Some("collab".to_owned()),
                folder_role: None,
                limit: Some(10),
            })
            .expect("category filter");
        assert_eq!(collab_only.len(), 1);
        assert_eq!(collab_only[0].id, "m-en-pr");

        // Pagination / limit cap.
        let limited = storage
            .search_messages_filtered(&SearchMessagesRequest {
                query: "Tuulik".to_owned(),
                account_id: None,
                category_id: None,
                folder_role: None,
                limit: Some(1),
            })
            .expect("limit 1");
        assert_eq!(limited.len(), 1);

        // Hostile FTS5 syntax & SQL LIKE wildcards must NEVER error or match
        // unrelated rows.
        for hostile in [
            "subject:foo OR \"unclosed * ^ - ( )",
            "NEAR(foo bar) NOT \"\"\" baz",
            "%",
            "__",
            "\\_%'",
        ] {
            let hits = storage
                .search_messages_filtered(&SearchMessagesRequest {
                    query: hostile.to_owned(),
                    ..SearchMessagesRequest::default()
                })
                .expect("hostile query must not fail");
            assert!(
                hits.is_empty(),
                "hostile query `{hostile}` unexpectedly matched {hits:?}"
            );
        }

        // Many whitespace-separated short tokens must be bounded cleanly
        // without hitting SQLite bind parameter limits.
        let many_tokens = "a ".repeat(40);
        let bounded = storage
            .search_messages_filtered(&SearchMessagesRequest {
                query: many_tokens,
                ..SearchMessagesRequest::default()
            })
            .expect("many short tokens must not fail");
        let _ = bounded;
    }

    #[test]
    fn bm25_relevance_score_is_monotonic_for_stronger_matches() {
        let storage = seed_search_db();
        storage
            .upsert_message_record(&NewMessageRecord {
                id: "m-strong".to_owned(),
                account_id: "acc-1".to_owned(),
                remote_uid: 10,
                thread_id: "t-10".to_owned(),
                rfc_message_id: None,
                reply_to_email: None,
                in_reply_to: None,
                references_header: None,
                from_name: Some("Rustacean".to_owned()),
                from_email: "rust@example.com".to_owned(),
                from_domain: "example.com".to_owned(),
                to_emails: vec!["alice@163.com".to_owned()],
                cc_emails: Vec::new(),
                subject: "quantum quantum quantum".to_owned(),
                snippet: "quantum".to_owned(),
                body_text: "quantum quantum quantum quantum".to_owned(),
                body_html: None,
                attachments: Vec::new(),
                list_id: None,
                list_unsubscribe: None,
                list_unsub_post: None,
                folder_role: None,
                remote_msg_id: None,
                body_truncated: false,
                category_id: "work".to_owned(),
                urgency: Urgency::Digest,
                triage_source: TriageSource::L0Rule,
                is_read: false,
                is_starred: false,
                received_at: 1_700_000_050,
            })
            .expect("insert strong");

        storage
            .upsert_message_record(&NewMessageRecord {
                id: "m-weak".to_owned(),
                account_id: "acc-1".to_owned(),
                remote_uid: 11,
                thread_id: "t-11".to_owned(),
                rfc_message_id: None,
                reply_to_email: None,
                in_reply_to: None,
                references_header: None,
                from_name: Some("General".to_owned()),
                from_email: "info@example.com".to_owned(),
                from_domain: "example.com".to_owned(),
                to_emails: vec!["alice@163.com".to_owned()],
                cc_emails: Vec::new(),
                subject: "Weekly digest".to_owned(),
                snippet: "Long article".to_owned(),
                body_text: "This is a long newsletter covering many unrelated engineering topics including databases, networking, design systems, and one brief mention of quantum at the end."
                    .to_owned(),
                body_html: None,
                attachments: Vec::new(),
                list_id: None,
                list_unsubscribe: None,
                list_unsub_post: None,
                folder_role: None,
                remote_msg_id: None,
                body_truncated: false,
                category_id: "newsletter".to_owned(),
                urgency: Urgency::Silent,
                triage_source: TriageSource::L0Rule,
                is_read: false,
                is_starred: false,
                received_at: 1_700_000_900,
            })
            .expect("insert weak");

        let hits = storage
            .search_messages_filtered(&SearchMessagesRequest {
                query: "quantum".to_owned(),
                ..SearchMessagesRequest::default()
            })
            .expect("search quantum");
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].id, "m-strong");
        assert_eq!(hits[1].id, "m-weak");
        assert!(
            hits[0].score > hits[1].score,
            "expected stronger match score ({}) > weaker match score ({})",
            hits[0].score,
            hits[1].score
        );
    }
}
