# A2UI 卡片持久化动作状态、终态按钮隐藏与后端幂等防重 — QA 业务测试用例规格

- **Status**: `Verified`（`TC-001`..`TC-010` 全量通过，`cargo xtask ci` / `apps/web` CI 与生产构建全绿，`staff-gatekeeper` 复核 `PASS`）
- **Module**: `a2ui-surface-action-state`
- **Scope**:
  1. **持久化状态（零表迁移）**：在 `AssistantBlockDto::A2uiSurface` 上增加可选 `actionState` 字段（`A2uiSurfaceActionStateDto`，序列化为 `blocks_json`）；`ExecuteAssistantA2uiActionRequest` 增加可选 `assistantMessageId`；`ExecuteAssistantA2uiActionResponseDto` 增加 `alreadyExecuted`。
  2. **后端幂等防重与原子撤销回写**：`IpcDispatcher::execute_assistant_a2ui_action` 按 `(assistantMessageId, surfaceId)` 加并发保护锁 `in_flight_a2ui_surfaces` 并查询持久化终态（`executed` / `queued_for_approval` 且 `!undone`），命中时直接返回 `alreadyExecuted=true` 不重复执行或写重复审计日志；执行失败不写入终态；`Storage::undo_audit_action` 在同一 `BEGIN IMMEDIATE` 事务中将匹配 `undoToken` 的卡片标为 `undone=true`。
  3. **前端终态按钮隐藏与 A2UI v1.0 `/_tuulik` 投影**：`ActionConfirm`、`RuleForm` 与一次性写操作 `Button` 在进入终态（`executed` / `queued_for_approval` 且 `!undone`）后不渲染主操作按钮，保留只读预览及状态条（支持撤销时保留 `a2ui-undo-btn`）；导航/只读动作及无动作触发按钮保持可点击；宿主状态通过 `updateDataModel` 同步投影到 Surface 保留路径 `/_tuulik`。
- **Reference Contracts**:
  - [docs/ARCHITECTURE_DECISIONS.md](file:///Users/jsonlee/Projects/Tuulik/docs/ARCHITECTURE_DECISIONS.md)（ADR-001 ~ ADR-004）
  - [AGENTS.md](file:///Users/jsonlee/Projects/Tuulik/AGENTS.md)

---

## 测试用例清单

| ID | Priority | Method | Scenario | Preconditions | Action & Input | Observable Expected Result | Target Layer |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `TC-001` | P0 | `[ST]` | `send_email` `ActionConfirm` 执行成功后持久化终态并隐藏发送按钮 | 会话消息 `msg-1` 含 `ActionConfirm`（`actionName="send_email"`、`surfaceId="send_email_confirm"`），存在可用发件账号 | 1) 点击「确认发送」触发 `execute_assistant_a2ui_action` 成功；2) 重新加载线程/以持久化 `initialActionState` 重新挂载 `A2uiSurfaceHost` | 执行后与重新挂载首屏均**不渲染**「确认发送」按钮；保留只读预览（收件人、主题、正文）与禁用状态发件账号选择器；底部 `a2ui-action-status` 显示 `邮件已发送至 ...`（`data-status="executed"`）且无 `a2ui-undo-btn`；SQLite `blocks_json` 持久化 `actionState` | Boundary Integration (Rust + Web) |
| `TC-002` | P0 | `[NEG]` | 后端幂等防重：同一 `(assistantMessageId, surfaceId)` 重复调用不二次发信 | `msg-1` 的 `send_email_confirm` 卡片已执行成功（SMTP 调用次数 = `1`） | 再次调用 `execute_assistant_a2ui_action` 传入相同 `(msg-1, send_email_confirm)`，即使篡改 `actionName` 或收件人参数 | 返回 `Ok` 且 `alreadyExecuted=true`、保留原始 `status="executed"` 与原始 `message`；`SendMailExecutor` 调用总次数维持 `1`；不新增重复审计日志 | Boundary Integration (Rust) |
| `TC-003` | P0 | `[EP]` | 多轮对话复用同一 `surfaceId` 时按 `assistantMessageId` 隔离 | 线程内存在 `msg-1` 与 `msg-2`，两者均包含 `surfaceId="send_email_confirm"` | 1) 执行 `msg-1` 的 `send_email`；2) 执行 `msg-2` 的 `send_email` | `msg-1` 写入终态而 `msg-2` 保持 `actionState=None`；随后执行 `msg-2` 正常发信（`alreadyExecuted=false`），`SendMailExecutor` 总次数 = `2` | Boundary Integration (Rust) |
| `TC-004` | P0 | `[ST]` | 可撤销 L2 动作（`rule_apply` / `archive_messages`）隐藏主按钮、原子撤销回写 `undone=true` 并支持重新执行 | 会话消息含 `RuleForm` / `archive_messages` 卡片 | 1) 执行动作后重复提交；2) 调用 `undo_audit_action(undoToken)`；3) 撤销后再次提交执行 | 1) 首次执行后提交按钮不渲染、表单禁用、展示 `a2ui-undo-btn`、后端持久化 `undoToken` 并幂等拦截重复调用；2) 撤销后原子回滚业务数据且 `blocks_json` 标为 `undone=true`、`message="已撤销操作"`，前端恢复提交按钮并隐藏 `a2ui-undo-btn`；3) 撤销后允许重新执行并写入新 `undoToken` 与 `undone=false` | Boundary Integration (Rust + Web) |
| `TC-005` | P0 | `[DT]` | 通用 `Button` 分类策略：一次性写操作按钮终态隐藏，导航/只读及无动作触发按钮保持可见可点击 | Surface 含 `Button(cleanup_confirm)`、`Button(send_email)`、`Button(open_message)`、`Button(open_compose_draft)`、`Button(open_settings)` 及无动作 `Modal` 触发按钮 | 传入 `initialActionState` 为 `status="executed", undone=false` 的终态 | 写操作按钮（`cleanup_confirm`、`send_email`）**不渲染**；`open_message`、`open_compose_draft`、`open_settings` 与无动作 `Modal` 触发按钮始终渲染且点击正常触发回调 | Boundary Integration (Web) |
| `TC-006` | P0 | `[NEG]` | 动作执行失败时不写入终态，保留重试能力与 `AI 修复` 入口 | `SendMailExecutor` 首次注入 SMTP 错误，随后恢复正常 | 1) 调用 `execute_assistant_a2ui_action` 触发失败；2) 检查 SQLite 与前端 UI；3) 恢复后重试 | 失败返回 `Err` 后 SQLite 中 `actionState` 仍为 `None`；前端保留「确认发送」按钮并展示 `a2ui-action-error` 与 `AI 修复` 按钮；重试成功后持久化终态且 SMTP 成功发信次数 = `1` | Boundary Integration (Rust + Web) |
| `TC-007` | P1 | `[ST]` | A2UI v1.0 原生 `dataModel` 状态投影（`/_tuulik`） | Surface 含绑定 `{"@path": "/_tuulik/status"}` 的 `Text` 组件及 `ActionConfirm`（返回 `undoToken`） | 依次观察初始渲染 → 执行完成 → 点击撤销 | 绑定文本随状态机响应式更新：`idle` → `executed` → `undone` | Boundary Integration (Web) |
| `TC-008` | P1 | `[NEG]` | 向后兼容：旧版 `blocks_json`（无 `actionState`）反序列化与省略 `assistantMessageId` 回退 | DB 中预置不含 `actionState` 键的旧版 `blocks_json` | 1) 反序列化旧版记录；2) 调用 `execute_assistant_a2ui_action` 且省略 `assistantMessageId`；3) 再次调用同样请求 | 旧版记录解析为 `action_state == None`；首次调用匹配最近活跃含该 `surfaceId` 的消息并落库；二次调用返回 `alreadyExecuted=true` 且不重复执行 | Boundary Integration (Rust) |
| `TC-009` | P1 | `[ST][HOLDOUT]` | 并发双发竞态防护 + `queued_for_approval` 终态防重 | 用 `std::sync::Barrier` 阻塞首次 `SendMailExecutor`；另备未确认的 L3 `expunge_messages` 卡片 | 1) 并发发起两次同一 `(msg-1, surface_id)` 的 `send_email`；2) 对 `expunge_messages`（`confirmedInUi=false`）连续调用两次 | 1) 并发第二请求被 `in_flight_a2ui_surfaces` 拒绝（`CoreError::Conflict`），SMTP 仅调用 `1` 次；2) 首次持久化 `status="queued_for_approval"` + `approvalId`，第二次返回 `alreadyExecuted=true` 且 `approval_queue` 仅 `1` 条记录 | Boundary Integration (Rust) |
| `TC-010` | P1 | `[BVA][HOLDOUT]` | 过时前端收到 `alreadyExecuted=true` 时收敛为终态且不弹 `AI 修复` | 前端初始未执行态渲染 `ActionConfirm(send_email)`，后端 mock 返回 `{ status: "executed", message: "邮件已发送至 alice@example.com", alreadyExecuted: true }` | 点击「确认发送」 | 前端直接隐藏「确认发送」按钮，展示 `a2ui-action-status`（`data-status="executed"`，含 `邮件已发送至 alice@example.com`），且**不渲染** `a2ui-action-error` 与 `AI 修复` 按钮 | Boundary Integration (Web) |

- **非快乐路径占比**：6 / 10 = **60%**（`>= 40%`，含 2 个 `[HOLDOUT]`：`TC-009`、`TC-010`）。
