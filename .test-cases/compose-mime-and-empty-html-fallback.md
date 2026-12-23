# 发信端空 `<p></p>` MIME 修复与读信端空壳 HTML 回退 — QA 业务测试用例规格

- **Status**: `Verified`（`TC-001`..`TC-007` 全量通过，`cargo xtask ci` / `apps/web` CI 与生产构建全绿，`staff-gatekeeper` 复核 `PASS`）
- **Module**: `compose-mime-and-empty-html-fallback`
- **Scope**:
  1. **发信端**：`build_compose_rfc5322` 在 `body_html` 为空或仅为无可见内容空壳（如 `<p></p>`）且 `body_text` 非空时，直接输出纯 `text/plain`（有附件时作为 `multipart/mixed` 首段），不再硬编码生成空 `<p></p>` 的 `text/html` 分支；MCP `send_email` 准备/入队校验归一化空壳 HTML；本地已发送持久化仅在存在可见 HTML 时写入 `body_html`；`ComposeMailDialog` 禁止在 `latestBody.html` 为空时直接插值未转义 `<p>${latestBody.text}</p>`。
  2. **读信端**：`tuulik-core` 新增 `html_has_visible_content` 判定（结合 `strip_html_to_plain_text` 与引号感知的可见 `<img>` 扫描）；`render_message_html_with_options` 净化后若 HTML 不含可见内容，自动回退按纯文本渲染（`is_plaintext = true`），从而在暗色模式下走纯文本暗色样式而非白色圆角 `#tuulik-email-canvas` 框；翻译源 HTML 同步过滤空壳 HTML。
- **Reference Contracts**:
  - [docs/ARCHITECTURE_DECISIONS.md](file:///Users/jsonlee/Projects/Tuulik/docs/ARCHITECTURE_DECISIONS.md)（ADR-001 ~ ADR-004）
  - [AGENTS.md](file:///Users/jsonlee/Projects/Tuulik/AGENTS.md)

---

## 测试用例清单

| ID | Priority | Method | Scenario | Preconditions | Action & Input | Observable Expected Result | Target Layer |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `TC-001` | P0 | `[EP]` | 纯文本发信（无附件、`body_html = ""`）仅发出标准 `text/plain` | 无 | 调用 `build_compose_rfc5322`（`body_text = "你好，测试邮件"`, `body_html = ""`, `attachments = []`）并经 `mail_parser::MessageParser` 与 `parse_rfc5322_message` 解析 | 顶层 `Content-Type` 为 `text/plain; charset=UTF-8`；原始 RFC 5322 不含 `multipart/alternative`、`text/html` 或 `<p></p>`；`body_text(0)` 完整匹配、不含 `PartType::Html` MIME 分支且 `parse_rfc5322_message(...).body_html == None`（注：`mail_parser::body_html(0)` 会对纯文本自动合成 HTML） | Pure Unit (Rust) |
| `TC-002` | P0 | `[EP]` | 纯文本 + 附件发信且 `body_html = "<p></p>"` 空壳时不附带 `text/html` 分支 | 携带二进制附件 | 调用 `build_compose_rfc5322`（`body_text = "请查收附件"`, `body_html = "<p></p>"`, 1 个 PDF 附件）并解析/提取附件 | 顶层为 `multipart/mixed`；不含 `multipart/alternative` 或 `text/html`；`body_text(0)` 完整、不含 `PartType::Html` MIME 分支且 `parse_rfc5322_message(...).body_html == None`；`extract_attachment_from_rfc5322` 字节与文件名原样还原 | Pure Unit (Rust) |
| `TC-003` | P0 | `[EP]` | 富文本 HTML 发信保留 `multipart/alternative` 双分支 | 无 | 调用 `build_compose_rfc5322`（`body_html = "<p>含 <b>加粗</b></p>"` 与仅含 `<img src="cid:logo">` 的 HTML） | 保留 `multipart/alternative`，同时包含 `text/plain` 与 `text/html`；`mail_parser` 正确提取 `body_html(0)` | Pure Unit (Rust) |
| `TC-004` | P0 | `[NEG]` | 读信端遇到空壳 HTML（`<p></p>`、`<div><br>&nbsp;</div>`、`<style>...</style><p>&#8203;</p>`）自动回退纯文本渲染与暗色样式 | 内存 `SQLite` 存入 `body_text` 非空但 `body_html_sanitized` 为空壳的邮件 | 调用 `TuulikService::render_message_html_with_options` 与 `handle_mail_protocol_request("tuulik-mail://localhost/message/<id>?theme=dark")` | `is_plaintext == true`；返回 HTML 含完整转义后的 `body_text`；`tuulik-mail://?theme=dark` 使用暗色纯文本 CSS（`background:#0d0f14;color:#e5e7eb`），不再套用白色 `#tuulik-email-canvas` 卡片背景 | Boundary Integration (Rust) |
| `TC-005` | P0 | `[NEG]` | 仅含合法远程图片的 HTML 保持 HTML 模式；仅含 1×1 追踪像素的 HTML 回退纯文本 | 内存 `SQLite` 存入两封测试邮件 | 1) `<img src="https://cdn.example/banner.png">`；2) `<p><img width="1" height="1" src="https://track.example/p.gif"></p>` 且 `body_text` 非空 | 1) `is_plaintext == false`、`has_remote_images == true` 且含 `data-tuulik-src`；2) 追踪像素被剥离后无可见内容，回退 `is_plaintext == true` 并渲染 `body_text` | Boundary Integration (Rust) |
| `TC-006` | P0 | `[NEG][HOLDOUT]` | 空壳 HTML 且 `body_text` 为空、无附件时被发信校验拒绝；本地已发送不持久化空壳 HTML；前端不插值未转义 HTML | 无 | 1) 空壳 HTML + 空 `body_text` + 无附件调 `build_compose_rfc5322`、`prepare_direct_confirmed_send_email` 及 MCP `send_email` 入队；2) `send_mail` / `compose.rs` 本地已发送写入空壳 `body_html`；3) `ComposeMailDialog` 在 `latestBody.html` 为空时发送含 `<script> & <b>` 的纯文本 | 1) 三处均返回 `Err` 拒绝；2) 本地已发送邮件 `render_message_html_with_options` 返回 `is_plaintext == true`；3) `sendMail` 收到的 `bodyHtml` 为 `""`，`bodyText` 保留原文，不出现未转义 `<p><script> & <b></p>` | Boundary Integration (Rust + Web) |
| `TC-007` | P1 | `[BVA][HOLDOUT]` | `html_has_visible_content` 边界安全判定与纯文本特殊字符端到端往返转义 | 无 | 1) 校验注释内 `<img>`、`<style>` 内 `<img>`、`<imgx>`、零宽字符、大写 `<IMG SRC="cid:1">`；2) 含 `"a < b & c > \"d\""` 的纯文本经 `build_compose_rfc5322` → `parse_rfc5322_message` → `Storage` → `render_message_html_with_options` | 1) 注释/`<style>`/`<imgx>`/零宽字符返回 `false`，`<IMG SRC="cid:1">` 返回 `true`；2) 往返解析不含 `PartType::Html` 且 `env.body_html == None`，渲染 `is_plaintext == true` 且正确转义为 `&lt;` / `&amp;` / `&gt;` 无 XSS | Pure Unit + Integration (Rust) |

- **非快乐路径占比**：4 / 7 = **57.1%**（`>= 40%`，含 2 个 `[HOLDOUT]`：`TC-006`、`TC-007`）。
