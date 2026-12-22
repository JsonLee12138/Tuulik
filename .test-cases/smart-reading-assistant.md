# 智能阅读与 AI 小助手 — QA 业务测试用例规格

- **Status**: `Verified`（已通过 `cargo xtask ci` 与 `pnpm --dir apps/web run ci` 全量验证及 `staff-gatekeeper` 问题修复）
- **Module**: `smart-reading-assistant`
- **Scope**:
  1. 全邮箱 Gmail 风格互相回复会话视图与双层远端 `Sent` 同步（常规 30 天/300 封增量 + 超期老会话按需精准补全）
  2. 邮件列表双模式折叠（会话折叠 + 30 分钟同源突发折叠）
  3. 保留 HTML 排版的 AI 页面翻译与 SQLite 缓存
  4. 右下角 AI 小助手（`@jolio` AI 组件 + `ai-dock` + `tuulik mcp` + Orca 流式轨迹 + OpenBot 四层上下文 + A2UI v1.0 混合 Surface 交互卡片）
  5. MCP / AI 强制验证码脱敏 + 本地回显 + `maskOtpInDisplay` 设置
- **Reference Contracts**:
  - [docs/ARCHITECTURE_DECISIONS.md](file:///Users/jsonlee/Projects/Tuulik/docs/ARCHITECTURE_DECISIONS.md)（ADR-001 ~ ADR-004）
  - [AGENTS.md](file:///Users/jsonlee/Projects/Tuulik/AGENTS.md)（跨端纯净性、HTML 零信任、Fail-Closed 审批、80 列与零 `unsafe` 门禁）

---

## 测试用例清单

### 模块一：全邮箱 Gmail 风格会话视图与远端 Sent 同步

| ID | Priority | Method | Scenario | Preconditions | Action & Input | Observable Expected Result | Target Layer |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `TC-001` | P0 | `[EP]` | Gmail `X-GM-THRID` + 本地 `LOCAL_SENT` 快速回复同会话时间轴查询 | 账号为 Gmail，库中存在收件 `msg-in-1`（`thread_id = gm-100`，`t=100`）与本地快速回复 `msg-out-1`（`remote_folder = LOCAL_SENT`，`folder_role = sent`，`thread_id = gm-100`，`t=200`） | 调用 `get_thread_messages({ messageId: "msg-in-1" })` | 返回 `threadId = "gm-100"`、`messageCount = 2`，`messages` 按 `received_at ASC` 排序：`[msg-in-1 (direction="inbound"), msg-out-1 (direction="outbound")]`；不包含 `trash`/`spam`/`expunged` 邮件 | Boundary Integration (Rust) |
| `TC-002` | P0 | `[EP]` | 非 Gmail 邮箱基于 `In-Reply-To` / `References` 归并往来回复为同一 `thread_id` | 账号为 `netease_163` / `qq` / `outlook`（无 `X-GM-THRID`）；依次同步根邮件 `M1`（`rfc_message_id = <m1@a.com>`）、回复 `M2`（`in_reply_to = <m1@a.com>`）、回复 `M3`（`references = <m1@a.com> <m2@b.com>`） | 写入三条邮件后查询 `get_thread_messages({ messageId: M3.id })` | `M1`、`M2`、`M3` 共享完全相同的 `thread_id`；`get_thread_messages` 按时间正序返回全部 3 封 | Boundary Integration (Rust) |
| `TC-003` | P0 | `[BVA][HOLDOUT]` | 乱序到达的孙邮件/子邮件/根邮件动态连通分量归并 | 同非 Gmail 账号，先到达孙邮件 `M3`（`references = <m1> <m2>`），再到达根邮件 `M1`（`rfc_message_id = <m1>`），最后到达子邮件 `M2`（`rfc_message_id = <m2>`, `in_reply_to = <m1>`），且初始 `thread_id` 各不相同 | 依次执行 `upsert_message_record` 并查询 SQLite 中 3 封邮件的 `thread_id` | 每次插入均触发同账号连通合并，最终 `M1`、`M2`、`M3` 全部共享同一个根 `thread_id`（若其中任一封为 `gm-*` 则保留 `gm-*`），无断链或孤儿会话 | Boundary Integration (Rust) |
| `TC-004` | P0 | `[DT]` | 远端 `Sent` 增量同步拉回与 `LOCAL_SENT` 同 `(account_id, rfc_message_id)` 时事务去重 | 账号下已通过快速回复或发信写入一条 `LOCAL_SENT` 记录（`rfc_message_id = <reply-1@tuulik>`，`thread_id = thr-42`）；远端 `Sent` 文件夹同步返回相同 `rfc_message_id` 的邮件 | 执行 `Sent` 文件夹批量入库并查询该会话消息及通知/分诊触发记录 | 数据库中 `(account_id, rfc_message_id = <reply-1@tuulik>)` 仅保留 **1 条** 记录且继承原 `thread_id = thr-42`；`LOCAL_SENT` 临时行被合并替换；所有 `Sent` 邮件强制 `is_read = 1`、`urgency = "silent"`，且未触发风铃通知或 L2 分诊调用 | Boundary Integration (Rust) |
| `TC-005` | P1 | `[NEG]` | 缺失 `In-Reply-To`/`References` 的验证码或 `noreply` 通知邮件不得被主题兜底误合并 | 同账号下 14 天内到达两封无引用头的邮件：发件人均为 `noreply@service.com`，主题归一化相同（如「登录验证码」或「Security alert」） | 写入两封邮件并检查其 `thread_id` | 两封邮件的 `thread_id` **保持不同**，不因主题相同而被兜底合并到同一会话 | Boundary Integration (Rust) |
| `TC-006` | P1 | `[ST]` | 阅读区多封会话折叠策略与 HTML 零 JS 引用折叠 | 会话含 4 封邮件：`M1`（已读，最早）、`M2`（已读）、`M3`（未读）、`M4`（最新，已读）；且 HTML 邮件含 `.gmail_quote` 或 `blockquote[type="cite"]` 引用块 | 1) 经 `sanitize_email_html` 清洗 HTML；2) 在 `ReadingPane` 打开该会话 | HTML 中引用块被包裹进原生 `<details class="tuulik-quote"><summary>···</summary>...</details>` 且无任何 `<script>`（严格兼容 `script-src 'none'`）；阅读区默认折叠 `M1`/`M2` 为单行摘要，自动展开 `M3`（未读）与 `M4`（最新） | Boundary Integration (Rust + Web) |
| `TC-029` | P0 | `[EP]` | Gmail 超期老会话按需补全远端 `Sent` 回复 | Gmail 账号存在超过 30 天常规同步窗口的历史会话（`thread_id = "gm-999"`），远端 `Sent` 含缺失回复 | 打开该历史会话触发按需 `Sent` 精准补全 | 向 IMAP 发送 `UID SEARCH X-GM-THRID 999`，拉取 `BODY.PEEK` 缺失回复写入库中并合并进当前会话（`is_read = 1`、`urgency = "silent"`） | Boundary Integration (Rust) |
| `TC-030` | P1 | `[EP]` | 非 Gmail 超期老会话按需补全远端 `Sent` 回复 | 非 Gmail 账号存在超过 30 天常规同步窗口的历史邮件（`rfc_message_id = "<old-root@example.com>"`），远端 `Sent` 含对应回复 | 打开该历史会话触发按需 `Sent` 精准补全 | 向 IMAP 发送 `UID SEARCH HEADER References` / `HEADER In-Reply-To` 精准检索缺失回复，写入库中并按 `(account_id, rfc_message_id)` 去重合并进原会话 | Boundary Integration (Rust) |

### 模块二：邮件列表双模式折叠（会话 + 30min 同源突发）

| ID | Priority | Method | Scenario | Preconditions | Action & Input | Observable Expected Result | Target Layer |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `TC-007` | P0 | `[EP]` | `list_messages(groupByThread=true)` 按会话聚合与 Keyset 游标分页无重无漏 | 同一收件箱有 5 个独立会话，共 9 封邮件（含多封未读、星标及不同参与者） | 调用 `list_messages({ folderRole: "inbox", groupByThread: true, limit: 2 })` 连续翻页至结束 | 共返回 5 行（每会话 1 行，取最新邮件作为代表），每行正确聚合 `threadCount`、`threadUnreadCount`、`threadHasStarred`、`threadHasAttachments`、`threadParticipants`（最多 3 个）；跨页拼接后会话 ID 集合无重复、无遗漏 | Boundary Integration (Rust) |
| `TC-008` | P0 | `[EP]` | 同发件人 30 分钟内连续 3 封验证码折叠为可展开突发组 | 列表含 3 封 `threadCount = 1`、同 `accountId`、同 `fromEmail`（忽略大小写）、`categoryId = "verification"`（或 `hasOtp = true`）且间隔 5 分钟的邮件（`t=1000, 1300, 1600`） | 调用纯函数 `foldMessageList(messages, { viewMode: "grouped", isSearchActive: false })` | 输出 1 个 `burst` 分组项：主行展示最新一封（`t=1600`），`count = 3`，`items` 包含全部 3 封（按时间倒序） | Pure Unit (Web) |
| `TC-009` | P1 | `[BVA]` | 突发折叠 30 分钟时间窗口精确边界 | 两组同源验证码邮件：A 组间隔正好 `1800s`（30m00s）；B 组间隔 `1801s`（30m01s） | 调用 `foldMessageList` | A 组折叠为 1 个 `count = 2` 的突发组；B 组拆分为 2 个独立的单封项，不合并 | Pure Unit (Web) |
| `TC-010` | P1 | `[DT]` | 自动化通知折叠与星标/搜索/平铺视图例外规则 | 列表包含：① 同源同 `subjectFingerprint` 且 `mergeEligible = true` 的 2 封 CI 告警（未星标）；② 含 1 封 `isStarred = true` 的同源验证码 | 分别在（a）默认 `grouped` 视图、（b）`isSearchActive = true`、（c）`viewMode = "flat"` 下调用 `foldMessageList` | （a）CI 告警折叠为 `count = 2` 突发组，已星标验证码独立保留不被吞入突发组；（b）与（c）下全部邮件均按单行独立返回，无任何突发组 | Pure Unit (Web) |
| `TC-011` | P1 | `[EP]` | 突发组展开后「保留最新，清理其余 N-1 封」仅作用旧邮件 | 列表渲染一个包含 3 封同源验证码的突发组（最新 `M3`，较旧 `M2`、`M1`） | 展开突发组并点击「保留最新，清理其余 2 封」 | 仅对 `[M2.id, M1.id]` 触发归档/移垃圾箱动作，最新 `M3.id` 不出现在清理参数中且保留在列表 | Boundary Integration (Web) |

### 模块三：保留排版的 AI 页面翻译与 SQLite 缓存

| ID | Priority | Method | Scenario | Preconditions | Action & Input | Observable Expected Result | Target Layer |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `TC-012` | P0 | `[EP]` | HTML 节点级翻译保留 DOM 结构并命中 SQLite 缓存 | 库中存在含段落、超链接、加粗与 `<code>` 的英文 HTML 邮件 `msg-en-1`；注入计数的桩 AI 后端 | 1) 调用 `translate_message({ messageId: "msg-en-1", targetLang: "zh-CN" })`；2) 再次调用相同参数或 `get_message_translation` | 首次返回 `cached = false` 并保留 `<a>`、`<strong>`、`<code>` 结构写入 `message_translations`；二次调用返回 `cached = true`，译文一致且桩 AI 调用总次数仍为 **1**（缓存命中为 0 次新增调用） | Boundary Integration (Rust) |
| `TC-013` | P0 | `[NEG][HOLDOUT]` | 恶意 AI 译文 XSS 载荷经二次零信任清洗与严格 CSP 阻断 | 桩 AI 后端故意返回包含 `<script>alert(1)</script>`、`<img src=x onerror=alert(2)>`、`<a href="javascript:alert(3)">click</a>` 的译文 | 执行 `translate_message` 后通过 `tuulik-mail://localhost/message/<id>?lang=zh-CN` 请求渲染结果 | `translated_html_sanitized` 与协议响应体中均**不含** `<script`、`onerror`、`javascript:`；HTTP 响应头仍包含 `script-src 'none'` CSP 与 `X-Content-Type-Options: nosniff` | Boundary Integration (Rust) |
| `TC-014` | P1 | `[NEG]` | `tuulik-mail://` 非法 `lang` 参数拒绝与 AI 非法 JSON 容错降级 | 邮件存在且已连接协议处理器；桩 AI 后端返回非标准 JSON（如带 Markdown 围栏或编号分段纯文本） | 1) 请求 `tuulik-mail://localhost/message/msg-1?lang=../zh%0a`；2) 对返回非标准 JSON 的桩后端调用 `translate_message` | 1) 非法 `lang` 返回 `400 Bad Request`；2) 容错解析成功提取译文文本，结果中不泄露提示词模板或原始 JSON 括号碎片（或解析彻底失败时返回类型化错误而非写入脏缓存） | Boundary Integration (Rust) |
| `TC-015` | P1 | `[ST]` | `force = true` 重译、`source_hash` 失效与前端「译文 / 原文」瞬时切换 | `msg-en-1` 已有 `zh-CN` 译文缓存 | 1) 修改原文并验证 `get_message_translation` 检测 `source_hash` 不匹配；2) 调用 `translate_message({ ..., force: true })` 刷新缓存；3) 在 `ReadingPane` 点击「查看原文 / 查看译文」 | 原文变更后旧缓存失效不返回脏译文；`force = true` 更新缓存并累加 AI 调用次数；前端切换「译文 / 原文」同步切换主题与正文且零新增 `translateMessage` 请求 | Boundary Integration (Rust + Web) |
| `TC-016` | P1 | `[BVA]` | 超长 HTML 邮件分批翻译并跳过不可翻译标签 | 构造可见文本总长度超过单批预算（如 > 4000 字符）且含 `<style>`、`<code>`、`<pre>`、纯 URL 的 HTML 文档 | 调用 HTML 文本节点提取、分块与回填函数 | 拆分为 `>= 2` 个批次，全部可见文本节点按 ID 无损回填；`<style>`、`<code>`、`<pre>` 内部文字与原始 URL 字节级原样保留 | Pure Unit (Rust) |

### 模块四：右下角 AI 小助手（OpenBot 上下文 + Orca 流式轨迹 + MCP）

| ID | Priority | Method | Scenario | Preconditions | Action & Input | Observable Expected Result | Target Layer |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `TC-017` | P0 | `[EP]` | OpenBot 4 层上下文组装与 `attachCurrentContext` 开关隔离 | SQLite 中存在活跃 `user_profile_prompts`、`global_preference_prompt`、当前邮件上下文及多轮历史消息 | 分别在 `attachCurrentContext = true` 与 `false` 下调用小助手上下文构建器 | 输出包含 Standing Role（含 `<untrusted_email_context>` 防注入隔离声明）、长期记忆 `<user_preferences>` 与裁剪后的历史窗口；`true` 时含当前邮件数据块（验证码已脱敏），`false` 时**完全不含**当前邮件正文 | Boundary Integration (Rust) |
| `TC-018` | P0 | `[EP]` | 小助手线程与结构化轨迹块 SQLite 持久化 CRUD | 空数据库 | 依次调用 `create_assistant_thread`、写入含 `thinking`/`tool_call`/`text` 块的 `assistant_messages`、`list_assistant_threads`、`get_assistant_thread`、`delete_assistant_thread` | `list` 按 `updated_at DESC` 返回线程；`get` 完整还原有序 `blocks` 数组与状态；`delete` 返回 `{ deleted: true }` 且级联删除关联 `assistant_messages` | Boundary Integration (Rust) |
| `TC-019` | P0 | `[ST]` | Orca 流式事件状态机与 `cancel_assistant_run` 安全中止 | 挂载可发射 `ThinkingDelta` → `ToolCall(running/completed)` → `TextDelta` 并支持阻塞等待取消的桩流式后端 | 1) 正常轮次完成；2) 中途调用 `cancel_assistant_run({ runId })` | 正常轮次依次推送 `thinkingDelta`、`toolCall`、`textDelta` 与终态 `done` 并落库 `completed`；取消轮次立即响应 `{ cancelled: true }`，后端必发终态事件且落库 `status = "cancelled"`，UI 不停留在挂起转圈态 | Boundary Integration (Rust + Web) |
| `TC-020` | P0 | `[NEG][HOLDOUT]` | 小助手调用 L3 高危 MCP 工具强制走审批队列，L2 可逆操作支持撤销 | 启用读写 MCP 后端与测试邮件 | 1) 通过小助手工具链路调用 `expunge_messages`；2) 调用 `archive_messages` 后使用返回的 `undoToken` 调用 `undo_audit_action` | 1) `expunge_messages` 绝不静默删信，必须在 `approval_queue` 生成 `pending_batch_review` 记录；2) `archive_messages` 归档成功并返回有效 `undoToken`，撤销后邮件恢复原文件夹 | Boundary Integration (Rust) |
| `TC-021` | P1 | `[NEG]` | AI 引擎 `GenerativeSlot` 未配置或不可用时的 Fail-Clean 错误态 | AI 引擎指向未下载的本地模型且无可用 API Key | 发送小助手消息 | 后端返回明确错误并落库 `status = "error"`（不遗留 `running` 僵尸行）；前端展示温和错误提示与「前往 AI 引擎设置」入口 | Boundary Integration (Rust + Web) |
| `TC-022` | P1 | `[ST]` | 右下角 `AssistantDock` 气泡/弹窗切换、上下文胶囊、历史切换与 `@jolio/trace` 渲染 | `TuulikWorkbench` 已挂载并选中一封邮件，Mock/Transport 支持小助手事件流 | 点击右下角悬浮气泡展开弹窗 → 点击上下文胶囊 `×` 取消附带 → 切换/新建历史线程 → 观察流式轨迹渲染 | 展开为紧凑弹窗不阻塞邮件列表操作；取消胶囊后下一次 `sendAssistantMessage` 请求的 `attachCurrentContext = false`；`@jolio/trace` 正确渲染 `running`（shimmer）/完成/错误状态；收起后恢复右下角悬浮气泡 | Boundary Integration (Web) |
| `TC-031` | P0 | `[EP]` | MCP 工具确定性生成 A2UI v1.0 Surface 并由 `@a2ui/react` 渲染受控交互卡片 | 小助手执行 `plan_cleanup` / 规则提案 / `search_messages` 等 MCP 工具 | 1) 后端构建 A2UI v1.0 Surface（`createSurface` / `updateComponents` / `updateDataModel`）；2) 前端经 `@a2ui/react` + `@a2ui/web_core` 渲染并触发受控 Action | Surface 严格符合 A2UI v1.0 结构且仅包含白名单组件；前端可正确渲染交互卡片，点击操作回传 `executeAssistantA2uiAction` 并在 L2 场景返回可撤销 `undoToken` | Boundary Integration (Rust + Web) |
| `TC-032` | P1 | `[NEG]` | LLM 输出非法或残缺 A2UI JSON 时优雅降级为普通 Markdown | LLM 响应中包含语法残缺、`version` 非 `"1.0"` 或缺少必填字段的 ```` ```a2ui ```` 代码块 | 经后端/前端 A2UI 提取校验器解析并渲染小助手消息 | 不抛异常、不白屏；非法 A2UI 块被安全降级保留为普通 Markdown 文本渲染，合法文本内容完整显示 | Boundary Integration (Rust + Web) |
| `TC-033` | P0 | `[NEG][HOLDOUT]` | A2UI 恶意组件注入与越权 L3 Action 防护 | 构造包含未注册危险组件（如 `Script` / `Iframe` / `Html`）的 A2UI Surface，或携带试图直接执行 `expunge_messages` 的 A2UI Action | 1) 提交恶意 Surface 给校验器与渲染器；2) 触发高危 Action 请求 `execute_assistant_a2ui_action` | 未知/危险组件被校验器严格拒绝/忽略，绝不渲染可执行脚本或内嵌 iframe；高危 L3 Action 强制写入 `approval_queue`（`pending_batch_review`）等待桌面审批，绝不静默删信 | Boundary Integration (Rust + Web) |

### 模块五：MCP/AI 强制验证码脱敏 + 本地回显 + `maskOtpInDisplay` 设置

| ID | Priority | Method | Scenario | Preconditions | Action & Input | Observable Expected Result | Target Layer |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `TC-023` | P0 | `[NEG]` | `mcp_get_message` / `mcp_search_messages` / `mcp_get_digest_summary` 强制脱敏验证码 | 库中存在含 `extracted_otp = "482910"` 且主题/摘要/正文均包含 `"482910"` 的邮件 | 依次调用 3 个 L1 MCP 工具查询该邮件 | 3 个工具返回的 JSON 中**绝不包含明文 `"482910"`**；原验证码位置被替换为 `[[OTP:<messageId>]]`，且 `hasOtp`（或对应标志）仍为 `true` | Boundary Integration (Rust) |
| `TC-024` | P0 | `[NEG][HOLDOUT]` | `extracted_otp` 为空时启发式兜底脱敏且不误伤年份/订单号/金额 | 邮件 `extracted_otp = NULL`，正文为：`您的登录验证码是 739204，请于 2026 年使用，订单号 2026040199，金额 1280 元` | 分别经 `mcp_get_message` 与小助手动态上下文构建器读取该邮件 | 明文 `"739204"` 被替换为 `[[OTP:<messageId>]]`；而 `"2026"`、`"2026040199"`、`"1280"` **原样保留不被误脱敏** | Boundary Integration (Rust) |
| `TC-025` | P0 | `[DT]` | 隐私设置 `maskOtpInDisplay` 默认为 `false` 且持久化至 SQLite | 全新初始化 SQLite（含 Schema v21 迁移） | 1) 读取默认设置；2) 更新 `maskOtpInDisplay = true` 并重新打开/查询 | 默认值为 `false`（显示不脱敏）；保存为 `true` 后重读仍为 `true`，跨端一致 | Boundary Integration (Rust) |
| `TC-026` | P0 | `[DT][HOLDOUT]` | `maskOtpInDisplay = true` 全端掩码但保留「复制验证码」拿到真码 | 邮件含 `extracted_otp = "482910"`（原文与译文 HTML 均含 `"482910"`），设置 `maskOtpInDisplay = true` | 1) 调用 `list_messages`、`get_message_detail`、`tuulik-mail://localhost/message/<id>?maskOtp=1` 与 `...&lang=zh-CN&maskOtp=1`、以及通知格式化；2) 调用 `get_message_otp_secret` / `copy_message_otp` | 列表中主题/摘要、阅读区主题/纯文本、HTML 原文与译文响应、桌面通知正文中的 `"482910"` 全部掩码为 `••••••`；而 `get_message_otp_secret` / `copy_message_otp` 仍返回真实 `"482910"` | Boundary Integration (Rust) |
| `TC-027` | P0 | `[DT]` | 小助手回显 `[[OTP:<messageId>]]` 按 `maskOtpInDisplay` 决定明文或掩码 | 小助手消息正文包含 `您的验证码为 [[OTP:msg-otp-1]]`，后端 `msg-otp-1` 对应真码 `"482910"` | 分别在 `maskOtpInDisplay = false` 与 `true` 时渲染小助手消息并点击复制按钮 | `false` 时前端纯本地回显明文 `"482910"` + 一键复制按钮；`true` 时仅显示 `••••••` + 一键复制按钮；两种模式下点击复制均调用 `copyMessageOtp({ messageId: "msg-otp-1" })` | Boundary Integration (Web) |
| `TC-028` | P1 | `[NEG]` | 小助手输出伪造/非法或不存在的 `[[OTP:...]]` 令牌安全降级 | 小助手消息包含 `[[OTP:../secret]]`、`[[OTP:<script>alert(1)</script>]]` 和 `[[OTP:msg-missing]]` | 渲染小助手消息组件 | 非法 ID 不发起后端 `copyMessageOtp`/秘钥查询请求，全部渲染为无敏感信息的安全占位文案，DOM 中无任何 `<script>` 或未转义 HTML | Boundary Integration (Web) |

---

## 覆盖率统计（Coverage Summary）

| 指标 | 统计 | 门禁要求 |
| --- | --- | --- |
| 总用例数 | **33 条**（P0: 20 条，P1: 13 条） | — |
| 正常路径 `[EP]` | 11 条（33.3%） | — |
| 非正常路径 `[BVA]/[ST]/[DT]/[NEG]` | **22 条（66.7%）** | `>= 40%` ✅ |
| 隐藏验证集 `[HOLDOUT]` | **6 条**（`TC-003`、`TC-013`、`TC-020`、`TC-024`、`TC-026`、`TC-033`） | Phase 2 隔离，Phase 4 执行 |
| 分层分布 | Rust 边界集成 18 / Rust+Web 混合 6 / Web 边界集成 5 / Pure Unit 4 | 契约优先、边界集成主导 ✅ |

---

## 已确认决策（Resolved Decisions）

1. **HTML 翻译节点解析**：复用现有 `ammonia` 底层 `html5ever` 或轻量纯 Rust 词法扫描（零 `unsafe`、跨端 `--no-default-features` 纯净），跳过 `<style>`/`<code>`/`<pre>` 与纯 URL/数字。
2. **本地 OTP 回显边界**：`maskOtpInDisplay = false` 时前端仅本地查询明文回显（不经过 LLM）；`true` 时前端**不主动拉取明文**，仅在点击「复制」按钮时调用 `copy_message_otp`；MCP 与 AI 动态上下文始终强制脱敏为 `[[OTP:<messageId>]]`。
3. **`ai-dock` 统一接线**：MCP 与系统提示词统一通过 `ai-dock` 注册调度（桌面 `ai-cli` feature 开启 `ai-dock/adk-mcp`）。
4. **远端 `Sent` 双层同步**：常规后台对 `Sent` 做与 `INBOX` 一致的 30 天 / 300 封有界增量同步（`is_read = 1`、`urgency = "silent"`、按 `rfc_message_id` 与 `LOCAL_SENT` 去重）+ 打开超过 30 天窗口的历史老会话时按需精准补全（Gmail 走 `UID SEARCH X-GM-THRID`，非 Gmail 走 `UID SEARCH HEADER References/In-Reply-To`）。
5. **A2UI v1.0 混合 Surface**：引入官方 `@a2ui/react` + `@a2ui/web_core`（v1.0）+ 受信任 `@jolio` 风格 Catalog，既支持关键 MCP 工具确定性生成 A2UI 卡片，也支持 LLM 流式输出经校验的 A2UI v1.0 JSON（非法块自动降级 Markdown，危险组件拒绝，L3 Action 强制进 `approval_queue`）。
