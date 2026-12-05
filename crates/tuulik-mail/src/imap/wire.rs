//! Low-level `IMAP4rev1` wire framing, bounded literal reading helpers,
//! string quoting, and authentication error classification.

use crate::error::MailError;

/// Maximum single IMAP response line length (`1 MiB`).
pub(crate) const MAX_IMAP_LINE_BYTES: usize = 1 << 20;

/// Maximum cumulative header length across literal continuations (`1 MiB`).
pub(crate) const MAX_IMAP_HEADER_BYTES: usize = 1 << 20;

/// Maximum single IMAP literal payload (`32 MiB`).
pub(crate) const MAX_IMAP_LITERAL_BYTES: usize = 32 << 20;

/// Maximum number of literals allowed inside a single untagged IMAP response.
pub(crate) const MAX_IMAP_LITERALS_PER_ITEM: usize = 32;

/// Maximum cumulative literal bytes buffered across one `sync_folder` batch
/// (`64 MiB`).
pub(crate) const MAX_IMAP_BATCH_BYTES: usize = 64 << 20;

/// Maximum cumulative literal bytes buffered across a single byte-packed IMAP
/// fetch slice (`16 MiB`), providing hard protection when a server under-reports
/// `RFC822.SIZE`.
pub(crate) const MAX_IMAP_SLICE_BYTES: usize = 16 << 20;

/// Maximum untagged response items allowed in a single IMAP command or sync
/// batch to prevent unbounded memory growth from malicious/broken servers.
pub(crate) const MAX_IMAP_UNTAGGED_ITEMS: usize = 65_536;

/// Pre-allocation budget enforced across IMAP response parsing so oversized
/// literals or untagged floods fail closed BEFORE allocating memory.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ReadBudget {
    pub(crate) remaining_literal_bytes: usize,
    pub(crate) remaining_untagged_items: usize,
    pub(crate) limit_bytes: usize,
}

impl ReadBudget {
    pub(crate) const fn batch_default() -> Self {
        Self {
            remaining_literal_bytes: MAX_IMAP_BATCH_BYTES,
            remaining_untagged_items: MAX_IMAP_UNTAGGED_ITEMS,
            limit_bytes: MAX_IMAP_BATCH_BYTES,
        }
    }

    pub(crate) const fn slice_default() -> Self {
        Self {
            remaining_literal_bytes: MAX_IMAP_SLICE_BYTES,
            remaining_untagged_items: MAX_IMAP_UNTAGGED_ITEMS,
            limit_bytes: MAX_IMAP_SLICE_BYTES,
        }
    }

    pub(crate) fn consume_untagged(&mut self) -> Result<(), MailError> {
        if self.remaining_untagged_items == 0 {
            return Err(MailError::Protocol(format!(
                "IMAP response exceeded {MAX_IMAP_UNTAGGED_ITEMS} untagged items ceiling"
            )));
        }
        self.remaining_untagged_items -= 1;
        Ok(())
    }

    pub(crate) fn reserve_literal_bytes(
        &mut self,
        len: usize,
    ) -> Result<(), MailError> {
        if len > MAX_IMAP_LITERAL_BYTES {
            return Err(MailError::Protocol(format!(
                "IMAP literal size {len} exceeds ceiling"
            )));
        }
        if len > self.remaining_literal_bytes {
            return Err(MailError::Protocol(format!(
                "IMAP sync batch exceeded {} byte ceiling",
                self.limit_bytes
            )));
        }
        self.remaining_literal_bytes -= len;
        Ok(())
    }
}

pub fn is_literal_budget_exceeded(err: &MailError) -> bool {
    matches!(
        err,
        MailError::Protocol(msg)
            if msg.contains("byte ceiling") || msg.contains("exceeds ceiling")
    )
}

/// Single IMAP literal paired with the attribute context that preceded `{N}`
/// (e.g. `BODY[]`, `RFC822`, `X-GM-LABELS`).
#[derive(Debug, Clone)]
pub struct ImapLiteral {
    pub attr_context: String,
    pub bytes: Vec<u8>,
}

/// One logical IMAP response item: either an untagged line/fetch with optional
/// embedded literals or a tagged completion line.
#[derive(Debug, Clone)]
pub struct ImapResponseItem {
    pub header: String,
    pub literals: Vec<ImapLiteral>,
}

#[derive(Debug)]
pub(crate) struct TaggedOutcome {
    pub(crate) status: String,
    pub(crate) text: String,
    pub(crate) untagged: Vec<ImapResponseItem>,
}

pub(crate) fn parse_tagged_line(
    rest: &str,
    untagged: Vec<ImapResponseItem>,
) -> TaggedOutcome {
    let mut parts = rest.splitn(2, ' ');
    let status = parts.next().unwrap_or("BAD").to_owned();
    let text = parts.next().unwrap_or("").to_owned();
    TaggedOutcome {
        status,
        text,
        untagged,
    }
}

pub(crate) fn classify_auth_failure(
    status: &str,
    text: &str,
    account_label: &str,
) -> MailError {
    if status.eq_ignore_ascii_case("BAD") {
        return MailError::Protocol(format!("IMAP authentication BAD: {text}"));
    }

    let lower = text.to_ascii_lowercase();
    let is_transient_or_rate_limit = lower.contains("[unavailable]")
        || lower.contains("[serverbug]")
        || lower.contains("[overquota]")
        || lower.contains("[trycreate]")
        || lower.contains("[inuse]")
        || lower.contains("[limit]")
        || lower.contains("too many simultaneous connections")
        || lower.contains("too many connections")
        || lower.contains("rate limit")
        || lower.contains("temporarily unavailable")
        || lower.contains("try again")
        || lower.contains("system error")
        || lower.contains("server busy");

    if is_transient_or_rate_limit {
        return MailError::Transport(format!(
            "transient IMAP login rejection: {status} {text}"
        ));
    }

    // Explicit `[AUTHENTICATIONFAILED]`, `[AUTHORIZATIONFAILED]`, `[EXPIRED]`,
    // `[PRIVACYREQUIRED]`, or any remaining `NO` credential rejection maps to
    // `AuthExpired`.
    MailError::AuthExpired(account_label.to_owned())
}

pub(crate) fn is_human_status_line(line: &str) -> bool {
    let Some(rest) = line.strip_prefix("* ") else {
        return false;
    };
    let mut tokens = rest.split_whitespace();
    let Some(first) = tokens.next() else {
        return true;
    };
    if first.eq_ignore_ascii_case("OK")
        || first.eq_ignore_ascii_case("NO")
        || first.eq_ignore_ascii_case("BAD")
        || first.eq_ignore_ascii_case("BYE")
        || first.eq_ignore_ascii_case("PREAUTH")
        || first.eq_ignore_ascii_case("CAPABILITY")
        || first.eq_ignore_ascii_case("SEARCH")
        || first.eq_ignore_ascii_case("FLAGS")
    {
        return true;
    }
    if first.bytes().all(|b| b.is_ascii_digit())
        && let Some(second) = tokens.next()
    {
        return second.eq_ignore_ascii_case("EXISTS")
            || second.eq_ignore_ascii_case("RECENT")
            || second.eq_ignore_ascii_case("EXPUNGE");
    }
    false
}

pub(crate) fn split_trailing_literal(line: &str) -> Option<(usize, usize)> {
    let trimmed = line.trim_end();
    if !trimmed.ends_with('}') {
        return None;
    }
    let open = trimmed.rfind('{')?;
    let inside = trimmed.get(open + 1..trimmed.len() - 1)?;
    let digits = inside.strip_suffix('+').unwrap_or(inside);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let len = digits.parse::<usize>().ok()?;
    Some((len, open))
}

pub(crate) fn extract_preceding_attr_context(prefix: &str) -> String {
    let trimmed = prefix.trim_end();
    if let Some(last_tok) = trimmed
        .rsplit(|c: char| c.is_whitespace() || c == '(')
        .find(|tok| !tok.is_empty())
    {
        let upper = last_tok.to_ascii_uppercase();
        if upper.starts_with("BODY[") || upper == "RFC822" {
            return upper;
        }
    }
    // Check if we are inside an enclosing `X-GM-LABELS (...)` list.
    let upper_all = trimmed.to_ascii_uppercase();
    if let Some(pos) = upper_all.rfind("X-GM-LABELS")
        && let Some(after) = upper_all.get(pos..)
        && after.contains('(')
        && !after.contains(')')
    {
        return "X-GM-LABELS".to_owned();
    }
    String::new()
}

pub(crate) fn extract_bracketed_section(line: &str) -> Option<&str> {
    let start = line.find('[')?;
    let rest = line.get(start + 1..)?;
    let end = rest.find(']')?;
    rest.get(..end)
}

pub(crate) fn strip_prefix_ignore_ascii_case<'a>(
    input: &'a str,
    prefix: &str,
) -> Option<&'a str> {
    if input.len() < prefix.len() {
        return None;
    }
    let head = input.get(..prefix.len())?;
    if head.eq_ignore_ascii_case(prefix) {
        input.get(prefix.len()..)
    } else {
        None
    }
}

pub(crate) fn quote_imap_string(value: &str) -> Result<String, MailError> {
    if value.bytes().any(|b| matches!(b, b'\r' | b'\n' | 0x00)) {
        return Err(MailError::Protocol(
            "IMAP argument contains forbidden control characters".to_owned(),
        ));
    }
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        if ch == '\\' || ch == '"' {
            out.push('\\');
        }
        out.push(ch);
    }
    out.push('"');
    Ok(out)
}
