//! Zero-trust Rust HTML email sanitizer (`tuulik-core::sanitizer`).
//!
//! 100% cross-platform pure Rust (ADR-001):
//! 1. Runs `ammonia` (`html5ever`) with a strict email HTML whitelist that
//!    eliminates `<script>`, `<iframe>`, `<object>`, `<embed>`, `<form>`,
//!    `<input>`, `<button>`, `<svg>`, `<math>`, `<meta>`, `<link>`, `<base>`,
//!    all `on*` event attributes, and `javascript:` / `vbscript:` URLs while
//!    preserving parsed `<style>` elements for token-level CSS sanitization.
//! 2. Sanitizes `<style>` blocks and inline `style` attributes via `cssparser`
//!    (`@import` / `@font-face` / `url()` / `image()` / `expression()` /
//!    `position` stripped; tracking-pixel hiding classes collected).
//! 3. Walks the canonicalized HTML output with a quote-aware tag processor to:
//!    - detect and completely strip 1×1 / zero-size / hidden tracking-pixel
//!      `<img>` elements (both inline and `<style>` class-hidden),
//!    - count legitimate remote (`http://` / `https://`) images accurately,
//!    - block remote image loading by default (`allow_remote_images = false`)
//!      by removing `src`/`srcset` and rewriting to `data-tuulik-src="<url>"`,
//!    - allow only safe `https://`, `cid:`, and raster `data:image/*` (never
//!      `data:image/svg+xml`) when `allow_remote_images = true`,
//!    - harden external `<a>` tags with `target="_blank"`, `rel="noopener
//!      noreferrer"`, and native `title` URL previews.

use std::collections::{HashMap, HashSet};

use ammonia::Builder;

use crate::sanitizer_css::{
    MAX_EMAIL_CSS_BYTES, is_safe_html_color_attr, is_zero_opacity,
    normalize_css_value, parse_css_dimension_px, sanitize_email_stylesheet,
    sanitize_inline_style_css,
};

/// Theme hint passed from the frontend shell to `tuulik-mail://`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EmailRenderTheme {
    #[default]
    Auto,
    Light,
    Dark,
}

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
    render_sandboxed_email_document_with_theme(
        raw_html,
        allow_remote_images,
        EmailRenderTheme::Auto,
    )
}

/// Render an untrusted HTML email body into a complete standalone sandboxed
/// HTML5 document styled for `theme`.
pub fn render_sandboxed_email_document_with_theme(
    raw_html: &str,
    allow_remote_images: bool,
    theme: EmailRenderTheme,
) -> SanitizedHtmlResult {
    let mut result = sanitize_email_html(raw_html, allow_remote_images);
    result.html = wrap_email_document_with_theme(&result.html, theme, false);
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
    render_plaintext_as_email_document_with_theme(
        body_text,
        EmailRenderTheme::Auto,
    )
}

/// Render a plain-text email body safely as an HTML5 document styled for
/// `theme`.
pub fn render_plaintext_as_email_document_with_theme(
    body_text: &str,
    theme: EmailRenderTheme,
) -> SanitizedHtmlResult {
    let mut result = render_plaintext_as_html_fragment(body_text);
    result.html = wrap_email_document_with_theme(&result.html, theme, true);
    result
}

/// Wrap an already-sanitized email HTML fragment in a standalone HTML5 document
/// matching `theme` and `is_plaintext` canvas rules.
pub fn wrap_email_document_with_theme(
    sanitized_body_fragment: &str,
    theme: EmailRenderTheme,
    is_plaintext: bool,
) -> String {
    let theme_css = if is_plaintext {
        match theme {
            EmailRenderTheme::Light => {
                "html,body{margin:0;padding:16px 20px;background:#ffffff;color:#171717;color-scheme:light;}"
            }
            EmailRenderTheme::Dark => {
                "html,body{margin:0;padding:16px 20px;background:#0d0f14;color:#e5e7eb;color-scheme:dark;}a{color:#60a5fa;}"
            }
            EmailRenderTheme::Auto => {
                "html,body{margin:0;padding:16px 20px;background:#ffffff;color:#171717;color-scheme:light dark;}@media (prefers-color-scheme:dark){html,body{background:#0d0f14;color:#e5e7eb;}a{color:#60a5fa;}}"
            }
        }
    } else {
        match theme {
            EmailRenderTheme::Light => {
                "html,body{margin:0;padding:0;background:#ffffff;color:#171717;color-scheme:light;}#tuulik-email-canvas{box-sizing:border-box;max-width:100%;overflow-x:auto;padding:20px 24px;background:#ffffff;color:#171717;}"
            }
            EmailRenderTheme::Dark => {
                "html,body{margin:0;padding:16px;background:#0d0f14;color-scheme:light;}#tuulik-email-canvas{box-sizing:border-box;max-width:100%;overflow-x:auto;padding:20px 24px;background:#ffffff;color:#171717;border-radius:10px;border:1px solid rgba(255,255,255,0.08);box-shadow:0 1px 4px rgba(0,0,0,0.35);}"
            }
            EmailRenderTheme::Auto => {
                "html,body{margin:0;padding:0;background:#ffffff;color:#171717;color-scheme:light dark;}#tuulik-email-canvas{box-sizing:border-box;max-width:100%;overflow-x:auto;padding:20px 24px;background:#ffffff;color:#171717;}@media (prefers-color-scheme:dark){html,body{padding:16px;background:#0d0f14;color-scheme:light;}#tuulik-email-canvas{border-radius:10px;border:1px solid rgba(255,255,255,0.08);box-shadow:0 1px 4px rgba(0,0,0,0.35);}}"
            }
        }
    };

    format!(
        "<!DOCTYPE html>\
<html lang=\"en\">\
<head>\
<meta charset=\"utf-8\">\
<meta name=\"referrer\" content=\"no-referrer\">\
<style>\
body{{font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,'PingFang SC',sans-serif;font-size:14px;line-height:1.6;}}\
p,li,blockquote,pre,a{{overflow-wrap:break-word;}}\
img{{max-width:100%;height:auto;}}\
table{{max-width:100%;}}\
blockquote{{border-left:3px solid #cbd5e1;margin:8px 0;padding-left:12px;}}\
pre,code{{font-family:ui-monospace,SFMono-Regular,Menlo,monospace;}}\
{theme_css}\
</style>\
</head>\
<body><div id=\"tuulik-email-canvas\">{sanitized_body_fragment}</div></body>\
</html>"
    )
}

fn run_ammonia_whitelist(raw_html: &str) -> String {
    let allowed_tags: HashSet<&str> = [
        "a",
        "abbr",
        "address",
        "article",
        "aside",
        "b",
        "bdi",
        "bdo",
        "blockquote",
        "br",
        "caption",
        "center",
        "cite",
        "code",
        "col",
        "colgroup",
        "dd",
        "del",
        "details",
        "dfn",
        "div",
        "dl",
        "dt",
        "em",
        "figcaption",
        "figure",
        "font",
        "footer",
        "h1",
        "h2",
        "h3",
        "h4",
        "h5",
        "h6",
        "header",
        "hr",
        "i",
        "img",
        "ins",
        "kbd",
        "li",
        "main",
        "mark",
        "nav",
        "ol",
        "p",
        "pre",
        "q",
        "s",
        "samp",
        "section",
        "small",
        "span",
        "strong",
        "style",
        "sub",
        "summary",
        "sup",
        "table",
        "tbody",
        "td",
        "tfoot",
        "th",
        "thead",
        "time",
        "tr",
        "u",
        "ul",
        "wbr",
    ]
    .into_iter()
    .collect();

    let clean_content_tags: HashSet<&str> = [
        "script", "svg", "math", "iframe", "object", "embed", "form",
        "noscript", "template", "applet", "textarea", "select", "button",
    ]
    .into_iter()
    .collect();

    let generic_attrs: HashSet<&str> = [
        "style",
        "title",
        "dir",
        "lang",
        "class",
        "align",
        "valign",
        "bgcolor",
        "role",
        "aria-label",
    ]
    .into_iter()
    .collect();

    let mut tag_attrs: HashMap<&str, HashSet<&str>> = HashMap::new();
    tag_attrs.insert(
        "a",
        ["href", "title", "target", "class", "style"]
            .into_iter()
            .collect(),
    );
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
            "border",
            "align",
            "class",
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
            "height",
            "align",
            "bgcolor",
            "style",
            "class",
        ]
        .into_iter()
        .collect(),
    );
    tag_attrs.insert(
        "tr",
        ["align", "valign", "bgcolor", "height", "style", "class"]
            .into_iter()
            .collect(),
    );
    tag_attrs.insert(
        "td",
        [
            "colspan", "rowspan", "width", "height", "align", "valign",
            "bgcolor", "style", "class",
        ]
        .into_iter()
        .collect(),
    );
    tag_attrs.insert(
        "th",
        [
            "colspan", "rowspan", "width", "height", "align", "valign",
            "bgcolor", "style", "class",
        ]
        .into_iter()
        .collect(),
    );
    tag_attrs.insert(
        "font",
        ["color", "size", "face", "style", "class"]
            .into_iter()
            .collect(),
    );
    tag_attrs.insert(
        "hr",
        [
            "width", "size", "color", "align", "noshade", "style", "class",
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

fn find_closing_style_tag(html: &str, start: usize) -> Option<(usize, usize)> {
    let mut idx = start;
    while idx < html.len() {
        let rel_lt = html[idx..].find('<')?;
        let lt = idx + rel_lt;
        let rest = &html[lt..];
        if rest.len() >= 7 && rest[..7].eq_ignore_ascii_case("</style") {
            let after_name = &rest[7..];
            if after_name.starts_with('>')
                || after_name.starts_with(char::is_whitespace)
            {
                let end = rest.find('>').map_or(html.len(), |g| lt + g + 1);
                return Some((lt, end));
            }
        }
        idx = lt + 1;
    }
    None
}

fn collect_sanitized_styles(html: &str) -> (Vec<String>, HashSet<String>) {
    let mut styles = Vec::new();
    let mut hidden_classes = HashSet::new();
    let mut budget_remaining = MAX_EMAIL_CSS_BYTES;

    let mut i = 0_usize;
    while i < html.len() {
        let Some(rel_lt) = html[i..].find('<') else {
            break;
        };
        let lt = i + rel_lt;
        let Some(gt) = find_tag_end(html, lt) else {
            break;
        };
        let raw_tag = &html[lt..=gt];
        if !raw_tag.starts_with("</")
            && !raw_tag.starts_with("<!")
            && let Some(parsed) = parse_start_tag(raw_tag)
            && parsed.name == "style"
            && !parsed.self_closing
        {
            let content_start = gt + 1;
            let (content_end, next_i) =
                find_closing_style_tag(html, content_start)
                    .unwrap_or((html.len(), html.len()));
            let raw_css = &html[content_start..content_end];
            let (cleaned, hidden) =
                sanitize_email_stylesheet(raw_css, &mut budget_remaining);
            styles.push(cleaned);
            hidden_classes.extend(hidden);
            i = next_i;
            continue;
        }
        i = gt + 1;
    }

    (styles, hidden_classes)
}

fn postprocess_sanitized_html(
    html: &str,
    allow_remote_images: bool,
) -> SanitizedHtmlResult {
    let has_style_tag = html
        .as_bytes()
        .windows(6)
        .any(|w| w.eq_ignore_ascii_case(b"<style"));
    let (sanitized_styles, hidden_classes) = if has_style_tag {
        collect_sanitized_styles(html)
    } else {
        (Vec::new(), HashSet::new())
    };
    let mut style_cursor = 0_usize;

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

        if tag_name == "style" && !self_closing {
            let content_start = gt + 1;
            let (_, next_i) = find_closing_style_tag(html, content_start)
                .unwrap_or((html.len(), html.len()));
            if let Some(css) = sanitized_styles.get(style_cursor)
                && !css.is_empty()
            {
                out.push_str("<style>");
                out.push_str(css);
                out.push_str("</style>");
            }
            style_cursor += 1;
            i = next_i;
            continue;
        }

        if tag_name.eq_ignore_ascii_case("img") {
            match process_img_tag(&attrs, allow_remote_images, &hidden_classes)
            {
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
    hidden_classes: &HashSet<String>,
) -> ImgAction {
    let src_val = find_attr(attrs, "src")
        .or_else(|| find_attr(attrs, "data-tuulik-src"))
        .map(str::trim);
    let width_attr = find_attr(attrs, "width");
    let height_attr = find_attr(attrs, "height");
    let style_attr = find_attr(attrs, "style");
    let class_attr = find_attr(attrs, "class");

    let is_remote = src_val.is_some_and(is_http_or_https_url);
    let hidden_by_class = is_remote
        && class_attr.is_some_and(|classes| {
            classes
                .split_whitespace()
                .any(|cls| hidden_classes.contains(cls))
        });
    if is_remote
        && (hidden_by_class
            || is_tracking_pixel(width_attr, height_attr, style_attr))
    {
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
    let mut title_val: Option<String> = None;
    let mut external_href: Option<String> = None;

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
        if matches!(lower.as_str(), "bgcolor" | "color") {
            let trimmed = v.trim();
            if is_safe_html_color_attr(trimmed) {
                out.push((lower, trimmed.to_owned()));
            }
            continue;
        }
        if is_anchor && lower == "href" {
            let trimmed = v.trim();
            if is_safe_link_href(trimmed) {
                if !trimmed.starts_with('#') {
                    external_href = Some(trimmed.to_owned());
                }
                out.push(("href".to_owned(), trimmed.to_owned()));
            }
            continue;
        }
        if is_anchor && lower == "target" {
            continue;
        }
        if is_anchor && lower == "title" {
            if !v.trim().is_empty() {
                title_val = Some(v.clone());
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

    if is_anchor {
        if !has_rel {
            out.push(("rel".to_owned(), "noopener noreferrer".to_owned()));
        }
        if let Some(href) = external_href {
            out.push(("target".to_owned(), "_blank".to_owned()));
            out.push(("title".to_owned(), title_val.unwrap_or(href)));
        } else if let Some(title) = title_val {
            out.push(("title".to_owned(), title));
        }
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
            let val = normalize_css_value(val);
            match prop.as_str() {
                "display" if val == "none" => return true,
                "visibility" if val == "hidden" => return true,
                "opacity" if is_zero_opacity(&val) => return true,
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

fn sanitize_inline_style(style: &str) -> String {
    sanitize_inline_style_css(style)
}

fn is_https_url(url: &str) -> bool {
    url.as_bytes()
        .get(..8)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"https://"))
}

fn is_http_url(url: &str) -> bool {
    url.as_bytes()
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(b"http://"))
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
        EmailRenderTheme, render_plaintext_as_email_document,
        render_plaintext_as_email_document_with_theme,
        render_sandboxed_email_document,
        render_sandboxed_email_document_with_theme, sanitize_email_html,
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

    #[test]
    fn handles_multibyte_utf8_img_src_and_blocks_css_escape_and_tracking_bypasses()
     {
        // Regression #1: multibyte UTF-8 in `data-tuulik-src` / `src` must
        // never panic when checking http/https prefixes.
        let utf8_res = sanitize_email_html(
            r#"<img data-tuulik-src="中文图片地址">"#,
            false,
        );
        assert!(!utf8_res.has_remote_images);
        assert_eq!(utf8_res.remote_image_count, 0);

        // Regression #2: CSS escape bypasses, image-set, non-whitelisted
        // properties, uppercase `!IMPORTANT`, zero-em, and decimal opacity.
        let bypass_html = r#"
            <div style="color: #111; background-image: \75 rl('https://tracker.evil/p.png'); background: image-set('https://tracker.evil/p2.png' 1x); list-style-image: url('https://tracker.evil/li.png'); color: red /* comment */">Body</div>
            <img src="https://tracker.evil/1.gif" style="display: none !IMPORTANT">
            <img src="https://tracker.evil/2.gif" style="width: 1px !IMPORTANT; height: 1px !IMPORTANT">
            <img src="https://tracker.evil/3.gif" style="width: 0em; height: 20px">
            <img src="https://tracker.evil/4.gif" style="opacity: 0.00">
            <img src="https://tracker.evil/5.gif" style="opacity: .0">
            <img src="https://cdn.example.com/ok.png" style="width: 120px; height: 80px">
        "#;

        let res = sanitize_email_html(bypass_html, false);
        assert_eq!(res.stripped_tracking_pixels, 5);
        assert_eq!(res.remote_image_count, 1);
        assert!(res.has_remote_images);
        assert!(!res.html.contains("tracker.evil"));
        assert!(!res.html.contains("background-image"));
        assert!(!res.html.contains("image-set"));
        assert!(!res.html.contains("list-style-image"));
        assert!(!res.html.contains("/*"));
        assert!(res.html.contains("color:#111"));
        assert!(
            res.html
                .contains("data-tuulik-src=\"https://cdn.example.com/ok.png\"")
        );
    }

    #[test]
    fn preserves_safe_styles_blocks_class_trackers_and_hardens_links() {
        let html = r##"
            <html><head>
            <style>
                @import url("https://evil.example/a.css");
                @font-face { font-family: Evil; src: url("https://evil.example/f.woff2"); }
                .btn { background: #2563eb; color: #ffffff; border-radius: 6px; padding: 8px 16px; }
                .px { display: none; width: 1px; height: 1px; }
                .evil { position: fixed; z-index: 9999; background: image("https://evil.example/x.png"); }
                @media screen and (max-width: 600px) {
                    .btn { width: 100%; }
                    .desktop-only { display: none; }
                }
            </style>
            <style>.break { content: "\3c/style><script>alert(1)</script>"; color: green; }</style>
            </head><body>
            <center><table bgcolor="#f3f4f6" width="600"><tr><td align="center">
                <a class="btn" href="https://example.com/verify">Verify</a>
                <a href="#section-1">Jump</a>
                <img class="px" src="https://track.evil/open.png" alt="">
                <img class="desktop-only" src="https://cdn.example.com/hero.png" width="600" height="300" alt="Hero">
            </td></tr></table></center>
            </body></html>
        "##;

        let res = sanitize_email_html(html, true);
        let lower = res.html.to_ascii_lowercase();
        assert!(res.html.contains("<style>"));
        assert!(res.html.contains("background-color:#2563eb"));
        assert!(res.html.contains("border-radius:6px"));
        assert!(res.html.contains("@media screen and (max-width: 600px)"));
        assert!(res.html.contains("<center>"));
        assert!(res.html.contains("bgcolor=\"#f3f4f6\""));
        assert!(res.html.contains("target=\"_blank\""));
        assert!(res.html.contains("title=\"https://example.com/verify\""));
        assert!(res.html.contains("href=\"#section-1\""));
        assert!(!lower.contains("@import"));
        assert!(!lower.contains("@font-face"));
        assert!(!lower.contains("position"));
        assert!(!lower.contains("z-index"));
        assert!(!lower.contains("track.evil"));
        assert!(!lower.contains("<script"));
        assert_eq!(res.stripped_tracking_pixels, 1);
        assert_eq!(res.remote_image_count, 1);
        assert!(
            res.html
                .contains("src=\"https://cdn.example.com/hero.png\"")
        );

        // Sanitization must be idempotent across repeated runs.
        let second = sanitize_email_html(&res.html, true);
        assert_eq!(second.html, res.html);
    }

    #[test]
    fn dark_theme_renders_html_on_light_paper_and_plaintext_in_dark_mode() {
        let html_doc = render_sandboxed_email_document_with_theme(
            "<p>Newsletter</p>",
            false,
            EmailRenderTheme::Dark,
        );
        assert!(html_doc.html.contains("id=\"tuulik-email-canvas\""));
        assert!(html_doc.html.contains("background:#0d0f14"));
        assert!(html_doc.html.contains("background:#ffffff;color:#171717"));
        assert!(!html_doc.html.contains("body{word-break:break-word"));

        let plain_doc = render_plaintext_as_email_document_with_theme(
            "Hello plain world",
            EmailRenderTheme::Dark,
        );
        assert!(plain_doc.html.contains("background:#0d0f14;color:#e5e7eb"));
        assert!(plain_doc.html.contains("color-scheme:dark"));
    }
}
