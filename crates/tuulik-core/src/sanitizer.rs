//! Zero-trust Rust HTML email sanitizer (`tuulik-core::sanitizer`).
//!
//! 100% cross-platform pure Rust (ADR-001):
//! 1. Runs `ammonia` with a strict email HTML whitelist that eliminates
//!    `<script>`, `<iframe>`, `<object>`, `<embed>`, `<form>`, `<input>`,
//!    `<button>`, `<svg>`, `<math>`, `<style>`, `<meta>`, `<link>`, `<base>`,
//!    all `on*` event attributes, and `javascript:` / `vbscript:` URLs.
//! 2. Walks the canonicalized HTML output with a quote-aware tag processor to:
//!    - strip remote `url(...)` / `expression(...)` / `@import` in inline
//!      `style` attributes,
//!    - detect and completely strip 1×1 / zero-size / hidden tracking-pixel
//!      `<img>` elements,
//!    - count legitimate remote (`http://` / `https://`) images accurately,
//!    - block remote image loading by default (`allow_remote_images = false`)
//!      by removing `src`/`srcset` and rewriting to `data-tuulik-src="<url>"`,
//!    - allow only safe `https://`, `cid:`, and raster `data:image/*` (never
//!      `data:image/svg+xml`) when `allow_remote_images = true`.

use std::collections::{HashMap, HashSet};

use ammonia::Builder;

/// Output of sanitizing an HTML email body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SanitizedHtmlResult {
    pub html: String,
    pub has_remote_images: bool,
    pub remote_image_count: usize,
    pub stripped_tracking_pixels: usize,
}

/// Sanitize untrusted email HTML into safe HTML fragment according to
/// `allow_remote_images`.
///
/// Works identically on raw HTML (`<img src="...">`) and previously sanitized
/// HTML (`<img data-tuulik-src="...">`) so toggling remote images on/off
/// always passes through the full zero-trust pipeline.
pub fn sanitize_email_html(
    raw_html: &str,
    allow_remote_images: bool,
) -> SanitizedHtmlResult {
    let ammonia_cleaned = run_ammonia_whitelist(raw_html);
    postprocess_sanitized_html(&ammonia_cleaned, allow_remote_images)
}

/// Render an untrusted HTML email body into a complete standalone sandboxed
/// HTML5 document suitable for serving over `tuulik-mail://`.
pub fn render_sandboxed_email_document(
    raw_html: &str,
    allow_remote_images: bool,
) -> SanitizedHtmlResult {
    let mut result = sanitize_email_html(raw_html, allow_remote_images);
    result.html = wrap_email_document(&result.html);
    result
}

/// Render a plain-text email body safely as an HTML fragment with full HTML
/// entity escaping.
pub fn render_plaintext_as_html_fragment(
    body_text: &str,
) -> SanitizedHtmlResult {
    let escaped = escape_html_text(body_text);
    let body = format!(
        "<pre style=\"white-space:pre-wrap;word-break:break-word;font-family:inherit;margin:0\">{escaped}</pre>"
    );
    SanitizedHtmlResult {
        html: body,
        has_remote_images: false,
        remote_image_count: 0,
        stripped_tracking_pixels: 0,
    }
}

/// Render a plain-text email body safely as an HTML5 document with full HTML
/// entity escaping.
pub fn render_plaintext_as_email_document(
    body_text: &str,
) -> SanitizedHtmlResult {
    let mut result = render_plaintext_as_html_fragment(body_text);
    result.html = wrap_email_document(&result.html);
    result
}

fn wrap_email_document(sanitized_body_fragment: &str) -> String {
    format!(
        "<!DOCTYPE html>\
<html lang=\"en\">\
<head>\
<meta charset=\"utf-8\">\
<meta name=\"referrer\" content=\"no-referrer\">\
<style>\
:root{{color-scheme:light dark;}}\
body{{margin:0;padding:16px;font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,sans-serif;font-size:14px;line-height:1.6;word-break:break-word;}}\
img{{max-width:100%;height:auto;}}\
blockquote{{border-left:3px solid #cbd5e1;margin:8px 0;padding-left:12px;}}\
pre,code{{font-family:ui-monospace,SFMono-Regular,Menlo,monospace;}}\
</style>\
</head>\
<body>{sanitized_body_fragment}</body>\
</html>"
    )
}

fn run_ammonia_whitelist(raw_html: &str) -> String {
    let allowed_tags: HashSet<&str> = [
        "a",
        "abbr",
        "b",
        "blockquote",
        "br",
        "caption",
        "code",
        "col",
        "colgroup",
        "dd",
        "del",
        "details",
        "div",
        "dl",
        "dt",
        "em",
        "figcaption",
        "figure",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "hr",
        "i",
        "img",
        "ins",
        "kbd",
        "li",
        "mark",
        "ol",
        "p",
        "pre",
        "q",
        "s",
        "samp",
        "small",
        "span",
        "strong",
        "sub",
        "summary",
        "sup",
        "table",
        "tbody",
        "td",
        "tfoot",
        "th",
        "thead",
        "tr",
        "u",
        "ul",
    ]
    .into_iter()
    .collect();

    let clean_content_tags: HashSet<&str> = [
        "script", "style", "svg", "math", "iframe", "object", "embed", "form",
        "noscript", "template", "applet", "textarea", "select", "button",
    ]
    .into_iter()
    .collect();

    let generic_attrs: HashSet<&str> =
        ["style", "title", "dir", "lang"].into_iter().collect();

    let mut tag_attrs: HashMap<&str, HashSet<&str>> = HashMap::new();
    tag_attrs.insert("a", ["href", "title", "target"].into_iter().collect());
    tag_attrs.insert(
        "img",
        [
            "src",
            "data-tuulik-src",
            "alt",
            "title",
            "width",
            "height",
            "style",
        ]
        .into_iter()
        .collect(),
    );
    tag_attrs.insert(
        "table",
        [
            "border",
            "cellpadding",
            "cellspacing",
            "width",
            "align",
            "style",
        ]
        .into_iter()
        .collect(),
    );
    tag_attrs.insert(
        "td",
        [
            "colspan", "rowspan", "width", "height", "align", "valign", "style",
        ]
        .into_iter()
        .collect(),
    );
    tag_attrs.insert(
        "th",
        [
            "colspan", "rowspan", "width", "height", "align", "valign", "style",
        ]
        .into_iter()
        .collect(),
    );

    let url_schemes: HashSet<&str> = ["http", "https", "mailto", "cid", "data"]
        .into_iter()
        .collect();

    Builder::empty()
        .tags(allowed_tags)
        .clean_content_tags(clean_content_tags)
        .generic_attributes(generic_attrs)
        .tag_attributes(tag_attrs)
        .url_schemes(url_schemes)
        .link_rel(Some("noopener noreferrer"))
        .strip_comments(true)
        .clean(raw_html)
        .to_string()
}

fn postprocess_sanitized_html(
    html: &str,
    allow_remote_images: bool,
) -> SanitizedHtmlResult {
    let mut out = String::with_capacity(html.len());
    let mut remote_image_count = 0_usize;
    let mut stripped_tracking_pixels = 0_usize;

    let bytes = html.as_bytes();
    let mut i = 0_usize;
    while i < bytes.len() {
        let Some(rel_lt) = html[i..].find('<') else {
            out.push_str(&html[i..]);
            break;
        };
        let lt = i + rel_lt;
        out.push_str(&html[i..lt]);

        let Some(gt) = find_tag_end(html, lt) else {
            out.push_str(&html[lt..]);
            break;
        };

        let raw_tag = &html[lt..=gt];
        if raw_tag.starts_with("</") || raw_tag.starts_with("<!") {
            out.push_str(raw_tag);
            i = gt + 1;
            continue;
        }

        let Some(ParsedStartTag {
            name: tag_name,
            attrs,
            self_closing,
        }) = parse_start_tag(raw_tag)
        else {
            out.push_str(raw_tag);
            i = gt + 1;
            continue;
        };

        if tag_name.eq_ignore_ascii_case("img") {
            match process_img_tag(&attrs, allow_remote_images) {
                ImgAction::StripTrackingPixel => {
                    stripped_tracking_pixels += 1;
                }
                ImgAction::Emit {
                    attrs: cleaned_attrs,
                    counted_remote,
                } => {
                    if counted_remote {
                        remote_image_count += 1;
                    }
                    write_tag(&mut out, "img", &cleaned_attrs, false);
                }
            }
        } else {
            let cleaned_attrs = sanitize_non_img_attrs(&tag_name, &attrs);
            write_tag(&mut out, &tag_name, &cleaned_attrs, self_closing);
        }

        i = gt + 1;
    }

    SanitizedHtmlResult {
        html: out,
        has_remote_images: remote_image_count > 0,
        remote_image_count,
        stripped_tracking_pixels,
    }
}

enum ImgAction {
    StripTrackingPixel,
    Emit {
        attrs: Vec<(String, String)>,
        counted_remote: bool,
    },
}

fn process_img_tag(
    attrs: &[(String, String)],
    allow_remote_images: bool,
) -> ImgAction {
    let src_val = find_attr(attrs, "src")
        .or_else(|| find_attr(attrs, "data-tuulik-src"))
        .map(str::trim);
    let width_attr = find_attr(attrs, "width");
    let height_attr = find_attr(attrs, "height");
    let style_attr = find_attr(attrs, "style");

    let is_remote = src_val.is_some_and(is_http_or_https_url);
    if is_remote && is_tracking_pixel(width_attr, height_attr, style_attr) {
        return ImgAction::StripTrackingPixel;
    }

    let mut out_attrs: Vec<(String, String)> = Vec::new();
    for (k, v) in attrs {
        let lower = k.to_ascii_lowercase();
        if matches!(lower.as_str(), "src" | "srcset" | "data-tuulik-src") {
            continue;
        }
        if lower == "style" {
            let safe_style = sanitize_inline_style(v);
            if !safe_style.is_empty() {
                out_attrs.push(("style".to_owned(), safe_style));
            }
        } else {
            out_attrs.push((lower, v.clone()));
        }
    }

    let mut counted_remote = false;
    if let Some(url) = src_val {
        if is_https_url(url) {
            counted_remote = true;
            if allow_remote_images {
                out_attrs.push(("src".to_owned(), url.to_owned()));
            } else {
                out_attrs.push(("data-tuulik-src".to_owned(), url.to_owned()));
            }
        } else if is_http_url(url) {
            counted_remote = true;
            // Even when `allow_remote_images = true`, only `https:` is
            // permitted by CSP `img-src https: data: cid:`; keep `http:`
            // safely quarantined in `data-tuulik-src`.
            out_attrs.push(("data-tuulik-src".to_owned(), url.to_owned()));
        } else if is_safe_inline_img_url(url) {
            out_attrs.push(("src".to_owned(), url.to_owned()));
        }
    }

    ImgAction::Emit {
        attrs: out_attrs,
        counted_remote,
    }
}

fn sanitize_non_img_attrs(
    tag_name: &str,
    attrs: &[(String, String)],
) -> Vec<(String, String)> {
    let mut out = Vec::with_capacity(attrs.len());
    let is_anchor = tag_name.eq_ignore_ascii_case("a");
    let mut has_rel = false;

    for (k, v) in attrs {
        let lower = k.to_ascii_lowercase();
        if lower.starts_with("on") {
            continue;
        }
        if lower == "style" {
            let safe_style = sanitize_inline_style(v);
            if !safe_style.is_empty() {
                out.push(("style".to_owned(), safe_style));
            }
            continue;
        }
        if is_anchor && lower == "href" {
            if is_safe_link_href(v.trim()) {
                out.push(("href".to_owned(), v.trim().to_owned()));
            }
            continue;
        }
        if is_anchor && lower == "rel" {
            has_rel = true;
            out.push(("rel".to_owned(), "noopener noreferrer".to_owned()));
            continue;
        }
        out.push((lower, v.clone()));
    }

    if is_anchor && !has_rel {
        out.push(("rel".to_owned(), "noopener noreferrer".to_owned()));
    }
    out
}

fn is_tracking_pixel(
    width_attr: Option<&str>,
    height_attr: Option<&str>,
    style_attr: Option<&str>,
) -> bool {
    let w_attr = width_attr.and_then(parse_css_dimension_px);
    let h_attr = height_attr.and_then(parse_css_dimension_px);

    if matches!(w_attr, Some(0)) || matches!(h_attr, Some(0)) {
        return true;
    }
    if matches!((w_attr, h_attr), (Some(w), Some(h)) if w <= 1 && h <= 1) {
        return true;
    }

    if let Some(style) = style_attr {
        let mut style_w: Option<u32> = None;
        let mut style_h: Option<u32> = None;

        for decl in style.split(';') {
            let Some((prop, val)) = decl.split_once(':') else {
                continue;
            };
            let prop = prop.trim().to_ascii_lowercase();
            let val = val
                .trim()
                .trim_end_matches("!important")
                .trim()
                .to_ascii_lowercase();
            match prop.as_str() {
                "display" if val == "none" => return true,
                "visibility" if val == "hidden" => return true,
                "opacity" if val == "0" || val == "0.0" => return true,
                "width" | "max-width" => {
                    style_w = parse_css_dimension_px(&val);
                }
                "height" | "max-height" => {
                    style_h = parse_css_dimension_px(&val);
                }
                _ => {}
            }
        }

        if matches!(style_w, Some(0)) || matches!(style_h, Some(0)) {
            return true;
        }
        let eff_w = style_w.or(w_attr);
        let eff_h = style_h.or(h_attr);
        if matches!((eff_w, eff_h), (Some(w), Some(h)) if w <= 1 && h <= 1) {
            return true;
        }
    }

    false
}

fn parse_css_dimension_px(raw: &str) -> Option<u32> {
    let trimmed = raw
        .trim()
        .trim_end_matches("!important")
        .trim()
        .to_ascii_lowercase();
    let numeric = trimmed
        .strip_suffix("px")
        .or_else(|| trimmed.strip_suffix("pt"))
        .unwrap_or(&trimmed)
        .trim();
    if numeric.is_empty() {
        return None;
    }
    if let Ok(int_val) = numeric.parse::<u32>() {
        return Some(int_val);
    }
    if let Ok(float_val) = numeric.parse::<f64>()
        && float_val.is_finite()
        && float_val >= 0.0
    {
        return Some(float_val.ceil() as u32);
    }
    None
}

fn sanitize_inline_style(style: &str) -> String {
    let mut kept = Vec::new();
    for decl in style.split(';') {
        let trimmed = decl.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        let compact: String =
            lower.chars().filter(|c| !c.is_whitespace()).collect();
        if compact.contains("url(")
            || compact.contains("expression(")
            || compact.contains("javascript:")
            || compact.contains("vbscript:")
            || compact.contains("@import")
            || compact.contains("behavior:")
            || compact.contains("-moz-binding")
        {
            continue;
        }
        kept.push(trimmed);
    }
    kept.join("; ")
}

fn is_https_url(url: &str) -> bool {
    url.len() >= 8 && url[..8].eq_ignore_ascii_case("https://")
}

fn is_http_url(url: &str) -> bool {
    url.len() >= 7 && url[..7].eq_ignore_ascii_case("http://")
}

fn is_http_or_https_url(url: &str) -> bool {
    is_https_url(url) || is_http_url(url)
}

fn is_safe_inline_img_url(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    if lower.starts_with("cid:") {
        return true;
    }
    // Only allow safe raster image data URIs (explicitly forbid `image/svg+xml`
    // and `text/html`).
    matches!(
        lower.as_str(),
        s if s.starts_with("data:image/png;")
            || s.starts_with("data:image/jpeg;")
            || s.starts_with("data:image/jpg;")
            || s.starts_with("data:image/gif;")
            || s.starts_with("data:image/webp;")
            || s.starts_with("data:image/bmp;")
    )
}

fn is_safe_link_href(href: &str) -> bool {
    let lower = href.to_ascii_lowercase();
    lower.starts_with("https://")
        || lower.starts_with("http://")
        || lower.starts_with("mailto:")
        || lower.starts_with('#')
}

fn find_attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

fn find_tag_end(html: &str, lt_index: usize) -> Option<usize> {
    let mut in_quote: Option<char> = None;
    for (rel, ch) in html[lt_index + 1..].char_indices() {
        if let Some(q) = in_quote {
            if ch == q {
                in_quote = None;
            }
        } else if ch == '"' || ch == '\'' {
            in_quote = Some(ch);
        } else if ch == '>' {
            return Some(lt_index + 1 + rel);
        }
    }
    None
}

struct ParsedStartTag {
    name: String,
    attrs: Vec<(String, String)>,
    self_closing: bool,
}

fn parse_start_tag(raw_tag: &str) -> Option<ParsedStartTag> {
    let inner = raw_tag.strip_prefix('<')?.strip_suffix('>')?.trim();
    let (inner, self_closing) = match inner.strip_suffix('/') {
        Some(trimmed) => (trimmed.trim_end(), true),
        None => (inner, false),
    };
    if inner.is_empty() {
        return None;
    }

    let name_end = inner.find(char::is_whitespace).unwrap_or(inner.len());
    let tag_name = inner[..name_end].to_ascii_lowercase();
    let mut rest = inner[name_end..].trim_start();
    let mut attrs = Vec::new();

    while !rest.is_empty() {
        let key_end = rest
            .find(|c: char| c == '=' || c.is_whitespace())
            .unwrap_or(rest.len());
        let key = rest[..key_end].to_ascii_lowercase();
        rest = rest[key_end..].trim_start();
        if key.is_empty() {
            break;
        }
        if let Some(after_eq) = rest.strip_prefix('=') {
            let after_eq = after_eq.trim_start();
            let (val, next_rest) = if let Some(q) = after_eq.strip_prefix('"') {
                let end = q.find('"').unwrap_or(q.len());
                let raw_val = &q[..end];
                let rem = if end < q.len() { &q[end + 1..] } else { "" };
                (unescape_basic_html_entities(raw_val), rem)
            } else if let Some(q) = after_eq.strip_prefix('\'') {
                let end = q.find('\'').unwrap_or(q.len());
                let raw_val = &q[..end];
                let rem = if end < q.len() { &q[end + 1..] } else { "" };
                (unescape_basic_html_entities(raw_val), rem)
            } else {
                let end = after_eq
                    .find(char::is_whitespace)
                    .unwrap_or(after_eq.len());
                (
                    unescape_basic_html_entities(&after_eq[..end]),
                    &after_eq[end..],
                )
            };
            attrs.push((key, val));
            rest = next_rest.trim_start();
        } else {
            attrs.push((key, String::new()));
        }
    }

    Some(ParsedStartTag {
        name: tag_name,
        attrs,
        self_closing,
    })
}

fn write_tag(
    out: &mut String,
    tag_name: &str,
    attrs: &[(String, String)],
    self_closing: bool,
) {
    out.push('<');
    out.push_str(tag_name);
    for (k, v) in attrs {
        out.push(' ');
        out.push_str(k);
        out.push_str("=\"");
        out.push_str(&escape_html_attr(v));
        out.push('"');
    }
    if self_closing {
        out.push_str(" /");
    }
    out.push('>');
}

fn escape_html_attr(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

fn escape_html_text(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(ch),
        }
    }
    out
}

fn unescape_basic_html_entities(value: &str) -> String {
    value
        .replace("&quot;", "\"")
        .replace("&#34;", "\"")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

#[cfg(test)]
mod tests {
    use super::{
        render_plaintext_as_email_document, render_sandboxed_email_document,
        sanitize_email_html,
    };

    #[test]
    fn strips_all_xss_vectors_including_case_obfuscation_and_dangerous_urls() {
        let hostile = r#"
            <div>Hello <b>Tuulik</b></div>
            <script>alert('xss1')</script>
            <ScRiPt src="https://evil.test/x.js">alert(2)</ScRiPt>
            <img src="x" onerror="alert('xss3')">
            <svg onload="alert('xss4')"><circle r="10"/></svg>
            <a href="javascript:alert('xss5')">Click</a>
            <a href="JaVaScRiPt:alert('xss6')">Click2</a>
            <a href="vbscript:msgbox(1)">Click3</a>
            <iframe src="https://evil.test/frame"></iframe>
            <object data="https://evil.test/obj.swf"></object>
            <embed src="https://evil.test/embed.swf">
            <form action="https://evil.test/phish"><input name="pw"><button>Go</button></form>
            <img src="data:image/svg+xml;base64,PHN2ZyBvbmxvYWQ9YWxlcnQoMSk+">
            <div style="color:red; background-image: url('https://track.evil/bg.png'); width: expression(alert(1))">Styled</div>
        "#;

        let res = sanitize_email_html(hostile, true);
        let lower = res.html.to_ascii_lowercase();

        assert!(res.html.contains("Hello"));
        assert!(res.html.contains("<b>Tuulik</b>"));
        for forbidden in [
            "<script",
            "alert(",
            "onerror",
            "onload",
            "<svg",
            "javascript:",
            "vbscript:",
            "<iframe",
            "<object",
            "<embed",
            "<form",
            "<input",
            "<button",
            "image/svg+xml",
            "background-image",
            "url(",
            "expression(",
        ] {
            assert!(
                !lower.contains(forbidden),
                "forbidden payload `{forbidden}` survived sanitization: {}",
                res.html
            );
        }
        assert!(lower.contains("color:red"));
    }

    #[test]
    fn strips_tracking_pixels_and_toggles_legitimate_remote_images() {
        let email_html = r#"
            <p>Weekly digest</p>
            <img src="https://track.example.com/open?id=1" width="1" height="1" alt="">
            <img src="https://track.example.com/open?id=2" style="width: 1px; height: 1px;">
            <img src="https://track.example.com/open?id=3" style="display: none;">
            <img src="https://track.example.com/open?id=4" style="visibility: hidden;">
            <img src="https://cdn.example.com/hero.png" srcset="https://cdn.example.com/hero@2x.png 2x" width="600" height="300" alt="Hero">
            <img src="http://legacy.example.com/banner.jpg" width="400" height="100" alt="Legacy">
            <img src="cid:inline-logo@tuulik" alt="Logo">
            <img src="data:image/png;base64,iVBORw0KGgo=" alt="DataPng">
        "#;

        // Default mode: remote images blocked (`src`/`srcset` stripped ->
        // `data-tuulik-src`), 4 tracking pixels completely removed, 2 legit
        // remote images counted, cid & data:image/png kept.
        let blocked = sanitize_email_html(email_html, false);
        assert_eq!(blocked.stripped_tracking_pixels, 4);
        assert!(blocked.has_remote_images);
        assert_eq!(blocked.remote_image_count, 2);
        assert!(!blocked.html.contains("track.example.com"));
        assert!(!blocked.html.contains("srcset"));
        assert!(
            blocked.html.contains(
                "data-tuulik-src=\"https://cdn.example.com/hero.png\""
            )
        );
        assert!(
            !blocked
                .html
                .contains(" src=\"https://cdn.example.com/hero.png\"")
        );
        assert!(blocked.html.contains(
            "data-tuulik-src=\"http://legacy.example.com/banner.jpg\""
        ));
        assert!(blocked.html.contains("src=\"cid:inline-logo@tuulik\""));
        assert!(
            blocked
                .html
                .contains("src=\"data:image/png;base64,iVBORw0KGgo=\"")
        );

        // Allow remote images: promotes `https://` to `src`, keeps `http://`
        // quarantined (aligned with `img-src https: data: cid:`), and works
        // both from original HTML and from already-sanitized blocked HTML.
        for source in [email_html, blocked.html.as_str()] {
            let allowed = sanitize_email_html(source, true);
            assert!(allowed.has_remote_images);
            assert_eq!(allowed.remote_image_count, 2);
            assert!(!allowed.html.contains("track.example.com"));
            assert!(
                allowed
                    .html
                    .contains("src=\"https://cdn.example.com/hero.png\"")
            );
            assert!(
                !allowed
                    .html
                    .contains(" src=\"http://legacy.example.com/banner.jpg\"")
            );
            assert!(allowed.html.contains("src=\"cid:inline-logo@tuulik\""));
            assert!(
                allowed
                    .html
                    .contains("src=\"data:image/png;base64,iVBORw0KGgo=\"")
            );
        }
    }

    #[test]
    fn document_renderers_wrap_html_and_escape_plaintext() {
        let doc = render_sandboxed_email_document(
            "<p>Safe</p><script>evil()</script>",
            false,
        );
        assert!(doc.html.starts_with("<!DOCTYPE html>"));
        assert!(doc.html.contains("<p>Safe</p>"));
        assert!(!doc.html.contains("<script"));

        let plain =
            render_plaintext_as_email_document("<script>alert(1)</script>");
        assert!(!plain.has_remote_images);
        assert!(plain.html.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
    }
}
