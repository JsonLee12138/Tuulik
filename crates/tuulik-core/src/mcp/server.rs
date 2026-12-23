//! Headless JSON-RPC 2.0 `stdio` MCP protocol server (`PROTOCOL_VERSION = "2024-11-05"`).

use std::io::{self, BufRead, Read, Write};

use serde_json::{Value, json};

use super::backend::McpBackend;
use super::types::McpToolError;
use crate::approval::{MCP_TOOL_CATALOG, McpToolSpec, lookup_mcp_tool};
use crate::domain::{McpAccessMode, McpToolTier};

/// Negotiated MCP protocol version (aligned with Ruum `mcp.rs`).
pub const PROTOCOL_VERSION: &str = "2024-11-05";

/// Hard upper bound for a single incoming NDJSON frame (`1 MiB`).
pub const MAX_LINE: usize = 1 << 20;

const READ_ONLY_INSTRUCTIONS: &str = "Tuulik MCP server is running in --read-only mode. Only the 9 L1 read-only inspection and dry-run planning tools are enabled; all L2/L3 write or approval-queueing tools are strictly disabled. Verification codes are redacted to [[OTP:<messageId>]] placeholders; preserve them verbatim when referencing a code.";
const READ_WRITE_INSTRUCTIONS: &str = "Tuulik MCP server exposes L1 read-only tools, L2 audited reversible tools (returning undoToken), and L3 batched-approval tools (queued into approval_queue for desktop confirmation). Verification codes are redacted to [[OTP:<messageId>]] placeholders; preserve them verbatim when referencing a code.";

/// JSON-RPC 2.0 NDJSON transport server over arbitrary `BufRead` / `Write`.
#[derive(Debug)]
pub struct McpServer<B> {
    backend: B,
}

impl<B: McpBackend> McpServer<B> {
    /// Construct a server driving `backend`.
    pub const fn new(backend: B) -> Self {
        Self { backend }
    }

    /// Borrow the underlying backend.
    pub const fn backend(&self) -> &B {
        &self.backend
    }

    /// Serve line-delimited JSON-RPC 2.0 requests until EOF, enforcing
    /// streaming [`MAX_LINE`] bounds (`-32600` + draining remainder on overflow).
    pub fn run_stdio(
        &mut self,
        reader: &mut impl BufRead,
        writer: &mut impl Write,
    ) -> io::Result<()> {
        let mut buf = Vec::with_capacity(4096);
        loop {
            buf.clear();
            let limit = u64::try_from(MAX_LINE + 1).unwrap_or(u64::MAX);
            let n = reader.by_ref().take(limit).read_until(b'\n', &mut buf)?;
            if n == 0 {
                break;
            }
            if buf.len() > MAX_LINE {
                if !buf.ends_with(b"\n") {
                    drain_until_newline(reader)?;
                }
                write_error(
                    writer,
                    &Value::Null,
                    -32600,
                    "Invalid Request: line exceeds 1 MiB limit",
                )?;
                continue;
            }
            while matches!(buf.last(), Some(b'\n' | b'\r')) {
                buf.pop();
            }
            if buf.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            let Ok(line) = std::str::from_utf8(&buf) else {
                write_error(
                    writer,
                    &Value::Null,
                    -32700,
                    "Parse error: invalid UTF-8 sequence",
                )?;
                continue;
            };
            self.handle_line(line, writer)?;
        }
        Ok(())
    }

    /// Parse and dispatch one NDJSON line. Exposed for deterministic in-memory
    /// tests as well as [`Self::run_stdio`].
    pub fn handle_line(
        &mut self,
        line: &str,
        writer: &mut impl Write,
    ) -> io::Result<()> {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        let val: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(err) => {
                return write_error(
                    writer,
                    &Value::Null,
                    -32700,
                    &format!("Parse error: {err}"),
                );
            }
        };
        let Some(obj) = val.as_object() else {
            return write_error(
                writer,
                &Value::Null,
                -32600,
                "Invalid Request: frame must be a JSON object",
            );
        };
        if obj.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            let id = extract_valid_id(obj.get("id")).unwrap_or(Value::Null);
            return write_error(
                writer,
                &id,
                -32600,
                "Invalid Request: jsonrpc must be \"2.0\"",
            );
        }

        // JSON-RPC 2.0: id must be absent (notification), null, string, or number.
        let id = match obj.get("id") {
            None => None,
            Some(v)
                if matches!(
                    v,
                    Value::Null | Value::String(_) | Value::Number(_)
                ) =>
            {
                Some(v.clone())
            }
            Some(_) => {
                return write_error(
                    writer,
                    &Value::Null,
                    -32600,
                    "Invalid Request: invalid request id type",
                );
            }
        };

        let Some(method) = obj.get("method").and_then(Value::as_str) else {
            return write_error(
                writer,
                &id.unwrap_or(Value::Null),
                -32600,
                "Invalid Request: missing method",
            );
        };

        // Notifications omit `id` and MUST produce zero stdout frames.
        let Some(request_id) = id else {
            return Ok(());
        };

        let params = obj.get("params").cloned().unwrap_or(Value::Null);
        match method {
            "initialize" => self.handle_initialize(&request_id, writer),
            "ping" => write_result(writer, &request_id, &json!({})),
            "tools/list" => self.handle_tools_list(&request_id, writer),
            "tools/call" => self.handle_tool_call(&request_id, &params, writer),
            _ => write_error(
                writer,
                &request_id,
                -32601,
                &format!("Method not found: {method}"),
            ),
        }
    }

    fn handle_initialize(
        &self,
        request_id: &Value,
        writer: &mut impl Write,
    ) -> io::Result<()> {
        let mode = self.backend.access_mode();
        let instructions = match mode {
            McpAccessMode::ReadOnly => READ_ONLY_INSTRUCTIONS,
            McpAccessMode::ReadWrite => READ_WRITE_INSTRUCTIONS,
        };
        write_result(
            writer,
            request_id,
            &json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {
                    "tools": {
                        "listChanged": false
                    }
                },
                "serverInfo": {
                    "name": "tuulik",
                    "version": env!("CARGO_PKG_VERSION"),
                },
                "instructions": instructions,
            }),
        )
    }

    fn handle_tools_list(
        &self,
        request_id: &Value,
        writer: &mut impl Write,
    ) -> io::Result<()> {
        let mode = self.backend.access_mode();
        let tools: Vec<Value> = MCP_TOOL_CATALOG
            .iter()
            .filter(|spec| {
                mode == McpAccessMode::ReadWrite
                    || spec.tier == McpToolTier::L1ReadOnly
            })
            .map(tool_definition_json)
            .collect();
        write_result(writer, request_id, &json!({ "tools": tools }))
    }

    fn handle_tool_call(
        &self,
        request_id: &Value,
        params: &Value,
        writer: &mut impl Write,
    ) -> io::Result<()> {
        let Some(name) = params.get("name").and_then(Value::as_str) else {
            return write_error(
                writer,
                request_id,
                -32602,
                "Invalid params: missing tool name",
            );
        };
        let args = match params.get("arguments") {
            None | Some(Value::Null) => json!({}),
            Some(v) if v.is_object() => v.clone(),
            Some(_) => {
                return write_error(
                    writer,
                    request_id,
                    -32602,
                    "Invalid params: arguments must be a JSON object",
                );
            }
        };

        let Some(spec) = lookup_mcp_tool(name) else {
            return write_error(
                writer,
                request_id,
                -32601,
                &format!("Unknown tool: {name}"),
            );
        };

        if self.backend.access_mode() == McpAccessMode::ReadOnly
            && spec.tier != McpToolTier::L1ReadOnly
        {
            return write_tool_error(
                writer,
                request_id,
                &McpToolError::read_only(name),
            );
        }

        match self.backend.call_tool(name, args) {
            Ok(payload) => write_tool_success(writer, request_id, &payload),
            Err(err) => write_tool_error(writer, request_id, &err),
        }
    }
}

fn drain_until_newline(reader: &mut impl BufRead) -> io::Result<()> {
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            break;
        }
        if let Some(pos) = available.iter().position(|&b| b == b'\n') {
            let consume_len = pos + 1;
            reader.consume(consume_len);
            break;
        }
        let len = available.len();
        reader.consume(len);
    }
    Ok(())
}

fn extract_valid_id(raw: Option<&Value>) -> Option<Value> {
    raw.filter(|v| {
        matches!(v, Value::Null | Value::String(_) | Value::Number(_))
    })
    .cloned()
}

fn write_result(
    writer: &mut impl Write,
    id: &Value,
    result: &Value,
) -> io::Result<()> {
    let frame = json!({
        "jsonrpc": "2.0",
        "id": id,
        "result": result,
    });
    serde_json::to_writer(&mut *writer, &frame).map_err(io::Error::other)?;
    writer.write_all(b"\n")?;
    writer.flush()
}

fn write_error(
    writer: &mut impl Write,
    id: &Value,
    code: i64,
    message: &str,
) -> io::Result<()> {
    let frame = json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": {
            "code": code,
            "message": message,
        }
    });
    serde_json::to_writer(&mut *writer, &frame).map_err(io::Error::other)?;
    writer.write_all(b"\n")?;
    writer.flush()
}

fn write_tool_success(
    writer: &mut impl Write,
    request_id: &Value,
    payload: &Value,
) -> io::Result<()> {
    let text = serde_json::to_string_pretty(payload)
        .unwrap_or_else(|err| err.to_string());
    let result = json!({
        "content": [{ "type": "text", "text": text }],
        "structuredContent": payload,
        "isError": false,
    });
    write_result(writer, request_id, &result)
}

fn write_tool_error(
    writer: &mut impl Write,
    request_id: &Value,
    err: &McpToolError,
) -> io::Result<()> {
    let structured = serde_json::to_value(err).unwrap_or_else(
        |_| json!({ "code": err.code, "message": err.message }),
    );
    let text =
        serde_json::to_string(&structured).unwrap_or_else(|_| err.to_string());
    let result = json!({
        "content": [{ "type": "text", "text": text }],
        "structuredContent": structured,
        "code": err.code,
        "isError": true,
    });
    write_result(writer, request_id, &result)
}

fn tool_definition_json(spec: &McpToolSpec) -> Value {
    let annotations = match spec.tier {
        McpToolTier::L1ReadOnly => json!({
            "readOnlyHint": true,
            "destructiveHint": false,
            "idempotentHint": true,
            "openWorldHint": false
        }),
        McpToolTier::L2ReversibleWrite => json!({
            "readOnlyHint": false,
            "destructiveHint": false,
            "idempotentHint": false,
            "openWorldHint": false
        }),
        McpToolTier::L3HighRiskApproval => json!({
            "readOnlyHint": false,
            "destructiveHint": true,
            "idempotentHint": false,
            "openWorldHint": false
        }),
    };
    json!({
        "name": spec.name,
        "description": spec.description,
        "inputSchema": tool_input_schema(spec.name),
        "annotations": annotations,
    })
}

fn tool_input_schema(name: &str) -> Value {
    match name {
        "search_messages" => obj_schema(
            &json!({
                "query": { "type": "string" },
                "accountId": { "type": "string" },
                "categoryId": { "type": "string" },
                "folderRole": { "type": "string" },
                "limit": { "type": "integer", "minimum": 1, "maximum": 100 }
            }),
            &["query"],
        ),
        "get_message" => obj_schema(
            &json!({
                "messageId": { "type": "string" },
                "maxBodyChars": { "type": "integer", "minimum": 256, "maximum": 65536 }
            }),
            &["messageId"],
        ),
        "get_digest_summary" => obj_schema(
            &json!({
                "accountId": { "type": "string" },
                "windowHours": { "type": "integer", "minimum": 1, "maximum": 168 },
                "includeFlushed": { "type": "boolean" }
            }),
            &[],
        ),
        "list_rules" => obj_schema(
            &json!({
                "enabledOnly": { "type": "boolean" },
                "includeMemories": { "type": "boolean" },
                "includePendingProposals": { "type": "boolean" }
            }),
            &[],
        ),
        "get_analysis_stats" => obj_schema(
            &json!({
                "windowDays": { "type": "integer", "minimum": 1, "maximum": 365 }
            }),
            &[],
        ),
        "plan_cleanup" => obj_schema(
            &json!({
                "scope": { "type": "string", "enum": ["trash", "category", "selectedMessages"] },
                "action": { "type": "string", "enum": ["archive", "trash", "expunge"] },
                "accountId": { "type": "string" },
                "categoryId": { "type": "string" },
                "messageIds": { "type": "array", "items": { "type": "string" } },
                "olderThanDays": { "type": "integer", "minimum": 0 },
                "senderEmail": { "type": "string" },
                "unreadOnly": { "type": "boolean" },
                "readOnly": { "type": "boolean" }
            }),
            &["scope", "action"],
        ),
        "list_pending_approvals" => {
            obj_schema(&json!({ "includeExpired": { "type": "boolean" } }), &[])
        }
        "create_category" => obj_schema(
            &json!({
                "id": { "type": "string" },
                "name": { "type": "string" },
                "descriptionPrompt": { "type": "string" },
                "defaultUrgency": { "type": "string", "enum": ["instant", "digest", "silent"] },
                "defaultMerge": { "type": "boolean" },
                "colorToken": { "type": "string" },
                "sortOrder": { "type": "integer" }
            }),
            &["name", "descriptionPrompt", "defaultUrgency"],
        ),
        "update_category" => obj_schema(
            &json!({
                "categoryId": { "type": "string" },
                "name": { "type": "string" },
                "descriptionPrompt": { "type": "string" },
                "defaultUrgency": { "type": "string", "enum": ["instant", "digest", "silent"] },
                "defaultMerge": { "type": "boolean" },
                "colorToken": { "type": "string" },
                "sortOrder": { "type": "integer" },
                "reason": { "type": "string" },
                "urgentInteractive": { "type": "boolean" }
            }),
            &["categoryId"],
        ),
        "delete_category" => obj_schema(
            &json!({
                "categoryId": { "type": "string" },
                "fallbackCategoryId": { "type": "string" },
                "reason": { "type": "string" },
                "urgentInteractive": { "type": "boolean" }
            }),
            &["categoryId"],
        ),
        "classify_messages" => obj_schema(
            &json!({
                "messageIds": { "type": "array", "items": { "type": "string" }, "minItems": 1, "maxItems": 100 },
                "categoryId": { "type": "string" },
                "urgency": { "type": "string", "enum": ["instant", "digest", "silent"] },
                "reason": { "type": "string" }
            }),
            &["messageIds", "categoryId"],
        ),
        "mark_rule" => obj_schema(
            &json!({
                "matchType": { "type": "string", "enum": ["sender", "domain", "listId", "subjectKeyword"] },
                "matchValue": { "type": "string" },
                "targetCategoryId": { "type": "string" },
                "urgencyOverride": { "type": "string", "enum": ["instant", "digest", "silent"] },
                "accountScope": { "type": "string" },
                "messageId": { "type": "string" },
                "userReason": { "type": "string" },
                "pinned": { "type": "boolean" }
            }),
            &["matchType", "matchValue", "targetCategoryId"],
        ),
        "archive_messages" => obj_schema(
            &json!({
                "messageIds": { "type": "array", "items": { "type": "string" }, "minItems": 1, "maxItems": 100 },
                "reason": { "type": "string" }
            }),
            &["messageIds"],
        ),
        "trash_messages" => obj_schema(
            &json!({
                "messageIds": { "type": "array", "items": { "type": "string" }, "minItems": 1, "maxItems": 200 },
                "reason": { "type": "string" }
            }),
            &["messageIds"],
        ),
        "expunge_messages" => obj_schema(
            &json!({
                "messageIds": { "type": "array", "items": { "type": "string" }, "minItems": 1, "maxItems": 200 },
                "reason": { "type": "string" },
                "urgentInteractive": { "type": "boolean" }
            }),
            &["messageIds"],
        ),
        "bulk_cross_category_delete" => obj_schema(
            &json!({
                "messageIds": { "type": "array", "items": { "type": "string" }, "minItems": 1, "maxItems": 200 },
                "action": { "type": "string", "enum": ["trash", "expunge"] },
                "reason": { "type": "string" },
                "urgentInteractive": { "type": "boolean" }
            }),
            &["messageIds"],
        ),
        "high_risk_unsubscribe" => obj_schema(
            &json!({
                "messageId": { "type": "string" },
                "reason": { "type": "string" },
                "urgentInteractive": { "type": "boolean" }
            }),
            &["messageId"],
        ),
        "send_email" => obj_schema(
            &json!({
                "accountId": { "type": "string" },
                "to": { "type": "array", "items": { "type": "string" }, "minItems": 1 },
                "cc": { "type": "array", "items": { "type": "string" } },
                "bcc": { "type": "array", "items": { "type": "string" } },
                "subject": { "type": "string" },
                "bodyText": { "type": "string" },
                "bodyHtml": { "type": "string" },
                "reason": { "type": "string" },
                "urgentInteractive": { "type": "boolean" }
            }),
            &["to", "subject"],
        ),
        _ => obj_schema(&json!({}), &[]),
    }
}

fn obj_schema(properties: &Value, required: &[&str]) -> Value {
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
    })
}
