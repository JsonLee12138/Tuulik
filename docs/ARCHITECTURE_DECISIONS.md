# Tuulik 架构决策记录（ADR-001 ~ ADR-003）

> 本文件作为对 [PRD.md](./PRD.md) 与 [ARCHITECTURE.md](./ARCHITECTURE.md) 的最高优先级补充决议，在 Phase 1 框架搭建及后续所有研发阶段强制生效。

---

## ADR-001：多邮箱 + 多端（桌面 Tauri v2 + 未来 Flutter 移动端）前后端严格分离与复用边界

### 背景
Tuulik 首期面向 macOS / Linux / Windows 桌面端（Tauri v2 + TanStack Start 纯 SPA + `@jolio`），后续计划拓展 iOS / Android 手机端（采用 **Flutter**）。同时支持国内外多邮箱与多 AI 方案，必须在框架搭设第一天明确**可跨端复用层**与**平台专属层**边界。

### 决策

#### 1. 100% 跨端可复用层（纯 Rust 平台无关核心）
以下 Crate **严禁引入任何桌面专属依赖**（如 `tray-icon`、`tauri`、`objc2-app-kit`、`SMAppService`、桌面弹窗、桌面本地 CLI 子进程），确保未来可直接通过 `flutter_rust_bridge` / UniFFI 编译到 `aarch64-apple-ios` / `aarch64-linux-android` 或作为服务端引擎复用：
- **`crates/tuulik-core`**：
  - 领域模型、SQLite + FTS5 存储层、`analysis_records` 台账、`rules` / `correction_memory` / `user_profile_prompts`、日/周/月多层次规则蒸馏引擎、`approval_queue` 待审批提案队列、Mark-and-Review 清理护栏与幂等 Outbox 队列；
  - 统一服务门面 **`TuulikService`** 与版本化跨端 **DTO 契约层**（桌面 Tauri IPC 与未来 Flutter FFI/RPC 共享同一套服务入口与 DTO）；
  - 纯 Trait 形态的 **`PlatformAdapters`** 抽象：`KeyStore`、`NotificationSink`、`ApprovalPrompter`、`AutostartManager`、`BackgroundScheduler`、`OsAuthVerifier`。
- **`crates/tuulik-mail`**：
  - 国内外多邮箱 Provider Registry（Gmail / Outlook OAuth2、iCloud / Fastmail / 自建、网易 `RFC 2971 IMAP ID`、QQ 并发限流与 Modified UTF-7、阿里/钉钉/飞书、新浪/139 `GB18030`/`GBK`）、`MailTransport` trait（IMAP/IDLE + SMTP，预留 JMAP）、MIME 清洗解码与双向同步核心。
- **`crates/tuulik-ai`**：
  - 统一多 AI 引擎与路由层（见 ADR-003），默认构建完全平台无关；桌面专属的本地 AI CLI 子进程执行器通过 Cargo feature `ai-cli` 隔离，移动端构建关闭该 feature 即可零改动复用。

#### 2. 平台专属层（桌面端不可直接复用到 Flutter，但实现同一套 Core Trait）
- **`crates/tuulik-daemon`**：桌面无头后台守护进程（零 WebView、系统托盘、`interprocess` Local Socket、`launchd`/`systemd --user`/`HKCU Run`、定时蒸馏与合并审批调度器）。未来 Flutter 移动端由 OS Background Fetch / APNs / FCM 唤醒直接调用 `tuulik-core` + `tuulik-mail` + `tuulik-ai`。
- **`crates/tuulik-app`**：Tauri v2 桌面壳（轻量薄封装：只做 Tauri Commands -> `TuulikService`/IPC 转发、自定义沙盒邮件协议 `tuulik-mail://`、桌面合并审批弹窗与窗口生命周期）。
- **`apps/web`**：TanStack Start 纯 SPA + `@jolio` 桌面前端。**严格纯展示与交互层**——严禁在 TypeScript 中编写邮件协议、AI 分类、规则匹配、蒸馏逻辑或清理安全护栏；所有业务状态均经类型安全 Transport Adapter 调用后端 `TuulikService` DTO。

---

## ADR-002：MCP 支持分类能力与「待审批提案队列 + 特定时段合并弹窗」安全机制

### 背景
AI / MCP 权限不能一刀切为纯只读，需要支持对邮箱进行分类管理和可逆整理；同时高危不可逆操作必须经过用户显式确认，但**绝不能每来一次请求就频繁弹窗打断用户**。

### 决策
1. **MCP 工具三级权限分层（`tuulik mcp [--read-only]`）**：
   - **L1 只读类（始终可用）**：`list_accounts`、`list_categories`、`search_messages`、`get_message`、`get_digest_summary`、`list_rules`、`get_analysis_stats`、`plan_cleanup`、`list_pending_approvals`。
   - **L2 分类与可逆写操作（`--read-only` 禁用，全量写入审计日志并支持一键撤销）**：
     - 分类管理与归类：`create_category`、`update_category`、`classify_messages`、`mark_rule`（同时支持分类归属与通知实时性）；
     - 可逆整理：`archive_messages`、`trash_messages`（受星标/白名单护栏约束）。
   - **L3 高危不可逆操作（`expunge_messages`、大规模跨分类删除、高风险退订/外发等）**：
     - **默认采用「待审批提案队列 + 特定时段合并弹窗（Batched Approval）」**：调用不直接执行，也不立刻频繁弹窗，而是落库 `approval_queue`（状态 `pending_batch_review`），立即返回 `proposal_id`、影响范围摘要与预计合并审核时间。
     - 由 `tuulik-daemon` 在用户配置的**特定合并审阅时段**（如每日固定时间窗 12:30 / 18:30，或待审批队列达到阈值 N 条，或用户主动打开 Review Center 时）**合并弹出一次统一的 Mark-and-Review 确认窗口**，支持逐条勾选放行/驳回，永久删除叠加 OS 原生验证（Touch ID / 密码），无桌面会话一律 Fail-Closed。
     - 仅当调用显式声明 `urgent_interactive = true` 且用户策略允许即时弹窗时才触发单次弹窗（带全局冷却防抖，避免轰炸）。

---

## ADR-003：决策模型统一归入多 AI 引擎（合并为 `crates/tuulik-ai`）

### 背景
`Laya` / `Jev` 等 System 1 决策模型与 OpenAI / Anthropic / Ollama / 本地 AI CLI / 未来 ACP 本质上同属多 AI 体系的不同能力槽位，拆成两个互不关联的顶层 Crate 会割裂配置、路由降级与成本统计。

### 决策
1. 将原架构中的 `tuulik-decision` 与 `tuulik-adk` **合并为统一的 `crates/tuulik-ai`**。
2. `crates/tuulik-ai` 内部采用统一的 **`AiRouter` + 能力槽位（Capability Roles）** 架构：
   - **`DecisionSlot`（System 1 快速决策槽位）**：优先支持 `Laya`（本地 HTTP/Sidecar，兼容 MLX / ONNX Runtime，可选 feature-gated 进程内 `ort`）与 `Jev` API；未配置专用决策模型时无缝降级至轻量 LLM 结构化输出。
   - **`GenerativeSlot`（System 2 生成式槽位）**：对齐 Ruum 双轨方案——直连 API（OpenAI / Anthropic / OpenAI-compatible / Ollama）+ 桌面 `ai-cli` feature（`Agy` / `Pi` / `Codex` / `Custom` + 延迟测速）。
   - **`AgentBackend` Trait（v2 预留）**：预留统一扩展边界，v1 不实现 ACP，后续直接对接 Ruum 中统一封装的 ACP 模块。
3. 最终 Rust Workspace 为 **6-Crate DAG**：
   - `crates/tuulik-core`
   - `crates/tuulik-mail`
   - `crates/tuulik-ai`
   - `crates/tuulik-daemon`
   - `crates/tuulik-app`
   - `xtask`
   - 外加独立纯展示前端：`apps/web`

---

## Phase 1 前后端并行契约（Day-1 Contract）

为保证 Rust 框架搭建与 TanStack Start SPA 前端搭建零冲突对接：
- **前端根目录**：`apps/web`（`pnpm` 管理）
- **开发端口**：`http://localhost:1420`
- **SPA 构建产物目录**：`apps/web/dist`（`crates/tuulik-app/tauri.conf.json` 中 `frontendDist = "../../apps/web/dist"`）
- **首批打通 DTO 与 Tauri Commands**（全量 `camelCase` JSON 序列化）：
  1. `get_daemon_status` → `{ connected, daemonVersion, rssBytes, activeAccounts, nextDistillationAt, pendingApprovalCount }`
  2. `list_accounts` → `AccountSummary[]`
  3. `list_categories` → `CategorySummary[]`（含 `id`, `name`, `defaultUrgency`, `unreadCount`, `totalCount`, `colorToken`）
  4. `list_pending_approvals` → `ApprovalProposalSummary[]`（含 `id`, `kind`, `title`, `affectedCount`, `source`, `createdAt`, `scheduledWindow`）
  5. `get_ai_routing_status` → `{ decisionProvider, generativeProvider, l0HitRate30d, aiCalls30d }`

---

## ADR-004：桌面端进程内嵌入 DaemonRuntime 与 UX Polish 前后端锁定契约（2026-12-04）

- **状态**：已采纳（Phase 4B 暂停期间优先执行 UX & 架构打磨冲刺）
- **背景与问题**：
  1. 桌面端此前通过 `DaemonLauncher` 拉起/复用外部 `tuulik-daemon` 子进程，开发构建或版本升级时，后台残留的旧 `tuulik-daemon` 进程会占住本地 IPC Socket，导致新版 `tuulik-app` 连接到旧守护进程并出现 `unknown IPC method list_messages` 等协议失配故障。
  2. 多登录方式（OAuth2 PKCE、应用专用密码、IMAP/SMTP 授权码）、完整 `/settings` 页面、系统文件夹过滤隔离（`inbox` / `starred` / `archive` / `spam` / `trash`）与图标轨折叠侧边栏需同步对齐前后端契约。
- **架构决策（借鉴 Ruum `WatchdogIpcServer` 模式）**：
  1. **桌面端进程内嵌入 `DaemonServer`**：`tuulik-app` 启动时在进程内直接初始化 `EmbeddedDaemonBridge`，由主应用后台 Tokio 运行时托管 `TuulikService` 与 `tuulik_daemon::DaemonServer`，所有 Tauri Commands 直接走进程内调度路径，彻底消除外部孤儿守护进程与跨版本 IPC 失配。
  2. **保留本地 IPC 监听与版本握手**：进程内运行时仍暴露本地 IPC 监听（供后续 CLI / MCP / 本地诊断工具连接），握手响应显式携带 `protocolVersion` 与 `appVersion`（并校验客户端版本兼容，失配时返回清晰升级/重连错误）。
  3. **保留关闭窗口托盘常驻模型**：桌面主窗口关闭行为保持 `DestroyWebViewAndStayResident`，销毁 WebView 释放渲染内存、主进程与托盘常驻同步/AI 轮询。
  4. **保留可选独立 `tuulik-daemon` 与零桌面依赖核心边界**：`tuulik-daemon` 作为独立无头服务二进制继续保留给服务器/CLI 无界面场景；`tuulik-core`、`tuulik-mail`、`tuulik-ai` 必须严格保持 `--no-default-features` 下零桌面平台依赖（无 Tauri / 托盘 / 桌面键链强耦合），确保未来 Flutter 移动端可通过 FFI 直接嵌入同一套 Rust 核心。

### UX & Architecture Polish Sprint 前后端锁定契约（Polish Sprint Contract）

所有 Tauri Commands 采用 Tauri v2 顶层扁平 `camelCase` 参数与 `camelCase` JSON 返回，必须同时在 `tuulik-core` / `tuulik-daemon`（IPC + 进程内服务） / `tuulik-app`（Tauri Commands）与前端 `TuulikTransport` / `TauriTransport` / `BrowserMockTransport` 完整对齐：

1. **向后兼容的 DTO 扩展**：
   - `ProviderDetectionDto`：新增
     - `supportedAuthModes: ("oauth2Pkce" | "appPassword" | "basicTls")[]`
     - `oauthSupported: boolean`
     - `authHelpUrl: string | null`
   - `ListMessagesRequest`：新增
     - `folderRole?: "inbox" | "starred" | "archive" | "trash" | "spam" | "all" | null`
     - 语义约定：省略或 `null` 时**默认按 `"inbox"` 过滤**，彻底防止已归档/垃圾邮件/垃圾箱邮件混入收件箱；当为 `"starred"` 时，查询 `is_starred = 1 AND folder_role NOT IN ('trash', 'spam') AND is_deleted_local = 0`；当为 `"all"` 时返回 `is_deleted_local = 0` 全量未彻底删除邮件。
   - `MessageSummaryDto` 与 `MessageDetailDto`：新增
     - `folderRole: "inbox" | "archive" | "trash" | "spam" | "sent" | "drafts"`

2. **新增 8 个跨端 Commands**：
   1. `get_folder_counts({ accountId? })` → `{ inboxUnread, inboxTotal, starredTotal, archiveTotal, spamTotal, trashTotal }`
   2. `set_message_starred({ messageIds, isStarred })` → `{ updatedCount }`
   3. `restore_messages({ messageIds, targetFolder? })` → `{ status: "completed" | "partial", affectedCount, auditId, errors: { messageId, message }[] }`（`targetFolder` 默认 `"inbox"`，用于取消归档或从垃圾箱恢复）
   4. `report_spam({ messageIds })` → `{ status: "completed" | "partial", affectedCount, auditId, errors: { messageId, message }[] }`
   5. `mark_not_spam({ messageIds })` → `{ status: "completed" | "partial", affectedCount, auditId, errors: { messageId, message }[] }`
   6. `test_account_connection({ email, providerId?, authMode, imapHost?, imapPort?, smtpHost?, smtpPort?, secret })` → `{ ok, imapLatencyMs: number | null, detectedCapabilities: string[], message }`
   7. `start_oauth_login({ providerId, emailHint?, clientIdOverride?, clientSecretOverride? })` → `{ status: "authorized" | "clientIdRequired" | "cancelled" | "failed", email: string | null, accessTokenExpiresAt: string | null, tokenPayloadJson: string | null, message }`（使用系统默认浏览器 + `127.0.0.1:0` PKCE 临时回调；未提供内置公开 Client ID 时返回 `"clientIdRequired"` 触发前端自备 Client ID 输入）
   8. `delete_account({ accountId })` → `{ deleted: boolean }`

3. **已有自启动能力前端接入**：
   - `get_autostart_status()` → `{ enabled, supported, platform, method, target, requiresApproval }`
   - `set_autostart_enabled({ enabled })` → `AutostartStatusDto`

4. **前端界面与交互边界约定**：
   - **独立全页设置路由**：使用 `/settings?tab=general|accounts|credentials|ai|notifications|rules|analytics` 取代原 `SettingsSheet` 抽屉；左栏导航 + 右侧宽屏内容区，顶部「返回收件箱」并支持 `Esc` 返回；`/settings/credentials` 自动重定向至 `/settings?tab=credentials`；General 标签接入开机自启动开关，Accounts 标签支持多账号列表与删除确认。
   - **多登录方式加账号向导**：首屏提供主流服务快捷卡片（`Gmail` / `Outlook` / `QQ 邮箱` / `网易 163` / `iCloud` / `企业邮 & 其他 IMAP`），按 `supportedAuthModes` 动态渲染 OAuth2 浏览器授权 / 应用专用密码 / 授权码表单，提供邮箱专项指引（如 QQ 16 位授权码区别于登录密码）、连接测试与 BYO Client ID 回退流程。
   - **系统文件夹与 Gmail 交互**：`SidebarNav` 展示 `收件箱 (inbox)`、`已加星标 (starred)`、`已归档 (archive)`、`垃圾邮件 (spam)`、`垃圾箱 (trash)` 及计数角标；支持列表悬浮快捷操作、多选批量工具栏、快捷键（`e` 归档、`#` 删除、`!` 举报垃圾、`s` 星标、`Shift+I` 已读、`Shift+U` 未读）以及带「撤销」按钮的 Toast。
   - **图标轨可折叠侧边栏**：桌面端将 `SidebarNav` 从 `collapsible="offcanvas"` 改为 `collapsible="icon"`（折叠宽度 `3rem` 图标轨 + Tooltip，零横向溢出），移动端保留 offcanvas 抽屉。
