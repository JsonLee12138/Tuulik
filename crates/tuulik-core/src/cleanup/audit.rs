//! Audit trail helpers for cleanup, batched approvals, and RFC 8058
//! unsubscribe operations (`JSO-390`).

use rusqlite::params;
use uuid::Uuid;

use crate::dto::NewAuditLog;
use crate::dto_phase3b_4a::UnsubscribeSenderResponseDto;
use crate::error::CoreError;
use crate::storage::Storage;

impl Storage {
    /// Persist an `audit_logs` record capturing every unsubscribe attempt and
    /// its final outcome (`unsubscribed`, `mailtoRequired`, `unsupported`, or
    /// `failed`).
    pub fn record_unsubscribe_audit(
        &self,
        message_id: &str,
        result: &UnsubscribeSenderResponseDto,
        actor: &str,
        now_secs: i64,
    ) -> Result<String, CoreError> {
        let audit_id = Uuid::new_v4().to_string();
        let detail_json = serde_json::json!({
            "messageId": message_id,
            "status": result.status,
            "method": result.method,
            "target": result.target,
            "message": result.message,
        })
        .to_string();
        self.insert_audit_log(&NewAuditLog {
            id: audit_id.clone(),
            actor: actor.to_owned(),
            action: "unsubscribe".to_owned(),
            affected_count: u32::from(
                result.status
                    == crate::dto_phase3b_4a::UnsubscribeStatus::Unsubscribed,
            ),
            os_auth_verified: false,
            detail_json,
            created_at: now_secs,
        })?;
        Ok(audit_id)
    }

    /// Count rows in `audit_logs` matching a specific `action`.
    pub fn count_audit_logs_by_action(
        &self,
        action: &str,
    ) -> Result<u64, CoreError> {
        let count: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM audit_logs WHERE action = ?1",
            params![action],
            |r| r.get(0),
        )?;
        Ok(count.max(0) as u64)
    }
}
