//! A2UI v1.0 declarative surface builders and strict allowlist validator
//! (`tuulik-core::a2ui`).
//!
//! Ensures agents can emit structured interactive cards without shipping
//! executable code or bypassing Tuulik's L3 approval gate.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// Current A2UI protocol version supported by Tuulik.
pub const A2UI_PROTOCOL_VERSION: &str = "1.0";

/// Basic v1.0 catalog ID referenced by Tuulik deterministic surfaces.
pub const A2UI_BASIC_CATALOG_ID: &str =
    "https://a2ui.org/specification/v1_0/catalogs/basic/catalog.json";

/// Tuulik custom v1.0 catalog ID extending basic layout components with
/// domain-specific interactive cards (`EmailCard`, `ActionConfirm`, `RuleForm`,
/// `OtpChip`, `Badge`).
pub const A2UI_TUULIK_CATALOG_ID: &str =
    "https://tuulik.app/a2ui/v1/catalog.json";

/// Maximum nesting depth allowed when flattening model-emitted component trees.
const MAX_A2UI_NESTING_DEPTH: usize = 8;

/// Maximum number of components allowed per A2UI surface after flattening.
const MAX_A2UI_COMPONENTS_PER_SURFACE: usize = 50;

/// Strict allowlist of permitted A2UI v1.0 component names (basic catalog +
/// Tuulik trusted domain components, keeping `Badge` as alias of `StatusBadge`).
pub const ALLOWED_A2UI_COMPONENTS: &[&str] = &[
    "Column",
    "Row",
    "Card",
    "Text",
    "Button",
    "Divider",
    "List",
    "Icon",
    "Tabs",
    "Badge",
    "StatusBadge",
    "TextField",
    "CheckBox",
    "ChoicePicker",
    "DateTimeInput",
    "Slider",
    "Modal",
    "EmailCard",
    "ActionConfirm",
    "RuleForm",
    "OtpChip",
];

/// Validated A2UI v1.0 surface payload ready to persist or stream to clients.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct A2uiSurfacePayload {
    pub surface_id: String,
    pub messages: Vec<Value>,
}

/// Deterministically build an A2UI v1.0 interactive surface for a cleanup plan
/// (`plan_cleanup`).
#[must_use]
pub fn build_cleanup_plan_surface(
    surface_id: &str,
    title: &str,
    affected_count: usize,
    action: &str,
    message_ids: &[String],
) -> A2uiSurfacePayload {
    let (action_label, action_cn) = match action {
        "expunge" => ("提交彻底删除审批", "彻底删除"),
        "trash" => ("移入回收站", "移入回收站"),
        _ => ("归档所选邮件", "归档"),
    };
    let messages = vec![
        json!({
            "version": A2UI_PROTOCOL_VERSION,
            "createSurface": {
                "surfaceId": surface_id,
                "catalogId": A2UI_BASIC_CATALOG_ID,
            }
        }),
        json!({
            "version": A2UI_PROTOCOL_VERSION,
            "updateComponents": {
                "surfaceId": surface_id,
                "components": [
                    { "id": "root", "component": "Card", "child": "body" },
                    { "id": "body", "component": "Column", "children": ["title", "meta", "cta"] },
                    { "id": "title", "component": "Text", "text": { "@path": "/title" }, "variant": "h3" },
                    { "id": "meta", "component": "Text", "text": { "@path": "/summary" } },
                    {
                        "id": "cta",
                        "component": "Button",
                        "child": "cta_label",
                        "action": {
                            "event": {
                                "name": "cleanup_confirm",
                                "context": {
                                    "action": action,
                                    "messageIds": message_ids,
                                    "title": title,
                                }
                            }
                        }
                    },
                    { "id": "cta_label", "component": "Text", "text": action_label }
                ]
            }
        }),
        json!({
            "version": A2UI_PROTOCOL_VERSION,
            "updateDataModel": {
                "surfaceId": surface_id,
                "path": "/",
                "value": {
                    "title": title,
                    "summary": format!("共影响 {affected_count} 封邮件 · 操作：{action_cn}"),
                    "affectedCount": affected_count,
                    "action": action,
                }
            }
        }),
    ];
    A2uiSurfacePayload {
        surface_id: surface_id.to_owned(),
        messages,
    }
}

/// Deterministically build an A2UI v1.0 interactive surface for a triage rule
/// proposal (`mark_rule` / rule suggestion).
#[must_use]
pub fn build_rule_proposal_surface(
    surface_id: &str,
    match_type: &str,
    match_value: &str,
    target_category_id: &str,
    urgency: &str,
) -> A2uiSurfacePayload {
    let match_type_cn = match match_type {
        "sender" => "发件人",
        "domain" => "域名",
        "subject_keyword" | "subjectKeyword" => "主题关键词",
        other => other,
    };
    let urgency_cn = match urgency {
        "instant" => "即时提醒",
        "digest" => "定时汇总",
        "silent" => "静默归档",
        other => other,
    };
    let messages = vec![
        json!({
            "version": A2UI_PROTOCOL_VERSION,
            "createSurface": {
                "surfaceId": surface_id,
                "catalogId": A2UI_BASIC_CATALOG_ID,
            }
        }),
        json!({
            "version": A2UI_PROTOCOL_VERSION,
            "updateComponents": {
                "surfaceId": surface_id,
                "components": [
                    { "id": "root", "component": "Card", "child": "body" },
                    { "id": "body", "component": "Column", "children": ["title", "detail", "apply"] },
                    { "id": "title", "component": "Text", "text": { "@path": "/title" }, "variant": "h3" },
                    { "id": "detail", "component": "Text", "text": { "@path": "/detail" } },
                    {
                        "id": "apply",
                        "component": "Button",
                        "child": "apply_label",
                        "action": {
                            "event": {
                                "name": "rule_apply",
                                "context": {
                                    "matchType": match_type,
                                    "matchValue": match_value,
                                    "targetCategoryId": target_category_id,
                                    "urgency": urgency,
                                }
                            }
                        }
                    },
                    { "id": "apply_label", "component": "Text", "text": "应用此分类规则" }
                ]
            }
        }),
        json!({
            "version": A2UI_PROTOCOL_VERSION,
            "updateDataModel": {
                "surfaceId": surface_id,
                "path": "/",
                "value": {
                    "title": format!("规则建议：{match_value}"),
                    "detail": format!("匹配 {match_type_cn} → 分类 {target_category_id}（{urgency_cn}）"),
                }
            }
        }),
    ];
    A2uiSurfacePayload {
        surface_id: surface_id.to_owned(),
        messages,
    }
}

/// Deterministically build an A2UI v1.0 interactive surface summarizing search
/// hits (`search_messages`).
#[must_use]
pub fn build_search_results_surface(
    surface_id: &str,
    query: &str,
    items: &[(String, String, String)],
) -> A2uiSurfacePayload {
    let mut children = Vec::with_capacity(items.len() + 1);
    children.push("heading".to_owned());
    let mut components = vec![json!({
        "id": "heading",
        "component": "Text",
        "text": { "@path": "/heading" },
        "variant": "h3"
    })];
    for (idx, (msg_id, subject, sender)) in items.iter().take(5).enumerate() {
        let cid = format!("hit_{idx}");
        let lbl_id = format!("hit_label_{idx}");
        children.push(cid.clone());
        components.push(json!({
            "id": cid,
            "component": "Button",
            "child": lbl_id,
            "action": {
                "event": {
                    "name": "open_message",
                    "context": { "messageId": msg_id }
                }
            }
        }));
        components.push(json!({
            "id": lbl_id,
            "component": "Text",
            "text": format!("{subject} · {sender}")
        }));
    }
    components.insert(
        0,
        json!({ "id": "body", "component": "Column", "children": children }),
    );
    components.insert(
        0,
        json!({ "id": "root", "component": "Card", "child": "body" }),
    );
    let messages = vec![
        json!({
            "version": A2UI_PROTOCOL_VERSION,
            "createSurface": {
                "surfaceId": surface_id,
                "catalogId": A2UI_BASIC_CATALOG_ID,
            }
        }),
        json!({
            "version": A2UI_PROTOCOL_VERSION,
            "updateComponents": {
                "surfaceId": surface_id,
                "components": components,
            }
        }),
        json!({
            "version": A2UI_PROTOCOL_VERSION,
            "updateDataModel": {
                "surfaceId": surface_id,
                "path": "/",
                "value": {
                    "heading": format!("检索结果「{query}」（共 {} 封）", items.len()),
                }
            }
        }),
    ];
    A2uiSurfacePayload {
        surface_id: surface_id.to_owned(),
        messages,
    }
}

fn component_type_snake(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    for (idx, ch) in name.chars().enumerate() {
        if ch.is_ascii_uppercase() {
            if idx > 0 {
                out.push('_');
            }
            out.push(ch.to_ascii_lowercase());
        } else if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_');
    if trimmed.is_empty() {
        "component".to_owned()
    } else if trimmed.starts_with(|c: char| c.is_ascii_digit()) {
        format!("item_{trimmed}")
    } else {
        trimmed.to_owned()
    }
}

fn is_valid_uax31_ascii_id(id: &str) -> bool {
    let mut chars = id.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn normalize_raw_component_id(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 5);
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        return "component".to_owned();
    }
    if out.starts_with(|c: char| c.is_ascii_digit()) {
        format!("item_{out}")
    } else {
        out
    }
}

fn is_inline_component_obj(val: &Value) -> bool {
    val.as_object()
        .and_then(|obj| obj.get("component"))
        .and_then(Value::as_str)
        .is_some()
}

struct A2uiNormalizer {
    flat: Vec<Map<String, Value>>,
    used_ids: HashSet<String>,
    id_map: HashMap<String, String>,
    type_counters: HashMap<String, usize>,
}

impl A2uiNormalizer {
    fn new() -> Self {
        Self {
            flat: Vec::new(),
            used_ids: HashSet::new(),
            id_map: HashMap::new(),
            type_counters: HashMap::new(),
        }
    }

    fn alloc_semantic_id(&mut self, comp_type: &str) -> String {
        let base = component_type_snake(comp_type);
        let counter = self.type_counters.entry(base.clone()).or_insert(0);
        loop {
            *counter = counter.saturating_add(1);
            let candidate = format!("{base}_{counter}");
            if self.used_ids.insert(candidate.clone()) {
                return candidate;
            }
        }
    }

    fn register_id(&mut self, raw_id: Option<&str>, comp_type: &str) -> String {
        let Some(raw) = raw_id.map(str::trim).filter(|s| !s.is_empty()) else {
            return self.alloc_semantic_id(comp_type);
        };
        if let Some(existing) = self.id_map.get(raw) {
            return existing.clone();
        }
        let base = normalize_raw_component_id(raw);
        let mut candidate = base.clone();
        let mut suffix = 2usize;
        while !self.used_ids.insert(candidate.clone()) {
            candidate = format!("{base}_{suffix}");
            suffix = suffix.saturating_add(1);
        }
        self.id_map.insert(raw.to_owned(), candidate.clone());
        candidate
    }

    fn flatten_node(
        &mut self,
        raw: &Map<String, Value>,
        depth: usize,
    ) -> Result<String, String> {
        if depth > MAX_A2UI_NESTING_DEPTH {
            return Err("A2UI component nesting depth exceeds limit".to_owned());
        }
        if self.flat.len() >= MAX_A2UI_COMPONENTS_PER_SURFACE {
            return Err(
                "A2UI surface exceeds maximum component count".to_owned()
            );
        }
        let comp_type = raw
            .get("component")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                "component entry missing `component` name".to_owned()
            })?
            .to_owned();
        if !ALLOWED_A2UI_COMPONENTS.contains(&comp_type.as_str()) {
            return Err(format!("disallowed A2UI component `{comp_type}`"));
        }

        let node_id =
            self.register_id(raw.get("id").and_then(Value::as_str), &comp_type);
        let mut node = Map::new();
        // Reserve a slot to preserve parent ordering cleanly.
        let slot_idx = self.flat.len();
        self.flat.push(Map::new());

        for (key, val) in raw {
            match key.as_str() {
                "id" => {}
                "child" | "trigger" | "content" => {
                    if let Some(child_obj) =
                        val.as_object().filter(|_| is_inline_component_obj(val))
                    {
                        let child_id =
                            self.flatten_node(child_obj, depth + 1)?;
                        node.insert(key.clone(), Value::String(child_id));
                    } else if let Some(s) = val.as_str() {
                        node.insert(key.clone(), Value::String(s.to_owned()));
                    } else {
                        node.insert(key.clone(), val.clone());
                    }
                }
                "children" => {
                    if let Some(arr) = val.as_array() {
                        let mut child_ids = Vec::with_capacity(arr.len());
                        for item in arr {
                            if let Some(child_obj) = item
                                .as_object()
                                .filter(|_| is_inline_component_obj(item))
                            {
                                let child_id =
                                    self.flatten_node(child_obj, depth + 1)?;
                                child_ids.push(Value::String(child_id));
                            } else if let Some(s) = item.as_str() {
                                child_ids.push(Value::String(s.to_owned()));
                            } else {
                                return Err(
                                    "A2UI children entry must be string ID or component object"
                                        .to_owned(),
                                );
                            }
                        }
                        if comp_type == "Card" {
                            // Repair Card misused with `children: [...]`.
                            if child_ids.len() == 1 {
                                if let Some(single) =
                                    child_ids.into_iter().next()
                                {
                                    node.insert("child".to_owned(), single);
                                }
                            } else if !child_ids.is_empty() {
                                let col_id = self.alloc_semantic_id("Column");
                                let mut col = Map::new();
                                col.insert(
                                    "id".to_owned(),
                                    Value::String(col_id.clone()),
                                );
                                col.insert(
                                    "component".to_owned(),
                                    Value::String("Column".to_owned()),
                                );
                                col.insert(
                                    "children".to_owned(),
                                    Value::Array(child_ids),
                                );
                                if self.flat.len()
                                    >= MAX_A2UI_COMPONENTS_PER_SURFACE
                                {
                                    return Err(
                                        "A2UI surface exceeds maximum component count"
                                            .to_owned(),
                                    );
                                }
                                self.flat.push(col);
                                node.insert(
                                    "child".to_owned(),
                                    Value::String(col_id),
                                );
                            }
                        } else {
                            node.insert(
                                "children".to_owned(),
                                Value::Array(child_ids),
                            );
                        }
                    } else if let Some(tpl) = val.as_object() {
                        // Preserve A2UI v1.0 template object `{ componentId, path }`.
                        node.insert(
                            "children".to_owned(),
                            Value::Object(tpl.clone()),
                        );
                    } else {
                        node.insert(key.clone(), val.clone());
                    }
                }
                "tabItems" | "tabs" => {
                    if let Some(items) = val.as_array() {
                        let mut next_items = Vec::with_capacity(items.len());
                        for item in items {
                            if let Some(item_obj) = item.as_object() {
                                let mut cloned = item_obj.clone();
                                if let Some(child_val) = item_obj.get("child")
                                    && is_inline_component_obj(child_val)
                                    && let Some(child_obj) =
                                        child_val.as_object()
                                {
                                    let cid = self
                                        .flatten_node(child_obj, depth + 1)?;
                                    cloned.insert(
                                        "child".to_owned(),
                                        Value::String(cid),
                                    );
                                }
                                next_items.push(Value::Object(cloned));
                            } else {
                                next_items.push(item.clone());
                            }
                        }
                        node.insert(key.clone(), Value::Array(next_items));
                    } else {
                        node.insert(key.clone(), val.clone());
                    }
                }
                _ => {
                    // Never rewrite business fields (`messageId`, `actionContext`, etc.).
                    node.insert(key.clone(), val.clone());
                }
            }
        }

        node.insert("id".to_owned(), Value::String(node_id.clone()));
        if let Some(slot) = self.flat.get_mut(slot_idx) {
            *slot = node;
        }
        Ok(node_id)
    }

    fn rewrite_tree_refs(&mut self) {
        let id_map_snapshot = self.id_map.clone();
        let remap = |raw: &str| -> String {
            id_map_snapshot
                .get(raw.trim())
                .cloned()
                .unwrap_or_else(|| normalize_raw_component_id(raw))
        };
        for comp in &mut self.flat {
            for ref_key in ["child", "trigger", "content"] {
                if let Some(child_val) =
                    comp.get(ref_key).and_then(Value::as_str)
                {
                    let mapped = remap(child_val);
                    comp.insert(ref_key.to_owned(), Value::String(mapped));
                }
            }
            if let Some(children_val) = comp.get_mut("children") {
                if let Some(arr) = children_val.as_array_mut() {
                    for entry in arr {
                        if let Some(s) = entry.as_str() {
                            *entry = Value::String(remap(s));
                        }
                    }
                } else if let Some(tpl) = children_val.as_object_mut()
                    && let Some(cid) =
                        tpl.get("componentId").and_then(Value::as_str)
                {
                    let mapped = remap(cid);
                    tpl.insert("componentId".to_owned(), Value::String(mapped));
                }
            }
            for tab_key in ["tabItems", "tabs"] {
                if let Some(items) =
                    comp.get_mut(tab_key).and_then(Value::as_array_mut)
                {
                    for item in items {
                        if let Some(obj) = item.as_object_mut()
                            && let Some(s) =
                                obj.get("child").and_then(Value::as_str)
                        {
                            let mapped = remap(s);
                            obj.insert(
                                "child".to_owned(),
                                Value::String(mapped),
                            );
                        }
                    }
                }
            }
        }
    }
}

/// Normalize and validate a sequence of raw A2UI v1.0 messages against
/// protocol version `"1.0"`, flat adjacency-list structure, readable UAX #31
/// component IDs, and [`ALLOWED_A2UI_COMPONENTS`].
pub fn validate_a2ui_messages(
    messages: &[Value],
) -> Result<Vec<Value>, String> {
    if messages.is_empty() {
        return Err("A2UI message list must not be empty".to_owned());
    }
    let mut has_create = false;
    let mut sanitized = Vec::with_capacity(messages.len());

    for msg in messages {
        let mut obj = msg
            .as_object()
            .ok_or_else(|| "A2UI message must be a JSON object".to_owned())?
            .clone();
        if obj.get("version").and_then(Value::as_str)
            != Some(A2UI_PROTOCOL_VERSION)
        {
            return Err("A2UI message version must be \"1.0\"".to_owned());
        }
        let known_kind = obj.contains_key("createSurface")
            || obj.contains_key("updateComponents")
            || obj.contains_key("updateDataModel")
            || obj.contains_key("deleteSurface");
        if !known_kind {
            return Err("unknown A2UI v1.0 message kind".to_owned());
        }
        if let Some(create) = obj.get("createSurface") {
            let sid = create
                .get("surfaceId")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty());
            if sid.is_none() {
                return Err(
                    "createSurface requires non-empty surfaceId".to_owned()
                );
            }
            has_create = true;
        }
        if let Some(update) = obj
            .get_mut("updateComponents")
            .and_then(Value::as_object_mut)
        {
            let components = update
                .get("components")
                .and_then(Value::as_array)
                .ok_or_else(|| {
                    "updateComponents requires components array".to_owned()
                })?;
            let mut normalizer = A2uiNormalizer::new();
            for comp in components {
                let comp_obj = comp.as_object().ok_or_else(|| {
                    "component entry must be an object".to_owned()
                })?;
                let _ = normalizer.flatten_node(comp_obj, 0)?;
            }
            normalizer.rewrite_tree_refs();
            for comp in &normalizer.flat {
                let id = comp
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "component missing id".to_owned())?;
                if !is_valid_uax31_ascii_id(id) {
                    return Err(format!("invalid A2UI component id `{id}`"));
                }
            }
            let flat_values: Vec<Value> =
                normalizer.flat.into_iter().map(Value::Object).collect();
            update.insert("components".to_owned(), Value::Array(flat_values));
        }
        sanitized.push(Value::Object(obj));
    }

    if !has_create {
        return Err("A2UI surface payload missing createSurface".to_owned());
    }
    Ok(sanitized)
}

/// Extract fenced ```` ```a2ui ```` blocks from assistant Markdown output.
///
/// Returns cleaned Markdown and validated A2UI v1.0 surfaces. Invalid blocks
/// are silently dropped so raw JSON never pollutes chat messages.
#[must_use]
pub fn extract_and_validate_a2ui_blocks(
    raw_text: &str,
) -> (String, Vec<A2uiSurfacePayload>) {
    let mut cleaned = String::with_capacity(raw_text.len());
    let mut surfaces = Vec::new();
    let mut rest = raw_text;

    while let Some(open_pos) = rest.find("```a2ui") {
        if let Some(before) = rest.get(..open_pos) {
            cleaned.push_str(before);
        }
        let after_marker = rest.get(open_pos + "```a2ui".len()..).unwrap_or("");
        let Some(nl_pos) = after_marker.find('\n') else {
            cleaned.push_str(rest.get(open_pos..).unwrap_or(""));
            rest = "";
            break;
        };
        let body_start = after_marker.get(nl_pos + 1..).unwrap_or("");
        let Some(close_pos) = body_start.find("```") else {
            cleaned.push_str(rest.get(open_pos..).unwrap_or(""));
            rest = "";
            break;
        };
        let json_body = body_start.get(..close_pos).unwrap_or("").trim();
        let next_rest = body_start.get(close_pos + 3..).unwrap_or("");

        if let Ok(surface) = parse_a2ui_block(json_body) {
            surfaces.push(surface);
        }
        rest = next_rest;
    }

    cleaned.push_str(rest);
    (cleaned.trim().to_owned(), surfaces)
}

fn parse_a2ui_block(json_body: &str) -> Result<A2uiSurfacePayload, String> {
    let val: Value =
        serde_json::from_str(json_body).map_err(|e| e.to_string())?;
    let list = match val {
        Value::Array(items) => items,
        Value::Object(_) => vec![val],
        _ => return Err("A2UI block must be JSON array or object".to_owned()),
    };
    let validated = validate_a2ui_messages(&list)?;
    let surface_id = validated
        .iter()
        .find_map(|m| {
            m.get("createSurface")
                .and_then(|c| c.get("surfaceId"))
                .and_then(Value::as_str)
                .map(ToOwned::to_owned)
        })
        .ok_or_else(|| "missing surfaceId".to_owned())?;
    Ok(A2uiSurfacePayload {
        surface_id,
        messages: validated,
    })
}
