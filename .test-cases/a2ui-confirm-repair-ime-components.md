# A2UI 确认直发、AI 修复闭环、IME 输入法防护与全组件宽松渲染 — QA 业务测试用例规格

- **Status**: `Verified`（`TC-001`..`TC-016` 全量通过，`cargo xtask ci` / `apps/web` CI 与生产构建全绿，`staff-gatekeeper` 复核 `PASS`，修复按钮文案固定为 `AI 修复`）
- **Module**: `a2ui-confirm-repair-ime-components`
- **Scope**:
  1. 共享高危确认预览组件（`ActionConfirmPreview`）、A2UI `ActionConfirm` 点击即直发/执行（`confirmedInUi: true`）、错误透出（`extractErrorMessage`）与 `send_email` 多账号/参数宽容归一化
  2. A2UI 动作失败/不支持组件内联错误提示 + `AI 修复` 按钮（Sentry 无 PII 上报 + 本地 `audit_logs` 修复经验记录 + 自动发起修复轮次 + 下次对话提示词与月度蒸馏预防）
  3. UI 基础组件库（`Input` / `Textarea`）默认拦截 IME 组字态 `Enter`（含 macOS WKWebView `keyCode === 229` 及 `compositionend` 同 tick 竞态），并补齐其余特殊输入框与全局快捷键
  4. A2UI 全部 21 个安全受支持组件统一免 Zod 严校验（修复 Sentry `TUULIK-5` 及同类隐雷）+ 不支持组件显式报错与上报 Sentry（不引入 `rehype-raw`/`Html` 原生 HTML 渲染）
- **Reference Contracts**:
  - [docs/ARCHITECTURE_DECISIONS.md](file:///Users/jsonlee/Projects/Tuulik/docs/ARCHITECTURE_DECISIONS.md)（ADR-001 ~ ADR-004）
  - [AGENTS.md](file:///Users/jsonlee/Projects/Tuulik/AGENTS.md)

---

## 测试用例清单

### 模块一：共享高危确认预览、A2UI 确认即执行与 `send_email` 鲁棒性

| ID | Priority | Method | Scenario | Preconditions | Action & Input | Observable Expected Result | Target Layer |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `TC-001` | P0 | `[EP]` | A2UI `ActionConfirm`（`confirmedInUi: true`）点击 `send_email` 直接走锁外 SMTP 发送 | 注入桩 `SendMailExecutor`；配置 1 个邮箱账号；订阅 `DaemonEventBus` | 调用 `IpcDispatcher::execute_assistant_a2ui_action`（`actionName: "send_email"`, `confirmedInUi: true`） | 桩 `SendMailExecutor` 执行 1 次；不向 `approval_queue` 写入待审批行、不发出 `ApprovalReviewRequested`；`audit_logs` 写入 `actor = "user_assistant_confirm"`、`action = "send_email"` 且含 `rfcMessageId`；返回 `status = "executed"` | Boundary Integration (Rust) |
| `TC-002` | P0 | `[EP]` | `send_email` 多账号上下文暴露 `accountId`、邮箱解析与模型参数宽容归一化 | 配置 2 个账号（`acc-1`/`me@example.com`、`acc-2`/`work@example.com`） | 1) 检查 `<user_accounts>` 含 `accountId`；2) 调用 `execute_assistant_a2ui_action`（`confirmedInUi: true`）传入别名 `sendEmail`、`to: "Alice <alice@example.com>"`、`cc: null`、`bcc: null`、`body: "Hello"`、`from: "WORK@EXAMPLE.COM"` | 成功归一化并匹配 `acc-2`，`SendMailExecutor` 收到 `to: ["alice@example.com"]`、`cc: []`、`bcc: []`、`bodyText: "Hello"` 并返回 `status = "executed"` | Boundary Integration (Rust) |
| `TC-003` | P0 | `[NEG]` | `confirmedInUi: false` 仍排队审批、CRLF 注入拒绝、SMTP 失败透出真实错误 | 配置账号与可失败桩 `SendMailExecutor` | 1) `confirmedInUi: false` 调 `send_email`；2) `"Alice <a@b.com>\r\nBcc: evil@x.com"` 与含 `\n` 的 `subject`；3) `SendMailExecutor` 返回 `Err("smtp auth failed")` 且 `confirmedInUi: true` | 1) 返回 `queued_for_approval`、发出 `ApprovalReviewRequested` 且 `SendMailExecutor` 调用 0 次；2) 入队/直发前均被拒绝；3) 返回含真实 `"smtp auth failed"` 的 `Err`，写入 `send_email:failed` 审计且不残留待审批行 | Boundary Integration (Rust) |
| `TC-004` | P0 | `[NEG][HOLDOUT]` | 其他高危动作 `confirmedInUi: true` 直执、审批弹窗 `payloadPreview` 填充、`extractErrorMessage` 透出纯字符串错误 | 存在邮件与分类；`approval_queue` 含提案 | 1) `confirmedInUi: true` 调 `delete_category` / `expunge_messages`；2) `list_pending_approvals` 检查 `payloadPreview`；3) `extractErrorMessage("raw tauri error", "执行操作失败")` | 1) 执行完成且不发 `ApprovalReviewRequested`；2) `payloadPreview` 包含脱敏结构化字段；3) 返回 `"raw tauri error"` 而非 `"执行操作失败"` | Boundary Integration (Rust + Web) |
| `TC-005` | P0 | `[EP]` | 共享 `ActionConfirmPreview` 在审批弹窗与 A2UI `ActionConfirm` 中展示不可伪造明细并支持多账号选择 | 渲染 `A2uiSurfaceHost`（2 个邮箱账号）与 `ApprovalConfirmDialog` | 1) A2UI 渲染 `ActionConfirm(send_email)`（标题故意写无关文案但 `actionContext` 含真实收件人/主题/正文）；2) 选择第 2 个账号并点确认；3) 审批弹窗渲染含 `payloadPreview` 的 `send_email` 提案 | 1) 两者均渲染真实收件人/主题/正文预览；2) A2UI 点击确认时以 `confirmedInUi: true` 且 `context.accountId === "acc-2"` 调用 `executeAssistantA2uiAction` | Boundary Integration (Web) |

### 模块二：A2UI `AI 修复` 闭环、Sentry 上报与本地经验防复发

| ID | Priority | Method | Scenario | Preconditions | Action & Input | Observable Expected Result | Target Layer |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `TC-006` | P0 | `[EP]` | A2UI 动作失败透出真实 Tauri 字符串错误并渲染 `AI 修复` 按钮闭环 | `executeAssistantA2uiAction` reject 纯字符串 `"multiple mail accounts configured"` | 1) 点击确认触发失败；2) 点击 `AI 修复` 按钮 | 错误提示显示真实文案 `"multiple mail accounts configured"`（非 `"执行操作失败"`）与按钮 `AI 修复`；点击后依次调用 `reportDiagnosticEvent`（零 PII）、`recordAssistantRepairLesson` 与 `onRequestAiRepair` | Boundary Integration (Web) |
| `TC-007` | P0 | `[EP]` | 本地修复经验写入 `audit_logs`、注入下次对话系统提示词并参与月度蒸馏 | Fresh SQLite；构造含邮箱/验证码的修复经验与月度蒸馏上下文 | 1) 调用 `record_assistant_repair_lesson`；2) `build_assistant_context_prompt` 注入 `repair_lessons`；3) `collect_monthly_profile_context` + `build_monthly_profile_synthesis_request` | `audit_logs` 记录 `action = "assistant.a2ui_repair_lesson"`、`actor = "user_assistant_repair"`；系统提示词包含 `<assistant_repair_lessons>`；月度蒸馏上下文包含去重后的修复经验 | Boundary Integration (Rust) |
| `TC-008` | P0 | `[NEG][HOLDOUT]` | 修复经验脱敏（去控制字符/邮箱/验证码）、空值拒绝与去重 | Fresh SQLite | 传入含 `\r\n`、`alice@example.com`、6 位验证码的经验；传入空 `target`/`lesson`；重复写入同一经验 | 空值返回 `InvalidInput`；入库内容不含 `\r`/`\n`/明文邮箱/6 位验证码；`list_recent_assistant_repair_lessons` 返回去重且有上限的列表 | Boundary Integration (Rust) |

### 模块三：UI 组件库层 IME `isComposing` + `Enter` 防护

| ID | Priority | Method | Scenario | Preconditions | Action & Input | Observable Expected Result | Target Layer |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `TC-009` | P0 | `[EP]` | `Input` 与 `Textarea` 默认拦截组字态 `Enter`（含 `keyCode === 229` 与 `compositionend` 同 tick 竞态） | 渲染 `<Input onKeyDown={spy} />` 与 `<Textarea onKeyDown={spy} />` | 1) `isComposing: true` 按 `Enter`；2) `keyCode: 229` 按 `Enter`；3) `compositionstart` -> `compositionend` 同 tick 按 `Enter`；4) 组字态按 `Escape`；5) 结束后正常按 `Enter` | 1–3) `spy` 调用 0 次且 `defaultPrevented === false`；4) `Escape` 正常透传；5) 正常 `Enter` 触发 `spy` | Boundary Integration (Web) |
| `TC-010` | P0 | `[ST]` | 小助手 `PromptInput` 组字态按 `Enter` 不提交，结束后按 `Enter` 正常提交 | 渲染 `PromptInput` | 1) 输入文字并触发 `isComposing: true` 的 `Enter`；2) `keyCode: 229` 的 `Enter`；3) 正常 `Enter` | 1–2) `onSubmit` 调用 0 次；3) `onSubmit` 调用 1 次 | Boundary Integration (Web) |
| `TC-011` | P1 | `[NEG][HOLDOUT]` | `ComposeMailDialog` 收件人芯片输入及 `isImeComposingEvent` 纯函数覆盖 | 渲染 `ComposeMailDialog` | 在收件人输入中于 `isComposing: true` / `keyCode: 229` 按 `Enter`；单元测试 `isImeComposingEvent` | 不误提交收件人芯片；纯函数对原生/React 事件的组字态与非组字态判定准确 | Boundary Integration (Web) + Pure Unit |

### 模块四：A2UI 全受支持组件免严校验与不支持组件显式报错上报

| ID | Priority | Method | Scenario | Preconditions | Action & Input | Observable Expected Result | Target Layer |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `TC-012` | P0 | `[EP]` | 全部受支持基础组件（含 Sentry `TUULIK-5` 的 `CheckBox`）免 Zod 严校验正常渲染 | 挂载 `A2uiSurfaceHost` | 渲染含 `CheckBox(checked: true, text: "同意")`、`TextField(缺 value)`、`ChoicePicker(字符串 options + 单值 value)`、`Tabs(tabItems + label)`、`Icon(name: "trash")`、`Row`/`Column`/`List(justify: "space-between", align: "flex-start")`、`Card`、`Divider`、`DateTimeInput`、`Slider`、`Modal` 的 Surface | 全部组件正常渲染，零 Zod 校验错误，零 `reportDiagnosticEvent` 调用 | Boundary Integration (Web) |
| `TC-013` | P0 | `[NEG]` | 不支持/禁止组件（`Html`/`Image`/`Video`/`Script`/`Iframe`/`FancyChart`）显式报错、上报 Sentry 并提供 `AI 修复` 按钮 | 挂载 `A2uiSurfaceHost` | 渲染分别含 `Html`、`Image`、`Video`、`Script`、`Iframe`、`FancyChart` 的 Surface | 不渲染危险 DOM；界面显示「当前暂不支持该组件渲染」及组件名 + `AI 修复` 按钮；自动调用 `reportDiagnosticEvent`（`a2ui.validation_rejected`，零 PII） | Boundary Integration (Web) |
| `TC-014` | P0 | `[EP]` | Rust 与 Web 白名单一致：接受 `DateTimeInput`/`Slider`/`Modal`（并拍平内联 `trigger`/`content`），拒绝 `Html`/`Image`/`Video`/`AudioPlayer`/`Script`/`Iframe` | 调用 `tuulik_core::validate_a2ui_messages` | 分别传入新增安全组件（含内联 `Modal.trigger`/`Modal.content`）与禁用组件 | 安全组件校验通过且 `Modal.trigger`/`content` 拍平为字符串 ID；全部禁用组件返回 `Err` | Boundary Integration (Rust) |
| `TC-015` | P1 | `[NEG]` | `Badge`/`StatusBadge` 与 `ActionConfirm` 别名兼容；`Text` 仍仅走纯 Markdown 零 `<script>` | 挂载 `A2uiSurfaceHost` | 渲染 `Badge(text: "新")`、`ActionConfirm(label: "确认", action: "archive_messages")`、`Text("<script>alert(1)</script>")` | 无 Zod 错误；DOM 中零 `<script>` 元素 | Boundary Integration (Web) |
| `TC-016` | P1 | `[BVA][HOLDOUT]` | 不支持组件卡片点击 `AI 修复` 记录 `unsupported_component` 教训并防重复点击 | 挂载含 `Html` 的 `A2uiSurfaceHost` | 连续快速点击 `AI 修复` 两次（`onRequestAiRepair` 返回未立即 resolve 的 Promise） | `recordAssistantRepairLesson` 仅调用 1 次且 `kind === "unsupported_component"`、`target === "Html"`；`onRequestAiRepair` 仅调用 1 次 | Boundary Integration (Web) |

---

## 覆盖率统计（Coverage Summary）

| 指标 | 统计 | 门禁要求 |
| --- | --- | --- |
| 总用例数 | **16 条**（P0: 13 条，P1: 3 条） | — |
| 正常路径 `[EP]` | 7 条（43.8%） | — |
| 非正常路径 `[BVA]/[ST]/[DT]/[NEG]` | **9 条（56.2%）** | `>= 40%` ✅ |
| 隐藏验证集 `[HOLDOUT]` | **4 条**（`TC-004`、`TC-008`、`TC-011`、`TC-016`） | Phase 2 隔离，Phase 4 执行 |
| 分层分布 | Rust 边界集成 4 / Web 边界集成 10 / 混合 2 | 契约优先、边界集成主导 ✅ |
