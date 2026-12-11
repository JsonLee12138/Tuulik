//! Pure-Rust HTML-to-plain-text and pre-inference body cleaner (`ADR-001`).
//!
//! Strips `<head>`, `<style>`, `<script>`, `<noscript>`, `<title>`, `<svg>`,
//! HTML/MSO comments, invisible preheader spacers, overly long tracking URLs,
//! and leading CSS blocks left behind in legacy persisted plain-text bodies
//! while preserving developer code or JSON snippets.

/// Current version of the persisted AI-ready cleaned body cache (`messages.triage_clean_version`).
///
/// Bump whenever cleaning/normalizing logic changes so stale rows refresh
/// lazily before inference without blocking startup.
pub const CURRENT_TRIAGE_CLEAN_VERSION: i64 = 1;

/// Maximum UTF-8 character length persisted in `messages.triage_body_clean`.
pub const MAX_CACHED_CLEAN_BODY_CHARS: usize = 8_192;

const MAX_RAW_URL_CHARS: usize = 80;

const RAW_SKIP_TAGS: &[&str] =
    &["head", "style", "script", "noscript", "title", "svg"];

const BLOCK_TAGS: &[&str] = &[
    "br",
    "p",
    "div",
    "tr",
    "li",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "blockquote",
    "section",
    "article",
    "header",
    "footer",
    "table",
    "ul",
    "ol",
    "pre",
    "hr",
];

const CSS_SIGNATURE_TOKENS: &[&str] = &[
    "margin:",
    "margin-",
    "padding:",
    "padding-",
    "font-",
    "color:",
    "background",
    "display:",
    "width:",
    "max-width:",
    "min-width:",
    "height:",
    "border",
    "text-align:",
    "line-height:",
    "text-decoration:",
    "!important",
    "mso-",
];

/// Convert raw HTML into clean, readable plain text for triage & snippet
/// generation.
pub fn strip_html_to_plain_text(html: &str) -> String {
    if html.is_empty() {
        return String::new();
    }

    let mut raw_out = String::with_capacity(html.len().min(32 * 1024));
    let mut rest = html;

    while !rest.is_empty() {
        let Some(lt_idx) = rest.find('<') else {
            decode_entities_into(rest, &mut raw_out);
            break;
        };

        if lt_idx > 0 {
            decode_entities_into(&rest[..lt_idx], &mut raw_out);
        }

        let after_lt = &rest[lt_idx..];

        // 1. HTML / MSO comments: `<!-- ... -->`
        if let Some(comment_body) = after_lt.strip_prefix("<!--") {
            if let Some(end_idx) = comment_body.find("-->") {
                rest = &comment_body[end_idx + 3..];
                continue;
            }
            break;
        }

        // 2. Locate tag end `>`. Unclosed `<` stops cleanly at EOF.
        let Some(gt_rel) = find_tag_end(after_lt) else {
            break;
        };
        let tag_inner = &after_lt[1..gt_rel];
        let after_tag = &after_lt[gt_rel + 1..];

        let trimmed = tag_inner.trim();
        let is_closing = trimmed.starts_with('/');
        let is_self_closing = trimmed.ends_with('/');
        let name_slice =
            trimmed.strip_prefix('/').unwrap_or(trimmed).trim_start();
        let tag_name = extract_tag_name(name_slice);

        // 3. Skip raw-text containers (`<head>`, `<style>`, `<script>`, ...).
        if !is_closing
            && !is_self_closing
            && RAW_SKIP_TAGS
                .iter()
                .any(|t| tag_name.eq_ignore_ascii_case(t))
        {
            if let Some(next_rest) =
                find_closing_tag_after(after_tag, &tag_name)
            {
                rest = next_rest;
                continue;
            }
            break;
        }

        // 4. Emit block newline or inline space.
        if BLOCK_TAGS.iter().any(|t| tag_name.eq_ignore_ascii_case(t)) {
            raw_out.push('\n');
        } else {
            raw_out.push(' ');
        }

        rest = after_tag;
    }

    normalize_whitespace(&raw_out)
}

/// Clean an email body before feeding it to L0 OTP, L1 Laya, or L2 LLM triage.
///
/// Handles raw HTML directly via [`strip_html_to_plain_text`] and cleans leading
/// CSS blocks, residual HTML/MSO comments, and oversized tracking URLs from
/// plain-text bodies while leaving JSON/code emails intact.
pub fn clean_body_for_triage(body: &str) -> String {
    if body.trim().is_empty() {
        return String::new();
    }

    if looks_like_raw_html(body) {
        let stripped = strip_html_to_plain_text(body);
        let collapsed = collapse_long_urls(&stripped);
        return normalize_whitespace(&collapsed);
    }

    let stripped = strip_leading_css_blocks(body);
    let without_comments = strip_residual_html_comments(stripped);
    let collapsed = collapse_long_urls(&without_comments);
    normalize_whitespace(&collapsed)
}

/// Produce a bounded AI-ready cleaned body from `body_text`, falling back to
/// `body_html` when `body_text` is empty or whitespace-only.
pub fn clean_message_body_for_triage(
    body_text: &str,
    body_html: Option<&str>,
) -> String {
    let source = if !body_text.trim().is_empty() {
        body_text
    } else if let Some(html) = body_html
        && !html.trim().is_empty()
    {
        html
    } else {
        ""
    };
    let cleaned = if source.trim().is_empty() {
        String::new()
    } else {
        let pass = clean_body_for_triage(source);
        if pass.is_empty() {
            let fallback = collapse_long_urls(source);
            normalize_whitespace(&fallback)
        } else {
            pass
        }
    };
    truncate_utf8_chars(&cleaned, MAX_CACHED_CLEAN_BODY_CHARS)
}

fn truncate_utf8_chars(s: &str, max_chars: usize) -> String {
    match s.char_indices().nth(max_chars) {
        Some((idx, _)) => s[..idx].to_owned(),
        None => s.to_owned(),
    }
}

fn strip_residual_html_comments(input: &str) -> String {
    if !input.contains("<!--") {
        return input.to_owned();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        let after_open = &rest[start + 4..];
        let Some(end) = after_open.find("-->") else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        };
        out.push(' ');
        rest = &after_open[end + 3..];
    }
    out.push_str(rest);
    out
}

fn collapse_long_urls(input: &str) -> String {
    if !input.contains("http://") && !input.contains("https://") {
        return input.to_owned();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some((rel_idx, scheme_len)) = find_next_http_url(rest) {
        let mut prefix = &rest[..rel_idx];
        let after_scheme_start = &rest[rel_idx..];
        let mut url_end = find_url_end(after_scheme_start, scheme_len);
        // Trim balanced trailing punctuation like `.`, `,`, `;`, `>` or unmatched `)`.
        let mut url_slice = &after_scheme_start[..url_end];
        let wrapped_in_angle = prefix.ends_with('<')
            && after_scheme_start[url_end..].starts_with('>');
        while let Some(last) = url_slice.chars().last() {
            if matches!(last, '.' | ',' | ';') {
                url_end -= last.len_utf8();
                url_slice = &after_scheme_start[..url_end];
            } else if last == ')'
                && url_slice.matches('(').count()
                    < url_slice.matches(')').count()
            {
                url_end -= 1;
                url_slice = &after_scheme_start[..url_end];
            } else {
                break;
            }
        }

        if url_slice.chars().count() > MAX_RAW_URL_CHARS {
            let extra_skip = if wrapped_in_angle {
                prefix = &prefix[..prefix.len() - 1];
                1
            } else {
                0
            };
            out.push_str(prefix);
            let host = extract_url_host(&url_slice[scheme_len..]);
            if host.is_empty() {
                out.push_str("[link]");
            } else {
                out.push_str("[link:");
                out.push_str(host);
                out.push(']');
            }
            rest = &after_scheme_start[url_end + extra_skip..];
        } else {
            out.push_str(prefix);
            out.push_str(url_slice);
            rest = &after_scheme_start[url_end..];
        }
    }
    out.push_str(rest);
    out
}

fn find_next_http_url(input: &str) -> Option<(usize, usize)> {
    let http_pos = input.find("http://");
    let https_pos = input.find("https://");
    match (http_pos, https_pos) {
        (Some(a), Some(b)) => {
            if a < b {
                Some((a, 7))
            } else {
                Some((b, 8))
            }
        }
        (Some(a), None) => Some((a, 7)),
        (None, Some(b)) => Some((b, 8)),
        (None, None) => None,
    }
}

fn find_url_end(url_and_after: &str, scheme_len: usize) -> usize {
    for (idx, ch) in url_and_after[scheme_len..].char_indices() {
        if ch.is_whitespace()
            || matches!(ch, '<' | '>' | '"' | '\'' | '`' | '[' | ']')
        {
            return scheme_len + idx;
        }
    }
    url_and_after.len()
}

fn extract_url_host(after_scheme: &str) -> &str {
    let authority_end = after_scheme
        .find(['/', '?', '#'])
        .unwrap_or(after_scheme.len());
    let authority = &after_scheme[..authority_end];
    let without_userinfo =
        authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = if without_userinfo.starts_with('[') {
        without_userinfo
    } else {
        without_userinfo
            .split_once(':')
            .map_or(without_userinfo, |(h, _)| h)
    };
    host.trim()
}

fn looks_like_raw_html(text: &str) -> bool {
    let sample = take_first_chars(text, 2048).to_ascii_lowercase();
    [
        "<!doctype",
        "<html",
        "<head",
        "<style",
        "<body",
        "<div",
        "<table",
        "<tr",
        "<td",
        "<p>",
        "<p ",
        "<br",
    ]
    .iter()
    .any(|marker| sample.contains(marker))
}

fn take_first_chars(s: &str, max_chars: usize) -> &str {
    match s.char_indices().nth(max_chars) {
        Some((idx, _)) => &s[..idx],
        None => s,
    }
}

fn strip_leading_css_blocks(input: &str) -> &str {
    let mut rest = input.trim_start();

    loop {
        let trimmed = rest.trim_start();
        if trimmed.is_empty() {
            return "";
        }

        // Skip leading CSS comments `/* ... */` only when they appear before
        // other CSS rules.
        if let Some(after_open) = trimmed.strip_prefix("/*") {
            let Some(end_idx) = after_open.find("*/") else {
                return trimmed;
            };
            let after_comment = after_open[end_idx + 2..].trim_start();
            if after_comment.starts_with('@')
                || find_css_brace_block(after_comment).is_some()
            {
                rest = after_comment;
                continue;
            }
            return trimmed;
        }

        // Leading `@charset ...;` or `@import ...;`
        if (starts_with_ascii_ci(trimmed, "@charset")
            || starts_with_ascii_ci(trimmed, "@import"))
            && let Some(semi_idx) = trimmed.find(';')
            && semi_idx < 512
        {
            rest = &trimmed[semi_idx + 1..];
            continue;
        }

        // Leading `@media ... { ... }`, `@font-face { ... }`, `@supports ...`
        if trimmed.starts_with('@')
            && let Some(after_block) = consume_balanced_css_at_rule(trimmed)
        {
            rest = after_block;
            continue;
        }

        // Leading `selector { margin: ...; }` block (strictly guarded against
        // JSON `{"..."}` and code blocks).
        if let Some(after_block) = find_css_brace_block(trimmed) {
            rest = after_block;
            continue;
        }

        return trimmed;
    }
}

fn consume_balanced_css_at_rule(text: &str) -> Option<&str> {
    let lower = take_first_chars(text, 64).to_ascii_lowercase();
    let is_css_at = lower.starts_with("@media")
        || lower.starts_with("@font-face")
        || lower.starts_with("@supports")
        || lower.starts_with("@keyframes")
        || lower.starts_with("@-webkit-keyframes")
        || lower.starts_with("@page");
    if !is_css_at {
        return None;
    }
    let open_idx = text.find('{')?;
    if open_idx > 240 {
        return None;
    }
    let close_idx = find_matching_brace(text, open_idx)?;
    Some(&text[close_idx + 1..])
}

fn find_css_brace_block(text: &str) -> Option<&str> {
    if text.starts_with('{')
        || text.starts_with("fn ")
        || text.starts_with("function ")
    {
        return None;
    }
    let open_idx = text.find('{')?;
    if open_idx == 0 || open_idx > 240 {
        return None;
    }
    let selector = text[..open_idx].trim();
    if selector.is_empty()
        || selector.contains('\n') && selector.lines().count() > 6
    {
        return None;
    }
    // Reject obvious prose sentences or code statements before `{`.
    if selector.ends_with(';') || selector.contains("=>") {
        return None;
    }
    let close_idx = find_matching_brace(text, open_idx)?;
    let inside = &text[open_idx + 1..close_idx];
    if inside.trim_start().starts_with('"') {
        return None;
    }
    let inside_lc = inside.to_ascii_lowercase();
    let has_css_decl = CSS_SIGNATURE_TOKENS
        .iter()
        .any(|tok| inside_lc.contains(tok));
    if !has_css_decl {
        return None;
    }
    Some(&text[close_idx + 1..])
}

fn find_matching_brace(text: &str, open_idx: usize) -> Option<usize> {
    let mut depth = 0_usize;
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;

    for (rel_idx, ch) in text[open_idx..].char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if (in_single || in_double) && ch == '\\' {
            escaped = true;
            continue;
        }
        if ch == '\'' && !in_double {
            in_single = !in_single;
            continue;
        }
        if ch == '"' && !in_single {
            in_double = !in_double;
            continue;
        }
        if in_single || in_double {
            continue;
        }
        if ch == '{' {
            depth += 1;
        } else if ch == '}' {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return Some(open_idx + rel_idx);
            }
        }
    }
    None
}

fn starts_with_ascii_ci(haystack: &str, prefix: &str) -> bool {
    haystack
        .get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

fn find_tag_end(after_lt: &str) -> Option<usize> {
    let mut in_single = false;
    let mut in_double = false;
    for (idx, ch) in after_lt.char_indices().skip(1) {
        if ch == '\'' && !in_double {
            in_single = !in_single;
        } else if ch == '"' && !in_single {
            in_double = !in_double;
        } else if ch == '>' && !in_single && !in_double {
            return Some(idx);
        }
    }
    None
}

fn extract_tag_name(raw: &str) -> String {
    raw.chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == ':')
        .collect::<String>()
        .to_ascii_lowercase()
}

fn find_closing_tag_after<'a>(
    text: &'a str,
    tag_name: &str,
) -> Option<&'a str> {
    let mut scan = text;
    while let Some(idx) = scan.find("</") {
        let after_slash = &scan[idx + 2..];
        let name = extract_tag_name(after_slash);
        if name == tag_name {
            let after_name = &after_slash[name.len()..];
            if let Some(gt_idx) = after_name.find('>') {
                return Some(&after_name[gt_idx + 1..]);
            }
            return None;
        }
        scan = after_slash;
    }
    None
}

fn decode_entities_into(segment: &str, out: &mut String) {
    let mut rest = segment;
    while let Some(amp_idx) = rest.find('&') {
        out.push_str(&rest[..amp_idx]);
        let after_amp = &rest[amp_idx + 1..];
        if let Some(semi_idx) = after_amp.find(';')
            && semi_idx > 0
            && semi_idx <= 12
        {
            let entity = &after_amp[..semi_idx];
            if let Some(decoded) = decode_single_entity(entity) {
                out.push_str(&decoded);
                rest = &after_amp[semi_idx + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after_amp;
    }
    out.push_str(rest);
}

fn decode_single_entity(entity: &str) -> Option<String> {
    if let Some(hex) = entity
        .strip_prefix("#x")
        .or_else(|| entity.strip_prefix("#X"))
    {
        let code = u32::from_str_radix(hex, 16).ok()?;
        let ch = char::from_u32(code)?;
        return Some(ch.to_string());
    }
    if let Some(dec) = entity.strip_prefix('#') {
        let code = dec.parse::<u32>().ok()?;
        let ch = char::from_u32(code)?;
        return Some(ch.to_string());
    }
    let ch = match entity.to_ascii_lowercase().as_str() {
        "nbsp" => ' ',
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "mdash" => '\u{2014}',
        "ndash" => '\u{2013}',
        "hellip" => '\u{2026}',
        "copy" => '\u{00A9}',
        "reg" => '\u{00AE}',
        "trade" => '\u{2122}',
        "lsquo" => '\u{2018}',
        "rsquo" => '\u{2019}',
        "ldquo" => '\u{201C}',
        "rdquo" => '\u{201D}',
        _ => return None,
    };
    Some(ch.to_string())
}

const fn is_invisible_preheader_char(ch: char) -> bool {
    matches!(
        ch,
        '\u{200B}'
            | '\u{200C}'
            | '\u{200D}'
            | '\u{FEFF}'
            | '\u{00AD}'
            | '\u{034F}'
    )
}

fn normalize_whitespace(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(32 * 1024));
    let mut pending_space = false;
    let mut consecutive_newlines = 0_usize;

    for ch in raw.chars() {
        if is_invisible_preheader_char(ch) {
            continue;
        }
        if ch == '\n' {
            pending_space = false;
            if !out.is_empty() && consecutive_newlines < 2 {
                out.push('\n');
                consecutive_newlines += 1;
            }
        } else if ch == '\r' || ch == '\t' || ch == ' ' || ch == '\u{00A0}' {
            if !out.is_empty() && consecutive_newlines == 0 {
                pending_space = true;
            }
        } else {
            if pending_space {
                out.push(' ');
                pending_space = false;
            }
            consecutive_newlines = 0;
            out.push(ch);
        }
    }

    out.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_html_skips_head_style_script_and_mso_comments() {
        let html = r#"<!DOCTYPE html><html><head><title>Promo</title>
<style type="text/css">
body { margin: 0; font-family: Arial; }
@media (max-width: 600px) { .wrap { width: 100% !important; } }
</style>
<script>console.log("track");</script>
</head>
<body>
<!--[if mso]><table><tr><td>MSO ONLY</td></tr></table><![endif]-->
<!-- hidden comment -->
<p>Your monthly invoice #4421 is&nbsp;ready &amp; due.</p>
</body></html>"#;

        assert_eq!(
            strip_html_to_plain_text(html),
            "Your monthly invoice #4421 is ready & due."
        );
    }

    #[test]
    fn strip_html_handles_unclosed_style_and_entities_without_panicking() {
        assert_eq!(strip_html_to_plain_text("<style>body { color: red;"), "");
        assert_eq!(
            strip_html_to_plain_text(
                "<div>Hello&#39;s &#x4E2D;&#x6587;&hellip;</div>"
            ),
            "Hello's 中文\u{2026}"
        );
    }

    #[test]
    fn clean_body_strips_historical_css_but_preserves_json_and_code() {
        let css_polluted = "body { margin: 0; font-family: Arial; } @media screen { .x { width: 100%; } } Dear user,\u{200B} your order shipped.";
        assert_eq!(
            clean_body_for_triage(css_polluted),
            "Dear user, your order shipped."
        );

        let json_body = r#"{"event": "deploy", "status": "ok"}"#;
        assert_eq!(clean_body_for_triage(json_body), json_body);

        let code_body = r#"fn main() { println!("hello"); }"#;
        assert_eq!(clean_body_for_triage(code_body), code_body);
    }

    #[test]
    fn clean_body_strips_residual_mso_comments_and_collapses_long_urls() {
        let noisy = "<!--[if !mso]><!-->Top deals<!--<endif]-->\nManage: <https://myaccount.google.com/communication-preferences/unsubscribe/gt/AOA7T2UNQTGMIk2syb4KSiYaAF3Dl3SOeiLZCXk4zaFXavR3lxtz-3xdpaIv9KZB> and short https://example.com/ok now.";
        let cleaned = clean_body_for_triage(noisy);
        assert!(!cleaned.contains("<!--[if"));
        assert!(cleaned.contains("Top deals"));
        assert!(cleaned.contains("[link:myaccount.google.com]"));
        assert!(!cleaned.contains("AOA7T2UNQTGMI"));
        assert!(cleaned.contains("https://example.com/ok"));
    }

    #[test]
    fn clean_message_body_falls_back_to_html_when_plain_text_empty() {
        let html = "<html><style>.cls { color: red; }</style><body><p>Figma ToS update effective Jan 2027.</p></body></html>";
        let cleaned = clean_message_body_for_triage("   \n ", Some(html));
        assert_eq!(cleaned, "Figma ToS update effective Jan 2027.");
    }
}
