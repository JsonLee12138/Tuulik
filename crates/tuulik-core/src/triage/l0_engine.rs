//! L0 deterministic local hard-rule engine (`< 5ms`, `0` tokens).
//!
//! Evaluates enabled `SQLite` rules (`sender`, `domain`, `listId`,
//! `subjectKeyword`) in strict deterministic priority order:
//! 1. Match specificity (`sender` > `listId` > `domain` > `subjectKeyword`)
//! 2. Explicit `priority DESC`
//! 3. `pinned DESC`
//! 4. `created_at DESC`, `id ASC`

use serde::{Deserialize, Serialize};

use crate::domain::Urgency;
use crate::dto_phase3::{HardRuleMatchType, HardRuleSource};

/// Stored L0 rule row hydrated with its target category's default urgency.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnabledHardRule {
    pub id: String,
    pub match_type: HardRuleMatchType,
    pub match_value: String,
    pub account_scope: Option<String>,
    pub target_category_id: String,
    pub target_urgency: Option<Urgency>,
    pub category_default_urgency: Urgency,
    pub source: HardRuleSource,
    pub pinned: bool,
    pub priority: i32,
    pub hit_count: u64,
    pub created_at: i64,
}

impl EnabledHardRule {
    /// Specificity tier used for deterministic precedence when multiple rules
    /// match the same message.
    pub const fn specificity_rank(&self) -> u8 {
        match self.match_type {
            HardRuleMatchType::Sender => 40,
            HardRuleMatchType::ListId => 30,
            HardRuleMatchType::Domain => 20,
            HardRuleMatchType::SubjectKeyword => 10,
        }
    }

    /// Resolve effective urgency (`target_urgency` override or category default).
    pub const fn resolved_urgency(&self) -> Urgency {
        match self.target_urgency {
            Some(urg) => urg,
            None => self.category_default_urgency,
        }
    }
}

/// Input attributes of a message evaluated by the L0 hard-rule engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct L0EvalInput<'a> {
    pub account_id: &'a str,
    pub from_email: &'a str,
    pub from_domain: &'a str,
    pub list_id: Option<&'a str>,
    pub subject: &'a str,
}

/// Outcome of a deterministic L0 rule hit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct L0RuleMatch {
    pub rule_id: String,
    pub match_type: HardRuleMatchType,
    pub target_category_id: String,
    pub urgency: Urgency,
    pub pinned: bool,
    pub source: HardRuleSource,
}

/// Evaluate `rules` deterministically against `input` without mutating storage.
pub fn evaluate_l0_rules(
    rules: &[EnabledHardRule],
    input: &L0EvalInput<'_>,
) -> Option<L0RuleMatch> {
    let from_email = input.from_email.trim().to_ascii_lowercase();
    let from_domain = input.from_domain.trim().to_ascii_lowercase();
    let list_id = input.list_id.map(|s| s.trim().to_ascii_lowercase());
    let subject_lower = input.subject.to_lowercase();
    let subject_fingerprint = compute_subject_fingerprint(input.subject);

    let mut matched: Vec<&EnabledHardRule> = rules
        .iter()
        .filter(|rule| {
            if let Some(scope) = &rule.account_scope
                && scope != input.account_id
            {
                return false;
            }
            let needle = rule.match_value.trim();
            if needle.is_empty() {
                return false;
            }
            match rule.match_type {
                HardRuleMatchType::Sender => {
                    from_email == needle.to_ascii_lowercase()
                }
                HardRuleMatchType::Domain => {
                    let dom = needle.to_ascii_lowercase();
                    from_domain == dom
                        || from_domain.ends_with(&format!(".{dom}"))
                }
                HardRuleMatchType::ListId => {
                    let needle_lc = needle.to_ascii_lowercase();
                    list_id.as_deref().is_some_and(|lid| {
                        lid == needle_lc || lid.contains(&needle_lc)
                    })
                }
                HardRuleMatchType::SubjectKeyword => {
                    let needle_lc = needle.to_lowercase();
                    subject_lower.contains(&needle_lc)
                        || subject_fingerprint.contains(&needle_lc)
                }
            }
        })
        .collect();

    matched.sort_by(|a, b| {
        b.specificity_rank()
            .cmp(&a.specificity_rank())
            .then_with(|| b.priority.cmp(&a.priority))
            .then_with(|| b.pinned.cmp(&a.pinned))
            .then_with(|| b.created_at.cmp(&a.created_at))
            .then_with(|| a.id.cmp(&b.id))
    });

    matched.first().map(|rule| L0RuleMatch {
        rule_id: rule.id.clone(),
        match_type: rule.match_type,
        target_category_id: rule.target_category_id.clone(),
        urgency: rule.resolved_urgency(),
        pinned: rule.pinned,
        source: rule.source,
    })
}

/// Normalize an email subject into a stable template fingerprint (strips
/// reply/forward prefixes and replaces numbers/order IDs with `#`) in a
/// strictly UTF-8 char-boundary-safe way.
pub fn compute_subject_fingerprint(subject: &str) -> String {
    let mut trimmed = subject.trim();
    loop {
        let lower = trimmed.to_ascii_lowercase();
        let next = if lower.starts_with("re:") || lower.starts_with("fw:") {
            trimmed.get(3..)
        } else if lower.starts_with("fwd:") {
            trimmed.get(4..)
        } else if let Some(rest) = trimmed.strip_prefix("回复：") {
            Some(rest)
        } else if let Some(rest) = trimmed.strip_prefix("回复:") {
            Some(rest)
        } else if let Some(rest) = trimmed.strip_prefix("转发：") {
            Some(rest)
        } else {
            trimmed.strip_prefix("转发:")
        };
        match next {
            Some(rest) => trimmed = rest.trim_start(),
            None => break,
        }
    }

    let mut out = String::with_capacity(trimmed.len().min(120 * 4));
    let mut char_count = 0_usize;
    let mut in_digits = false;
    let mut prev_space = false;
    for ch in trimmed.chars() {
        if ch.is_ascii_digit() {
            if !in_digits {
                out.push('#');
                char_count += 1;
                in_digits = true;
                prev_space = false;
            }
        } else if ch.is_whitespace() {
            in_digits = false;
            if !prev_space && !out.is_empty() {
                out.push(' ');
                char_count += 1;
                prev_space = true;
            }
        } else {
            in_digits = false;
            prev_space = false;
            for lc in ch.to_lowercase() {
                out.push(lc);
                char_count += 1;
                if char_count >= 120 {
                    break;
                }
            }
        }
        if char_count >= 120 {
            break;
        }
    }
    out.trim().to_owned()
}
