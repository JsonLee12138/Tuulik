//! Parsers for IMAP `SELECT`, `LIST`, `FETCH`, UID windowing, and RFC 5322
//! message envelopes.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use mail_parser::{Address, MessageParser, MimeHeaders};

use crate::imap::wire::{
    ImapLiteral, ImapResponseItem, extract_bracketed_section,
    strip_prefix_ignore_ascii_case,
};
use crate::imap::{RawMessageDecoder, SelectedMailbox};
use crate::provider::{CanonicalFolderRole, ProviderProfile, ProviderRegistry};
use crate::transport::{
    DiscoveredFolder, FetchedAttachmentMeta, FetchedEnvelope,
};

/// Parse raw RFC 5322 bytes into a [`FetchedEnvelope`] using `mail-parser`.
pub fn parse_rfc5322_message(
    raw: &[u8],
    _fallback_charset: Option<&str>,
) -> FetchedEnvelope {
    let parsed = MessageParser::default().parse(raw);
    let (list_id, list_unsubscribe, list_unsub_post) =
        extract_unfolded_list_headers(raw);
    let Some(msg) = parsed else {
        let fallback = String::from_utf8_lossy(raw).into_owned();
        let snippet = make_snippet(&fallback);
        return FetchedEnvelope {
            remote_uid: 0,
            message_id: None,
            remote_msg_id: None,
            reply_to_email: None,
            in_reply_to: None,
            references_header: None,
            thread_id: None,
            gmail_labels: Vec::new(),
            from_name: None,
            from_email: "unknown@invalid".to_owned(),
            to_emails: Vec::new(),
            cc_emails: Vec::new(),
            subject: String::new(),
            snippet,
            body_text: fallback,
            body_html: None,
            attachments: Vec::new(),
            list_id,
            list_unsubscribe,
            list_unsub_post,
            is_read: false,
            is_starred: false,
            body_truncated: false,
            internal_date_epoch: None,
            received_at: 0,
        };
    };

    let (from_name, from_email) = extract_first_address(msg.from());
    let reply_to_email = extract_first_valid_reply_to(msg.reply_to());
    let to_emails = extract_all_addresses(msg.to());
    let cc_emails = extract_all_addresses(msg.cc());
    let subject = msg.subject().unwrap_or_default().to_owned();
    let message_id = msg.message_id().and_then(|id| {
        crate::smtp::normalize_message_id("Message-ID", id).ok()
    });
    let in_reply_to = extract_in_reply_to_header(&msg);
    let references_header = extract_references_header(&msg);
    let received_at = msg.date().map_or(0, mail_parser::DateTime::to_timestamp);

    let mut body_html = msg.html_bodies().find_map(|part| match &part.body {
        mail_parser::PartType::Html(html) => Some(html.as_ref().to_owned()),
        _ => None,
    });
    let inlined_cids = if let Some(ref mut html) = body_html {
        inline_cid_images_in_html(&msg, html)
    } else {
        HashSet::new()
    };
    let body_text = msg.body_text(0).map_or_else(
        || {
            body_html
                .as_deref()
                .map(tuulik_core::strip_html_to_plain_text)
                .unwrap_or_default()
        },
        std::borrow::Cow::into_owned,
    );
    let snippet = make_snippet(&body_text);

    let attachments = msg
        .attachments()
        .enumerate()
        .filter_map(|(idx, part)| {
            let is_inline_disp =
                !part.content_disposition().is_some_and(|cd| {
                    cd.ctype().eq_ignore_ascii_case("attachment")
                });
            if is_inline_disp
                && let Some(cid) = part.content_id()
                && inlined_cids.contains(&normalize_content_id(cid))
            {
                return None;
            }
            let filename = part.attachment_name().map_or_else(
                || format!("attachment-{}", idx + 1),
                str::to_owned,
            );
            let mime_type = part.content_type().map_or_else(
                || "application/octet-stream".to_owned(),
                |ct| match ct.subtype() {
                    Some(sub) => format!("{}/{sub}", ct.ctype()),
                    None => ct.ctype().to_owned(),
                },
            );
            Some(FetchedAttachmentMeta {
                id: format!("att-{}", idx + 1),
                filename,
                mime_type,
                size_bytes: part.contents().len() as u64,
            })
        })
        .collect();

    FetchedEnvelope {
        remote_uid: 0,
        message_id,
        remote_msg_id: None,
        reply_to_email,
        in_reply_to,
        references_header,
        thread_id: None,
        gmail_labels: Vec::new(),
        from_name,
        from_email,
        to_emails,
        cc_emails,
        subject,
        snippet,
        body_text,
        body_html,
        attachments,
        list_id,
        list_unsubscribe,
        list_unsub_post,
        is_read: false,
        is_starred: false,
        body_truncated: false,
        internal_date_epoch: None,
        received_at,
    }
}

fn extract_unfolded_list_headers(
    raw: &[u8],
) -> (Option<String>, Option<String>, Option<String>) {
    let header_end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .or_else(|| raw.windows(2).position(|w| w == b"\n\n"))
        .unwrap_or(raw.len());
    let header_block = raw.get(..header_end).unwrap_or(raw);

    let mut list_id = None;
    let mut list_unsubscribe = None;
    let mut list_unsub_post = None;
    let mut current_key: Option<String> = None;
    let mut current_val = String::new();

    let flush_header = |key: Option<String>,
                        val: &mut String,
                        list_id: &mut Option<String>,
                        list_unsub: &mut Option<String>,
                        list_post: &mut Option<String>| {
        if let Some(name) = key {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                match name.as_str() {
                    "list-id" if list_id.is_none() => {
                        *list_id = Some(trimmed.to_owned());
                    }
                    "list-unsubscribe" if list_unsub.is_none() => {
                        *list_unsub = Some(trimmed.to_owned());
                    }
                    "list-unsubscribe-post" if list_post.is_none() => {
                        *list_post = Some(trimmed.to_owned());
                    }
                    _ => {}
                }
            }
        }
        val.clear();
    };

    for line_bytes in header_block.split(|&b| b == b'\n') {
        let line_bytes = line_bytes.strip_suffix(b"\r").unwrap_or(line_bytes);
        if line_bytes.is_empty() {
            break;
        }
        if matches!(line_bytes.first(), Some(b' ' | b'\t')) {
            if current_key.is_some() {
                let cont = String::from_utf8_lossy(line_bytes);
                let trimmed = cont.trim();
                if !trimmed.is_empty() {
                    if !current_val.is_empty() {
                        current_val.push(' ');
                    }
                    current_val.push_str(trimmed);
                }
            }
            continue;
        }
        flush_header(
            current_key.take(),
            &mut current_val,
            &mut list_id,
            &mut list_unsubscribe,
            &mut list_unsub_post,
        );
        if let Some(colon) = line_bytes.iter().position(|&b| b == b':')
            && let (Some(name_bytes), Some(val_bytes)) =
                (line_bytes.get(..colon), line_bytes.get(colon + 1..))
        {
            let name = String::from_utf8_lossy(name_bytes)
                .trim()
                .to_ascii_lowercase();
            let val = String::from_utf8_lossy(val_bytes);
            current_key = Some(name);
            current_val.push_str(val.trim());
        }
    }
    flush_header(
        current_key,
        &mut current_val,
        &mut list_id,
        &mut list_unsubscribe,
        &mut list_unsub_post,
    );

    (list_id, list_unsubscribe, list_unsub_post)
}

/// Create a UTF-8 safe single-line snippet (max 160 Unicode scalar values).
pub fn make_snippet(body: &str) -> String {
    let mut out = String::new();
    let mut prev_ws = true;
    let mut count = 0_usize;
    for ch in body.chars() {
        if ch.is_whitespace() {
            if !prev_ws && count < 160 {
                out.push(' ');
                count += 1;
            }
            prev_ws = true;
        } else {
            if count >= 160 {
                break;
            }
            out.push(ch);
            count += 1;
            prev_ws = false;
        }
    }
    out.trim().to_owned()
}

pub(crate) fn build_uid_fetch_windows(
    start_uid: u32,
    uid_next: Option<u32>,
    window_size: u32,
) -> Vec<(u32, Option<u32>)> {
    let step = window_size.max(1);
    let Some(next_uid) = uid_next else {
        return vec![(start_uid, None)];
    };
    if next_uid <= start_uid {
        return Vec::new();
    }
    let end_uid = next_uid - 1;
    let mut windows = Vec::new();
    let mut cursor = start_uid;
    while cursor <= end_uid {
        let win_end = cursor.saturating_add(step - 1).min(end_uid);
        windows.push((cursor, Some(win_end)));
        if win_end == u32::MAX || win_end == end_uid {
            break;
        }
        cursor = win_end + 1;
    }
    windows
}

/// Parse all `* SEARCH <uid1> <uid2> ...` untagged responses into a sorted,
/// deduplicated list of positive UIDs.
pub(crate) fn parse_search_uids(untagged: &[ImapResponseItem]) -> Vec<u32> {
    let mut uids = Vec::new();
    for item in untagged {
        let Some(rest) =
            strip_prefix_ignore_ascii_case(&item.header, "* SEARCH")
        else {
            continue;
        };
        for tok in rest.split_whitespace() {
            if let Ok(uid) = tok.parse::<u32>()
                && uid > 0
            {
                uids.push(uid);
            }
        }
    }
    uids.sort_unstable();
    uids.dedup();
    uids
}

/// Partition a sorted list of existing UIDs into windows of at most
/// `window_size` messages and compress each window into a compact RFC 3501
/// IMAP sequence-set string (e.g. `"1:3,42,500000:500002"`).
pub(crate) fn build_uid_sequence_windows(
    uids: &[u32],
    window_size: u32,
) -> Vec<String> {
    let step = usize::try_from(window_size.max(1)).unwrap_or(1);
    uids.chunks(step)
        .filter(|chunk| !chunk.is_empty())
        .map(compress_uid_sequence_set)
        .collect()
}

/// Compress a sorted slice of UIDs into a minimal RFC 3501 sequence set.
pub(crate) fn compress_uid_sequence_set(uids: &[u32]) -> String {
    use std::fmt::Write as _;

    let mut out = String::new();
    let mut iter = uids.iter().copied();
    let Some(mut run_start) = iter.next() else {
        return out;
    };
    let mut run_end = run_start;

    let flush_run = |buf: &mut String, start: u32, end: u32| {
        if !buf.is_empty() {
            buf.push(',');
        }
        if start == end {
            let _ = write!(buf, "{start}");
        } else {
            let _ = write!(buf, "{start}:{end}");
        }
    };

    for uid in iter {
        if uid == run_end {
            continue;
        }
        if uid != run_end.saturating_add(1) {
            flush_run(&mut out, run_start, run_end);
            run_start = uid;
        }
        run_end = uid;
    }
    flush_run(&mut out, run_start, run_end);
    out
}

pub(crate) fn parse_select_untagged(line: &str, info: &mut SelectedMailbox) {
    // `* 42 EXISTS`
    if let Some(rest) = line.strip_prefix("* ") {
        let mut tokens = rest.split_whitespace();
        if let (Some(num), Some(kind)) = (tokens.next(), tokens.next())
            && kind.eq_ignore_ascii_case("EXISTS")
            && let Ok(count) = num.parse::<u32>()
        {
            info.exists = count;
        }
    }

    if let Some(bracket) = extract_bracketed_section(line) {
        let mut parts = bracket.split_whitespace();
        if let (Some(key), Some(val)) = (parts.next(), parts.next()) {
            if key.eq_ignore_ascii_case("UIDVALIDITY")
                && let Ok(v) = val.parse::<u32>()
            {
                info.uid_validity = Some(v);
            } else if key.eq_ignore_ascii_case("UIDNEXT")
                && let Ok(v) = val.parse::<u32>()
            {
                info.uid_next = Some(v);
            } else if key.eq_ignore_ascii_case("HIGHESTMODSEQ")
                && let Ok(v) = val.parse::<u64>()
            {
                info.highest_modseq = Some(v);
            }
        }
    }
}

pub(crate) fn parse_list_line(
    item: &ImapResponseItem,
    profile: &ProviderProfile,
    folder_decoder: fn(&str) -> String,
) -> Option<DiscoveredFolder> {
    let rest = strip_prefix_ignore_ascii_case(&item.header, "* LIST ")?;
    let flags_start = rest.find('(')?;
    let flags_after = rest.get(flags_start + 1..)?;
    let flags_rel_end = flags_after.find(')')?;
    let flags_raw = flags_after.get(..flags_rel_end)?;
    let after_flags = flags_after.get(flags_rel_end + 1..)?.trim_start();

    let (delimiter, after_delim) =
        if let Some(rem) = strip_prefix_ignore_ascii_case(after_flags, "NIL") {
            (None, rem.trim_start())
        } else if let Some(quoted) = after_flags.strip_prefix('"') {
            let (delim_val, rem) = parse_quoted_string_tail(quoted)?;
            (Some(delim_val), rem.trim_start())
        } else {
            let (tok, rem) = after_flags.split_once(' ')?;
            (Some(tok.to_owned()), rem.trim_start())
        };

    let remote_name_raw = if let Some(lit) = item.literals.first() {
        String::from_utf8_lossy(&lit.bytes).into_owned()
    } else if let Some(quoted) = after_delim.strip_prefix('"') {
        let (name, _) = parse_quoted_string_tail(quoted)?;
        name
    } else {
        after_delim.trim().to_owned()
    };

    let flags_lower: Vec<String> = flags_raw
        .split_whitespace()
        .map(str::to_ascii_lowercase)
        .collect();
    let selectable = !flags_lower.iter().any(|f| f == "\\noselect");
    let display_name = folder_decoder(&remote_name_raw);

    let role = role_from_imap_flags(&flags_lower).unwrap_or_else(|| {
        ProviderRegistry::map_folder_role(profile, &display_name)
    });

    Some(DiscoveredFolder {
        remote_name_raw,
        display_name,
        role,
        selectable,
        delimiter,
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ProbedMessageMeta {
    pub(crate) uid: u32,
    pub(crate) rfc822_size: u64,
    pub(crate) internal_date_epoch: Option<i64>,
    pub(crate) gmail_labels: Vec<String>,
    pub(crate) remote_msg_id: Option<String>,
}

pub(crate) fn parse_uid_from_fetch_item(
    item: &ImapResponseItem,
) -> Option<u32> {
    let upper = item.header.to_ascii_uppercase();
    if !upper.starts_with("* ") || !upper.contains(" FETCH (") {
        return None;
    }
    extract_u32_field(&item.header, "UID")
}

pub(crate) fn parse_probe_metadata_item(
    item: &ImapResponseItem,
) -> Option<ProbedMessageMeta> {
    let upper = item.header.to_ascii_uppercase();
    if !upper.starts_with("* ") || !upper.contains(" FETCH (") {
        return None;
    }
    let uid = extract_u32_field(&item.header, "UID")?;
    let rfc822_size =
        extract_u64_field(&item.header, "RFC822.SIZE").unwrap_or(0);
    let internal_date_epoch = extract_internal_date(&item.header);
    let remote_msg_id =
        extract_u64_field(&item.header, "X-GM-MSGID").map(|id| id.to_string());
    let gmail_labels = extract_parenthesized_after(&item.header, "X-GM-LABELS")
        .map(|raw| {
            parse_imap_list_tokens(raw)
                .into_iter()
                .map(|tok| resolve_literal_token(&tok, &item.literals))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    Some(ProbedMessageMeta {
        uid,
        rfc822_size,
        internal_date_epoch,
        gmail_labels,
        remote_msg_id,
    })
}

pub(crate) fn assemble_fetch_body_bytes(
    literals: &[ImapLiteral],
) -> (Cow<'_, [u8]>, bool) {
    let full_lit = literals.iter().find(|lit| {
        let upper = lit.attr_context.to_ascii_uppercase();
        upper == "BODY[]" || upper.starts_with("BODY[]<") || upper == "RFC822"
    });
    if let Some(lit) = full_lit {
        let truncated = lit.attr_context.contains("]<");
        return (Cow::Borrowed(lit.bytes.as_slice()), truncated);
    }

    let header_lit = literals.iter().find(|lit| {
        let upper = lit.attr_context.to_ascii_uppercase();
        upper.starts_with("BODY[HEADER")
    });
    let text_lit = literals.iter().find(|lit| {
        let upper = lit.attr_context.to_ascii_uppercase();
        upper.starts_with("BODY[TEXT]")
    });

    if header_lit.is_some() || text_lit.is_some() {
        let header_bytes =
            header_lit.map_or(&b""[..], |lit| lit.bytes.as_slice());
        let text_bytes = text_lit.map_or(&b""[..], |lit| lit.bytes.as_slice());
        let mut combined =
            Vec::with_capacity(header_bytes.len() + text_bytes.len() + 4);
        combined.extend_from_slice(header_bytes);
        if !text_bytes.is_empty() {
            if combined.ends_with(b"\r\n\r\n") || combined.ends_with(b"\n\n") {
                // Header separator already present.
            } else if combined.ends_with(b"\r\n") || combined.ends_with(b"\n") {
                combined.extend_from_slice(b"\r\n");
            } else if !combined.is_empty() {
                combined.extend_from_slice(b"\r\n\r\n");
            }
            combined.extend_from_slice(text_bytes);
        }
        let truncated = text_lit
            .is_some_and(|lit| lit.attr_context.contains("]<"))
            || header_lit.is_some_and(|lit| lit.attr_context.contains("]<"));
        return (Cow::Owned(combined), truncated);
    }

    if let Some(lit) = literals
        .iter()
        .find(|lit| lit.attr_context.to_ascii_uppercase().starts_with("BODY["))
    {
        let truncated = lit.attr_context.contains("]<");
        return (Cow::Borrowed(lit.bytes.as_slice()), truncated);
    }

    (Cow::Borrowed(&b""[..]), false)
}

pub(crate) fn parse_fetch_item(
    item: &ImapResponseItem,
    fallback_charset: Option<&str>,
    raw_decoder: Option<RawMessageDecoder>,
    max_modseq: &mut Option<u64>,
) -> Option<FetchedEnvelope> {
    let upper = item.header.to_ascii_uppercase();
    if !upper.starts_with("* ") || !upper.contains(" FETCH (") {
        return None;
    }

    let uid = extract_u32_field(&item.header, "UID")?;
    if let Some(modseq) = extract_modseq_field(&item.header) {
        *max_modseq = Some(max_modseq.map_or(modseq, |prev| prev.max(modseq)));
    }
    let flags =
        extract_parenthesized_after(&item.header, "FLAGS").unwrap_or_default();
    let is_read = flags
        .split_whitespace()
        .any(|f| f.eq_ignore_ascii_case("\\Seen"));
    let is_starred = flags
        .split_whitespace()
        .any(|f| f.eq_ignore_ascii_case("\\Flagged"));

    let gm_thrid = extract_u64_field(&item.header, "X-GM-THRID");
    let remote_msg_id =
        extract_u64_field(&item.header, "X-GM-MSGID").map(|id| id.to_string());
    let internal_date_epoch = extract_internal_date(&item.header);
    let gm_labels = extract_parenthesized_after(&item.header, "X-GM-LABELS")
        .map(|raw| {
            parse_imap_list_tokens(raw)
                .into_iter()
                .map(|tok| resolve_literal_token(&tok, &item.literals))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    let (raw_body, body_truncated) = assemble_fetch_body_bytes(&item.literals);
    let mut env = match raw_decoder {
        Some(decoder) => decoder(raw_body.as_ref(), fallback_charset),
        None => parse_rfc5322_message(raw_body.as_ref(), fallback_charset),
    };
    env.remote_uid = uid;
    env.is_read = is_read;
    env.is_starred = is_starred;
    if env.remote_msg_id.is_none() {
        env.remote_msg_id = remote_msg_id;
    }
    env.body_truncated |= body_truncated;
    env.internal_date_epoch = internal_date_epoch;
    if env.received_at == 0
        && let Some(ts) = internal_date_epoch
    {
        env.received_at = ts;
    }
    if let Some(thrid) = gm_thrid {
        env.thread_id = Some(format!("gm-{thrid}"));
    } else if env.thread_id.is_none() {
        let ref_root = env
            .references_header
            .as_deref()
            .and_then(|raw| raw.split_whitespace().find(|tok| !tok.is_empty()))
            .map(str::to_owned);
        env.thread_id = ref_root
            .or_else(|| env.in_reply_to.clone())
            .or_else(|| env.message_id.clone())
            .or_else(|| Some(format!("uid-{uid}")));
    }
    env.gmail_labels = gm_labels;
    Some(env)
}

fn extract_first_address(
    addr: Option<&Address<'_>>,
) -> (Option<String>, String) {
    let Some(addr) = addr else {
        return (None, "unknown@invalid".to_owned());
    };
    if let Some(first) = addr.first() {
        let name = first.name().map(str::to_owned);
        let email = first.address().unwrap_or("unknown@invalid").to_owned();
        return (name, email);
    }
    (None, "unknown@invalid".to_owned())
}

fn extract_first_valid_reply_to(addr: Option<&Address<'_>>) -> Option<String> {
    let addr = addr?;
    for item in addr.iter() {
        if let Some(raw) = item.address()
            && let Ok(valid) =
                crate::smtp::validate_single_email_address("reply_to", raw)
        {
            return Some(valid);
        }
    }
    None
}

fn extract_in_reply_to_header(
    msg: &mail_parser::Message<'_>,
) -> Option<String> {
    match msg.in_reply_to() {
        mail_parser::HeaderValue::Text(raw) => {
            crate::smtp::normalize_message_id("In-Reply-To", raw).ok()
        }
        mail_parser::HeaderValue::TextList(list) => {
            list.iter().find_map(|raw| {
                crate::smtp::normalize_message_id("In-Reply-To", raw).ok()
            })
        }
        _ => None,
    }
}

fn extract_references_header(msg: &mail_parser::Message<'_>) -> Option<String> {
    let raw_joined = match msg.references() {
        mail_parser::HeaderValue::Text(raw) => raw.to_string(),
        mail_parser::HeaderValue::TextList(list) => {
            let mut joined = String::new();
            for (idx, item) in list.iter().enumerate() {
                if idx > 0 {
                    joined.push(' ');
                }
                joined.push_str(item);
            }
            joined
        }
        _ => return None,
    };
    crate::smtp::build_references_header(Some(&raw_joined), None)
        .ok()
        .flatten()
}

fn extract_all_addresses(addr: Option<&Address<'_>>) -> Vec<String> {
    let Some(addr) = addr else {
        return Vec::new();
    };
    addr.iter()
        .filter_map(|item| item.address().map(str::to_owned))
        .collect()
}

fn role_from_imap_flags(flags: &[String]) -> Option<CanonicalFolderRole> {
    for flag in flags {
        match flag.as_str() {
            "\\inbox" => return Some(CanonicalFolderRole::Inbox),
            "\\sent" => return Some(CanonicalFolderRole::Sent),
            "\\drafts" | "\\draft" => return Some(CanonicalFolderRole::Drafts),
            "\\trash" => return Some(CanonicalFolderRole::Trash),
            "\\junk" | "\\spam" => return Some(CanonicalFolderRole::Spam),
            "\\archive" | "\\all" => return Some(CanonicalFolderRole::Archive),
            _ => {}
        }
    }
    None
}

pub(crate) fn extract_internal_date(line: &str) -> Option<i64> {
    let upper = line.to_ascii_uppercase();
    let needle = "INTERNALDATE \"";
    let mut search_from = 0_usize;
    while let Some(rel) = upper.get(search_from..)?.find(needle) {
        let abs = search_from + rel;
        let boundary_ok = abs == 0
            || matches!(upper.as_bytes().get(abs - 1), Some(b' ' | b'('));
        if boundary_ok {
            let val_start = abs + needle.len();
            let rest = line.get(val_start..)?;
            let end = rest.find('"')?;
            if let Some(epoch) = parse_imap_internal_date(rest.get(..end)?) {
                return Some(epoch);
            }
        }
        search_from = abs + needle.len();
    }
    None
}

pub(crate) fn parse_imap_internal_date(raw: &str) -> Option<i64> {
    // Format: " 5-Dec-2026 10:20:30 +0800" or "05-Dec-2026 10:20:30 -0500"
    let trimmed = raw.trim();
    let mut parts = trimmed.split_whitespace();
    let date_part = parts.next()?;
    let time_part = parts.next()?;
    let tz_part = parts.next()?;

    let mut date_segs = date_part.split('-');
    let day: i64 = date_segs.next()?.parse().ok()?;
    let month_str = date_segs.next()?;
    let year: i64 = date_segs.next()?.parse().ok()?;
    if date_segs.next().is_some() {
        return None;
    }

    let month: i64 = match month_str.to_ascii_lowercase().as_str() {
        "jan" => 1,
        "feb" => 2,
        "mar" => 3,
        "apr" => 4,
        "may" => 5,
        "jun" => 6,
        "jul" => 7,
        "aug" => 8,
        "sep" => 9,
        "oct" => 10,
        "nov" => 11,
        "dec" => 12,
        _ => return None,
    };

    let mut time_segs = time_part.split(':');
    let hour: i64 = time_segs.next()?.parse().ok()?;
    let minute: i64 = time_segs.next()?.parse().ok()?;
    let second: i64 = time_segs.next()?.parse().ok()?;
    if time_segs.next().is_some() {
        return None;
    }

    if !(1..=31).contains(&day)
        || !(0..=23).contains(&hour)
        || !(0..=59).contains(&minute)
        || !(0..=60).contains(&second)
    {
        return None;
    }

    let tz_offset_secs = parse_tz_offset_seconds(tz_part)?;
    let days = days_from_civil(year, month, day);
    let utc_secs =
        days * 86_400 + hour * 3_600 + minute * 60 + second - tz_offset_secs;
    Some(utc_secs)
}

fn parse_tz_offset_seconds(tz: &str) -> Option<i64> {
    if tz.eq_ignore_ascii_case("GMT")
        || tz.eq_ignore_ascii_case("UTC")
        || tz == "Z"
    {
        return Some(0);
    }
    let bytes = tz.as_bytes();
    let &sign_byte = bytes.first()?;
    if bytes.len() != 5 {
        return None;
    }
    let sign: i64 = match sign_byte {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let hh: i64 = tz.get(1..3)?.parse().ok()?;
    let mm: i64 = tz.get(3..5)?.parse().ok()?;
    if hh > 23 || mm > 59 {
        return None;
    }
    Some(sign * (hh * 3_600 + mm * 60))
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    // Howard Hinnant's civil-to-days algorithm (Unix epoch 1970-01-01 = 0).
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy =
        (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn parse_quoted_string_tail(input: &str) -> Option<(String, &str)> {
    let mut out = String::new();
    let mut escaped = false;
    for (idx, ch) in input.char_indices() {
        if escaped {
            out.push(ch);
            escaped = false;
        } else if ch == '\\' {
            escaped = true;
        } else if ch == '"' {
            return Some((out, input.get(idx + 1..)?));
        } else {
            out.push(ch);
        }
    }
    None
}

fn resolve_literal_token(token: &str, literals: &[ImapLiteral]) -> String {
    if let Some(rest) = token.strip_prefix("__TUULIK_LIT_")
        && let Some(idx_str) = rest.strip_suffix("__")
        && let Ok(idx) = idx_str.parse::<usize>()
        && let Some(lit) = literals.get(idx)
    {
        return String::from_utf8_lossy(&lit.bytes).into_owned();
    }
    token.to_owned()
}

fn extract_u32_field(line: &str, key: &str) -> Option<u32> {
    extract_u64_field(line, key).and_then(|v| u32::try_from(v).ok())
}

fn extract_u64_field(line: &str, key: &str) -> Option<u64> {
    let upper = line.to_ascii_uppercase();
    let needle = format!("{} ", key.to_ascii_uppercase());
    let mut search_from = 0_usize;
    while let Some(rel) = upper.get(search_from..)?.find(&needle) {
        let abs = search_from + rel;
        let boundary_ok = abs == 0
            || matches!(upper.as_bytes().get(abs - 1), Some(b' ' | b'('));
        if boundary_ok {
            let val_start = abs + needle.len();
            let digits: String = line
                .get(val_start..)
                .unwrap_or("")
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            if let Ok(parsed) = digits.parse::<u64>() {
                return Some(parsed);
            }
        }
        search_from = abs + needle.len();
    }
    None
}

fn extract_modseq_field(line: &str) -> Option<u64> {
    let inner = extract_parenthesized_after(line, "MODSEQ")?;
    inner.trim().parse::<u64>().ok()
}

fn extract_parenthesized_after<'a>(
    line: &'a str,
    key: &str,
) -> Option<&'a str> {
    let upper = line.to_ascii_uppercase();
    let needle = format!("{} (", key.to_ascii_uppercase());
    let pos = upper.find(&needle)?;
    let start = pos + needle.len();
    let rest = line.get(start..)?;
    let mut in_quotes = false;
    let mut escaped = false;
    let mut depth = 1_usize;
    for (idx, ch) in rest.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_quotes => escaped = true,
            '"' => in_quotes = !in_quotes,
            '(' if !in_quotes => depth += 1,
            ')' if !in_quotes => {
                depth -= 1;
                if depth == 0 {
                    return rest.get(..idx);
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_imap_list_tokens(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = raw.chars().peekable();
    while let Some(&ch) = chars.peek() {
        if ch.is_whitespace() {
            chars.next();
            continue;
        }
        if ch == '"' {
            chars.next();
            let mut val = String::new();
            let mut escaped = false;
            for c in chars.by_ref() {
                if escaped {
                    val.push(c);
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    break;
                } else {
                    val.push(c);
                }
            }
            out.push(val);
        } else {
            let mut val = String::new();
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() {
                    break;
                }
                val.push(c);
                chars.next();
            }
            if !val.is_empty() {
                out.push(val);
            }
        }
    }
    out
}

const MAX_INLINE_CID_IMAGE_BYTES: usize = 512 * 1024;
const MAX_TOTAL_INLINE_CID_BYTES: usize = 2 * 1024 * 1024;

fn safe_raster_image_mime(
    part: &mail_parser::MessagePart<'_>,
) -> Option<&'static str> {
    let ct = part.content_type()?;
    if !ct.ctype().eq_ignore_ascii_case("image") {
        return None;
    }
    let sub = ct.subtype()?.trim().to_ascii_lowercase();
    match sub.as_str() {
        "png" => Some("image/png"),
        "jpeg" | "jpg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "bmp" => Some("image/bmp"),
        _ => None,
    }
}

fn normalize_content_id(raw: &str) -> String {
    let trimmed = raw
        .trim()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .trim();
    let decoded = percent_decode_ascii(trimmed);
    decoded.trim().to_ascii_lowercase()
}

fn percent_decode_ascii(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0_usize;
    while i < bytes.len() {
        if bytes.get(i) == Some(&b'%')
            && let Some(hex_bytes) = bytes.get(i + 1..i + 3)
            && let Ok(hex) = std::str::from_utf8(hex_bytes)
            && let Ok(val) = u8::from_str_radix(hex, 16)
            && val.is_ascii()
            && !val.is_ascii_control()
        {
            out.push(char::from(val));
            i += 3;
            continue;
        }
        if let Some(ch) = input.get(i..).and_then(|s| s.chars().next()) {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    out
}

fn inline_cid_images_in_html(
    msg: &mail_parser::Message<'_>,
    html: &mut String,
) -> HashSet<String> {
    let mut inlined_cids = HashSet::new();
    if !html
        .as_bytes()
        .windows(4)
        .any(|w| w.eq_ignore_ascii_case(b"cid:"))
    {
        return inlined_cids;
    }

    let mut cid_parts: HashMap<String, (&'static str, &[u8])> = HashMap::new();
    for part in &msg.parts {
        let Some(raw_cid) = part.content_id() else {
            continue;
        };
        let Some(mime) = safe_raster_image_mime(part) else {
            continue;
        };
        let bytes = part.contents();
        if bytes.is_empty() || bytes.len() > MAX_INLINE_CID_IMAGE_BYTES {
            continue;
        }
        let key = normalize_content_id(raw_cid);
        if !key.is_empty() {
            cid_parts.entry(key).or_insert((mime, bytes));
        }
    }

    if cid_parts.is_empty() {
        return inlined_cids;
    }

    let mut encoded_cache: HashMap<String, String> = HashMap::new();
    let mut total_inlined_bytes = 0_usize;
    let mut out = String::with_capacity(html.len());
    let mut cursor = 0_usize;
    let mut changed = false;

    while cursor < html.len() {
        let Some(rel_src) = find_ascii_case_insensitive(&html[cursor..], "src")
        else {
            out.push_str(&html[cursor..]);
            break;
        };
        let src_pos = cursor + rel_src;
        let boundary_ok = src_pos > 0
            && matches!(
                html.as_bytes().get(src_pos - 1),
                Some(b' ' | b'\t' | b'\r' | b'\n')
            );
        if !boundary_ok {
            out.push_str(&html[cursor..src_pos + 3]);
            cursor = src_pos + 3;
            continue;
        }

        let after_src = &html[src_pos + 3..];
        let ws_len = after_src
            .bytes()
            .take_while(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
            .count();
        if !after_src[ws_len..].starts_with('=') {
            out.push_str(&html[cursor..src_pos + 3]);
            cursor = src_pos + 3;
            continue;
        }
        let after_eq = &after_src[ws_len + 1..];
        let ws2_len = after_eq
            .bytes()
            .take_while(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n'))
            .count();
        let val_start_abs = src_pos + 3 + ws_len + 1 + ws2_len;
        let Some(quote_char) = html[val_start_abs..].chars().next() else {
            out.push_str(&html[cursor..]);
            break;
        };
        if quote_char != '"' && quote_char != '\'' {
            out.push_str(&html[cursor..val_start_abs]);
            cursor = val_start_abs;
            continue;
        }

        let inner_start = val_start_abs + 1;
        let Some(rel_end) = html[inner_start..].find(quote_char) else {
            out.push_str(&html[cursor..]);
            break;
        };
        let inner_end = inner_start + rel_end;
        let raw_val = html[inner_start..inner_end].trim();

        if let Some(cid_ref) = strip_prefix_ignore_ascii_case(raw_val, "cid:") {
            let key = normalize_content_id(cid_ref);
            let replacement = if let Some(cached) = encoded_cache.get(&key) {
                Some(cached.as_str())
            } else if let Some(&(mime, bytes)) = cid_parts.get(&key)
                && total_inlined_bytes + bytes.len()
                    <= MAX_TOTAL_INLINE_CID_BYTES
            {
                let data_uri =
                    format!("data:{mime};base64,{}", STANDARD.encode(bytes));
                total_inlined_bytes += bytes.len();
                inlined_cids.insert(key.clone());
                encoded_cache.insert(key.clone(), data_uri);
                encoded_cache.get(&key).map(String::as_str)
            } else {
                None
            };

            if let Some(uri) = replacement {
                out.push_str(&html[cursor..inner_start]);
                out.push_str(uri);
                out.push(quote_char);
                cursor = inner_end + 1;
                changed = true;
                continue;
            }
        }

        out.push_str(&html[cursor..=inner_end]);
        cursor = inner_end + 1;
    }

    if changed {
        *html = out;
    }
    inlined_cids
}

fn find_ascii_case_insensitive(haystack: &str, needle: &str) -> Option<usize> {
    let n_bytes = needle.as_bytes();
    haystack
        .as_bytes()
        .windows(n_bytes.len())
        .position(|w| w.eq_ignore_ascii_case(n_bytes))
}

#[cfg(test)]
mod tests {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;

    use super::{MAX_INLINE_CID_IMAGE_BYTES, parse_rfc5322_message};

    #[test]
    fn inlines_safe_raster_cid_images_and_keeps_attachment_indices_stable() {
        let png_b64 = STANDARD.encode(b"\x89PNG\r\n\x1a\nlogo");
        let svg_b64 = STANDARD.encode(b"<svg onload=alert(1)></svg>");
        let pdf_b64 = STANDARD.encode(b"%PDF-1.4\nreport");

        let raw = format!(
            concat!(
                "From: Sender <sender@example.com>\r\n",
                "To: Me <me@example.com>\r\n",
                "Subject: Inline Logo\r\n",
                "MIME-Version: 1.0\r\n",
                "Content-Type: multipart/mixed; boundary=\"mix\"\r\n\r\n",
                "--mix\r\n",
                "Content-Type: multipart/related; boundary=\"rel\"\r\n\r\n",
                "--rel\r\n",
                "Content-Type: text/html; charset=\"utf-8\"\r\n\r\n",
                "<p>Logo: <img src=\"cid:logo%40tuulik.dev\" alt=\"Logo\">",
                " <img src='CID:bad-svg@tuulik.dev' alt=\"Svg\"></p>\r\n",
                "--rel\r\n",
                "Content-Type: image/png; name=\"logo.png\"\r\n",
                "Content-ID: <LOGO@tuulik.dev>\r\n",
                "Content-Disposition: inline; filename=\"logo.png\"\r\n",
                "Content-Transfer-Encoding: base64\r\n\r\n",
                "{0}\r\n",
                "--rel\r\n",
                "Content-Type: image/svg+xml; name=\"evil.svg\"\r\n",
                "Content-ID: <bad-svg@tuulik.dev>\r\n",
                "Content-Disposition: inline; filename=\"evil.svg\"\r\n",
                "Content-Transfer-Encoding: base64\r\n\r\n",
                "{1}\r\n",
                "--rel--\r\n",
                "--mix\r\n",
                "Content-Type: application/pdf; name=\"report.pdf\"\r\n",
                "Content-Disposition: attachment; filename=\"report.pdf\"\r\n",
                "Content-Transfer-Encoding: base64\r\n\r\n",
                "{2}\r\n",
                "--mix--\r\n"
            ),
            png_b64, svg_b64, pdf_b64,
        );

        let env = parse_rfc5322_message(raw.as_bytes(), None);
        let html = env.body_html.expect("body_html");
        assert!(
            html.contains(&format!("data:image/png;base64,{png_b64}")),
            "raster CID must be inlined: {html}"
        );
        assert!(
            !html.contains("data:image/svg+xml"),
            "SVG CID must never be inlined: {html}"
        );
        assert_eq!(env.attachments.len(), 2);
        assert_eq!(env.attachments[0].filename, "evil.svg");
        assert_eq!(env.attachments[1].filename, "report.pdf");
        // Original 1-based attachment IDs must remain aligned with extract_attachment_from_rfc5322.
        assert_eq!(env.attachments[1].id, "att-3");
    }

    #[test]
    fn skips_oversized_cid_image_and_retains_it_as_downloadable_attachment() {
        let big_bytes = vec![0xFF_u8; MAX_INLINE_CID_IMAGE_BYTES + 16];
        let big_b64 = STANDARD.encode(&big_bytes);
        let raw = format!(
            concat!(
                "From: Sender <sender@example.com>\r\n",
                "To: Me <me@example.com>\r\n",
                "Subject: Oversized Inline\r\n",
                "MIME-Version: 1.0\r\n",
                "Content-Type: multipart/related; boundary=\"rel\"\r\n\r\n",
                "--rel\r\n",
                "Content-Type: text/html; charset=\"utf-8\"\r\n\r\n",
                "<img src=\"cid:big@tuulik.dev\" alt=\"Big\">\r\n",
                "--rel\r\n",
                "Content-Type: image/jpeg; name=\"big.jpg\"\r\n",
                "Content-ID: <big@tuulik.dev>\r\n",
                "Content-Disposition: inline; filename=\"big.jpg\"\r\n",
                "Content-Transfer-Encoding: base64\r\n\r\n",
                "{0}\r\n",
                "--rel--\r\n"
            ),
            big_b64,
        );

        let env = parse_rfc5322_message(raw.as_bytes(), None);
        let html = env.body_html.expect("body_html");
        assert!(html.contains("cid:big@tuulik.dev"));
        assert!(!html.contains("data:image/jpeg"));
        assert_eq!(env.attachments.len(), 1);
        assert_eq!(env.attachments[0].id, "att-1");
        assert_eq!(env.attachments[0].filename, "big.jpg");
    }
}
