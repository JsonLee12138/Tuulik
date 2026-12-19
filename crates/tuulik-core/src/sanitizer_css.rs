//! `cssparser`-backed zero-trust CSS sanitizer for email `<style>` blocks
//! and inline `style` attributes (`tuulik-core`).

use std::collections::HashSet;
use std::fmt::Write as _;

use cssparser::{
    AtRuleParser, CowRcStr, DeclarationParser, ParseError, Parser, ParserState,
    QualifiedRuleParser, RuleBodyItemParser, RuleBodyParser, StyleSheetParser,
    ToCss, Token, parse_important,
};

/// Maximum cumulative CSS bytes retained per email message (256 KiB).
pub(crate) const MAX_EMAIL_CSS_BYTES: usize = 256 * 1024;
const MAX_CSS_RULE_DEPTH: usize = 4;

const SAFE_CSS_PROPERTIES: &[&str] = &[
    "color",
    "background-color",
    "font-family",
    "font-size",
    "font-weight",
    "font-style",
    "font-variant",
    "line-height",
    "letter-spacing",
    "word-spacing",
    "text-align",
    "text-decoration",
    "text-indent",
    "text-transform",
    "text-overflow",
    "vertical-align",
    "white-space",
    "word-break",
    "word-wrap",
    "overflow-wrap",
    "overflow",
    "overflow-x",
    "overflow-y",
    "direction",
    "margin",
    "margin-top",
    "margin-right",
    "margin-bottom",
    "margin-left",
    "padding",
    "padding-top",
    "padding-right",
    "padding-bottom",
    "padding-left",
    "border",
    "border-top",
    "border-right",
    "border-bottom",
    "border-left",
    "border-width",
    "border-top-width",
    "border-right-width",
    "border-bottom-width",
    "border-left-width",
    "border-style",
    "border-top-style",
    "border-right-style",
    "border-bottom-style",
    "border-left-style",
    "border-color",
    "border-top-color",
    "border-right-color",
    "border-bottom-color",
    "border-left-color",
    "border-radius",
    "border-top-left-radius",
    "border-top-right-radius",
    "border-bottom-left-radius",
    "border-bottom-right-radius",
    "border-collapse",
    "border-spacing",
    "box-shadow",
    "outline",
    "outline-color",
    "outline-style",
    "outline-width",
    "outline-offset",
    "width",
    "min-width",
    "max-width",
    "height",
    "min-height",
    "max-height",
    "display",
    "visibility",
    "opacity",
    "table-layout",
    "box-sizing",
    "float",
    "clear",
    "list-style-type",
    "list-style-position",
    "object-fit",
    "object-position",
    "aspect-ratio",
    "flex",
    "flex-direction",
    "flex-wrap",
    "flex-grow",
    "flex-shrink",
    "flex-basis",
    "justify-content",
    "align-items",
    "align-self",
    "align-content",
    "gap",
    "row-gap",
    "column-gap",
];

const SAFE_CSS_FUNCTIONS: &[&str] = &[
    "rgb",
    "rgba",
    "hsl",
    "hsla",
    "oklch",
    "oklab",
    "lab",
    "lch",
    "color",
    "calc",
    "min",
    "max",
    "clamp",
    "linear-gradient",
    "repeating-linear-gradient",
    "radial-gradient",
    "minmax",
    "repeat",
    "fit-content",
];

const SAFE_COLOR_FUNCTIONS: &[&str] =
    &["rgb", "rgba", "hsl", "hsla", "oklch", "oklab", "lab", "lch"];

const SAFE_SELECTOR_FUNCTIONS: &[&str] = &[
    "not",
    "is",
    "where",
    "nth-child",
    "nth-of-type",
    "nth-last-child",
    "nth-last-of-type",
    "lang",
];

#[derive(Clone, Debug)]
struct CleanCssDecl {
    prop: String,
    value: String,
    important: bool,
    is_hiding: bool,
}

impl CleanCssDecl {
    fn write_into(&self, out: &mut String) {
        out.push_str(&self.prop);
        out.push(':');
        out.push_str(&self.value);
        if self.important {
            out.push_str(" !important");
        }
    }
}

/// Sanitize an inline `style="..."` attribute value using `cssparser`.
pub(crate) fn sanitize_inline_style_css(raw: &str) -> String {
    if raw.trim().is_empty() || raw.len() > MAX_EMAIL_CSS_BYTES {
        return String::new();
    }
    let mut parser = Parser::new(raw);
    let mut decl_parser = EmailDeclParser;
    let mut kept = Vec::new();
    for decl in RuleBodyParser::new(&mut parser, &mut decl_parser).flatten() {
        let mut s = String::new();
        decl.write_into(&mut s);
        kept.push(s);
    }
    kept.join("; ")
}

/// Sanitize a `<style>` stylesheet via `cssparser`, enforcing `budget_remaining`
/// and returning `(sanitized_css, hidden_tracking_classes)`.
pub(crate) fn sanitize_email_stylesheet(
    raw_css: &str,
    budget_remaining: &mut usize,
) -> (String, HashSet<String>) {
    let mut hidden_classes = HashSet::new();
    if *budget_remaining == 0 || raw_css.trim().is_empty() {
        return (String::new(), hidden_classes);
    }
    if raw_css.len() > MAX_EMAIL_CSS_BYTES * 2 {
        return (String::new(), hidden_classes);
    }

    let mut parser = Parser::new(raw_css);
    let mut sheet_parser = EmailSheetParser {
        hidden_classes: &mut hidden_classes,
        depth: 0,
        collect_hidden_classes: true,
    };

    let mut out = String::new();
    for rule in StyleSheetParser::new(&mut parser, &mut sheet_parser).flatten()
    {
        if rule.is_empty() {
            continue;
        }
        if out.len() + rule.len() > *budget_remaining {
            break;
        }
        out.push_str(&rule);
    }

    if out.contains('<') {
        out = out.replace('<', "\\3c ");
    }
    *budget_remaining = budget_remaining.saturating_sub(out.len());
    (out, hidden_classes)
}

/// Returns `true` if a normalized HTML color attribute (`bgcolor`/`color`) is safe.
pub(crate) fn is_safe_html_color_attr(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 32 {
        return false;
    }
    if let Some(hex) = trimmed.strip_prefix('#') {
        return matches!(hex.len(), 3 | 4 | 6 | 8)
            && hex.bytes().all(|b| b.is_ascii_hexdigit());
    }
    trimmed.bytes().all(|b| b.is_ascii_alphabetic())
}

pub(crate) fn normalize_css_value(raw: &str) -> String {
    let lower = raw.trim().to_ascii_lowercase();
    let mut stripped = lower.as_str();
    loop {
        let next = stripped
            .trim_end()
            .trim_end_matches("!important")
            .trim_end();
        if next.len() == stripped.len() {
            break;
        }
        stripped = next;
    }
    stripped.trim().to_owned()
}

pub(crate) fn is_zero_opacity(val: &str) -> bool {
    val.parse::<f64>()
        .is_ok_and(|num| num.is_finite() && num <= 0.0)
}

pub(crate) fn parse_css_dimension_px(raw: &str) -> Option<u32> {
    let normalized = normalize_css_value(raw);
    if normalized.is_empty() {
        return None;
    }

    let num_end = normalized
        .char_indices()
        .find(|&(_, ch)| !matches!(ch, '0'..='9' | '.' | '+' | '-'))
        .map_or(normalized.len(), |(idx, _)| idx);
    let numeric = normalized.get(..num_end)?.trim();
    let unit = normalized.get(num_end..)?.trim();
    if numeric.is_empty() {
        return None;
    }

    let float_val = numeric.parse::<f64>().ok()?;
    if !float_val.is_finite() || float_val < 0.0 {
        return None;
    }
    if float_val == 0.0 {
        return Some(0);
    }
    if matches!(unit, "" | "px" | "pt") {
        return Some(float_val.ceil() as u32);
    }
    None
}

fn is_hiding_declaration(prop: &str, value: &str) -> bool {
    let norm = normalize_css_value(value);
    match prop {
        "display" => norm == "none",
        "visibility" => norm == "hidden",
        "opacity" => is_zero_opacity(&norm),
        "width" | "max-width" | "height" | "max-height" => {
            parse_css_dimension_px(&norm).is_some_and(|px| px <= 1)
        }
        _ => false,
    }
}

struct EmailDeclParser;

impl<'i> DeclarationParser<'i> for EmailDeclParser {
    type Declaration = CleanCssDecl;
    type Error = ();

    fn parse_value(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i>,
        _declaration_start: &ParserState,
    ) -> Result<Self::Declaration, ParseError<Self::Error>> {
        let prop = name.to_ascii_lowercase();
        if prop == "background" {
            let (color_val, important) = parse_safe_background_color(input)?;
            return Ok(CleanCssDecl {
                prop: "background-color".to_owned(),
                value: color_val,
                important,
                is_hiding: false,
            });
        }
        if !SAFE_CSS_PROPERTIES.contains(&prop.as_str()) {
            return Err(ParseError::unexpected_token());
        }

        let (value, important) = serialize_safe_value_tokens(input)?;
        if value.is_empty() {
            return Err(ParseError::unexpected_token());
        }
        let is_hiding = is_hiding_declaration(&prop, &value);
        Ok(CleanCssDecl {
            prop,
            value,
            important,
            is_hiding,
        })
    }
}

impl AtRuleParser<'_> for EmailDeclParser {
    type Prelude = ();
    type AtRule = CleanCssDecl;
    type Error = ();
}

impl QualifiedRuleParser<'_> for EmailDeclParser {
    type Prelude = ();
    type QualifiedRule = CleanCssDecl;
    type Error = ();
}

impl RuleBodyItemParser<'_, CleanCssDecl, ()> for EmailDeclParser {
    fn parse_declarations(&self) -> bool {
        true
    }

    fn parse_qualified(&self) -> bool {
        false
    }
}

/// Extract a single solid color from a `background` shorthand (never URLs or
/// gradients/images), stripping optional trailing `!important`.
fn parse_safe_background_color(
    input: &mut Parser<'_>,
) -> Result<(String, bool), ParseError<()>> {
    let mut color_out: Option<String> = None;
    let mut important = false;

    loop {
        if input.try_parse(parse_important).is_ok() {
            important = true;
            input.skip_whitespace();
            if input.is_exhausted() {
                break;
            }
            return Err(ParseError::unexpected_token());
        }

        let Ok(token) = input.next_including_whitespace().cloned() else {
            break;
        };
        match token {
            Token::WhiteSpace(_) => {}
            Token::Hash(h) | Token::IDHash(h) => {
                if color_out.is_some()
                    || !matches!(h.len(), 3 | 4 | 6 | 8)
                    || !h.bytes().all(|b| b.is_ascii_hexdigit())
                {
                    return Err(ParseError::unexpected_token());
                }
                color_out = Some(format!("#{h}"));
            }
            Token::Ident(name) => {
                if color_out.is_some()
                    || !name.bytes().all(|b| b.is_ascii_alphabetic())
                {
                    return Err(ParseError::unexpected_token());
                }
                color_out = Some(name.to_string());
            }
            Token::Function(fn_name) => {
                let lower = fn_name.to_ascii_lowercase();
                if color_out.is_some()
                    || !SAFE_COLOR_FUNCTIONS.contains(&lower.as_str())
                {
                    return Err(ParseError::unexpected_token());
                }
                let inner = input.parse_nested_block(serialize_color_args)?;
                color_out = Some(format!("{lower}({inner})"));
            }
            _ => return Err(ParseError::unexpected_token()),
        }
    }

    color_out
        .map(|c| (c, important))
        .ok_or_else(ParseError::unexpected_token)
}

fn serialize_color_args(
    input: &mut Parser<'_>,
) -> Result<String, ParseError<()>> {
    let mut out = String::new();
    let mut pending_ws = false;
    while let Ok(token) = input.next_including_whitespace() {
        match token {
            Token::WhiteSpace(_) => {
                if !out.is_empty() {
                    pending_ws = true;
                }
            }
            Token::Number { .. }
            | Token::Percentage { .. }
            | Token::Dimension { .. }
            | Token::Comma
            | Token::Delim('/')
            | Token::Ident(_) => {
                if pending_ws && !matches!(token, Token::Comma) {
                    out.push(' ');
                }
                pending_ws = false;
                if let Token::Ident(id) = token {
                    let lower = id.to_ascii_lowercase();
                    if contains_forbidden_css_word(&lower) {
                        return Err(ParseError::unexpected_token());
                    }
                }
                token
                    .to_css(&mut out)
                    .map_err(|_| ParseError::unexpected_token())?;
            }
            _ => return Err(ParseError::unexpected_token()),
        }
    }
    if out.is_empty() {
        return Err(ParseError::unexpected_token());
    }
    Ok(out)
}

fn serialize_safe_value_tokens(
    input: &mut Parser<'_>,
) -> Result<(String, bool), ParseError<()>> {
    let mut out = String::new();
    let mut important = false;
    let mut pending_ws = false;

    loop {
        if input.try_parse(parse_important).is_ok() {
            important = true;
            input.skip_whitespace();
            if input.is_exhausted() {
                break;
            }
            return Err(ParseError::unexpected_token());
        }

        let Ok(token) = input.next_including_whitespace().cloned() else {
            break;
        };
        if let Token::WhiteSpace(_) = token {
            if !out.is_empty() {
                pending_ws = true;
            }
            continue;
        }
        if pending_ws && !matches!(token, Token::Comma) {
            out.push(' ');
        }
        pending_ws = false;

        serialize_one_value_token(&token, input, &mut out)?;
    }

    let trimmed = out.trim().to_owned();
    if contains_forbidden_css_markup(&trimmed) {
        return Err(ParseError::unexpected_token());
    }
    Ok((trimmed, important))
}

fn serialize_one_value_token(
    token: &Token<'_>,
    input: &mut Parser<'_>,
    out: &mut String,
) -> Result<(), ParseError<()>> {
    match token {
        Token::UnquotedUrl(_)
        | Token::BadUrl(_)
        | Token::BadString(_)
        | Token::AtKeyword(_)
        | Token::CurlyBracketBlock
        | Token::CloseParenthesis
        | Token::CloseSquareBracket
        | Token::CloseCurlyBracket
        | Token::Delim('<') => Err(ParseError::unexpected_token()),
        Token::Ident(id) => {
            let lower = id.to_ascii_lowercase();
            if contains_forbidden_css_word(&lower) {
                return Err(ParseError::unexpected_token());
            }
            token
                .to_css(out)
                .map_err(|_| ParseError::unexpected_token())
        }
        Token::QuotedString(s) => {
            if contains_forbidden_css_string(s) {
                return Err(ParseError::unexpected_token());
            }
            token
                .to_css(out)
                .map_err(|_| ParseError::unexpected_token())
        }
        Token::Function(fn_name) => {
            let lower = fn_name.to_ascii_lowercase();
            if !SAFE_CSS_FUNCTIONS.contains(&lower.as_str()) {
                return Err(ParseError::unexpected_token());
            }
            let inner = input.parse_nested_block(|nested| {
                serialize_nested_value_block(nested)
            })?;
            let _ = write!(out, "{lower}({inner})");
            Ok(())
        }
        Token::ParenthesisBlock => {
            let inner =
                input.parse_nested_block(serialize_nested_value_block)?;
            let _ = write!(out, "({inner})");
            Ok(())
        }
        Token::SquareBracketBlock => {
            let inner =
                input.parse_nested_block(serialize_nested_value_block)?;
            let _ = write!(out, "[{inner}]");
            Ok(())
        }
        _ => token
            .to_css(out)
            .map_err(|_| ParseError::unexpected_token()),
    }
}

fn serialize_nested_value_block(
    input: &mut Parser<'_>,
) -> Result<String, ParseError<()>> {
    let mut out = String::new();
    let mut pending_ws = false;
    while let Ok(token) = input.next_including_whitespace().cloned() {
        if let Token::WhiteSpace(_) = token {
            if !out.is_empty() {
                pending_ws = true;
            }
            continue;
        }
        if pending_ws && !matches!(token, Token::Comma) {
            out.push(' ');
        }
        pending_ws = false;
        serialize_one_value_token(&token, input, &mut out)?;
    }
    Ok(out)
}

fn contains_forbidden_css_word(lower: &str) -> bool {
    lower.contains("expression")
        || lower.contains("javascript")
        || lower.contains("vbscript")
        || lower.contains("behavior")
        || lower.contains("-moz-binding")
}

fn contains_forbidden_css_string(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    let compact: String =
        lower.chars().filter(|c| !c.is_whitespace()).collect();
    compact.contains("</")
        || compact.contains('<')
        || compact.contains("javascript:")
        || compact.contains("vbscript:")
        || compact.contains("expression(")
        || compact.contains("url(")
        || compact.contains("image(")
        || compact.contains("image-set(")
        || compact.contains("@import")
}

fn contains_forbidden_css_markup(raw: &str) -> bool {
    let lower = raw.to_ascii_lowercase();
    lower.contains("</") || lower.contains('<') || lower.contains("/*")
}

struct EmailSheetParser<'a> {
    hidden_classes: &'a mut HashSet<String>,
    depth: usize,
    collect_hidden_classes: bool,
}

#[derive(Clone, Debug)]
enum SafeAtRulePrelude {
    Media {
        prelude: String,
        collect_hidden: bool,
    },
    Supports(String),
}

#[derive(Clone, Debug)]
struct SafeSelectorPrelude {
    selector: String,
    classes: Vec<String>,
}

impl<'i> AtRuleParser<'i> for EmailSheetParser<'_> {
    type Prelude = SafeAtRulePrelude;
    type AtRule = String;
    type Error = ();

    fn parse_prelude(
        &mut self,
        name: CowRcStr<'i>,
        input: &mut Parser<'i>,
    ) -> Result<Self::Prelude, ParseError<Self::Error>> {
        if self.depth >= MAX_CSS_RULE_DEPTH {
            return Err(ParseError::unexpected_token());
        }
        let lower = name.to_ascii_lowercase();
        match lower.as_str() {
            "media" => {
                let (prelude, is_conditional) =
                    serialize_safe_media_prelude(input)?;
                Ok(SafeAtRulePrelude::Media {
                    prelude,
                    collect_hidden: self.collect_hidden_classes
                        && !is_conditional,
                })
            }
            "supports" => {
                let prelude = serialize_safe_supports_prelude(input)?;
                Ok(SafeAtRulePrelude::Supports(prelude))
            }
            _ => Err(ParseError::unexpected_token()),
        }
    }

    fn parse_block(
        &mut self,
        prelude: Self::Prelude,
        _start: &ParserState,
        input: &mut Parser<'i>,
    ) -> Result<Self::AtRule, ParseError<Self::Error>> {
        let (keyword, cond_text, child_collect_hidden) = match prelude {
            SafeAtRulePrelude::Media {
                prelude,
                collect_hidden,
            } => ("media", prelude, collect_hidden),
            SafeAtRulePrelude::Supports(prelude) => {
                ("supports", prelude, false)
            }
        };

        let mut nested_parser = EmailSheetParser {
            hidden_classes: self.hidden_classes,
            depth: self.depth + 1,
            collect_hidden_classes: child_collect_hidden,
        };
        let mut inner_css = String::new();
        for rule in StyleSheetParser::new(input, &mut nested_parser).flatten() {
            inner_css.push_str(&rule);
        }
        if inner_css.is_empty() {
            return Ok(String::new());
        }
        Ok(format!("@{keyword} {cond_text}{{{inner_css}}}"))
    }
}

impl<'i> QualifiedRuleParser<'i> for EmailSheetParser<'_> {
    type Prelude = SafeSelectorPrelude;
    type QualifiedRule = String;
    type Error = ();

    fn parse_prelude(
        &mut self,
        input: &mut Parser<'i>,
    ) -> Result<Self::Prelude, ParseError<Self::Error>> {
        serialize_safe_selector_prelude(input)
    }

    fn parse_block(
        &mut self,
        prelude: Self::Prelude,
        _start: &ParserState,
        input: &mut Parser<'i>,
    ) -> Result<Self::QualifiedRule, ParseError<Self::Error>> {
        let mut decl_parser = EmailDeclParser;
        let mut decls = String::new();
        let mut has_hiding_decl = false;

        for decl in RuleBodyParser::new(input, &mut decl_parser).flatten() {
            if decl.is_hiding {
                has_hiding_decl = true;
            }
            if !decls.is_empty() {
                decls.push(';');
            }
            decl.write_into(&mut decls);
        }

        if decls.is_empty() {
            return Ok(String::new());
        }
        if self.collect_hidden_classes && has_hiding_decl {
            for cls in prelude.classes {
                self.hidden_classes.insert(cls);
            }
        }
        Ok(format!("{}{{{decls}}}", prelude.selector))
    }
}

fn serialize_safe_media_prelude(
    input: &mut Parser<'_>,
) -> Result<(String, bool), ParseError<()>> {
    let mut out = String::new();
    let mut is_conditional = false;
    let mut pending_ws = false;

    while let Ok(token) = input.next_including_whitespace().cloned() {
        if let Token::WhiteSpace(_) = token {
            if !out.is_empty() {
                pending_ws = true;
            }
            continue;
        }
        if pending_ws && !matches!(token, Token::Comma) {
            out.push(' ');
        }
        pending_ws = false;

        match token {
            Token::Ident(ref id) => {
                let lower = id.to_ascii_lowercase();
                if contains_forbidden_css_word(&lower) {
                    return Err(ParseError::unexpected_token());
                }
                if matches!(
                    lower.as_str(),
                    "min-width"
                        | "max-width"
                        | "width"
                        | "min-height"
                        | "max-height"
                        | "height"
                        | "prefers-color-scheme"
                        | "orientation"
                        | "hover"
                        | "pointer"
                ) {
                    is_conditional = true;
                }
                token
                    .to_css(&mut out)
                    .map_err(|_| ParseError::unexpected_token())?;
            }
            Token::ParenthesisBlock => {
                is_conditional = true;
                let (inner, _) =
                    input.parse_nested_block(serialize_safe_media_prelude)?;
                let _ = write!(out, "({inner})");
            }
            Token::Colon
            | Token::Comma
            | Token::Delim('/')
            | Token::Number { .. }
            | Token::Dimension { .. }
            | Token::Percentage { .. } => {
                token
                    .to_css(&mut out)
                    .map_err(|_| ParseError::unexpected_token())?;
            }
            _ => return Err(ParseError::unexpected_token()),
        }
    }

    let trimmed = out.trim().to_owned();
    if trimmed.is_empty() || contains_forbidden_css_markup(&trimmed) {
        return Err(ParseError::unexpected_token());
    }
    Ok((trimmed, is_conditional))
}

fn serialize_safe_supports_prelude(
    input: &mut Parser<'_>,
) -> Result<String, ParseError<()>> {
    let mut out = String::new();
    let mut pending_ws = false;

    while let Ok(token) = input.next_including_whitespace().cloned() {
        if let Token::WhiteSpace(_) = token {
            if !out.is_empty() {
                pending_ws = true;
            }
            continue;
        }
        if pending_ws && !matches!(token, Token::Comma) {
            out.push(' ');
        }
        pending_ws = false;

        match token {
            Token::ParenthesisBlock => {
                let inner = input
                    .parse_nested_block(serialize_safe_supports_prelude)?;
                let _ = write!(out, "({inner})");
            }
            Token::Ident(_)
            | Token::Colon
            | Token::Comma
            | Token::Number { .. }
            | Token::Dimension { .. }
            | Token::Percentage { .. }
            | Token::Hash(_)
            | Token::IDHash(_)
            | Token::Delim('-' | '/') => {
                if let Token::Ident(ref id) = token
                    && contains_forbidden_css_word(&id.to_ascii_lowercase())
                {
                    return Err(ParseError::unexpected_token());
                }
                token
                    .to_css(&mut out)
                    .map_err(|_| ParseError::unexpected_token())?;
            }
            _ => return Err(ParseError::unexpected_token()),
        }
    }

    let trimmed = out.trim().to_owned();
    if trimmed.is_empty() || contains_forbidden_css_markup(&trimmed) {
        return Err(ParseError::unexpected_token());
    }
    Ok(trimmed)
}

fn serialize_safe_selector_prelude(
    input: &mut Parser<'_>,
) -> Result<SafeSelectorPrelude, ParseError<()>> {
    let mut out = String::new();
    let mut classes = Vec::new();
    serialize_selector_tokens(input, &mut out, &mut classes)?;
    let selector = out.trim().to_owned();
    if selector.is_empty() || contains_forbidden_css_markup(&selector) {
        return Err(ParseError::unexpected_token());
    }
    Ok(SafeSelectorPrelude { selector, classes })
}

fn serialize_selector_tokens(
    input: &mut Parser<'_>,
    out: &mut String,
    classes: &mut Vec<String>,
) -> Result<(), ParseError<()>> {
    let mut pending_ws = false;
    let mut prev_was_dot = false;

    while let Ok(token) = input.next_including_whitespace().cloned() {
        if let Token::WhiteSpace(_) = token {
            if !out.is_empty() {
                pending_ws = true;
            }
            prev_was_dot = false;
            continue;
        }
        if pending_ws && !matches!(token, Token::Comma) {
            out.push(' ');
        }
        pending_ws = false;

        match token {
            Token::AtKeyword(_)
            | Token::UnquotedUrl(_)
            | Token::BadUrl(_)
            | Token::BadString(_)
            | Token::CurlyBracketBlock
            | Token::CloseParenthesis
            | Token::CloseSquareBracket
            | Token::CloseCurlyBracket
            | Token::Delim('<') => return Err(ParseError::unexpected_token()),
            Token::Delim('.') => {
                prev_was_dot = true;
                out.push('.');
            }
            Token::Ident(ref id) => {
                let lower = id.to_ascii_lowercase();
                if contains_forbidden_css_word(&lower) {
                    return Err(ParseError::unexpected_token());
                }
                if prev_was_dot {
                    classes.push(id.to_string());
                }
                prev_was_dot = false;
                token
                    .to_css(out)
                    .map_err(|_| ParseError::unexpected_token())?;
            }
            Token::Function(ref fn_name) => {
                prev_was_dot = false;
                let lower = fn_name.to_ascii_lowercase();
                if !SAFE_SELECTOR_FUNCTIONS.contains(&lower.as_str()) {
                    return Err(ParseError::unexpected_token());
                }
                let inner = input.parse_nested_block(|nested| {
                    let mut buf = String::new();
                    serialize_selector_tokens(nested, &mut buf, classes)?;
                    Ok(buf)
                })?;
                let _ = write!(out, "{lower}({inner})");
            }
            Token::ParenthesisBlock => {
                prev_was_dot = false;
                let inner = input.parse_nested_block(|nested| {
                    let mut buf = String::new();
                    serialize_selector_tokens(nested, &mut buf, classes)?;
                    Ok(buf)
                })?;
                let _ = write!(out, "({inner})");
            }
            Token::SquareBracketBlock => {
                prev_was_dot = false;
                let inner =
                    input.parse_nested_block(serialize_attr_selector_block)?;
                let _ = write!(out, "[{inner}]");
            }
            Token::QuotedString(ref s) => {
                prev_was_dot = false;
                if contains_forbidden_css_string(s) {
                    return Err(ParseError::unexpected_token());
                }
                token
                    .to_css(out)
                    .map_err(|_| ParseError::unexpected_token())?;
            }
            _ => {
                prev_was_dot = false;
                token
                    .to_css(out)
                    .map_err(|_| ParseError::unexpected_token())?;
            }
        }
    }
    Ok(())
}

fn serialize_attr_selector_block(
    input: &mut Parser<'_>,
) -> Result<String, ParseError<()>> {
    let mut out = String::new();
    let mut pending_ws = false;
    while let Ok(token) = input.next_including_whitespace() {
        if let Token::WhiteSpace(_) = token {
            if !out.is_empty() {
                pending_ws = true;
            }
            continue;
        }
        if pending_ws {
            out.push(' ');
        }
        pending_ws = false;
        match token {
            Token::Ident(_)
            | Token::Delim('=')
            | Token::IncludeMatch
            | Token::DashMatch
            | Token::PrefixMatch
            | Token::SuffixMatch
            | Token::SubstringMatch => {
                token
                    .to_css(&mut out)
                    .map_err(|_| ParseError::unexpected_token())?;
            }
            Token::QuotedString(s) => {
                if contains_forbidden_css_string(s) {
                    return Err(ParseError::unexpected_token());
                }
                token
                    .to_css(&mut out)
                    .map_err(|_| ParseError::unexpected_token())?;
            }
            _ => return Err(ParseError::unexpected_token()),
        }
    }
    Ok(out)
}
