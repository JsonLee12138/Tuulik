# MCP 发信、A2UI 渲染、AI Token 与前台更新检测 — QA 业务测试用例规格

- **Status**: `Verified`（17 条用例 `TC-001`..`TC-017`、`staff-gatekeeper` 复核阻塞项修复、Rust `cargo xtask ci` 与前端 CI/构建均已通过）
- **Module**: `mcp-send-a2ui-tokens-updater`
- **Scope**:
  1. MCP 新增 `send_email` 工具（ADR-002 L3 人工确认 + 锁外 SMTP 发送）
  2. A2UI v1.0 Catalog 降低严格性 + `Text`/`Button` 富文本与组件覆盖 + 提示词完善（对应 Sentry `TUULIK-2`、`TUULIK-3`、`TUULIK-4`）
  3. 移除 `AssistantTurnInput` 与 `translate_batch_with_generative_slot` 的默认 `max_output_tokens` 上限
  4. 主窗口启动与置于前台（`WindowEvent::Focused(true)`）触发更新检测（5 分钟节流 + 防并发重入）与 `timeout: 0` 持久化更新 Toast
- **Reference Contracts**:
  - [docs/ARCHITECTURE_DECISIONS.md](file:///Users/jsonlee/Projects/Tuulik/docs/ARCHITECTURE_DECISIONS.md)（ADR-001 ~ ADR-004）
  - [AGENTS.md](file:///Users/jsonlee/Projects/Tuulik/AGENTS.md)（零 `unsafe`、跨端纯净性、Fail-Closed 审批、80 列与契约优先测试）

---

## 测试用例清单

### 模块一：MCP `send_email`（L3 审批队列 + 锁外 SMTP 发送）

| ID | Priority | Method | Scenario | Preconditions | Action & Input | Observable Expected Result | Target Layer |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `TC-001` | P0 | `[EP]` | `tools/list`（ReadWrite）暴露 `send_email` 且单账号省略 `accountId` 可入队审批 | 读写模式 MCP；SQLite 仅配置 1 个邮箱账号；`gui_session_available = true` | 1) 调用 `tools/list`；2) 调用 `tools/call` `send_email`（含 `to`、`subject`、`bodyText`，省略 `accountId`） | `tools/list` 包含 `send_email` 且 schema 覆盖 `to`/`subject`/`bodyText`/`bodyHtml`/`cc`/`bcc`/`accountId`/`reason`/`urgentInteractive`；调用后返回 `queued = true`、`kind = "sendEmail"`、`status = "urgentReviewPrompted"`；`approval_queue` 新增 `kind = "send_email"`、`status = "pending_batch_review"` 记录并写入审计日志 | Boundary Integration (Rust) |
| `TC-002` | P0 | `[EP]` | 在桌面端批准 `SendEmail` 提案后，在 SQLite 锁外调用 SMTP 发送并终态落库 | `approval_queue` 中存在 `mcp_client` 创建的 `send_email` 提案；`IpcDispatcher` 注入桩 `SendMailExecutor` | 调用 `IpcDispatcher::resolve_approval_batch`（`approved = true`） | 桩 `SendMailExecutor` 收到正确的 `account_id`/`to`/`cc`/`bcc`/`subject`/`body_text`/`body_html` 且仅执行 1 次；提案状态更新为 `executed`；写入 `send_email` 审计日志（含 `rfcMessageId`）；返回 `BatchApprovalResultStatus::Executed` | Boundary Integration (Rust) |
| `TC-003` | P0 | `[NEG]` | `--read-only` 拒绝 `send_email` 及多账号/非法参数校验拒绝 | SQLite 配置 2 个账号；分别在 ReadOnly 与 ReadWrite 模式测试 | 1) ReadOnly 下调用 `send_email`；2) 多账号 ReadWrite 省略 `accountId`；3) 传入空 `to`、非法邮箱、空 `subject`、空 `bodyText`+`bodyHtml` | 1) 返回 `READ_ONLY_MODE`；2) 返回 `INVALID_PARAMS`；3) 全部返回 `INVALID_PARAMS`；以上场景均未在 `approval_queue` 新增任何记录 | Boundary Integration (Rust) |
| `TC-004` | P0 | `[NEG][HOLDOUT]` | 邮件头注入防护、直调核心 Fail-Closed、拒绝不发信及 SMTP 失败保活重试 | `approval_queue` 存在合法 `send_email` 提案与注入桩 `SendMailExecutor`（可配置返回 Err） | a) `to`/`cc`/`bcc`/`subject` 含 `\r` 或 `\n` 调用 `send_email`；b) 直接调用 `Storage::apply_approved_proposal_atomic`；c) 拒绝提案（`approved = false`）；d) `SendMailExecutor` 返回错误时批准提案 | a) 入队阶段拒绝并无审批行落库；b) 直接核心路径返回 `Failed`（Fail-Closed）；c) 状态变为 `rejected` 且 `SendMailExecutor` 调用次数为 0；d) 提案保持 `pending_batch_review` 并写入 `send_email:failed` 审计记录，绝不误标为 `executed` | Boundary Integration (Rust) |
| `TC-005` | P1 | `[ST]` | `urgentInteractive = false` / Headless 降级排队及小助手 A2UI Action 路由 | SQLite 含 1 个账号；`AssistantRuntime` 已启动 | 1) 以 `urgentInteractive = false` 或 `gui_session_available = false` 调用 `send_email`；2) 调用 `AssistantRuntime::execute_assistant_a2ui_action("send_email", ...)` | 1) 返回 `status = "queuedForReview"` 且 `downgraded_urgent_interactive` 按预期置位；2) 严格落入 `approval_queue`（不静默发信），返回 `status = "queued_for_approval"` 并发出 `ApprovalReviewRequested` 事件 | Boundary Integration (Rust) |

### 模块二：A2UI Catalog 降低严格性 + 富文本/Button 渲染 + Prompt

| ID | Priority | Method | Scenario | Preconditions | Action & Input | Observable Expected Result | Target Layer |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `TC-006` | P0 | `[EP]` | `Text` 支持 `h1`–`h5`/`caption`/`body`、未知多余字段透传与富文本 Markdown 渲染（`TUULIK-2`） | 挂载 `A2uiSurfaceHost` | 渲染含 `Text { variant: "h3", text: "标题", style: "bold", usageHint: "title" }` 与 `Text { variant: "body", text: "**加粗**\n- 列表\n[示例](https://example.com) [[OTP:msg-otp-9]]", extraField: true }` 的 A2UI Surface | 不触发 Zod 校验失败也不上报诊断错误；`<h3>` 正常渲染「标题」；`body` 经 `AssistantMarkdown` 渲染 `<strong>`、`<li>`、`<a>` 与脱敏 OTP 芯片，而非被降级为纯文本 `<span>` | Boundary Integration (Web) |
| `TC-007` | P0 | `[EP]` | `Button` 同时兼容标准 v1.0 结构与常见模型简写并派发 Host Action（`TUULIK-3`、`TUULIK-4`） | 挂载 `A2uiSurfaceHost`，注入 `onOpenComposeDraft` 与 mock `executeAssistantA2uiAction` | 渲染并依次点击：a) 标准 `child` ID + `action: { event: { name, context } }`；b) 仅 `label` + 字符串 `action: "open_compose_draft"` + `actionContext`；c) `text` + 扁平 `action: { name, context }`；d) `actionName` + `actionContext` | 全部按钮均正常渲染文字且不报 Zod 错误；点击分别触发对应的 `onOpenComposeDraft` 或 `executeAssistantA2uiAction` | Boundary Integration (Web) |
| `TC-008` | P0 | `[NEG]` | 放宽 Catalog 后仍保持安全白名单与无 PII 细粒度诊断 | 挂载 `A2uiSurfaceHost` 并监听 `reportDiagnosticEvent` | 1) 传入含 `Script`/`Iframe`/`Html` 的 Surface；2) `Text` Markdown 中嵌入 `<script>alert(1)</script>`；3) 调用 `extractA2uiValidationMeta` 解析含 `unrecognized_keys` 与 `invalid_enum_value` 的错误串 | 1) 非白名单组件仍被拒绝、DOM 为空；2) DOM 中不存在 `<script>` 元素；3) 提取出 `unrecognized_keys` 与 `invalid_enum_value` 且不含 payload 原文 | Boundary Integration (Web) |
| `TC-009` | P1 | `[BVA][HOLDOUT]` | 确定性 Rust Surface（含 `variant: "h3"`）与 v1.0 `Tabs.tabs` 扁平化跨端渲染 | Rust 生成 `build_cleanup_plan_surface`/`build_rule_proposal_surface`/`build_search_results_surface`；构造含内联 `tabs[*].child` 的 A2UI 消息 | 1) 在 Rust 校验 `tabs` 并于 Web `A2uiSurfaceHost` 渲染 3 个确定性 Surface；2) 校验 `Tabs` 扁平化结果 | 3 个确定性 Surface 均通过并在页面渲染 `<h3>` 标题与可点击按钮；`Tabs.tabs[*].child` 内联组件对象被正确拍平为字符串 ID 且通过双端校验 | Boundary Integration (Rust + Web) |
| `TC-010` | P1 | `[EP]` | 小助手系统提示词包含 `Text`/`Button` v1.0 规范、`ActionConfirm` 引导及 `send_email` | 构造默认 `AssistantContextInput` | 调用 `build_assistant_context_prompt` | `system_prompt` 包含 `h1`/`h3`/`body`/`caption` 说明、Markdown 支持、`Button` 的 `child` 与 `action` 对象格式、优先 `ActionConfirm` 提示以及 `send_email` | Pure Unit (Rust) |

### 模块三：移除 AI `max_tokens` 默认限制

| ID | Priority | Method | Scenario | Preconditions | Action & Input | Observable Expected Result | Target Layer |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `TC-011` | P0 | `[EP]` | `AssistantTurnInput::new` 默认不设 `max_output_tokens` 上限 | 无 | 调用 `AssistantTurnInput::new("sys", "user")` | `input.max_output_tokens == None`（不再硬编码 `Some(2048)`） | Pure Unit (Rust) |
| `TC-012` | P0 | `[EP]` | `translate_batch_with_generative_slot` 默认不设 `max_output_tokens` 上限 | 注入记录请求的桩 `GenerativeSlot` | 调用 `translate_batch_with_generative_slot` | 传入槽位的 `StructuredPromptRequest.max_output_tokens == None`（不再估算并限制 `256..4096`） | Boundary Integration (Rust) |
| `TC-013` | P1 | `[NEG][HOLDOUT]` | OpenAI 兼容端到端请求体不包含 `max_tokens` 字段 | 启动本地回环 Mock HTTP 服务记录原始请求体 | 使用 `AssistantTurnInput::new` 调用 `run_assistant_turn_async`（OpenAI-Compatible） | 捕获到的 HTTP JSON 请求体**不含** `"max_tokens"` 键，且正常返回助手正文 | Boundary Integration (Rust) |

### 模块四：前台版本检测实时性 + 持久化 Toast 提示

| ID | Priority | Method | Scenario | Preconditions | Action & Input | Observable Expected Result | Target Layer |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `TC-014` | P0 | `[DT]` | 前台自动检测节流与并发防重入策略（5 分钟冷却） | 创建 `AppUpdateManager` | 依次测试：首次检查、冷却期内（<300s）、超冷却期（>=300s）、`auto_check=false`、`disabled=true`、已有检查进行中、下载进行中、已下载待安装 | 首次与 `>=300s` 返回 `Some(guard)`；其余条件全部返回 `None`；`guard` drop 后允许下次合规检查 | Boundary Integration (Rust) |
| `TC-015` | P0 | `[EP]` | 发现未跳过的新版本时弹出 `timeout: 0` 持久化 Toast 并支持一键打开更新弹窗 | 渲染 `AppUpdateDialog` 与 `Toaster`（`AppProviders`） | 触发 `applyAvailableUpdateEvent(dto)` | 调用/渲染 `timeout: 0`、`id = "app-update-available-<version>"` 的持久化 Toast（含新版本号与「立即更新」按钮）；点击按钮后关闭 Toast 并打开 `AppUpdateDialog` | Boundary Integration (Web) |
| `TC-016` | P0 | `[ST]` | 持久化 Toast 去重、同版本关闭抑制、新版本重弹与弹窗/跳过清理 | 渲染 `AppUpdateDialog` 与 `Toaster` | 1) 连续两次推送 `1.5.0`；2) 手动关闭 `1.5.0` Toast 后再次推送 `1.5.0`；3) 推送 `1.6.0`；4) 打开更新弹窗或跳过 `1.6.0` | 同版本不重复弹出多个 Toast；手动关闭后本会话对 `1.5.0` 不再重弹；新版本 `1.6.0` 重新弹出持久化 Toast；打开弹窗或跳过后对应 Toast 自动关闭 | Boundary Integration (Web) |
| `TC-017` | P1 | `[NEG][HOLDOUT]` | 已跳过/无更新版本绝不弹 Toast；失败的前台检查仍受 300s 冷却节流 | `AppUpdateManager` 与 `AppUpdateDialog` 测试环境 | 1) Web 推送 `skippedByUser: true` 或 `updateAvailable: false`；2) Rust 获取前台检查 guard 后不更新 `last_checked_at_secs`（模拟离线失败），立即于 60s 后再次尝试 | 1) 零更新 Toast 弹出；2) 60s 内再次调用 `try_begin_foreground_auto_check` 返回 `None`，300s 后恢复 `Some(guard)` | Boundary Integration (Rust + Web) |

---

## 覆盖率统计（Coverage Summary）

| 指标 | 统计 | 门禁要求 |
| --- | --- | --- |
| 总用例数 | **17 条**（P0: 11 条，P1: 6 条） | — |
| 正常路径 `[EP]` | 6 条（35.3%） | — |
| 非正常路径 `[BVA]/[ST]/[DT]/[NEG]` | **11 条（64.7%）** | `>= 40%` ✅ |
| 隐藏验证集 `[HOLDOUT]` | **4 条**（`TC-004`、`TC-009`、`TC-013`、`TC-017`） | Phase 2 隔离，Phase 4 执行 |
| 分层分布 | Rust 边界集成 8 / Web 边界集成 5 / Rust+Web 混合 2 / Pure Unit 2 | 契约优先、边界集成主导 ✅ |
