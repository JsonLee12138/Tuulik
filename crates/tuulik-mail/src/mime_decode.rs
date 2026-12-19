//! Resilient MIME, legacy Chinese charset (`GB18030` / `GBK` / `Big5` /
//! `HZ-GB-2312`), bare unencoded header, and multi-line RFC 2231 attachment
//! filename decoder built on `mail-parser` + `encoding_rs`.
//!
//! Designed for legacy and non-standard domestic servers (Sina, Sohu, 139,
//! enterprise relays) so every decoded string is guaranteed valid UTF-8 with
//! zero mojibake.

use std::collections::BTreeMap;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use encoding_rs::{BIG5, Encoding, GB18030};
use mail_parser::MimeHeaders;

use crate::imap_sync::{make_snippet, parse_rfc5322_message};
use crate::transport::FetchedEnvelope;

/// Decode raw bytes using an optional charset label (`UTF-8`, `GB18030`,
/// `GBK`, `GB2312`, `Big5`, `HZ-GB-2312`, etc.), falling back cleanly to
/// auto-detection when unspecified or non-standard.
pub fn decode_bytes_with_charset(
    bytes: &[u8],
    charset_hint: Option<&str>,
) -> String {
    if bytes.is_empty() {
        return String::new();
    }

    if let Some(label) = charset_hint {
        let normalized = label.trim().trim_matches('"').to_ascii_lowercase();
        if matches!(normalized.as_str(), "hz-gb-2312" | "hz" | "hz-gb2312") {
            return decode_hz_gb2312(bytes);
        }
        if matches!(
            normalized.as_str(),
            "gb18030" | "gbk" | "gb2312" | "gb_2312" | "gb_2312-80" | "x-gbk"
        ) {
            let (cow, _, _) = GB18030.decode(bytes);
            return cow.into_owned();
        }
        if matches!(normalized.as_str(), "big5" | "big5-hkscs" | "csbig5") {
            let (cow, _, _) = BIG5.decode(bytes);
            return cow.into_owned();
        }
        if let Some(enc) = Encoding::for_label(normalized.as_bytes()) {
            let (cow, _, _) = enc.decode(bytes);
            return cow.into_owned();
        }
    }

    if let Ok(utf8) = std::str::from_utf8(bytes) {
        if utf8.contains("~{") && utf8.contains("~}") {
            return decode_hz_gb2312(bytes);
        }
        return utf8.to_owned();
    }

    // Legacy Chinese bare-byte fallback: GB18030 is a strict superset of GBK
    // and GB2312; if GB18030 produces replacement characters, compare against
    // Big5 and choose the cleaner decode.
    let (gb_cow, _, gb_had_errors) = GB18030.decode(bytes);
    if !gb_had_errors {
        return gb_cow.into_owned();
    }
    let (big5_cow, _, big5_had_errors) = BIG5.decode(bytes);
    if !big5_had_errors {
        return big5_cow.into_owned();
    }
    gb_cow.into_owned()
}

/// Decode RFC 1843 `HZ-GB-2312` byte sequences into UTF-8.
///
/// Handles `~{` (shift into GB2312 2-byte high-bit-stripped mode), `~}`
/// (shift back to ASCII), `~~` (literal `~`), and `~\n` / `~\r\n` line
/// continuation.
pub fn decode_hz_gb2312(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_gb = false;
    let mut gb_buf: Vec<u8> = Vec::new();
    let mut i = 0_usize;

    while let Some(&b) = input.get(i) {
        if in_gb {
            if b == b'~' && input.get(i + 1) == Some(&b'}') {
                flush_hz_gb_buffer(&mut gb_buf, &mut out);
                in_gb = false;
                i += 2;
                continue;
            }
            if b == b'\r' || b == b'\n' {
                flush_hz_gb_buffer(&mut gb_buf, &mut out);
                in_gb = false;
                out.push(char::from(b));
                i += 1;
                continue;
            }
            if let Some(&b2) = input.get(i + 1)
                && (0x21..=0x7e).contains(&b)
                && (0x21..=0x7e).contains(&b2)
            {
                gb_buf.push(b | 0x80);
                gb_buf.push(b2 | 0x80);
                i += 2;
            } else {
                flush_hz_gb_buffer(&mut gb_buf, &mut out);
                out.push(char::from(b));
                i += 1;
            }
        } else {
            if b == b'~'
                && let Some(&next) = input.get(i + 1)
            {
                match next {
                    b'{' => {
                        in_gb = true;
                        i += 2;
                        continue;
                    }
                    b'~' => {
                        out.push('~');
                        i += 2;
                        continue;
                    }
                    b'\n' => {
                        i += 2;
                        continue;
                    }
                    b'\r' if input.get(i + 2) == Some(&b'\n') => {
                        i += 3;
                        continue;
                    }
                    _ => {}
                }
            }
            if b < 0x80 {
                out.push(char::from(b));
                i += 1;
            } else {
                // Collect raw high bytes and decode via GB18030.
                let start = i;
                while let Some(&cur) = input.get(i) {
                    if cur < 0x80 {
                        break;
                    }
                    i += 1;
                }
                if let Some(chunk) = input.get(start..i) {
                    let (cow, _, _) = GB18030.decode(chunk);
                    out.push_str(&cow);
                }
            }
        }
    }

    flush_hz_gb_buffer(&mut gb_buf, &mut out);
    out
}

fn flush_hz_gb_buffer(gb_buf: &mut Vec<u8>, out: &mut String) {
    if gb_buf.is_empty() {
        return;
    }
    let (cow, _, _) = GB18030.decode(gb_buf);
    out.push_str(&cow);
    gb_buf.clear();
}

/// Decode raw bytes when no explicit charset was declared, trying strict UTF-8
/// first before falling back to an optional provider legacy charset hint (such
/// as `GB18030` for Chinese mail providers).
pub fn decode_bytes_with_fallback(
    bytes: &[u8],
    fallback_charset: Option<&str>,
) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    if let Ok(utf8) = std::str::from_utf8(bytes) {
        if utf8.is_ascii() && utf8.contains("~{") && utf8.contains("~}") {
            return decode_hz_gb2312(bytes);
        }
        return utf8.to_owned();
    }
    decode_bytes_with_charset(bytes, fallback_charset)
}

/// Decode a raw header value containing RFC 2047 encoded-words (`=?...?=`),
/// bare legacy Chinese bytes (no RFC 2047 encoding), or mixed ASCII/UTF-8.
pub fn decode_header_value_tolerant(
    raw: &[u8],
    fallback_charset: Option<&str>,
) -> String {
    let unfolded = unfold_header_bytes(raw);
    if contains_rfc2047_word(&unfolded) {
        return decode_rfc2047_bytes(&unfolded, fallback_charset);
    }
    decode_bytes_with_fallback(&unfolded, fallback_charset)
        .trim()
        .to_owned()
}

/// Decode RFC 2231 `filename` / `name` attachment parameters into UTF-8.
///
/// Supports multi-line continuations (`filename*0*` / `filename*1*`), single
/// `filename*`, RFC 2047 encoded-words, and bare legacy-charset values.
pub fn decode_rfc2231_filename(
    raw_header_value: &[u8],
    fallback_charset: Option<&str>,
) -> Option<String> {
    let unfolded = unfold_header_bytes(raw_header_value);
    let segments = split_semicolon_params(&unfolded);

    let mut continuations: BTreeMap<usize, (bool, Vec<u8>)> = BTreeMap::new();
    let mut single_star: Option<Vec<u8>> = None;
    let mut plain_name: Option<Vec<u8>> = None;

    for seg in segments {
        let trimmed = trim_ascii_bytes(seg);
        let Some((key_raw, val_raw)) =
            trimmed.iter().position(|&b| b == b'=').and_then(|eq_pos| {
                Some((trimmed.get(..eq_pos)?, trimmed.get(eq_pos + 1..)?))
            })
        else {
            continue;
        };
        let key = String::from_utf8_lossy(trim_ascii_bytes(key_raw))
            .to_ascii_lowercase();
        let val = unquote_param_bytes(trim_ascii_bytes(val_raw));

        if key == "filename*" || key == "name*" {
            if single_star.is_none() || key == "filename*" {
                single_star = Some(val.to_vec());
            }
        } else if let Some(rest) = key
            .strip_prefix("filename*")
            .or_else(|| key.strip_prefix("name*"))
        {
            let (idx_str, is_encoded) = match rest.strip_suffix('*') {
                Some(prefix) => (prefix, true),
                None => (rest, false),
            };
            if let Ok(index) = idx_str.parse::<usize>() {
                continuations.insert(index, (is_encoded, val.to_vec()));
            }
        } else if key == "filename" || (key == "name" && plain_name.is_none()) {
            plain_name = Some(val.to_vec());
        }
    }

    if !continuations.is_empty() {
        let mut charset: Option<String> = None;
        let mut combined_bytes = Vec::new();
        let mut first = true;

        for (_idx, (is_encoded, raw_val)) in continuations {
            if first && is_encoded {
                first = false;
                if let Some((cs, payload)) =
                    split_rfc2231_charset_lang(&raw_val)
                {
                    if !cs.is_empty() {
                        charset = Some(cs);
                    }
                    combined_bytes
                        .extend_from_slice(&percent_decode_bytes(payload));
                } else {
                    combined_bytes
                        .extend_from_slice(&percent_decode_bytes(&raw_val));
                }
            } else {
                first = false;
                if is_encoded {
                    combined_bytes
                        .extend_from_slice(&percent_decode_bytes(&raw_val));
                } else {
                    combined_bytes.extend_from_slice(&raw_val);
                }
            }
        }

        let decoded_raw = match charset.as_deref() {
            Some(explicit) => {
                decode_bytes_with_charset(&combined_bytes, Some(explicit))
            }
            None => {
                decode_bytes_with_fallback(&combined_bytes, fallback_charset)
            }
        };
        let decoded = sanitize_filename(&decoded_raw);
        if !decoded.is_empty() {
            return Some(decoded);
        }
    }

    if let Some(raw_val) = single_star {
        let (charset, payload) = split_rfc2231_charset_lang(&raw_val)
            .map_or((None, raw_val.as_slice()), |(cs, p)| {
                (if cs.is_empty() { None } else { Some(cs) }, p)
            });
        let pct_decoded = percent_decode_bytes(payload);
        let decoded_raw = match charset.as_deref() {
            Some(explicit) => {
                decode_bytes_with_charset(&pct_decoded, Some(explicit))
            }
            None => decode_bytes_with_fallback(&pct_decoded, fallback_charset),
        };
        let decoded = sanitize_filename(&decoded_raw);
        if !decoded.is_empty() {
            return Some(decoded);
        }
    }

    if let Some(raw_val) = plain_name {
        let decoded = sanitize_filename(&decode_header_value_tolerant(
            &raw_val,
            fallback_charset,
        ));
        if !decoded.is_empty() {
            return Some(decoded);
        }
    }

    None
}

/// Parse a raw RFC 5322 message with full legacy Chinese charset (`GB18030` /
/// `GBK` / `Big5` / `HZ-GB-2312`), bare-byte header, and multi-line RFC 2231
/// attachment filename recovery.
pub fn parse_cn_tolerant_message(
    raw: &[u8],
    fallback_charset: Option<&str>,
) -> FetchedEnvelope {
    let mut env = parse_rfc5322_message(raw, fallback_charset);

    let (header_block, body_block) = split_header_and_body(raw);
    let headers = parse_raw_headers(header_block);

    // 1. Recover Subject if bare legacy bytes, HZ-GB-2312, or mojibake/empty.
    if let Some(raw_subject) = find_header(&headers, "subject")
        && (needs_header_recovery(raw_subject, &env.subject))
    {
        let recovered =
            decode_header_value_tolerant(raw_subject, fallback_charset);
        if !recovered.is_empty() {
            env.subject = recovered;
        }
    }

    // 2. Recover From display name & address if bare legacy bytes or HZ-GB-2312.
    if let Some(raw_from) = find_header(&headers, "from")
        && needs_header_recovery(
            raw_from,
            env.from_name.as_deref().unwrap_or(""),
        )
    {
        let decoded_from =
            decode_header_value_tolerant(raw_from, fallback_charset);
        let (name, email) = parse_decoded_from_header(&decoded_from);
        if name.is_some() {
            env.from_name = name;
        }
        if let Some(addr) = email {
            env.from_email = addr;
        }
    }

    // 3. Recover HZ-GB-2312 or legacy bare-byte single-part bodies when
    //    `mail-parser` could not decode them cleanly.
    let top_ct = find_header(&headers, "content-type")
        .map(|v| String::from_utf8_lossy(v).into_owned());
    let declared_charset = top_ct
        .as_deref()
        .and_then(extract_charset_from_content_type);
    let is_multipart = top_ct
        .as_deref()
        .is_some_and(|ct| ct.to_ascii_lowercase().contains("multipart/"));

    if !is_multipart {
        let is_hz = declared_charset.as_deref().is_some_and(|cs| {
            matches!(
                cs.to_ascii_lowercase().as_str(),
                "hz-gb-2312" | "hz" | "hz-gb2312"
            )
        });
        let cte = find_header(&headers, "content-transfer-encoding")
            .map(|v| String::from_utf8_lossy(v).trim().to_ascii_lowercase());
        if is_hz
            || env.body_text.contains('\u{FFFD}')
            || (env.body_text.trim().is_empty() && !body_block.is_empty())
        {
            let decoded_transfer = match cte.as_deref() {
                Some("base64") => decode_base64_lenient(body_block),
                Some("quoted-printable") => decode_quoted_printable(body_block),
                _ => body_block.to_vec(),
            };
            let recovered = match declared_charset.as_deref() {
                Some(explicit) => {
                    decode_bytes_with_charset(&decoded_transfer, Some(explicit))
                }
                None => decode_bytes_with_fallback(
                    &decoded_transfer,
                    fallback_charset,
                ),
            };
            if !recovered.trim().is_empty() {
                let is_html = top_ct.as_deref().is_some_and(|ct| {
                    ct.to_ascii_lowercase().contains("text/html")
                });
                let plain = if is_html {
                    if env.body_html.is_none() {
                        env.body_html = Some(recovered.clone());
                    }
                    tuulik_core::strip_html_to_plain_text(&recovered)
                } else {
                    recovered
                };
                env.snippet = make_snippet(&plain);
                env.body_text = plain;
            }
        }
    }

    // 4. Recover multi-line RFC 2231 / legacy-charset attachment filenames from
    //    MIME parts.
    let part_filenames = extract_all_part_filenames(raw, fallback_charset);
    if !part_filenames.is_empty() {
        for (idx, att) in env.attachments.iter_mut().enumerate() {
            if let Some(name) = part_filenames.get(idx)
                && !name.is_empty()
            {
                att.filename.clone_from(name);
            }
        }
    }

    env
}

fn needs_header_recovery(raw: &[u8], current: &str) -> bool {
    if raw.windows(2).any(|w| w == b"~{")
        || current.is_empty()
        || current.contains('\u{FFFD}')
        || current.contains("=?")
    {
        return true;
    }
    // Only recover bare non-ASCII header bytes when they are NOT valid UTF-8.
    raw.iter().any(|&b| b >= 0x80) && std::str::from_utf8(raw).is_err()
}

fn parse_decoded_from_header(
    decoded: &str,
) -> (Option<String>, Option<String>) {
    let trimmed = decoded.trim();
    if let (Some(lt), Some(gt)) = (trimmed.rfind('<'), trimmed.rfind('>'))
        && lt < gt
    {
        let name = trimmed[..lt].trim().trim_matches('"').trim();
        let email = trimmed[lt + 1..gt].trim();
        let name_opt = if name.is_empty() {
            None
        } else {
            Some(name.to_owned())
        };
        let email_opt = if email.contains('@') {
            Some(email.to_owned())
        } else {
            None
        };
        return (name_opt, email_opt);
    }
    if trimmed.contains('@') {
        (None, Some(trimmed.to_owned()))
    } else {
        (Some(trimmed.to_owned()), None)
    }
}

fn extract_all_part_filenames(
    raw: &[u8],
    fallback_charset: Option<&str>,
) -> Vec<String> {
    let mut names = Vec::new();
    let (top_headers, body) = split_header_and_body(raw);
    let parsed_top = parse_raw_headers(top_headers);

    if let Some(cd) = find_header(&parsed_top, "content-disposition")
        && let Some(name) = decode_rfc2231_filename(cd, fallback_charset)
    {
        names.push(name);
    }

    if let Some(ct) = find_header(&parsed_top, "content-type")
        && let Some(boundary) = extract_boundary_from_content_type(ct)
    {
        let marker = format!("--{boundary}");
        let marker_bytes = marker.as_bytes();
        let mut cursor = 0_usize;
        while let Some(tail) = body.get(cursor..)
            && let Some(pos) = find_subslice(tail, marker_bytes)
        {
            let after_marker = cursor + pos + marker_bytes.len();
            if body.get(after_marker..after_marker + 2) == Some(b"--") {
                break;
            }
            let part_start = skip_crlf(body, after_marker);
            let next_pos = body
                .get(part_start..)
                .and_then(|rest| find_subslice(rest, marker_bytes))
                .map_or(body.len(), |rel| part_start + rel);
            let Some(part) = body.get(part_start..next_pos) else {
                break;
            };
            let (part_hdr, _) = split_header_and_body(part);
            let part_headers = parse_raw_headers(part_hdr);
            let found = find_header(&part_headers, "content-disposition")
                .and_then(|v| decode_rfc2231_filename(v, fallback_charset))
                .or_else(|| {
                    find_header(&part_headers, "content-type").and_then(|v| {
                        decode_rfc2231_filename(v, fallback_charset)
                    })
                });
            if let Some(name) = found {
                names.push(name);
            }
            cursor = next_pos;
        }
    }

    names
}

fn extract_boundary_from_content_type(ct_raw: &[u8]) -> Option<String> {
    let unfolded = unfold_header_bytes(ct_raw);
    let text = String::from_utf8_lossy(&unfolded);
    for seg in text.split(';') {
        if let Some((k, v)) = seg.split_once('=')
            && k.trim().eq_ignore_ascii_case("boundary")
        {
            let cleaned = v.trim().trim_matches('"').trim();
            if !cleaned.is_empty() {
                return Some(cleaned.to_owned());
            }
        }
    }
    None
}

fn extract_charset_from_content_type(ct: &str) -> Option<String> {
    for seg in ct.split(';') {
        if let Some((k, v)) = seg.split_once('=')
            && k.trim().eq_ignore_ascii_case("charset")
        {
            let cleaned = v.trim().trim_matches('"').trim();
            if !cleaned.is_empty() {
                return Some(cleaned.to_owned());
            }
        }
    }
    None
}

fn split_header_and_body(raw: &[u8]) -> (&[u8], &[u8]) {
    if let Some(pos) = find_subslice(raw, b"\r\n\r\n")
        && let (Some(hdr), Some(body)) = (raw.get(..pos), raw.get(pos + 4..))
    {
        (hdr, body)
    } else if let Some(pos) = find_subslice(raw, b"\n\n")
        && let (Some(hdr), Some(body)) = (raw.get(..pos), raw.get(pos + 2..))
    {
        (hdr, body)
    } else {
        (raw, b"")
    }
}

fn parse_raw_headers(header_block: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut headers: Vec<(String, Vec<u8>)> = Vec::new();
    for line in header_block.split(|&b| b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() {
            continue;
        }
        if matches!(line.first(), Some(b' ' | b'\t')) {
            if let Some((_, val)) = headers.last_mut() {
                val.push(b' ');
                val.extend_from_slice(trim_ascii_bytes(line));
            }
            continue;
        }
        if let Some(colon) = line.iter().position(|&b| b == b':')
            && let (Some(name_bytes), Some(val_bytes)) =
                (line.get(..colon), line.get(colon + 1..))
        {
            let name = String::from_utf8_lossy(name_bytes)
                .trim()
                .to_ascii_lowercase();
            let val = trim_ascii_bytes(val_bytes).to_vec();
            headers.push((name, val));
        }
    }
    headers
}

fn find_header<'a>(
    headers: &'a [(String, Vec<u8>)],
    name: &str,
) -> Option<&'a [u8]> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_slice())
}

fn unfold_header_bytes(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0_usize;
    while let Some(&b) = raw.get(i) {
        if b == b'\r' && raw.get(i + 1) == Some(&b'\n') {
            i += 2;
            while raw.get(i).is_some_and(|ch| matches!(ch, b' ' | b'\t')) {
                i += 1;
            }
            out.push(b' ');
        } else if b == b'\n' {
            i += 1;
            while raw.get(i).is_some_and(|ch| matches!(ch, b' ' | b'\t')) {
                i += 1;
            }
            out.push(b' ');
        } else {
            out.push(b);
            i += 1;
        }
    }
    out
}

fn contains_rfc2047_word(input: &[u8]) -> bool {
    find_subslice(input, b"=?").is_some()
        && find_subslice(input, b"?=").is_some()
}

fn decode_rfc2047_bytes(
    input: &[u8],
    fallback_charset: Option<&str>,
) -> String {
    let mut out = String::new();
    let mut cursor = 0_usize;
    let mut last_was_encoded = false;

    while let Some(rest) = input.get(cursor..) {
        if rest.is_empty() {
            break;
        }
        let Some(rel_start) = find_subslice(rest, b"=?") else {
            out.push_str(&decode_bytes_with_fallback(rest, fallback_charset));
            break;
        };
        let start = cursor + rel_start;
        let between = rest.get(..rel_start).unwrap_or(b"");
        let skip_inter_word_ws =
            last_was_encoded && between.iter().all(u8::is_ascii_whitespace);
        if !between.is_empty() && !skip_inter_word_ws {
            out.push_str(&decode_bytes_with_fallback(
                between,
                fallback_charset,
            ));
        }

        if let Some(word_slice) = input.get(start..)
            && let Some((decoded_word, next_pos)) =
                parse_single_rfc2047_word(word_slice)
        {
            out.push_str(&decoded_word);
            cursor = start + next_pos;
            last_was_encoded = true;
        } else {
            out.push_str("=?");
            cursor = start + 2;
            last_was_encoded = false;
        }
    }

    out.trim().to_owned()
}

fn parse_single_rfc2047_word(slice: &[u8]) -> Option<(String, usize)> {
    let rest = slice.strip_prefix(b"=?")?;
    let q1 = rest.iter().position(|&b| b == b'?')?;
    let charset = std::str::from_utf8(rest.get(..q1)?).ok()?;
    let after_q1 = rest.get(q1 + 1..)?;
    let q2 = after_q1.iter().position(|&b| b == b'?')?;
    let encoding = std::str::from_utf8(after_q1.get(..q2)?).ok()?;
    let after_q2 = after_q1.get(q2 + 1..)?;
    let end = find_subslice(after_q2, b"?=")?;
    let payload = after_q2.get(..end)?;

    let decoded_bytes = if encoding.eq_ignore_ascii_case("B") {
        decode_base64_lenient(payload)
    } else if encoding.eq_ignore_ascii_case("Q") {
        decode_rfc2047_q(payload)
    } else {
        return None;
    };

    let text = decode_bytes_with_charset(&decoded_bytes, Some(charset));
    let total_consumed = 2 + q1 + 1 + q2 + 1 + end + 2;
    Some((text, total_consumed))
}

fn decode_rfc2047_q(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0_usize;
    while let Some(&b) = input.get(i) {
        match b {
            b'_' => {
                out.push(b' ');
                i += 1;
            }
            b'=' => {
                if let (Some(&b1), Some(&b2)) =
                    (input.get(i + 1), input.get(i + 2))
                    && let (Some(hi), Some(lo)) =
                        (hex_nibble(b1), hex_nibble(b2))
                {
                    out.push((hi << 4) | lo);
                    i += 3;
                } else {
                    out.push(b'=');
                    i += 1;
                }
            }
            other => {
                out.push(other);
                i += 1;
            }
        }
    }
    out
}

fn decode_quoted_printable(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0_usize;
    while let Some(&b) = input.get(i) {
        if b == b'=' {
            if input.get(i + 1) == Some(&b'\r')
                && input.get(i + 2) == Some(&b'\n')
            {
                i += 3;
                continue;
            }
            if input.get(i + 1) == Some(&b'\n') {
                i += 2;
                continue;
            }
            if let (Some(&b1), Some(&b2)) = (input.get(i + 1), input.get(i + 2))
                && let (Some(hi), Some(lo)) = (hex_nibble(b1), hex_nibble(b2))
            {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(b);
        i += 1;
    }
    out
}

fn decode_base64_lenient(input: &[u8]) -> Vec<u8> {
    let cleaned: Vec<u8> = input
        .iter()
        .copied()
        .filter(|b| !b.is_ascii_whitespace())
        .collect();
    STANDARD.decode(&cleaned).unwrap_or(cleaned)
}

fn split_semicolon_params(input: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut start = 0_usize;
    let mut in_quotes = false;
    let mut escaped = false;
    for (idx, &b) in input.iter().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        if in_quotes && b == b'\\' {
            escaped = true;
            continue;
        }
        if b == b'"' {
            in_quotes = !in_quotes;
        } else if b == b';' && !in_quotes {
            if let Some(seg) = input.get(start..idx) {
                out.push(seg);
            }
            start = idx + 1;
        }
    }
    if let Some(tail) = input.get(start..) {
        out.push(tail);
    }
    out
}

fn split_rfc2231_charset_lang(raw: &[u8]) -> Option<(String, &[u8])> {
    let first = raw.iter().position(|&b| b == b'\'')?;
    let rest = raw.get(first + 1..)?;
    let second = rest.iter().position(|&b| b == b'\'')?;
    let charset = String::from_utf8_lossy(raw.get(..first)?).trim().to_owned();
    Some((charset, rest.get(second + 1..)?))
}

fn percent_decode_bytes(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len());
    let mut i = 0_usize;
    while let Some(&b) = input.get(i) {
        if b == b'%'
            && let (Some(&b1), Some(&b2)) = (input.get(i + 1), input.get(i + 2))
            && let (Some(hi), Some(lo)) = (hex_nibble(b1), hex_nibble(b2))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(b);
        i += 1;
    }
    out
}

const fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

const fn trim_ascii_bytes(s: &[u8]) -> &[u8] {
    s.trim_ascii()
}

fn unquote_param_bytes(s: &[u8]) -> &[u8] {
    s.strip_prefix(b"\"")
        .and_then(|rest| rest.strip_suffix(b"\""))
        .unwrap_or(s)
}

fn sanitize_filename(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for ch in name.chars() {
        if !ch.is_control() && !matches!(ch, '\0' | '/' | '\\') {
            out.push(ch);
        }
    }
    out.trim().to_owned()
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn skip_crlf(buf: &[u8], mut idx: usize) -> usize {
    if buf.get(idx) == Some(&b'\r') {
        idx += 1;
    }
    if buf.get(idx) == Some(&b'\n') {
        idx += 1;
    }
    idx
}

/// Extract a single attachment's `(filename, mime_type, raw_bytes)` from a raw
/// RFC 5322 message by `att-<1-based-index>` ID or fallback `filename_hint`.
pub fn extract_attachment_from_rfc5322(
    raw_bytes: &[u8],
    attachment_id: &str,
    filename_hint: Option<&str>,
) -> Result<(String, String, Vec<u8>), crate::error::MailError> {
    let msg = mail_parser::MessageParser::default()
        .parse(raw_bytes)
        .ok_or_else(|| {
            crate::error::MailError::Encoding(
                "failed parsing RFC 5322 message for attachment extraction"
                    .to_owned(),
            )
        })?;
    let recovered_names = extract_all_part_filenames(raw_bytes, None);

    let candidates: Vec<(String, String, Vec<u8>)> = msg
        .attachments()
        .enumerate()
        .map(|(idx, part)| {
            let mut filename = part.attachment_name().map_or_else(
                || format!("attachment-{}", idx + 1),
                str::to_owned,
            );
            if let Some(recovered) = recovered_names.get(idx)
                && !recovered.is_empty()
            {
                filename.clone_from(recovered);
            }
            let mime_type = part.content_type().map_or_else(
                || "application/octet-stream".to_owned(),
                |ct| match ct.subtype() {
                    Some(sub) => format!("{}/{sub}", ct.ctype()),
                    None => ct.ctype().to_owned(),
                },
            );
            (filename, mime_type, part.contents().to_vec())
        })
        .collect();

    if let Some(idx) = attachment_id
        .trim()
        .strip_prefix("att-")
        .and_then(|s| s.parse::<usize>().ok())
        .and_then(|n| n.checked_sub(1))
        && let Some(found) = candidates.get(idx)
    {
        return Ok(found.clone());
    }

    if let Some(hint) = filename_hint.map(str::trim).filter(|s| !s.is_empty())
        && let Some(found) =
            candidates.into_iter().find(|(name, _, _)| name == hint)
    {
        return Ok(found);
    }

    Err(crate::error::MailError::Encoding(format!(
        "attachment `{attachment_id}` not found in RFC 5322 message"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn html_only_email_strips_style_head_and_single_part_gbk_html_strips_tags()
    {
        let html_only = b"From: promo@shop.example\r\nSubject: Weekend Deal\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<html><head><style>body{margin:0;font-family:Arial;}</style></head><body><p>50% off today only</p></body></html>";
        let env = parse_cn_tolerant_message(html_only, None);
        assert_eq!(env.body_text.trim(), "50% off today only");
        assert!(!env.body_text.contains("font-family"));

        // Single-part GBK HTML where `mail-parser` leaves U+FFFD or bare bytes
        // recovered by fallback charset must still strip HTML & `<style>`.
        let gbk_html = b"From: bill@cn.example\r\nSubject: Bill\r\nContent-Type: text/html; charset=gbk\r\n\r\n<html><head><style>.a{color:red;}</style></head><body><p>\xB6\xD4\xD5\xCB\xB5\xA5\xD2\xD1\xC9\xFA\xB3\xC9</p></body></html>";
        let env_gbk = parse_cn_tolerant_message(gbk_html, Some("gbk"));
        assert!(
            env_gbk.body_text.contains("对账单已生成"),
            "got body_text: {}",
            env_gbk.body_text
        );
        assert!(!env_gbk.body_text.contains("<style>"));
        assert!(!env_gbk.body_text.contains("color:red"));
    }
}
