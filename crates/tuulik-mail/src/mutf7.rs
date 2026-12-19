//! RFC 3501 §5.1.3 Modified UTF-7 codec and Chinese/English IMAP folder role
//! normalization.
//!
//! Used by QQ Mail, Tencent Exmail, `NetEase`, Alimail, Sina, Sohu, and 139
//! Mail to represent localized mailbox names on the IMAP wire.

use crate::error::MailError;
use crate::provider::{CanonicalFolderRole, map_generic_folder_role};

const MODIFIED_B64_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+,";

/// Encode a UTF-8 mailbox name into RFC 3501 §5.1.3 Modified UTF-7.
///
/// Printable ASCII characters (`0x20..=0x7E`) except `&` pass through
/// verbatim; `&` encodes as `&-`; all other Unicode scalar values are encoded
/// as UTF-16BE Modified Base64 (using `,` instead of `/`, with no `=` padding)
/// bracketed by `&` and `-`.
pub fn encode_mutf7(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut non_ascii_buf: Vec<u16> = Vec::new();

    for ch in input.chars() {
        let cp = u32::from(ch);
        if (0x20..=0x7e).contains(&cp) {
            flush_utf16_segment(&mut non_ascii_buf, &mut out);
            if ch == '&' {
                out.push_str("&-");
            } else {
                out.push(ch);
            }
        } else {
            let mut units = [0_u16; 2];
            let encoded = ch.encode_utf16(&mut units);
            non_ascii_buf.extend_from_slice(encoded);
        }
    }
    flush_utf16_segment(&mut non_ascii_buf, &mut out);
    out
}

/// Decode an RFC 3501 §5.1.3 Modified UTF-7 mailbox name into UTF-8.
///
/// Rejects unterminated shift sequences, illegal Modified Base64 characters
/// (such as `/` or `=`), non-zero trailing padding bits, truncated UTF-16BE
/// units, and unpaired UTF-16 surrogates.
pub fn decode_mutf7(input: &str) -> Result<String, MailError> {
    let bytes = input.as_bytes();
    let mut out = String::with_capacity(input.len());
    let mut i = 0_usize;

    while let Some(&b) = bytes.get(i) {
        if b != b'&' {
            if !(0x20..=0x7e).contains(&b) {
                return Err(MailError::Encoding(format!(
                    "non-printable byte 0x{b:02x} outside Modified UTF-7 shift"
                )));
            }
            out.push(char::from(b));
            i += 1;
            continue;
        }

        // Shift start `&`.
        i += 1;
        let Some(&next) = bytes.get(i) else {
            return Err(MailError::Encoding(
                "unterminated Modified UTF-7 shift sequence".to_owned(),
            ));
        };
        if next == b'-' {
            out.push('&');
            i += 1;
            continue;
        }

        let start = i;
        while let Some(&cur) = bytes.get(i) {
            if cur == b'-' {
                break;
            }
            i += 1;
        }
        if i >= bytes.len() {
            return Err(MailError::Encoding(
                "unterminated Modified UTF-7 shift sequence (missing `-`)"
                    .to_owned(),
            ));
        }

        let Some(b64_slice) = bytes.get(start..i) else {
            return Err(MailError::Encoding(
                "unterminated Modified UTF-7 shift sequence".to_owned(),
            ));
        };
        i += 1; // consume closing `-`

        let raw_utf16be = decode_modified_base64(b64_slice)?;
        if raw_utf16be.is_empty() || raw_utf16be.len() % 2 != 0 {
            return Err(MailError::Encoding(
                "Modified UTF-7 payload is not aligned to UTF-16 code units"
                    .to_owned(),
            ));
        }

        let mut units = Vec::with_capacity(raw_utf16be.len() / 2);
        for chunk in raw_utf16be.chunks_exact(2) {
            if let &[hi, lo] = chunk {
                units.push(u16::from_be_bytes([hi, lo]));
            }
        }

        for decoded in char::decode_utf16(units) {
            let ch = decoded.map_err(|_| {
                MailError::Encoding(
                    "unpaired UTF-16 surrogate in Modified UTF-7".to_owned(),
                )
            })?;
            out.push(ch);
        }
    }

    Ok(out)
}

/// Decode Modified UTF-7, falling back to the original string if the server
/// sent already-decoded UTF-8 or a non-conforming folder name.
pub fn decode_mutf7_lossy(input: &str) -> String {
    decode_mutf7(input).unwrap_or_else(|_| input.to_owned())
}

/// Decode a raw IMAP folder name (Modified UTF-7 or UTF-8) and normalize it
/// into a [`CanonicalFolderRole`] covering Chinese and English system mailbox
/// names.
pub fn normalize_cn_folder_role(folder_name: &str) -> CanonicalFolderRole {
    let decoded = decode_mutf7_lossy(folder_name);
    let trimmed = decoded.trim();
    match trimmed {
        "INBOX" | "inbox" | "收件箱" => CanonicalFolderRole::Inbox,
        "已发送" | "已发送邮件" | "Sent" | "Sent Messages" | "Sent Items"
        | "发件箱" => CanonicalFolderRole::Sent,
        "草稿箱" | "草稿" | "Drafts" => CanonicalFolderRole::Drafts,
        "已删除" | "已删除邮件" | "垃圾箱" | "回收站" | "Trash"
        | "Deleted Messages" | "Deleted Items" | "废纸篓" => {
            CanonicalFolderRole::Trash
        }
        "垃圾邮件" | "垃圾信箱" | "广告邮件" | "Junk" | "Spam" => {
            CanonicalFolderRole::Spam
        }
        "归档" | "所有邮件" | "Archive" => CanonicalFolderRole::Archive,
        _ => map_generic_folder_role(trimmed),
    }
}

fn flush_utf16_segment(units: &mut Vec<u16>, out: &mut String) {
    if units.is_empty() {
        return;
    }
    let mut bytes = Vec::with_capacity(units.len() * 2);
    for &unit in units.iter() {
        bytes.extend_from_slice(&unit.to_be_bytes());
    }
    units.clear();

    out.push('&');
    encode_modified_base64(&bytes, out);
    out.push('-');
}

fn encode_modified_base64(input: &[u8], out: &mut String) {
    let mut i = 0_usize;
    while let Some(&b0) = input.get(i) {
        let b1 = input.get(i + 1).copied();
        let b2 = input.get(i + 2).copied();

        let c0 = usize::from(b0 >> 2);
        let c1 = usize::from(((b0 & 0x03) << 4) | (b1.unwrap_or(0) >> 4));
        if let Some(&ch0) = MODIFIED_B64_ALPHABET.get(c0) {
            out.push(char::from(ch0));
        }
        if let Some(&ch1) = MODIFIED_B64_ALPHABET.get(c1) {
            out.push(char::from(ch1));
        }

        if let Some(v1) = b1 {
            let c2 = usize::from(((v1 & 0x0f) << 2) | (b2.unwrap_or(0) >> 6));
            if let Some(&ch2) = MODIFIED_B64_ALPHABET.get(c2) {
                out.push(char::from(ch2));
            }
            if let Some(v2) = b2 {
                let c3 = usize::from(v2 & 0x3f);
                if let Some(&ch3) = MODIFIED_B64_ALPHABET.get(c3) {
                    out.push(char::from(ch3));
                }
            }
        }
        i += 3;
    }
}

fn decode_modified_base64(input: &[u8]) -> Result<Vec<u8>, MailError> {
    if input.is_empty() || input.len() % 4 == 1 {
        return Err(MailError::Encoding(
            "invalid Modified Base64 length in Modified UTF-7".to_owned(),
        ));
    }

    let mut out = Vec::with_capacity((input.len() * 3) / 4);
    let mut chunks = input.chunks_exact(4);
    for chunk in &mut chunks {
        let &[b0, b1, b2, b3] = chunk else {
            return Err(MailError::Encoding(
                "invalid Modified Base64 chunk".to_owned(),
            ));
        };
        let s0 = decode_b64_sextet(b0)?;
        let s1 = decode_b64_sextet(b1)?;
        let s2 = decode_b64_sextet(b2)?;
        let s3 = decode_b64_sextet(b3)?;

        out.push((s0 << 2) | (s1 >> 4));
        out.push((s1 << 4) | (s2 >> 2));
        out.push((s2 << 6) | s3);
    }

    let rem = chunks.remainder();
    match rem {
        [] => {}
        &[b0, b1] => {
            let s0 = decode_b64_sextet(b0)?;
            let s1 = decode_b64_sextet(b1)?;
            if (s1 & 0x0f) != 0 {
                return Err(MailError::Encoding(
                    "non-zero trailing padding bits in Modified UTF-7"
                        .to_owned(),
                ));
            }
            out.push((s0 << 2) | (s1 >> 4));
        }
        &[b0, b1, b2] => {
            let s0 = decode_b64_sextet(b0)?;
            let s1 = decode_b64_sextet(b1)?;
            let s2 = decode_b64_sextet(b2)?;
            if (s2 & 0x03) != 0 {
                return Err(MailError::Encoding(
                    "non-zero trailing padding bits in Modified UTF-7"
                        .to_owned(),
                ));
            }
            out.push((s0 << 2) | (s1 >> 4));
            out.push((s1 << 4) | (s2 >> 2));
        }
        _ => {
            return Err(MailError::Encoding(
                "invalid Modified Base64 remainder".to_owned(),
            ));
        }
    }

    Ok(out)
}

fn decode_b64_sextet(b: u8) -> Result<u8, MailError> {
    match b {
        b'A'..=b'Z' => Ok(b - b'A'),
        b'a'..=b'z' => Ok(b - b'a' + 26),
        b'0'..=b'9' => Ok(b - b'0' + 52),
        b'+' => Ok(62),
        b',' => Ok(63),
        _ => Err(MailError::Encoding(format!(
            "illegal Modified Base64 byte 0x{b:02x} in Modified UTF-7"
        ))),
    }
}
