# Tuulik（风铃）系统架构文档 (ARCHITECTURE)

| 字段 | 内容 |
| --- | --- |
| **项目名称** | **Tuulik**（风铃） |
| **文档版本** | `v1.0.0` |
| **架构路线** | **路线 A**：纯 Rust 独立无头守护进程 + Tauri v2 桌面壳 + TanStack Start 纯 SPA + `@jolio` |
| **开源协议** | `GPL-3.0-only` |
| **参考标杆** | `/Users/jsonlee/Projects/Ruum`（Workspace 分层、`ruum-adk` + `ai_cli`、`LazyCredentialStore`、`ruum-watchdog`、Mark-and-Review、`ruum mcp`、三端 `Factory + Adapter` 与 `xtask` 门禁） |
| **关联文档** | [产品需求文档 (PRD.md)](./PRD.md) · [初稿规格书 (SPEC.md)](../.artifacts/SPEC.md) |

---

## 1. 架构总览与核心不变量 (Architecture Overview & Invariants)

### 1.1 总体进程拓扑

Tuulik 严格采用 **前后端进程分离（Headless Daemon + Thin GUI Shell）** 架构：后台守护进程 `tuulik-daemon` 拥有邮件同步、SQLite 单写协调、AI 分类与蒸馏调度、离线幂等回写与风铃通知路由的全部运行时主权；桌面端 `tuulik-app`（Tauri v2 + WebView）仅在用户需要浏览、搜索、审阅清理或配置时按需加载，关闭主窗口即彻底释放 WebView 内存。外部 Agent 通过无头 `tuulik mcp [--read-only]` 复用 `tuulik-core` 与 Daemon IPC 协同工作。

```mermaid
flowchart TB
    subgraph OS["OS 原生能力层 (Tri-Platform Factory + Adapter)"]
        Keychain["OS Keychain\n仅存 32B 根密钥"]
        Autostart["开机自启\nlaunchd / systemd --user / HKCU Run"]
        Notify["OS 原生通知\n含验证码一键复制"]
        OsAuth["OS 原生鉴权\nTouch ID / zenity / WinForms"]
        Tray["系统托盘 / Menu Bar"]
        PowerNet["睡眠唤醒 & 网络变化监听"]
    end

    subgraph Daemon["tuulik-daemon (纯 Rust 无头守护进程 · 0 WebView)"]
        SyncMgr["tuulik-mail\nProvider Registry / IMAP IDLE / SMTP / OAuth2"]
        Triage["三层分类管道\nL0 硬规则 -> L1 Laya/Jev -> L2 ADK/CLI"]
        Bell["风铃通知调度器\nInstant / Digest 窗口 / Silent / DND"]
        Distill["日/周/月规则蒸馏调度器"]
        Outbox["离线幂等回写与清理执行队列"]
        IpcSrv["Local IPC Server\nUnix Socket / Named Pipe + ipc.token"]
    end

    subgraph Core["tuulik-core (领域层 & 持久化)"]
        SQLite["SQLite (WAL + FTS5)\n消息/规则/纠错记忆/分析台账/队列/审计"]
        Creds["LazyCredentialStore\nAES-256-GCM + HMAC-SHA256 + AAD + zeroize"]
        Guard["CleanupGuard\n白名单/星标排除/Fail-Closed"]
        Sanitizer["HTML 清洗器 (ammonia)\n禁 JS / 去追踪像素"]
    end

    subgraph GUI["tuulik-app (Tauri v2 壳) + apps/web (按需启动/关窗销毁)"]
        Tauri["Tauri Commands + tuulik-mail:// 安全协议"]
        SPA["TanStack Start 纯 SPA\nReact 19 + Tailwind v4 + @jolio"]
        Sandbox["iframe sandbox 阅读器\n严格 CSP / 按需加载远图"]
    end

    subgraph Headless["无头外部入口 (0 GUI 启动)"]
        MCP["tuulik mcp [--read-only]\nstdio JSON-RPC 2.0 (2024-11-05)"]
        CLI["tuulik CLI"]
    end

    SyncMgr <--> SQLite
    SyncMgr --> Triage
    Triage --> SQLite
    Triage --> Bell
    Bell --> Notify
    Distill <--> SQLite
    Outbox <--> SQLite
    Outbox <--> SyncMgr
    Outbox --> Guard
    PowerNet --> SyncMgr
    Daemon --> Autostart
    Daemon --> Tray
    Daemon <--> IpcSrv
    Core --> Keychain
    Creds --> Keychain

    Tauri <--> IpcSrv
    Tauri --> Sanitizer
    Tauri --> SPA
    SPA --> Sandbox

    MCP <--> IpcSrv
    MCP --> Guard
    MCP -. "expunge_messages 双重确认" .-> Tauri
    MCP -. "OS 生物/密码验证" .-> OsAuth
    CLI <--> IpcSrv
```

### 1.2 系统级架构不变量 (Architectural Invariants)

继承 Ruum `AGENTS.md` 的「不变量驱动工程」哲学，以下 10 条不变量在全仓库强制执行并须由自动化测试守护：

1. **零 WebView 后台常驻**：关闭主窗口仅保留纯 Rust `tuulik-daemon` 与轻量托盘，WebView 实例必须销毁，后台常驻内存预算 `<= 40 MB RSS`。
2. **单根密钥懒加载凭据库**：遵循 Ruum `LazyCredentialStore` 模式（参考 `Ruum/crates/ruum-core/src/credentials.rs#L1-L65`），OS Keychain 仅存唯一一条 32 字节根密钥；所有邮箱 OAuth2 Token、授权码、AI API Key 以 `AES-256-GCM` + `HMAC-SHA256` 子密钥 + OS 用户绑定 AAD 存于本地密文文件，内存中经 `zeroize` 析构清零；密文文件不存在时 `get`/`delete` 零钥匙串调用直接短路。
3. **严格单向依赖图 (DAG)**：`tuulik-core` 绝不依赖 `tuulik-daemon` 或 `tuulik-app`（Tauri）；`tuulik-decision` 与 `tuulik-adk` 彼此解耦，由 `tuulik-daemon` 管道编排。
4. **标记与破坏性执行物理隔离**：任何批量清理（含垃圾箱一键清理、分类批量清理与 MCP 调用）必须先经 `CleanupGuard` 生成只读 `CleanupPlan`（强制剔除星标与白名单保护项），未经用户 Review 确认不得产生远端写操作。
5. **高危操作 Fail-Closed**：`expunge_messages`（永久删除）通过 MCP 或自动化触发时，必须依次通过 `CleanupConfirmAdapter` GUI 复选框确认与 `AuthAdapter` OS 原生验证；无桌面会话、取消或超时一律拒绝并保持零变更。
6. **远端写操作持久化幂等队列**：所有 IMAP 变更（已读、星标、归档、移垃圾箱、Expunge、RFC 8058 退订）一律先落 `mutation_queue`（含 `idempotency_key`），由守护进程异步幂等回写，杜绝离线丢单或 UI 阻塞。
7. **HTML 邮件零信任渲染**：邮件 HTML 必须在 Rust 侧完成白名单清洗后再通过 `tuulik-mail://` 自定义协议注入 `<iframe sandbox>`，配合 `script-src 'none'` CSP 与默认阻断远程图片，严禁在主 SPA DOM 直接 `dangerouslySetInnerHTML`。
8. **全量分析台账与可回滚蒸馏**：每一次人工标记与 L0/L1/L2 判定都必须记录至 `analysis_records`；所有周期蒸馏对 `l0_rules` / `user_profile_prompts` 的修改均保留版本与回滚快照，且验证码高置信度预检默认可穿透非显式锁定的 `Silent` 规则以防误静音。
9. **三端无条件编译 `Factory + Adapter`**：macOS、Linux、Windows 所有 OS 适配层封装为 `<Domain>Os` + `<Domain>Env` + `<Domain>Adapter` trait + 无状态三端 Adapter + `<Domain>Factory`，三端代码在任意平台均无条件编译并接受跨 OS 单元测试（参考 `Ruum/AGENTS.md#L62-L71`）。
10. **零 `unsafe` 与严格 Clippy 门禁**：工作区强制 `unsafe_code = "deny"`、`clippy::all = "deny"`、`clippy::pedantic = "deny"`、`clippy::nursery = "warn"`，且 `cargo xtask lint` 附加 `-D warnings`。

---

## 2. 仓库目录与 Rust 7-Crate Workspace 依赖边界

### 2.1 目录布局

```text
Tuulik/
├── Cargo.toml                  # Workspace (edition = "2024", resolver = "3", license = "GPL-3.0-only")
├── rust-toolchain.toml         # 固定 Rust 版本 (与 Ruum 对齐)
├── rustfmt.toml                # max_width = 80, stable options only
├── LICENSE                     # GPL-3.0-only
├── AGENTS.md                   # 工程契约、命令门禁、模块归属与架构不变量
├── Makefile                    # build / dev / lint / test / bundle / ci / install
├── docs/
│   ├── PRD.md                  # 正式产品需求文档
│   └── ARCHITECTURE.md         # 本架构文档
├── crates/
│   ├── tuulik-core/            # 领域模型、SQLite+FTS5、LazyCredentialStore、L0 规则与台账、CleanupGuard、HTML 清洗、IPC 协议、三端 Adapter、MCP Server
│   ├── tuulik-mail/            # Provider Registry、OAuth2 PKCE、IMAP/IDLE/SMTP 客户端、MIME/GB18030 解码、同步引擎与 Outbox 回写
│   ├── tuulik-decision/        # System 1 决策模型层：DecisionEngine trait、Laya 本地推理(ONNX/MLX-HTTP)、Jev API 客户端、OTP 快速预检器
│   ├── tuulik-adk/             # System 2 生成式 AI 门面：AgentBackend trait、DirectApiBackend (OpenAI/Anthropic/Ollama)、AiCliBackend (Agy/Pi/Codex/Custom)、延迟测速、[v2 AcpBackend 预留]
│   ├── tuulik-daemon/          # 独立无头守护进程：同步编排、L0->L1->L2 分类管道、风铃通知调度器、日/周/月规则蒸馏引擎、IPC 服务端、系统托盘与睡眠监听
│   └── tuulik-app/             # Tauri v2 桌面入口 (src-tauri)：窗口按需生命周期、Tauri Commands (转发 IPC)、tuulik-mail:// 沙盒协议、--confirm-cleanup 确认窗、CLI 分发入口
├── apps/
│   └── web/                    # TanStack Start 纯 SPA (pnpm + Vite + React 19 + Tailwind v4 + @jolio)
├── xtask/                      # cargo xtask lint / cross-lint / fmt / clippy / test / ci / bundle / package / release-*
└── packaging/                  # macOS Info.plist & icns / Linux .desktop & AppImage / Windows MSI & NSIS
```

### 2.2 7-Crate 依赖 DAG 与边界约束

```mermaid
flowchart BT
    core["tuulik-core\n(Domain / SQLite / Creds / Guard / IPC / OS Adapters / MCP)"]
    mail["tuulik-mail\n(Provider Registry / IMAP IDLE / SMTP / OAuth2 / MIME)"]
    decision["tuulik-decision\n(System 1: Laya / Jev / OTP Precheck)"]
    adk["tuulik-adk\n(System 2: DirectApi / AiCli / AgentBackend trait)"]
    daemon["tuulik-daemon\n(Headless Runtime / Pipeline / Bell / Distillation / IPC Server)"]
    app["tuulik-app\n(Tauri v2 Shell / Custom Protocol / Confirm Window / CLI)"]
    xtask["xtask\n(Lint / Test / Bundle / Package)"]

    mail --> core
    decision --> core
    adk --> core
    daemon --> core
    daemon --> mail
    daemon --> decision
    daemon --> adk
    app --> core
    app --> daemon
```

| Crate | 核心职责 | 严禁依赖 / 边界红线 |
| --- | --- | --- |
| **`tuulik-core`** | 领域结构体、SQLite Schema/Migration/DAO、FTS5 检索、`LazyCredentialStore`、`CleanupGuard`、`ammonia` HTML 清洗、IPC 消息契约、三端 `Factory+Adapter`、`McpServer`（`stdio` JSON-RPC 2.0） | 严禁依赖 Tauri、`tokio` 运行时重耦合（核心校验与数据逻辑保持可同步测试）、具体 IMAP/LLM SDK |
| **`tuulik-mail`** | Provider Registry、OAuth2 PKCE、`MailTransport` trait、IMAP/IDLE/SMTP 实现、`RFC 2971`、Modified UTF-7、`GB18030`/`GBK` MIME 解析、双向增量同步与 `RFC 8058` 退订执行 | 严禁直接操作 UI 或弹通知；所有状态持久化经 `tuulik-core` trait/store |
| **`tuulik-decision`** | `DecisionEngine` trait、`LayaBackend`（进程内 ONNX Runtime / 本地 HTTP Sidecar 兼容 MLX）、`JevBackend`（HTTPS API）、确定性验证码/激活特征预检器 | 严禁依赖 `tuulik-adk` 或具体大语言模型 Prompt 模板 |
| **`tuulik-adk`** | `AgentBackend` trait、`DirectApiBackend`（对齐 `ruum-adk`：`AiProtocol::OpenAi\|Anthropic`、`Zeroizing` Key、`CancelToken`、延迟测速）、`AiCliBackend`（对齐 `ruum-core/ai_cli.rs`：`Agy`/`Pi`/`Codex`/`Custom` + `CommandRunner`）、动态 Prompt 组装器、v2 `AcpBackend` 扩展位 | 严禁在 v1 引入 ACP 协议实现；严禁直接执行清理动作 |
| **`tuulik-daemon`** | 独立常驻进程入口：账号同步任务监督器、L0→L1→L2 管道执行器、风铃通知调度器（`Instant`/`Digest`/`Silent`/DND）、日/周/月规则蒸馏定时器、Outbox 回写调度、Local IPC Server、单实例锁 | 严禁依赖 Tauri WebView 或前端构建产物 |
| **`tuulik-app`** | Tauri v2 桌面壳与统一二进制分发入口（`tuulik` GUI / `tuulik daemon` / `tuulik mcp [--read-only]` / `tuulik --confirm-cleanup`）：窗口按需创建与销毁、托盘菜单桥接、`tuulik-mail://` 协议处理器、Tauri Commands | 严禁把业务规则、SQL 拼接或 IMAP 连接逻辑放进 Tauri Command，一律经 Local IPC 委托给 `tuulik-daemon` |
| **`xtask`** | 跨平台检查与打包工具链：`lint`、`cross-lint`、`fmt`、`clippy`、`test`、`ci`、`bundle`、`package`、`release-*` | 独立工具包，不进入运行时依赖图 |

> **分发形态说明**：对外安装统一提供 `tuulik` 与 `tuulik-daemon`（或单二进制子命令 `tuulik daemon` / `tuulik mcp` / `tuulik gui` 并在 `tuulik mcp` 路径零初始化 Tauri/WebView，对齐 `ruum mcp` 架构），确保 `tuulik mcp` 冷启动 `< 50 ms` 且 `stdout` 绝对干净。

---

## 3. Daemon ↔ Tauri / CLI / MCP Local IPC 协议设计

参考 Ruum `crates/ruum-core/src/confirm.rs#L1-L120` 的本地 IPC 安全实践，设计轻量、跨平台、双向事件流的 Local IPC 通道：

### 3.1 传输层与身份鉴权
- **传输实现**：使用 `interprocess` crate（与 Ruum `Cargo.toml` 保持一致）：
  - **macOS / Linux**：Unix Domain Socket，路径位于 `<runtime_or_config_dir>/tuulik/daemon.sock`，强制校验 `MAX_SOCKET_PATH_BYTES <= 96`（低于 POSIX `sun_path` 104/108 字节上限；超长时自动回退至 `/tmp/tuulik-<uid-hash>.sock` 并设目录权限 `0700`）。
  - **Windows**：每用户 Named Pipe `\\.\pipe\tuulik-daemon-<user-sid-hash>`，带当前用户 DACL 访问控制。
- **鉴权握手**：`tuulik-daemon` 启动时生成（或复用）32 字节加密随机 `ipc.token` 存于 `<config_dir>/tuulik/ipc.token`（Unix 权限 `0600`，Windows 当前用户 ACL）。任意客户端连接后的首帧必须发送 `AuthHello { token, client_kind, protocol_version }`，未通过验证立即断开连接。
- **单实例锁与按需拉起**：守护进程持有 `<config_dir>/tuulik/daemon.lock` 文件锁；当 `tuulik-app` / `tuulik CLI` / `tuulik mcp` 连接失败时，检测锁状态并自动以 detached 后台方式拉起 `tuulik-daemon`（Windows 强制 `CREATE_NO_WINDOW = 0x0800_0000`），指数退避等待握手就绪（上限 5s）。

### 3.2 帧格式与核心消息契约
- **编码与限流**：换行分隔 JSON（NDJSON），单帧最大 `MAX_LINE = 1 MiB`（`1 << 20`），全双工多路复用（通过 `req_id: u64` 匹配 Request/Response，通过 `event` 帧承载服务端推送）。
- **核心 RPC 与事件表**：

| 命名空间 | RPC 方法 (`client -> daemon`) | 服务端推送事件 (`daemon -> client`) |
| --- | --- | --- |
| **System** | `system.ping`, `system.status`, `system.shutdown` | `daemon.health_changed` |
| **Account** | `account.list`, `account.detect_provider`, `account.add`, `account.update`, `account.remove`, `account.sync_now` | `account.sync_progress`, `account.auth_expired`, `account.connection_state` |
| **Mail** | `mail.list_unified`, `mail.get_thread`, `mail.get_message`, `mail.search_fts`, `mail.send`, `mail.download_attachment` | `mail.arrived`, `mail.updated`, `mail.removed` |
| **Triage & AI** | `triage.mark_message`, `triage.list_categories`, `triage.upsert_category`, `triage.list_rules`, `triage.toggle_rule`, `triage.revert_rule`, `ai.probe_and_benchmark`, `ai.reclassify_message` | `triage.classified`, `bell.digest_ready` |
| **Distillation** | `distill.run_now`, `distill.list_runs`, `distill.list_proposals`, `distill.apply_proposal`, `distill.reject_proposal`, `distill.get_stats`, `distill.list_profiles`, `distill.rollback_profile` | `distill.proposal_ready`, `distill.completed` |
| **Cleanup** | `cleanup.plan`, `cleanup.commit`, `cleanup.unsubscribe`, `cleanup.list_audit_logs`, `whitelist.list`, `whitelist.upsert`, `whitelist.delete` | `cleanup.job_progress`, `cleanup.job_done` |
| **Confirm (反向)** | `confirm.request_gui_approval`（Daemon/MCP 请求活跃 GUI 展示确认窗） | `confirm.decision_submitted` |

---

## 4. SQLite 核心数据模型、FTS5 与凭据加密存储

### 4.1 SQLite 并发与可靠性配置
- 库文件位置：`<data_dir>/tuulik/tuulik.db`（使用 `rusqlite` `bundled` + `fts5` 特性）。
- 启动 PRAGMA：`journal_mode = WAL`、`synchronous = NORMAL`、`foreign_keys = ON`、`busy_timeout = 5000`、`temp_store = MEMORY`。
- 写入架构：**单写线程队列（Writer Actor）+ 多只读连接池**，彻底杜绝多线程并发写触发 `SQLITE_BUSY`；Schema 变更通过内置单调递增 `schema_migrations` 表自动幂等升级。

### 4.2 核心表结构设计 (DDL 摘要)

```sql
-- 1. 邮箱账号与同步状态
CREATE TABLE accounts (
    id                  TEXT PRIMARY KEY,              -- UUID v4
    email               TEXT NOT NULL UNIQUE,
    display_name        TEXT NOT NULL,
    provider_id         TEXT NOT NULL,                 -- gmail | outlook | netease_163 | qq | alimail | ...
    auth_mode           TEXT NOT NULL,                 -- oauth2_pkce | app_password | basic_tls
    credential_ref      TEXT NOT NULL,                 -- LazyCredentialStore key (绝不存明文)
    imap_host           TEXT NOT NULL,
    imap_port           INTEGER NOT NULL,
    smtp_host           TEXT NOT NULL,
    smtp_port           INTEGER NOT NULL,
    max_concurrency     INTEGER NOT NULL DEFAULT 2,    -- QQ 等邮局限流控制
    idle_renew_secs     INTEGER NOT NULL DEFAULT 360,  -- 国内默认 6min，海外 15-25min
    sync_status         TEXT NOT NULL DEFAULT 'idle',  -- idle | syncing | error | auth_expired
    last_sync_at        INTEGER,
    last_error          TEXT,
    created_at          INTEGER NOT NULL,
    updated_at          INTEGER NOT NULL
);

-- 2. 远端文件夹与规范角色映射
CREATE TABLE folders (
    id                  TEXT PRIMARY KEY,
    account_id          TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    remote_name_raw     TEXT NOT NULL,                 -- 原始 IMAP 名 (含 Modified UTF-7)
    display_name        TEXT NOT NULL,                 -- 解码后显示名
    canonical_role      TEXT NOT NULL,                 -- inbox | sent | drafts | trash | spam | archive | custom
    uid_validity        INTEGER,
    highest_modseq      INTEGER,
    last_seen_uid       INTEGER NOT NULL DEFAULT 0,
    unread_count        INTEGER NOT NULL DEFAULT 0,
    UNIQUE(account_id, remote_name_raw)
);

-- 3. 邮件主表
CREATE TABLE messages (
    id                  TEXT PRIMARY KEY,              -- 内部 UUID v4
    account_id          TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    folder_id           TEXT NOT NULL REFERENCES folders(id) ON DELETE CASCADE,
    remote_uid          INTEGER NOT NULL,
    rfc_message_id      TEXT,                          -- Message-ID header
    thread_id           TEXT NOT NULL,                 -- X-GM-THRID 或 References 归一化线程 ID
    from_name           TEXT,
    from_email          TEXT NOT NULL,
    from_domain         TEXT NOT NULL,
    to_json             TEXT NOT NULL,                 -- JSON array
    cc_json             TEXT NOT NULL DEFAULT '[]',
    subject             TEXT NOT NULL DEFAULT '',
    subject_fingerprint TEXT NOT NULL DEFAULT '',      -- 去数字/订单号后的模板指纹，供蒸馏使用
    snippet             TEXT NOT NULL DEFAULT '',
    body_text           TEXT NOT NULL DEFAULT '',      -- 纯文本/清洗 Markdown
    body_html_sanitized TEXT,                          -- ammonia 清洗后安全 HTML
    has_remote_images   INTEGER NOT NULL DEFAULT 0,
    list_id             TEXT,
    list_unsubscribe    TEXT,                          -- 原始 List-Unsubscribe header
    list_unsub_post     TEXT,                          -- RFC 8058 List-Unsubscribe-Post
    extracted_otp       TEXT,                          -- 提取到的验证码 (可选，过期后可定时清空)
    is_read             INTEGER NOT NULL DEFAULT 0,
    is_starred          INTEGER NOT NULL DEFAULT 0,
    is_deleted_local    INTEGER NOT NULL DEFAULT 0,    -- 软删标记，待 Outbox 回写
    size_bytes          INTEGER NOT NULL DEFAULT 0,
    category_id         TEXT NOT NULL REFERENCES categories(id),
    urgency             TEXT NOT NULL,                 -- instant | digest | silent
    merge_eligible      INTEGER NOT NULL DEFAULT 1,
    triage_source       TEXT NOT NULL,                 -- user_mark | l0_rule | l1_decision | l2_llm | fallback
    triage_confidence   REAL NOT NULL DEFAULT 0.0,
    ai_summary          TEXT,
    received_at         INTEGER NOT NULL,
    opened_at           INTEGER,                       -- 首次阅读时间 (行为信号)
    cleaned_at          INTEGER,                       -- 被用户清理时间 (行为信号)
    created_at          INTEGER NOT NULL,
    UNIQUE(account_id, folder_id, remote_uid)
);

-- 3.1 FTS5 全文检索虚拟表 (trigram tokenizer 原生兼顾中英文子串检索)
CREATE VIRTUAL TABLE messages_fts USING fts5(
    message_id UNINDEXED,
    subject,
    from_name,
    from_email,
    body_text,
    ai_summary,
    tokenize = 'trigram'
);

-- 4. 分类定义表 (内置 + 用户自定义)
CREATE TABLE categories (
    id                  TEXT PRIMARY KEY,              -- verification | work | finance | collab | order | newsletter | promo | spam | custom_*
    name                TEXT NOT NULL,
    description_prompt  TEXT NOT NULL,                 -- 注入 L2 的自然语言分类定义
    default_urgency     TEXT NOT NULL,                 -- instant | digest | silent
    default_merge       INTEGER NOT NULL DEFAULT 1,
    is_builtin          INTEGER NOT NULL DEFAULT 0,
    sort_order          INTEGER NOT NULL DEFAULT 100
);

-- 5. L0 本地确定性硬规则表
CREATE TABLE l0_rules (
    id                  TEXT PRIMARY KEY,
    match_type          TEXT NOT NULL,                 -- sender | domain | list_id | header | subject_pattern
    match_value         TEXT NOT NULL,
    account_scope       TEXT,                          -- NULL 表示全局，否则仅限指定 account_id
    target_category_id  TEXT NOT NULL REFERENCES categories(id),
    urgency_override    TEXT,                          -- NULL 表示跟随分类默认，或 instant | digest | silent
    source              TEXT NOT NULL,                 -- user | daily_distill | weekly_distill | monthly_distill
    pinned              INTEGER NOT NULL DEFAULT 0,    -- 用户锁定，禁止蒸馏自动淘汰
    priority            INTEGER NOT NULL DEFAULT 100,
    hit_count           INTEGER NOT NULL DEFAULT 0,
    correction_count    INTEGER NOT NULL DEFAULT 0,
    enabled             INTEGER NOT NULL DEFAULT 1,
    distill_run_id      TEXT,                          -- 关联蒸馏批次，支持一键撤销
    created_at          INTEGER NOT NULL,
    updated_at          INTEGER NOT NULL
);

-- 6. 语义纠错记忆库 (Top-K Few-Shot 检索源)
CREATE TABLE correction_memory (
    id                  TEXT PRIMARY KEY,
    from_email          TEXT,
    from_domain         TEXT NOT NULL,
    subject_fingerprint TEXT NOT NULL,
    user_reason         TEXT NOT NULL,                 -- 用户输入的自然语言规则说明
    prev_category_id    TEXT,
    target_category_id  TEXT NOT NULL REFERENCES categories(id),
    target_urgency      TEXT,
    weight              REAL NOT NULL DEFAULT 1.0,
    compacted_into_id   TEXT,                          -- 周蒸馏去重压缩指针
    active              INTEGER NOT NULL DEFAULT 1,
    created_at          INTEGER NOT NULL
);

-- 7. 全量分析台账 (核心数据资产，驱动日/周/月规则蒸馏与成本报表)
CREATE TABLE analysis_records (
    id                  TEXT PRIMARY KEY,
    message_id          TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
    account_id          TEXT NOT NULL,
    from_email          TEXT NOT NULL,
    from_domain         TEXT NOT NULL,
    list_id             TEXT,
    subject_fingerprint TEXT NOT NULL,
    source              TEXT NOT NULL,                 -- user_mark | l0_rule | l1_decision | l2_llm | fallback
    rule_id             TEXT,                          -- 若由 L0 命中，记录对应 l0_rules.id
    model_id            TEXT,                          -- L1/L2 使用的模型名
    predicted_category  TEXT NOT NULL,
    predicted_urgency   TEXT NOT NULL,
    confidence          REAL NOT NULL,
    was_corrected       INTEGER NOT NULL DEFAULT 0,
    corrected_category  TEXT,
    corrected_urgency   TEXT,
    latency_ms          INTEGER NOT NULL DEFAULT 0,
    prompt_tokens       INTEGER NOT NULL DEFAULT 0,
    completion_tokens   INTEGER NOT NULL DEFAULT 0,
    opened_at           INTEGER,
    cleaned_at          INTEGER,
    created_at          INTEGER NOT NULL
);

-- 8. 蒸馏运行记录与待审阅提案
CREATE TABLE distillation_runs (
    id                  TEXT PRIMARY KEY,
    tier                TEXT NOT NULL,                 -- daily | weekly | monthly
    window_start        INTEGER NOT NULL,
    window_end          INTEGER NOT NULL,
    status              TEXT NOT NULL,                 -- running | completed | failed
    stats_json          TEXT NOT NULL,                 -- L0 拦截率、节省 Token、新增/淘汰规则数等
    started_at          INTEGER NOT NULL,
    finished_at         INTEGER
);

CREATE TABLE distillation_proposals (
    id                  TEXT PRIMARY KEY,
    run_id              TEXT NOT NULL REFERENCES distillation_runs(id) ON DELETE CASCADE,
    tier                TEXT NOT NULL,                 -- daily | weekly | monthly
    action_type         TEXT NOT NULL,                 -- add_l0 | demote_l0 | merge_l0 | compact_memory | update_profile | suggest_silent | suggest_unsub
    summary             TEXT NOT NULL,
    payload_json        TEXT NOT NULL,                 -- 变更内容 + 支撑样本邮件 ID 列表
    rollback_json       TEXT,                          -- 应用前快照，支持一键撤销
    status              TEXT NOT NULL DEFAULT 'pending', -- pending | auto_applied | applied | rejected | reverted
    created_at          INTEGER NOT NULL,
    resolved_at         INTEGER
);

-- 9. 版本化用户邮件偏好画像 Prompt (月蒸馏产出)
CREATE TABLE user_profile_prompts (
    version             INTEGER PRIMARY KEY AUTOINCREMENT,
    prompt_text         TEXT NOT NULL,                 -- 严格限长 <= 500 tokens
    distill_run_id      TEXT REFERENCES distillation_runs(id),
    is_active           INTEGER NOT NULL DEFAULT 0,
    created_at          INTEGER NOT NULL
);

-- 10. 离线幂等回写队列、白名单与审计日志
CREATE TABLE mutation_queue (
    id                  TEXT PRIMARY KEY,
    idempotency_key     TEXT NOT NULL UNIQUE,
    account_id          TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    op_type             TEXT NOT NULL,                 -- set_read | set_star | archive | move_trash | expunge | unsubscribe_rfc8058
    payload_json        TEXT NOT NULL,
    status              TEXT NOT NULL DEFAULT 'pending', -- pending | in_flight | done | dead_letter
    attempts            INTEGER NOT NULL DEFAULT 0,
    next_retry_at       INTEGER NOT NULL,
    last_error          TEXT,
    created_at          INTEGER NOT NULL
);

CREATE TABLE whitelist_entries (
    id                  TEXT PRIMARY KEY,
    match_type          TEXT NOT NULL,                 -- sender | domain
    match_value         TEXT NOT NULL UNIQUE,
    note                TEXT,
    created_at          INTEGER NOT NULL
);

CREATE TABLE audit_logs (
    id                  TEXT PRIMARY KEY,
    actor               TEXT NOT NULL,                 -- gui_user | mcp_client | daemon_distill
    action              TEXT NOT NULL,                 -- trash_messages | expunge_messages | unsubscribe | rule_change
    affected_count      INTEGER NOT NULL DEFAULT 0,
    os_auth_verified    INTEGER NOT NULL DEFAULT 0,
    detail_json         TEXT NOT NULL,
    created_at          INTEGER NOT NULL
);
```

**关键复合索引**：
- `idx_messages_unified (received_at DESC, is_deleted_local)` — 合并收件箱分页主索引
- `idx_messages_cat_time (category_id, received_at DESC, is_read, is_starred)` — 分类视图与批量清理筛选索引
- `idx_messages_thread (thread_id, received_at ASC)` — 会话折叠索引
- `idx_l0_rules_lookup (enabled, match_type, match_value, priority DESC)` — `< 5ms` L0 规则精确查找
- `idx_analysis_distill (created_at, from_domain, from_email, source)` — 日/周/月蒸馏聚合查询
- `idx_mutation_queue_due (status, next_retry_at)` — Outbox 轮询索引

### 4.3 `LazyCredentialStore` 加密凭据存储（对齐 Ruum）
复用 Ruum `crates/ruum-core/src/credentials.rs` 验证过的设计：
1. OS Keychain（`keyring` crate：`apple-native` / `windows-native` / `async-secret-service`）中**仅保存一条 32 字节随机根密钥**（Service: `tuulik.desktop`，Account: `root-secret-v1`）。
2. 所有业务密钥——按命名空间隔离为 `tuulik.mail`（账号 OAuth2 access/refresh token、IMAP 授权码）与 `tuulik.ai`（Direct API Key、Jev API Key）——均序列化后使用从根密钥派生的 `HMAC-SHA256` 子密钥（`KDF_INFO = b"tuulik:device-credentials:v1"`）与 `AES-256-GCM` 加密，绑定 OS 当前用户身份作为 AAD，原子替换写入 `<config_dir>/tuulik/device-credentials.enc`（魔数 `TLDC`，权限 `0600`）。
3. 懒加载约束：构造 `LazyCredentialStore` 时零钥匙串 I/O；`device-credentials.enc` 不存在时 `get`/`delete` 直接短路；所有明文密钥类型包裹 `Zeroizing<String>` 并隐藏 `Debug` 输出。

---

## 5. 国内外邮箱 Provider Registry 与同步/保活状态机 (`tuulik-mail`)

### 5.1 Provider Registry 画像与自动识别

```rust
#[derive(Debug, Clone)]
pub struct ProviderProfile {
    pub id: &'static str,                    // e.g. "netease_163", "qq", "gmail", "outlook"
    pub domains: &'static [&'static str],
    pub imap_host: &'static str,
    pub imap_port: u16,                      // 默认 993 (Implicit TLS)
    pub smtp_host: &'static str,
    pub smtp_port: u16,                      // 默认 465 (SMTPS) 或 587 (STARTTLS)
    pub auth_modes: &'static [AuthMode],
    pub send_rfc2971_imap_id: bool,          // 网易系强制 true
    pub use_gmail_extensions: bool,          // Gmail 启用 X-GM-EXT-1
    pub max_concurrent_conns: u8,            // QQ/企业邮限制为 2，海外一般 3-4
    pub idle_renew_interval_secs: u64,       // 国内 300-480s，海外 900-1500s
    pub folder_aliases: &'static [(&'static str, CanonicalRole)],
}
```

**国内与海外核心避坑矩阵实现**：
- **自动识别顺序**：① 邮箱后缀精确匹配内置 Registry → ② 查 MX 记录归属（识别使用腾讯企业邮/网易企业邮/阿里企业邮/Google Workspace/M365 的自定义企业域名）→ ③ Mozilla ISPDB Autoconfig / Autodiscover → ④ 用户手动配置。
- **网易系（163/126/yeah.net/网易企业邮）**：TLS 握手建立后、`SELECT` 之前（按网易规范在 `LOGIN` 后立即发送）自动下发 `ID ("name" "Tuulik" "version" "<semver>" "vendor" "Tuulik" "contact" "https://github.com/JsonLee12138/Tuulik")`，彻底规避 `NO SELECT Unsafe Login`。
- **QQ 邮箱 / 腾讯企业邮**：内置 `Semaphore` 限制每账号最大活跃 IMAP 连接数为 `2`（1 条用于 `INBOX` `IDLE`，1 条用于按需正文/回写复用）；内置 RFC 3501 Modified UTF-7 编解码器正确映射「已发送」「草稿箱」「已删除」「垃圾邮件」「QQ邮件订阅」等中文文件夹。
- **新浪 / 搜狐 / 139 及传统邮局**：MIME 解析采用 `mail-parser` + `encoding_rs` 多级解码兜底，针对缺少 RFC 2047 封装的裸字节 Header、非标 `gb2312`/`gbk`/`gb18030` 字符集及跨行 RFC 2231 附件名实施自动探测与无损转 UTF-8。
- **JMAP & Graph 扩展边界**：`tuulik-mail` 对上层暴露统一的 `MailTransport` trait（`sync_incremental`, `watch_changes`, `fetch_body`, `apply_mutation`, `send_message`）；v1 提供 `ImapSmtpTransport`，v2 可无痛新增 `JmapTransport`（Fastmail/Stalwart）与 `GraphTransport`（Outlook/M365）。

### 5.2 `IMAP IDLE` 保活与休眠/断网恢复状态机

```mermaid
stateDiagram-v2
    [*] --> Disconnected
    Disconnected --> Connecting: "启动 / 定时重连 / 网络恢复事件"
    Connecting --> Authenticating: "TLS 握手成功"
    Connecting --> BackoffWait: "连接失败"

    Authenticating --> HandshakeExt: "XOAUTH2 / LOGIN 成功"
    Authenticating --> AuthExpired: "401 / Refresh 失效 (通知用户重授权)"

    HandshakeExt --> IncrementalSync: "完成 CAPABILITY / RFC2971 ID / 文件夹映射"
    IncrementalSync --> Idling: "按 UIDVALIDITY + CONDSTORE/UID 追平新邮件"

    Idling --> IncrementalSync: "收到 EXISTS / EXPUNGE 推送"
    Idling --> HeartbeatRenew: "达到 Provider idle_renew_secs (国内 5-8m)"
    HeartbeatRenew --> Idling: "DONE -> NOOP OK -> 重入 IDLE"
    HeartbeatRenew --> BackoffWait: "超时 / 连接半开(TCP RST)"

    Idling --> Suspended: "OS 睡眠事件 (Sleep)"
    Suspended --> Connecting: "OS 唤醒事件 (Wake) 立即触发重连"

    Idling --> BackoffWait: "网络接口切换 / IO 错误"
    BackoffWait --> Connecting: "指数退避 + Jitter (2s -> 4s -> 8s ... max 120s)"
```

- **OAuth2 Token 刷新**：Access Token 过期前 5 分钟由 `tuulik-mail` 在单飞互斥锁（Single-Flight Lock）下静默刷新并原子回写 `LazyCredentialStore`；Refresh Token 失效时转入 `AuthExpired` 状态并向前端推送轻量重授权提示，绝不进入死循环重试。

---

## 6. 双系统 AI 管道、风铃通知引擎与多层次规则蒸馏

### 6.1 三层混合分类与通知时序

```mermaid
sequenceDiagram
    participant Mail as tuulik-mail (IMAP IDLE)
    participant DB as SQLite (WAL)
    participant L0 as L0 本地硬规则 & OTP 预检
    participant L1 as L1 tuulik-decision (Laya/Jev)
    participant L2 as L2 tuulik-adk (API/CLI)
    participant Bell as 风铃通知调度器

    Mail->>DB: 1. 事务落库原始元数据 + 清洗后正文 + FTS5
    Mail->>L0: 2. 触发分类管道 (message_id)
    L0->>L0: 匹配 l0_rules + 验证码启发式预检 (<5ms)
    alt 命中 L0 (含验证码穿透校验)
        L0->>DB: 写 messages 分类/实时性 + analysis_records (source=l0_rule, 0 token)
    else 未命中 L0 且已启用 L1
        L0->>L1: 3. 发送标题+发件人+裁剪纯文本 (ms级单次前向推理)
        L1-->>L0: DecisionResult { category, urgency, merge_eligible, is_verification, confidence }
        alt confidence >= threshold 且无需深度摘要
            L0->>DB: 写结果 + analysis_records (source=l1_decision)
        else 低置信度 / 未启用 L1 / 需生成摘要
            L0->>DB: 检索分类 Prompt + 当前 UserProfilePrompt + Top-K correction_memory
            L0->>L2: 4. 组装有界 Prompt 调用 DirectApiBackend 或 AiCliBackend
            L2-->>L0: 结构化分类 + 实时性 + 一句话摘要 + token 用量
            L0->>DB: 写结果 + analysis_records (source=l2_llm)
        end
    end
    DB->>Bell: 5. 推送路由决策 (urgency, category, extracted_otp)
    alt urgency == Instant
        Bell->>Bell: 0 延迟触发 OS 原生通知 (附一键复制验证码 Action)
    else urgency == Digest
        Bell->>Bell: 写入窗口聚合缓冲队列 (到期按账号/分类/主题合并摘要推送)
    else urgency == Silent
        Bell->>Bell: 静默更新分类计数 (零弹窗)
    end
```

### 6.2 `tuulik-decision` (L1 System 1) 抽象与运行时

```rust
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DecisionOutput {
    pub category_id: String,
    pub urgency: Urgency,            // Instant | Digest | Silent
    pub merge_eligible: bool,
    pub is_spam: bool,
    pub is_verification: bool,
    pub confidence: f32,             // 0.0..=1.0
    pub latency_ms: u32,
}

pub trait DecisionEngine: Send + Sync {
    fn kind(&self) -> DecisionBackendKind; // LayaOnnx | LayaSidecar | JevApi
    fn classify(&self, input: &DecisionInput, cancel: &CancelToken)
        -> Result<DecisionOutput, DecisionError>;
    fn health_check(&self) -> Result<ProbeStats, DecisionError>;
}
```

- **Laya 本地运行双形态**（Apache 2.0，ModernBERT/mmBERT 多语言非自回归编码器）：
  1. **推荐首选**：`LayaHttpSidecar`（本地回环 HTTP 推理服务，原生支持 Apple Silicon MLX 与跨平台 ONNX Runtime，避免将百 MB 模型与推理运行库强耦合进主二进制，并支持按需引导下载 + SHA-256 校验）；
  2. **可选进程内**：`LayaOnnxBackend`（Feature-gated `ort` 进程内推理，方便桌面端零外部依赖一键运行）。
- **Jev 托管 API**：HTTPS 低延迟接口，API Key 存于 `LazyCredentialStore`；不开启 L1 时平滑降级至 L2。

### 6.3 `tuulik-adk` (L2 System 2) 与 ACP 预留边界

v1 完全对齐 Ruum 的双轨 AI 体验（参考 `Ruum/crates/ruum-adk/src/model.rs` 与 `Ruum/crates/ruum-core/src/ai_cli.rs`），并抽象出统一的 `AgentBackend` trait，确保 **v1 不做 ACP、v2 直接接入 Ruum 封装的 ACP 模块时上层零改动**：

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentBackendKind {
    DirectApi,   // v1: OpenAI / Anthropic / OpenAI-Compatible / Ollama (对齐 ruum-adk)
    AiCli,       // v1: Agy / Pi / Codex / Custom (对齐 ruum-core ai_cli.rs)
    // Acp,      // v2 预留: 接入 Ruum 统一封装的 Agent Client Protocol 后端
}

pub trait AgentBackend: Send + Sync {
    fn kind(&self) -> AgentBackendKind;
    fn run_structured(
        &self,
        req: &StructuredPromptRequest,
        cancel: &CancelToken,
    ) -> Result<StructuredPromptResponse, AdkError>;
    fn list_models(&self, cancel: &CancelToken) -> Result<Vec<DiscoveredModel>, AdkError>;
    fn benchmark_model(&self, model_id: &str, cancel: &CancelToken) -> Result<ModelSpeedResult, AdkError>;
}
```

- **有界 Prompt 组装器（防 Token 膨胀）**：总输入硬上限 `<= 4,000 tokens`（Windows Batch CLI 自动触发对齐 Ruum `compact_windows_batch_arg` 的 `5,500 chars` 安全裁剪）：
  1. 固定系统指令 + 严格 JSON Schema（~350 tokens）
  2. 当前所有启用的 `categories` 名称与自然语言说明（~300 tokens）
  3. 当前激活版本 `user_profile_prompts`（`<= 500 tokens`）
  4. 按 `from_domain` + `subject_fingerprint` + 关键词从 `correction_memory` 检索出的 **Top-K（默认 K=5）历史纠错 Few-Shot**（~450 tokens）
  5. 当前邮件头部与首尾裁剪后的纯文本正文（`<= 2,000 tokens`）

### 6.4 日/周/月多层次规则蒸馏流水线 (`tuulik-daemon::distillation`)

蒸馏任务由守护进程在设备空闲窗口调度（也支持前端「立即运行」），全部读写均记录在 `distillation_runs` 与 `distillation_proposals`，具备**防误静音安全阀**与**一键回滚快照**：

1. **每日战术蒸馏（Daily Distillation，0 Token 纯统计）**：
   - **扫描范围**：近 3 天内 `analysis_records` 中 `source IN ('l1_decision', 'l2_llm', 'user_mark')` 且尚未被 L0 覆盖的 `(from_email / list_id)` 桶。
   - **固化准入条件**：① 桶内样本 `>= 3` 封；② 分类与实时性一致性 `100%`；③ `was_corrected == 0` 且平均 `confidence >= 0.90`；④ **多用途发件人保护**：历史 30 天内该发件人不得出现过 `>= 2` 种不同分类（防止把同时发告警和促销的 `noreply@cloud.com` 粗暴固化）。
   - **生效策略**：归类到非敏感分类且不改变实时性或保持 `Digest` 的规则可按用户设置自动写入 `l0_rules`（`source = 'daily_distill'`，记录 `rollback_json` 支持一键撤销）；任何升级为 `Instant` 或降级为 `Silent` 的规则强制落入 `pending` 提案等待用户确认。
2. **每周策略蒸馏（Weekly Distillation，统计 + 轻量 L2 辅助）**：
   - **失效规则淘汰检测**：统计近 7 天每条非 `pinned` 的 `l0_rules` 的纠错率 `correction_count / hit_count`；当 `correction_count >= 2` 且纠错率 `> 20%` 时，生成 `demote_l0` 提案（附误判邮件样例）。
   - **跨发件人模板抽象**：聚合同一 `from_domain` 或相同 `subject_fingerprint` 下的多条高一致记录，提炼 `domain` 或 `subject_pattern` 规则提案。
   - **Few-Shot 记忆压缩**：对超过 50 条的活跃 `correction_memory` 按域名/分类聚类，调用 L2（或规则合并）去重精炼为高信息密度代表样例，保留原记录 ID 供追溯。
3. **每月画像蒸馏（Monthly Distillation，深度 L2 综合）**：
   - **最小样本门槛**：当月有效邮件 `< 30` 封时仅生成成本报表，不重写画像。
   - **用户偏好画像提炼**：向 L2 喂入「当月分类分布 + Top 纠错原因 + 高打开率主题特征 + 高清理率来源统计」（严格脱敏，仅传统计摘要与代表标题），生成新版本 `user_profile_prompts`（硬校验 `<= 500 tokens`），用户审核后切换 `is_active = 1`，旧版本永久保留支持一键回滚。
   - **冗余规则合并**：检测已被同一父域名/更通用规则完全覆盖的子规则并提出 `merge_l0` 提案。
   - **沉睡订阅与成本报表**：识别连续 30 天到达 `>= 5` 封、`opened_at IS NULL` 比例 `>= 95%` 且清理率 `>= 50%` 的来源，输出一键「降级为 `Silent`」或「执行 `RFC 8058` 退订」建议清单；同时生成月度成本报表（`L0 拦截率`、`估算节省 Token = L0 命中数 × 历史单封 L2 平均 Token`）。

### 6.5 风铃通知调度器 (`tuulik-daemon::bell`)
- **`Instant` 通道**：绕过聚合缓冲，0 延迟通过 `NotificationAdapter` 发送 OS 原生通知；若 `extracted_otp` 非空，附带平台原生 Action 按钮「复制验证码 `<code>`」（点击触发本地回调写入系统剪贴板并可选标记已读）。
- **`Digest` 通道**：维护内存 + SQLite 持久化的 `digest_buffer`，按用户配置周期（如每 15/30/60 分钟或定时点）触发冲刷；将同分类/同主题邮件归并，若超过 3 封且 L2 可用则生成 1–2 句精炼摘要，推送单条合并通知。
- **`Silent` 通道**：仅发射 IPC `mail.arrived` 事件更新前端柔和未读数，永不调用 `NotificationAdapter`。
- **防误静音安全阀**：若某邮件被 L0 验证码启发式预检器判定为高置信度 OTP（`otp_score >= 0.95`）且未命中用户显式 `pinned` 静音规则，则自动提升为 `Instant` 穿透推送。

---

## 7. 桌面壳与前端架构 (`tuulik-app` + `apps/web`)

### 7.1 Tauri v2 薄壳设计 (`tuulik-app`)
- **窗口生命周期**：启动主窗口时加载本地打包的 TanStack Start 纯 SPA 静态产物；当用户点击关闭窗口按钮（且启用托盘常驻）时，**显式销毁主 WebView 窗口**（而非仅 `hide()` 滞留内存），确保后台 WebView 进程归零；点击托盘图标或全局快捷键时瞬间重建窗口并通过 IPC 拉取最新状态。
- **独立确认窗口模式**：支持 `tuulik --confirm-cleanup <ipc-request-id>` 轻量入口，专供 MCP/后台服务在主窗口未打开时拉起 Mark-and-Review 确认弹窗。
- **Tauri Commands**：仅作为薄桥接层将前端请求转发至 `tuulik-daemon` Local IPC，并把 IPC 的 Server-Push Event 转译为 Tauri Event 推送给 SPA 状态层。

### 7.2 TanStack Start 纯 SPA + `@jolio` 前端分层 (`apps/web`)
- **构建配置**：TanStack Start 配置为纯客户端 SPA 模式（无 Node SSR 运行时），React 19 + TypeScript + Vite + Tailwind CSS v4 + `pnpm`，配合 TanStack Router（路由管理）与 TanStack Query（IPC 查询缓存与增量失效）。
- **`@jolio` 组件库集成**（`https://jolio.jsonlee12138.com/r/{name}.json`）：

| 界面区域 | 采用的 `@jolio` 组件 | 交互职责 |
| --- | --- | --- |
| **三栏工作台骨架** | `@jolio/sidebar`, `@jolio/resizable`, `@jolio/scroll-area` | 左侧账号/AI 分类/智能规则/清理导航 + 中栏邮件列表 + 右栏沙盒阅读器，三栏宽度记忆可拖拽 |
| **邮件列表 & 批量清理** | `@jolio/data-table`, `@jolio/checkbox`, `@jolio/badge`, `@jolio/context-menu`, `@jolio/alert-dialog` | 虚拟滚动支持数万封邮件、分类与实时性徽章、右键快捷标记、Mark-and-Review 清理确认弹窗 |
| **全局快捷键与命令面板** | `@jolio/command`, `@jolio/kbd` | `⌘K`/`Ctrl+K` 瞬时 FTS5 检索、切换视图、触发立即同步或规则蒸馏 |
| **「下次分类+实时性」标记浮层** | `@jolio/popover`, `@jolio/select`, `@jolio/toast`, `@jolio/sheet` | 一键独立选择目标分类 + `Instant`/`Digest`/`Silent` + L0 固化/语义记忆输入框 + 可撤销 Toast |
| **AI 摘要、附件与蒸馏提案** | `@jolio/attachment`, `@jolio/bubble`, `@jolio/card` | 阅读器顶部 AI 摘要气泡、附件卡片、日/周/月规则蒸馏提案审阅卡片与成本看板 |

### 7.3 沙盒 HTML 邮件阅读器安全链路
1. **Rust 清洗层（`tuulik-core::sanitizer`）**：使用 `ammonia` 严格白名单清洗原始 HTML：
   - 彻底移除 `<script>`、`<iframe>`、`<object>`、`<embed>`、`<form>`、`<meta http-equiv="refresh">`、所有 `on*` 事件属性与 `javascript:`/`vbscript:` URL；
   - 识别并剥离常见 1×1 像素追踪 `<img>` 与远程 `background-image` URL；
   - 将合法远程图片 `src` 重写为 `data-tuulik-src` 并记录 `has_remote_images = 1`，仅保留安全的内联 `cid:` 图片引用（经自定义协议映射至本地附件流）。
2. **自定义协议与 CSP（`tuulik-app`）**：注册 Tauri 自定义协议 `tuulik-mail://msg/<message_id>/body?allow_remote=0|1`：
   - `allow_remote=0`（默认）：响应头强制 `Content-Security-Policy: default-src 'none'; img-src 'self' data: tuulik-mail:; style-src 'unsafe-inline'; font-src 'none'; script-src 'none'; connect-src 'none'; frame-ancestors 'self'`；
   - `allow_remote=1`（用户点击「加载本封远程图片」或发件人在受信任图片列表）：仅放宽 `img-src https: 'self' data: tuulik-mail:`，依然绝对禁止 `script-src` 与 `connect-src`。
3. **前端隔离层**：阅读器渲染 `<iframe sandbox="allow-popups allow-popups-to-escape-sandbox" referrerpolicy="no-referrer" src="tuulik-mail://..." />`；所有外部链接在 Tauri 导航钩子中被拦截并交由操作系统默认浏览器安全打开。

---

## 8. `tuulik mcp [--read-only]` 契约与 Fail-Closed 安全护栏

完全对齐 Ruum `crates/ruum-core/src/mcp.rs` 的无头 `stdio` JSON-RPC 2.0 实现（`PROTOCOL_VERSION = "2024-11-05"`、`MAX_LINE = 1 MiB`、所有诊断日志严格写往 `stderr` 保持 `stdout` 纯净）：

### 8.1 11 个 MCP Tools 契约与安全级别

| Tool 名称 | 权限等级 | 核心入参 | 返回摘要与护栏约束 |
| --- | --- | --- | --- |
| `list_accounts` | 只读 | 无 | 返回 `id`, `email`, `provider_id`, `sync_status`, `unread_count`（**严禁返回任何 Secret/Token**） |
| `list_categories` | 只读 | `account_id?` | 返回分类列表、默认 `urgency`、总计与未读数 |
| `search_messages` | 只读 | `query?`, `account_id?`, `category_id?`, `from?`, `after?`, `before?`, `unread_only?`, `limit?(<=100)` | FTS5 检索并返回结构化邮件摘要列表 |
| `get_message` | 只读 | `message_id`, `include_html?` | 返回清洗后的纯文本/Markdown 正文、附件元数据、AI 分类/摘要与提取验证码 |
| `get_digest_summary` | 只读 | `window_hours?`, `account_id?`, `category_id?` | 按分类/账号聚合指定时间窗邮件简报 |
| `list_rules` | 只读 | `include_proposals?` | 返回启用的 L0 规则、分类 Prompt、Top 纠错记忆与待审阅蒸馏提案 |
| `get_analysis_stats` | 只读 | `days?(7\|30\|90)` | 返回 L0 拦截率、L1/L2 调用占比、Token 估算节省、近几次蒸馏运行记录 |
| `plan_cleanup` | 只读 | `scope` (`trash`\|`category`\|`message_ids`), `filters?` | Dry-run 经 `CleanupGuard` 返回命中数、Top 发件人分布与自动排除的星标/白名单清单，**零副作用** |
| `mark_rule` | 常规读写 | `match_type`, `match_value` / `message_id`, `category_id`, `urgency?`, `scope` (`l0`\|`semantic`), `reason?` | `--read-only` 禁用；写入规则/语义纠错并记审计日志 |
| `trash_messages` | 常规读写 | `message_ids` (上限 200) 或 `plan_token` | `--read-only` 禁用；强制通过 `CleanupGuard` 过滤星标/白名单后移至垃圾箱（可恢复），超阈值触发 GUI 确认 |
| `expunge_messages` | **高危读写** | `message_ids` 或 `plan_token`, `reason?` | `--read-only` 禁用；**强制执行双重 Fail-Closed 确认链** |

### 8.2 高危操作 Fail-Closed 双重确认链

```mermaid
flowchart LR
    Call["MCP 调用\nexpunge_messages"] --> RO{"--read-only ?"}
    RO -- "是" --> Reject["Fail-Closed 拒绝\n(零副作用)"]
    RO -- "否" --> Guard["1. CleanupGuard 校验\n自动剔除星标 & 白名单\n校验 IDs 合法性"]
    Guard -- "无合法目标" --> Reject
    Guard -- "有效目标清单" --> GUI["2. CleanupConfirmAdapter\n经 IPC 唤醒活跃 GUI 或\n拉起 --confirm-cleanup 复选框窗"]
    GUI -- "取消 / 超时 / 无桌面会话" --> Reject
    GUI -- "人类勾选确认" --> Auth["3. AuthAdapter (OS 原生鉴权)\nmacOS Touch ID(LAContext)\nLinux zenity/kdialog/pkexec\nWindows WinForms/Hello"]
    Auth -- "失败 / 取消" --> Reject
    Auth -- "鉴权通过" --> Exec["4. 写入 mutation_queue (expunge)\n& audit_logs (os_auth_verified=1)"]
```

---

## 9. 三端 `Factory + Adapter` 抽象与工程质量门禁

### 9.1 三端平台能力抽象清单（对齐 Ruum）

严禁在业务代码中散落 `cfg!(target_os = ...)` 分支。以下 5 个 OS 能力域全部实现 `<Domain>Os` + `<Domain>Env::current()` + `pub trait <Domain>Adapter` + 无状态 `MacOs*`/`Linux*`/`Windows*` 结构体 + `<Domain>Factory`，三端代码无条件编译，支持在单一开发机上执行全三端单元测试：

| 能力域 | macOS 实现 | Linux 实现 | Windows 实现 |
| --- | --- | --- | --- |
| **开机自启 (`AutostartAdapter`)** | `~/Library/LaunchAgents/io.github.jsonlee12138.tuulik.daemon.plist` (`launchctl`) | `~/.config/systemd/user/tuulik-daemon.service` (`systemctl --user`) | 零 UAC `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` + `CREATE_NO_WINDOW` |
| **原生通知 (`NotificationAdapter`)** | UserNotifications / `UNUserNotificationCenter`（支持验证码 Action 按钮）+ `osascript` 兜底 | D-Bus `org.freedesktop.Notifications`（支持 Action 回调）+ `notify-send` 兜底 | WinRT `ToastNotificationManager`（支持 Toast Action 按钮，AUMID 注册）+ 隐藏 PowerShell 兜底 |
| **高危原生鉴权 (`AuthAdapter`)** | `LocalAuthentication` (`LAContext` Touch ID / 密码，参数经环境变量传入，对齐 Ruum `auth.rs`) | `zenity` / `kdialog` / `pkexec`（桌面会话探测） | Windows Hello / WinForms Confirm（`CREATE_NO_WINDOW`） |
| **根密钥与路径 (`RootSecretAdapter`)** | macOS Keychain + `~/Library/Application Support/tuulik` | Secret Service (D-Bus) + `$XDG_CONFIG_HOME/tuulik` | Windows Credential Manager + `%APPDATA%\tuulik` |
| **CLI PATH 注册 (`CliInstallAdapter`)** | 软链 `/usr/local/bin/tuulik` | 软链 `~/.local/bin/tuulik` | 复制至 `%LOCALAPPDATA%\Programs\tuulik\bin` 并更新用户 `Path` |

### 9.2 工程门禁与 `xtask` 流水线（对齐 Ruum）
- **Workspace Lints**（写入根 `Cargo.toml`）：
  - `unsafe_code = "deny"`
  - `rust_2018_idioms = "deny"`
  - `clippy::all = "deny"`, `clippy::pedantic = "deny"`, `clippy::nursery = "warn"`（任何刻意豁免必须在 `Cargo.toml` 或 `#[allow(..., reason = "...")]` 写明理由）
- **代码格式**：`rustfmt.toml` 固定 `max_width = 80`，仅使用 stable 选项。
- **前端门禁**：`apps/web` 集成 TypeScript 严格模式 (`tsc --noEmit`) + ESLint + Vitest 单元测试，由 `Makefile` / `cargo xtask ci` 串联执行。
- **`cargo xtask` 标准任务**：
  - `cargo xtask fmt` / `fmt-fix`
  - `cargo xtask clippy`（`--workspace --all-targets -- -D warnings`）
  - `cargo xtask lint`（`fmt --check` + `clippy` + 前端 typecheck/lint，只报错不修改）
  - `cargo xtask cross-lint`（Windows MSVC 交叉静态检查）
  - `cargo xtask test`（Rust Workspace 单测/SQLite/Mock IMAP/MCP 集成测试 + 前端单测）
  - `cargo xtask ci`（`lint` + `test`）
  - `cargo xtask bundle` / `package`（三端签名、`.dmg`/`.pkg`/AppImage/`.deb`/MSI/NSIS、`SHA256SUMS` 与发布清单）

---

## 10. 关键架构决策记录 (ADRs)

| ADR | 决策主题 | 选定方案 | 核心理由与权衡 |
| --- | --- | --- | --- |
| **ADR-01** | 后台同步进程形态 | 独立纯 Rust `tuulik-daemon` + 按需拉起/关窗销毁的 Tauri v2 WebView | 彻底解决系统邮箱关窗失联与 Electron/常驻 WebView 内存膨胀问题；牺牲少量 Local IPC 编码复杂度换取 `< 40 MB` 常驻开销与无头 CLI/MCP 原生共享能力。 |
| **ADR-02** | 凭据存储方案 | 单根密钥入 OS Keychain + 本地 `AES-256-GCM` 密文库（继承 Ruum `LazyCredentialStore`） | 多邮箱用户（3–6 个账号 + OAuth2 Token + AI Key）若逐条存入 Keychain 会频繁触发 macOS/Linux 密码解锁弹窗；单根密钥 + 用户绑定 AAD 兼具安全性与零打扰体验。 |
| **ADR-03** | AI 分类与成本控制 | L0 硬规则 → L1 `Laya`/`Jev` → L2 `tuulik-adk`/`ai_cli` + 日/周/月规则蒸馏 | 纯 LLM 逐封分类延迟高、成本随邮件量线性飙升且不稳定；三层漏斗 + 周期蒸馏将 70%+ 常规邮件下沉至 `< 5ms` / 0 Token 本地 L0 规则，同时通过周淘汰与月画像防止规则漂移。 |
| **ADR-04** | v1 AI 接入与 ACP 边界 | v1 完全对齐 Ruum（Direct API + `ai_cli`），通过 `AgentBackend` trait 预留 v2 `AcpBackend` | 降低 v1 交付风险、复用主人已在 Ruum 打磨成熟的 AI 配置与测速体验，同时保证 Ruum 完成 ACP 统一封装后可零破坏接入 Tuulik。 |
| **ADR-05** | HTML 邮件安全阅读 | Rust `ammonia` 清洗 + Tauri 自定义协议严格 CSP + `<iframe sandbox>` | 相比纯文本剥离能 100% 还原现代富排版账单/协作邮件，相比直接渲染可从协议与浏览器内核双层封死 XSS 与 1×1 追踪像素。 |
| **ADR-06** | SQLite FTS5 中文分词 | 默认采用 SQLite 原生 `trigram` tokenizer | 零外部 C/Rust 分词词典体积开销，对中英文混合主题、发件人片段、订单号和验证码子串检索均具备一致的毫秒级召回能力；后续若 3 字以下短词检索有需求可叠加 `unicode61` 辅助列。 |
