//! Multilingual (Chinese + English) OTP / verification code & activation email
//! heuristic precheck (`< 1ms`, `0` tokens).
//!
//! Extracts 4–8 digit verification codes with action hints and confidence
//! scores while rejecting common false positives (calendar years `2024`–`2030`,
//! phone numbers, currency amounts, order/invoice IDs, and CSS/hex colors).

use serde::{Deserialize, Serialize};

/// High-confidence threshold used by the Wind Chime OTP anti-mute safety valve.
pub const HIGH_CONFIDENCE_OTP_THRESHOLD: f32 = 0.95;

/// Semantic action inferred for a verification / OTP email.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OtpActionKind {
    Login,
    Register,
    ResetPassword,
    VerifyAccount,
    SecurityAlert,
    Generic,
}

impl OtpActionKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Login => "login",
            Self::Register => "register",
            Self::ResetPassword => "reset",
            Self::VerifyAccount | Self::Generic => "verify",
            Self::SecurityAlert => "security",
        }
    }
}

/// Result of the L0 OTP / verification code heuristic precheck.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OtpExtraction {
    pub code: String,
    pub action: OtpActionKind,
    pub action_hint: String,
    pub confidence: f32,
}

const STRONG_ZH_KEYWORDS: &[&str] = &[
    "验证码",
    "动态码",
    "校验码",
    "安全码",
    "一次性密码",
    "登录码",
    "确认码",
    "激活码",
    "短信验证",
    "邮箱验证",
    "身份验证",
];

const STRONG_EN_KEYWORDS: &[&str] = &[
    "verification code",
    "verify code",
    "one-time password",
    "one-time code",
    "onetime code",
    "passcode",
    "security code",
    "login code",
    "sign-in code",
    "signin code",
    "auth code",
    "authentication code",
    "confirmation code",
    "activation code",
    "2fa code",
    "mfa code",
    "otp code",
    "otp:",
    "otp ",
    " otp",
    "pin code",
    "your code is",
    "code is:",
    "code:",
];

const WEAK_CONTEXT_KEYWORDS: &[&str] = &[
    "verify your",
    "confirm your email",
    "confirm your account",
    "reset your password",
    "sign in",
    "log in",
    "two-factor",
    "two factor",
    "验证",
    "激活账号",
    "重置密码",
    "安全提醒",
];

const ORDER_ID_MARKERS: &[&str] = &[
    "order",
    "invoice",
    "tracking",
    "shipment",
    "parcel",
    "ticket",
    "receipt",
    "po#",
    "订单",
    "运单",
    "单号",
    "发票",
    "流水号",
    "编号",
];

const PHONE_MARKERS: &[&str] = &[
    "tel", "phone", "call", "hotline", "mobile", "fax", "电话", "客服", "热线",
    "手机", "致电",
];

const CURRENCY_MARKERS: &[&str] = &[
    "usd",
    "cny",
    "rmb",
    "eur",
    "gbp",
    "jpy",
    "hkd",
    "total",
    "amount",
    "price",
    "paid",
    "金额",
    "合计",
    "实付",
    "人民币",
    "美元",
    "总计",
];

/// Run the multilingual (Chinese + English) OTP / verification heuristic
/// precheck over an email's subject, plain text body, and sender.
pub fn extract_otp_heuristic(
    subject: &str,
    body_text: &str,
    from_email: &str,
) -> Option<OtpExtraction> {
    let subj_lower = subject.to_ascii_lowercase();
    let body_lower = body_text.to_ascii_lowercase();
    let from_lower = from_email.to_ascii_lowercase();

    let subj_has_strong = contains_any(&subj_lower, STRONG_EN_KEYWORDS)
        || contains_any(subject, STRONG_ZH_KEYWORDS);
    let body_has_strong = contains_any(&body_lower, STRONG_EN_KEYWORDS)
        || contains_any(body_text, STRONG_ZH_KEYWORDS);
    let has_weak = contains_any(&subj_lower, WEAK_CONTEXT_KEYWORDS)
        || contains_any(&body_lower, WEAK_CONTEXT_KEYWORDS)
        || contains_any(subject, WEAK_CONTEXT_KEYWORDS)
        || contains_any(body_text, WEAK_CONTEXT_KEYWORDS);

    if !subj_has_strong && !body_has_strong && !has_weak {
        return None;
    }

    let action = infer_action(&subj_lower, &body_lower, subject, body_text);

    // Search subject first (highest signal), then body.
    let mut best: Option<(f32, String)> = None;
    for (text, in_subject) in [(subject, true), (body_text, false)] {
        for cand in scan_digit_candidates(text) {
            if is_false_positive(text, &cand, in_subject) {
                continue;
            }
            let score = score_candidate(
                text,
                &cand,
                in_subject,
                subj_has_strong,
                body_has_strong,
                &from_lower,
            );
            if score >= 0.80
                && best
                    .as_ref()
                    .is_none_or(|(best_score, _)| score > *best_score)
            {
                best = Some((score, cand.digits));
            }
        }
    }

    let (confidence, code) = best?;
    let action_hint = format!("一键复制验证码 {code} ({})", action.as_str());
    Some(OtpExtraction {
        code,
        action,
        action_hint,
        confidence: confidence.clamp(0.0, 1.0),
    })
}

struct DigitCandidate {
    digits: String,
    byte_start: usize,
    byte_end: usize,
}

/// Scan standalone 4–8 ASCII digit sequences (allowing CJK characters or
/// punctuation directly adjacent, e.g. `验证码：482910，5分钟内有效`, while
/// rejecting digits embedded inside ASCII words/hex identifiers).
fn scan_digit_candidates(text: &str) -> Vec<DigitCandidate> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;

    while let Some(&b) = bytes.get(i) {
        if !b.is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while let Some(&cur) = bytes.get(i) {
            if !cur.is_ascii_digit() {
                break;
            }
            i += 1;
        }
        let end = i;
        let len = end - start;
        if !(4..=8).contains(&len) {
            continue;
        }
        // Reject if immediately adjacent to ASCII alphabetic or underscore
        // (e.g. `abc12345`, `123456px`, `v2026`).
        let prev_is_ascii_alpha = start > 0
            && bytes
                .get(start - 1)
                .is_some_and(|&ch| ch.is_ascii_alphabetic() || ch == b'_');
        let next_is_ascii_alpha = bytes
            .get(end)
            .is_some_and(|&ch| ch.is_ascii_alphabetic() || ch == b'_');
        if prev_is_ascii_alpha || next_is_ascii_alpha {
            continue;
        }
        if let Some(digits) = text.get(start..end) {
            out.push(DigitCandidate {
                digits: digits.to_owned(),
                byte_start: start,
                byte_end: end,
            });
        }
    }
    out
}

fn is_false_positive(
    text: &str,
    cand: &DigitCandidate,
    in_subject: bool,
) -> bool {
    let before = slice_before_chars(text, cand.byte_start, 32);
    let after = slice_after_chars(text, cand.byte_end, 24);
    let before_trim = before.trim_end();
    let after_trim = after.trim_start();
    let before_lower = before.to_ascii_lowercase();
    let after_lower = after.to_ascii_lowercase();

    // 1. Hex / CSS color or hash-prefixed ticket/order ID (`#123456`, `#2026`).
    if before_trim.ends_with('#') {
        return true;
    }

    // 2. Currency amounts (`$1234`, `¥5000`, `1234.50`, `5000元`).
    if before_trim.ends_with(['$', '¥', '￥', '€', '£']) {
        return true;
    }
    if after_trim.starts_with('.')
        && after_trim.as_bytes().get(1).is_some_and(u8::is_ascii_digit)
    {
        return true;
    }
    if after_trim.starts_with("元")
        || after_trim.starts_with("美元")
        || after_trim.starts_with('%')
        || after_lower.starts_with("usd")
        || after_lower.starts_with("cny")
        || after_lower.starts_with("rmb")
    {
        return true;
    }
    if contains_any(&before_lower, CURRENCY_MARKERS)
        || contains_any(before, CURRENCY_MARKERS)
    {
        return true;
    }

    // 3. Phone numbers (`+86-138-...`, `400-800-1234`, `(800) 555-0199`).
    let prev_char = before.chars().next_back();
    let next_char = after.chars().next();
    if matches!(prev_char, Some('+' | '(')) {
        return true;
    }
    if prev_char == Some('-')
        && before_trim
            .strip_suffix('-')
            .and_then(|s| s.chars().next_back())
            .is_some_and(|c| c.is_ascii_digit())
    {
        return true;
    }
    if next_char == Some('-')
        && after
            .get(1..)
            .and_then(|s| s.chars().next())
            .is_some_and(|c| c.is_ascii_digit())
    {
        return true;
    }
    if contains_any(&before_lower, PHONE_MARKERS)
        || contains_any(before, PHONE_MARKERS)
    {
        return true;
    }

    // 4. Order / invoice / tracking IDs.
    if contains_any(&before_lower, ORDER_ID_MARKERS)
        || contains_any(before, ORDER_ID_MARKERS)
    {
        return true;
    }

    // 5. Calendar years (`1990`..=`2099`, especially `2024`..=`2030`).
    if cand.digits.len() == 4
        && let Ok(num) = cand.digits.parse::<u16>()
        && (1990..=2099).contains(&num)
    {
        // Always reject when attached to date/copyright context.
        let date_adjacent = matches!(prev_char, Some('-' | '/' | '.'))
            || matches!(next_char, Some('-' | '/' | '.' | '年'))
            || before_trim.ends_with('©')
            || before_lower.contains("copyright")
            || before_lower.contains("date");
        if date_adjacent {
            return true;
        }
        // For `2020..=2035` (including `2024`–`2030`), require an explicit OTP
        // label immediately adjacent (`<= 16` chars before) or reject as year.
        if (2020..=2035).contains(&num) {
            let tight_before = slice_before_chars(text, cand.byte_start, 18);
            let tight_lower = tight_before.to_ascii_lowercase();
            let has_immediate_label =
                contains_any(&tight_lower, STRONG_EN_KEYWORDS)
                    || contains_any(tight_before, STRONG_ZH_KEYWORDS);
            if !has_immediate_label
                || !in_subject
                    && !tight_before.contains([':', '：', '为', '是'])
            {
                return true;
            }
        }
    }

    // 6. CSS / HTML numeric units or dimensions (e.g. `rgba(1234)` or `width=1200`).
    if before_lower.contains("width")
        || before_lower.contains("height")
        || before_lower.contains("rgb")
        || before_lower.contains("color")
        || before_lower.contains("font-size")
    {
        return true;
    }

    false
}

fn score_candidate(
    text: &str,
    cand: &DigitCandidate,
    in_subject: bool,
    subj_has_strong: bool,
    body_has_strong: bool,
    from_lower: &str,
) -> f32 {
    let before = slice_before_chars(text, cand.byte_start, 48);
    let after = slice_after_chars(text, cand.byte_end, 40);
    let before_lower = before.to_ascii_lowercase();
    let after_lower = after.to_ascii_lowercase();

    let near_strong = contains_any(&before_lower, STRONG_EN_KEYWORDS)
        || contains_any(before, STRONG_ZH_KEYWORDS)
        || contains_any(&after_lower, STRONG_EN_KEYWORDS)
        || contains_any(after, STRONG_ZH_KEYWORDS);

    let mut score: f32 = if near_strong {
        0.96
    } else if in_subject && subj_has_strong {
        0.95
    } else if subj_has_strong || body_has_strong {
        0.88
    } else {
        0.74
    };

    // 6-digit codes are the standard TOTP/OTP length.
    if cand.digits.len() == 6 {
        score += 0.02;
    }
    // Automated security/auth senders boost confidence slightly.
    if from_lower.contains("noreply")
        || from_lower.contains("no-reply")
        || from_lower.contains("security")
        || from_lower.contains("verify")
        || from_lower.contains("auth")
        || from_lower.contains("account")
    {
        score += 0.01;
    }
    score.clamp(0.0, 0.99)
}

fn infer_action(
    subj_lower: &str,
    body_lower: &str,
    subject: &str,
    body_text: &str,
) -> OtpActionKind {
    let any_en = |needles: &[&str]| {
        contains_any(subj_lower, needles) || contains_any(body_lower, needles)
    };
    let any_zh = |needles: &[&str]| {
        contains_any(subject, needles) || contains_any(body_text, needles)
    };

    if any_en(&["reset password", "password reset", "forgot password"])
        || any_zh(&["重置密码", "找回密码", "修改密码"])
    {
        OtpActionKind::ResetPassword
    } else if any_en(&[
        "sign up",
        "signup",
        "register",
        "create account",
        "activate",
    ]) || any_zh(&["注册", "激活", "创建账号"])
    {
        OtpActionKind::Register
    } else if any_en(&["sign in", "signin", "login", "log in", "2fa", "mfa"])
        || any_zh(&["登录", "登入", "两步验证"])
    {
        OtpActionKind::Login
    } else if any_en(&["security alert", "suspicious", "new device"])
        || any_zh(&["安全提醒", "异地登录", "异常登录"])
    {
        OtpActionKind::SecurityAlert
    } else {
        OtpActionKind::VerifyAccount
    }
}

fn contains_any(haystack: &str, needles: &[&str]) -> bool {
    needles.iter().any(|n| haystack.contains(n))
}

fn slice_before_chars(text: &str, byte_end: usize, max_chars: usize) -> &str {
    let prefix = &text[..byte_end];
    let mut start = byte_end;
    for (count, (idx, _)) in prefix.char_indices().rev().enumerate() {
        start = idx;
        if count + 1 >= max_chars {
            break;
        }
    }
    &text[start..byte_end]
}

/// Visual mask displayed when `mask_otp_in_display` is enabled.
pub const OTP_DISPLAY_MASK: &str = "••••••";

/// Redact verification codes inside `text`, replacing exact digit-boundary
/// occurrences with `replacement` (e.g. `[[OTP:<messageId>]]` or `••••••`).
///
/// Prefers `extracted_otp` when non-empty; otherwise runs
/// [`extract_otp_heuristic`] against `(subject_hint, body_hint)` so years,
/// order IDs, phone numbers, and amounts are never falsely redacted.
#[must_use]
pub fn redact_otp_in_text(
    text: &str,
    extracted_otp: Option<&str>,
    replacement: &str,
    subject_hint: &str,
    body_hint: &str,
) -> (String, bool) {
    if text.is_empty() {
        return (String::new(), false);
    }
    let resolved_code = extracted_otp
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| {
            extract_otp_heuristic(subject_hint, body_hint, "")
                .map(|hit| hit.code)
        });
    let Some(code) = resolved_code else {
        return (text.to_owned(), false);
    };
    replace_digit_boundary_token(text, &code, replacement)
}

/// Mask verification codes inside visible HTML text nodes without modifying
/// tags, attributes, or `<style>`/`<script>` blocks.
#[must_use]
pub fn mask_otp_in_html(
    html: &str,
    extracted_otp: Option<&str>,
    subject_hint: &str,
    body_hint: &str,
) -> String {
    let resolved_code = extracted_otp
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| {
            extract_otp_heuristic(subject_hint, body_hint, "")
                .map(|hit| hit.code)
        });
    let Some(code) = resolved_code else {
        return html.to_owned();
    };
    let bytes = html.as_bytes();
    let mut out = String::with_capacity(html.len());
    let mut i = 0_usize;
    let mut in_skip_tag = false;
    while i < bytes.len() {
        if bytes.get(i) == Some(&b'<') {
            let start = i;
            let mut quote: Option<u8> = None;
            i += 1;
            while let Some(&b) = bytes.get(i) {
                match quote {
                    Some(q) => {
                        if b == q {
                            quote = None;
                        }
                    }
                    None => match b {
                        b'"' | b'\'' => quote = Some(b),
                        b'>' => {
                            i += 1;
                            break;
                        }
                        _ => {}
                    },
                }
                i += 1;
            }
            if let Some(tag) = html.get(start..i) {
                let lower = tag.to_ascii_lowercase();
                if lower.starts_with("<style") || lower.starts_with("<script") {
                    in_skip_tag = true;
                } else if lower.starts_with("</style")
                    || lower.starts_with("</script")
                {
                    in_skip_tag = false;
                }
                out.push_str(tag);
            }
            continue;
        }
        let start = i;
        while i < bytes.len() && bytes.get(i) != Some(&b'<') {
            i += 1;
        }
        if let Some(chunk) = html.get(start..i) {
            if in_skip_tag {
                out.push_str(chunk);
            } else {
                let (masked, _) = replace_digit_boundary_token(
                    chunk,
                    &code,
                    OTP_DISPLAY_MASK,
                );
                out.push_str(&masked);
            }
        }
    }
    out
}

fn replace_digit_boundary_token(
    text: &str,
    code: &str,
    replacement: &str,
) -> (String, bool) {
    if code.is_empty() || !text.contains(code) {
        return (text.to_owned(), false);
    }
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut cursor = 0_usize;
    let mut replaced = false;

    while let Some(rel) = text.get(cursor..).and_then(|s| s.find(code)) {
        let pos = cursor + rel;
        let end = pos + code.len();
        let prev_is_digit =
            pos > 0 && bytes.get(pos - 1).is_some_and(u8::is_ascii_digit);
        let next_is_digit = bytes.get(end).is_some_and(u8::is_ascii_digit);
        if let Some(prefix) = text.get(cursor..pos) {
            out.push_str(prefix);
        }
        if !prev_is_digit && !next_is_digit {
            out.push_str(replacement);
            replaced = true;
        } else if let Some(raw) = text.get(pos..end) {
            out.push_str(raw);
        }
        cursor = end;
    }
    if let Some(tail) = text.get(cursor..) {
        out.push_str(tail);
    }
    (out, replaced)
}

fn slice_after_chars(text: &str, byte_start: usize, max_chars: usize) -> &str {
    let suffix = &text[byte_start..];
    let mut end = suffix.len();
    for (count, (idx, ch)) in suffix.char_indices().enumerate() {
        end = idx + ch.len_utf8();
        if count + 1 >= max_chars {
            break;
        }
    }
    &suffix[..end]
}
