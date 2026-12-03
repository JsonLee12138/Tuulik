# Tuulik（风铃）系统架构文档 (ARCHITECTURE)

| 字段 | 内容 |
| --- | --- |
| **项目名称** | **Tuulik**（风铃） |
| **文档版本** | `v1.1.0`（已对齐 ADR-001 ~ ADR-003） |
| **架构路线** | **路线 A**：100% 跨端复用纯 Rust Core + 独立无头守护进程 (`tuulik-daemon`) + Tauri v2 薄桌面壳 (`tuulik-app`) + TanStack Start 纯 SPA (`apps/web`)，预留未来 Flutter 移动端 FFI/RPC 复用 |
| **开源协议** | `GPL-3.0-only` |
| **参考标杆** | `/Users/jsonlee/Projects/Ruum`（Workspace 分层、双轨 AI + `ai_cli`、`LazyCredentialStore`、Mark-and-Review、`ruum mcp`、三端 `Factory + Adapter` 与 `xtask` 门禁） |
| **关联文档** | **[架构决策记录 (ARCHITECTURE_DECISIONS.md · 最高优先级)](./ARCHITECTURE_DECISIONS.md)** · [产品需求文档 (PRD.md)](./PRD.md) |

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

    subgraph Daemon["tuulik-daemon (纯 Rust 桌面无头守护进程 · 0 WebView)"]
        SyncMgr["tuulik-mail\nProvider Registry / IMAP IDLE / SMTP / JMAP 预留"]
        Triage["tuulik-ai (统一多 AI 引擎)\nL0 硬规则 -> DecisionSlot(Laya/Jev) -> GenerativeSlot(API/ai-cli)"]
        Bell["风铃通知调度器\nInstant / Digest 窗口 / Silent / DND"]
        Distill["日/周/月规则蒸馏 & 合并审批调度器"]
        Outbox["离线幂等回写与清理执行队列"]
        IpcSrv["Local IPC Server\nUnix Socket / Named Pipe + ipc.token"]
    end

    subgraph Core["tuulik-core (100% 跨端复用核心层 · 零桌面依赖)"]
        Facade["TuulikService 统一服务门面 & 版本化 camelCase DTO\n+ PlatformAdapters (6 纯 Trait)"]
        SQLite["SQLite (WAL + FTS5)\n10 张核心表含 rules / approval_queue / analysis_records"]
        Creds["LazyCredentialStore\nAES-256-GCM + HMAC-SHA256 + AAD + zeroize"]
        Policy["MCP 三级权限 & BatchedApprovalPolicy\n白名单/星标排除/Fail-Closed"]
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
    Outbox --> Policy
    PowerNet --> SyncMgr
    Daemon --> Autostart
    Daemon --> Tray
    Daemon <--> IpcSrv
    Core --> Keychain
    Creds --> Keychain
    Facade <--> SQLite

    Tauri <--> IpcSrv
    Tauri --> Facade
    Tauri --> SPA
    SPA --> Sandbox

    MCP <--> IpcSrv
    MCP --> Policy
    MCP -. "L3 合并审批队列 (approval_queue)" .-> Tauri
    MCP -. "OS 生物/密码验证" .-> OsAuth
    CLI <--> IpcSrv
```

### 1.2 系统级架构不变量 (Architectural Invariants)

继承 Ruum `AGENTS.md` 的「不变量驱动工程」哲学，以下 10 条不变量在全仓库强制执行并须由自动化测试守护：

1. **零 WebView 后台常驻**：关闭主窗口仅保留纯 Rust `tuulik-daemon` 与轻量托盘，WebView 实例必须销毁，后台常驻内存预算 `<= 40 MB RSS`。
2. **单根密钥懒加载凭据库**：遵循 Ruum `LazyCredentialStore` 模式，`tuulik-core` 仅依赖纯 Trait `KeyStore`（桌面由 `tuulik-daemon` 注入 OS Keychain 适配器，未来移动端由 Flutter 注入 iOS Keychain / Android Keystore），OS Keychain 仅存唯一一条 32 字节根密钥；所有业务密钥以 `AES-256-GCM` + `HMAC-SHA256` 子密钥 + OS 用户绑定 AAD 存于本地密文文件，内存中经 `zeroize` 析构清零；密文文件不存在时 `get`/`delete` 零钥匙串调用直接短路。
3. **严格 6-Crate 单向依赖图 (DAG) 与跨端复用边界（ADR-001 / ADR-003）**：`tuulik-core`、`tuulik-mail` 与默认构建的 `tuulik-ai` 严禁引入任何桌面 GUI、Tauri、托盘或桌面本地子进程依赖，确保未来通过 `flutter_rust_bridge` / UniFFI 直接复用到 iOS / Android；桌面专属本地 AI CLI 适配器通过 `tuulik-ai` 的 `ai-cli` Cargo feature 严格隔离。
4. **标记与破坏性执行物理隔离**：任何批量清理与高危 MCP 调用必须先生成只读计划或进入 `approval_queue`（状态 `pending_batch_review`），未经用户在合并审阅窗口确认不得产生不可逆远端写操作。
5. **高危操作定时合并审批 + Fail-Closed（ADR-002）**：L3 高危操作（`expunge_messages` 等）默认落库 `approval_queue` 并在用户配置的审阅时段（如 `12:30` / `18:30`）或达到队列阈值时合并弹窗审阅，永久删除叠加 `OsAuthVerifier` OS 原生验证；无桌面会话、取消或超时一律 Fail-Closed 拒绝并保持零变更。
6. **远端写操作持久化幂等队列**：所有 IMAP 变更（已读、星标、归档、移垃圾箱、Expunge、RFC 8058 退订）一律先落 `mutation_queue`（含 `idempotency_key`），由守护进程异步幂等回写，杜绝离线丢单或 UI 阻塞。
7. **HTML 邮件零信任渲染**：邮件 HTML 必须在 Rust 侧完成白名单清洗后再通过 `tuulik-mail://` 自定义协议注入 `<iframe sandbox>`，配合 `script-src 'none'` CSP 与默认阻断远程图片，严禁在主 SPA DOM 直接 `dangerouslySetInnerHTML`。
8. **全量分析台账与可回滚蒸馏**：每一次人工标记与 L0/L1/L2 判定都必须记录至 `analysis_records`；所有周期蒸馏对 `l0_rules` / `user_profile_prompts` 的修改均保留版本与回滚快照，且验证码高置信度预检默认可穿透非显式锁定的 `Silent` 规则以防误静音。
9. **三端无条件编译 `Factory + Adapter`**：macOS、Linux、Windows 所有 OS 适配层封装为 `<Domain>Os` + `<Domain>Env` + `<Domain>Adapter` trait + 无状态三端 Adapter + `<Domain>Factory`，三端代码在任意平台均无条件编译并接受跨 OS 单元测试（参考 `Ruum/AGENTS.md#L62-L71`）。
10. **零 `unsafe` 与严格 Clippy 门禁**：工作区强制 `unsafe_code = "deny"`、`clippy::all = "deny"`、`clippy::pedantic = "deny"`、`clippy::nursery = "warn"`，且 `cargo xtask lint` 附加 `-D warnings`。

---

## 2. 仓库目录与 Rust 6-Crate Workspace 依赖边界（ADR-001 ~ ADR-003）

### 2.1 目录布局

```text
Tuulik/
├── Cargo.toml                  # 6-Crate Workspace (edition = "2024", resolver = "3", license = "GPL-3.0-only")
├── rust-toolchain.toml         # 固定 Rust 版本 (1.97 + clippy + rustfmt)
├── rustfmt.toml                # max_width = 80, stable options only
├── .cargo/config.toml          # `cargo xtask` alias
├── LICENSE                     # GPL-3.0-only
├── AGENTS.md                   # 工程契约、命令门禁、模块归属与架构不变量
├── Makefile                    # build / lint / test / check-core / ci / fmt / clean
├── docs/
│   ├── ARCHITECTURE_DECISIONS.md # ADR-001 ~ ADR-003 与 Day-1 前后端契约（最高优先级）
│   ├── ARCHITECTURE.md         # 本架构文档
│   └── PRD.md                  # 正式产品需求文档
├── crates/
│   ├── tuulik-core/            # [100% 跨端复用] 领域模型、PlatformAdapters(6 Traits)、SQLite+FTS5(10表)、TuulikService 门面与 camelCase DTO、MCP 三级权限与 BatchedApprovalPolicy、LazyCredentialStore
│   ├── tuulik-mail/            # [100% 跨端复用] 国内外 ProviderRegistry、RFC 2971 / Modified UTF-7 / GB18030 标记、MailTransport & SyncEngine trait（IMAP/IDLE + SMTP，预留 JMAP）
│   ├── tuulik-ai/              # [100% 跨端复用，ai-cli feature 隔离] 统一多 AI 引擎：AiRouter、DecisionSlot(Laya/Jev/轻量LLM降级)、GenerativeSlot(Direct API + feature `ai-cli`)、v2 AgentBackend trait 预留
│   ├── tuulik-daemon/          # [桌面专属] 无头守护进程二进制 `tuulik-daemon`、三端 Factory+Adapter 实现 PlatformAdapters、周期蒸馏/合并审批调度器、Local IPC 服务端边界
│   └── tuulik-app/             # [桌面专属] Tauri v2 薄桌面壳：devUrl=http://localhost:1420、frontendDist=../../apps/web/dist、Day-1 5 个 Tauri Commands 直接薄转发给 TuulikService
├── apps/
│   └── web/                    # [桌面纯展示前端] TanStack Start 纯 SPA (pnpm + Vite + React 19 + Tailwind v4 + @jolio)
├── xtask/                      # cargo xtask fmt / fmt-fix / clippy / lint / test / check-core / ci
└── packaging/                  # macOS Info.plist.in / Linux tuulik.desktop.in / Windows 打包骨架
```

### 2.2 6-Crate 依赖 DAG 与跨端复用边界

```mermaid
flowchart BT
    subgraph Shared["100% 跨端可复用核心 (Desktop + 未来 Flutter Mobile FFI/RPC)"]
        core["tuulik-core\n(Domain / PlatformAdapters / SQLite+FTS5 / TuulikService / MCP Policy / Creds)"]
        mail["tuulik-mail\n(ProviderRegistry / MailTransport / SyncEngine / JMAP Reserved)"]
        ai["tuulik-ai\n(AiRouter / DecisionSlot / GenerativeSlot / v2 AgentBackend)\n[desktop CLI gated by feature = ai-cli]"]
    end

    subgraph Desktop["桌面专属层 (实现 Core PlatformAdapters)"]
        daemon["tuulik-daemon\n(Headless Binary / Tri-Platform Factory+Adapter / Scheduler / Local IPC)"]
        app["tuulik-app\n(Tauri v2 Thin Shell / Day-1 Commands -> TuulikService)"]
    end

    xtask["xtask\n(Lint / Test / Feature-Matrix CI)"]

    mail --> core
    ai --> core
    daemon --> core
    daemon --> mail
    daemon --> ai
    app --> core
    app --> daemon
```

| Crate | 复用分层 | 核心职责 | 严禁依赖 / 边界红线 |
| --- | --- | --- | --- |
| **`tuulik-core`** | 跨端复用 | 领域模型、6 个 `PlatformAdapters` 纯 Trait、SQLite + FTS5 10 表存储、`TuulikService` 门面与全量 `camelCase` DTO、MCP 三级权限 + `BatchedApprovalPolicy`、`LazyCredentialStore` | 严禁依赖 Tauri、`tray-icon`、`keyring`、桌面弹窗或具体 IMAP/LLM SDK |
| **`tuulik-mail`** | 跨端复用 | 国内外 `ProviderRegistry`（Gmail/Outlook/iCloud/Fastmail/网易 RFC 2971/QQ 并发与 Modified UTF-7/阿里/钉钉/飞书/新浪/139 GB18030）、MX 探测、`MailTransport` & `SyncEngine` trait（预留 JMAP） | 严禁操作桌面 UI 或原生通知；仅依赖 `tuulik-core` 与纯 Rust crate |
| **`tuulik-ai`** | 跨端复用（默认零子进程） | 统一多 AI 引擎（ADR-003）：`AiRouter`、`DecisionSlot`（`Laya` 本地 HTTP/Sidecar、`Jev` API、轻量 LLM 降级）、`GenerativeSlot`（Direct API + 桌面 `ai-cli` feature）、v2 `AgentBackend` trait 预留 | 默认关闭 `ai-cli` feature 时严禁引入任何子进程执行代码；v1 严禁实现 ACP |
| **`tuulik-daemon`** | 桌面专属 | 独立无头守护进程 `tuulik-daemon`、三端 `Factory + Adapter` 实现全部 6 个 `PlatformAdapters`、日/周/月蒸馏与合并审批调度器、Local IPC 服务端边界 | 严禁依赖 Tauri WebView 或前端构建产物 |
| **`tuulik-app`** | 桌面专属 | Tauri v2 薄桌面壳：`tauri.conf.json` 约定 `devUrl = "http://localhost:1420"` 与 `frontendDist = "../../apps/web/dist"`；默认关闭 `custom-protocol` feature 以支持无 `apps/web/dist` 时 CI 全绿；暴露 Day-1 5 个 Tauri Commands | 严禁在 Tauri Command 中编写业务规则、SQL 或邮件协议逻辑，一律薄转发至 `TuulikService` |
| **`xtask`** | 工具链 | `fmt` / `fmt-fix` / `clippy` / `lint` / `test` / `check-core` / `ci` | 独立构建门禁工具，不进入运行时依赖图 |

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

## 6. 统一多 AI 引擎 (`tuulik-ai`)、风铃通知与多层次规则蒸馏（ADR-003）

### 6.1 三层混合分类与通知时序

```mermaid
sequenceDiagram
    participant Mail as tuulik-mail (IMAP IDLE)
    participant DB as SQLite (WAL)
    participant L0 as L0 本地硬规则 & OTP 预检
    participant L1 as tuulik-ai::DecisionSlot (Laya/Jev/Fallback)
    participant L2 as tuulik-ai::GenerativeSlot (Direct API / ai-cli)
    participant Bell as 风铃通知调度器

    Mail->>DB: 1. 事务落库原始元数据 + 清洗后正文 + FTS5
    Mail->>L0: 2. 触发分类管道 (message_id)
    L0->>L0: 匹配 rules + 验证码启发式预检 (<5ms)
    alt 命中 L0 (含验证码穿透校验)
        L0->>DB: 写 messages 分类/实时性 + analysis_records (source=l0_rule, 0 token)
    else 未命中 L0 且已启用 DecisionSlot
        L0->>L1: 3. 经 AiRouter 调用 DecisionSlot (ms级单次前向推理)
        L1-->>L0: DecisionOutput { category_id, urgency, merge_eligible, is_verification, confidence }
        alt confidence >= threshold 且无需深度摘要
            L0->>DB: 写结果 + analysis_records (source=l1_decision)
        else 低置信度 / 未启用 DecisionSlot / 需生成摘要
            L0->>DB: 检索分类 Prompt + 当前 UserProfilePrompt + Top-K correction_memory
            L0->>L2: 4. 经 AiRouter 降级/升级至 GenerativeSlot (DirectApiSlot 或 ai-cli)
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

### 6.2 `tuulik-ai` 统一路由与双能力槽位 (`DecisionSlot` + `GenerativeSlot`)

依据 **ADR-003**，原 `tuulik-decision` 与 `tuulik-adk` 合并为统一的 **`crates/tuulik-ai`**，内部由 `AiRouter` 统一编排路由、置信度升级、降级策略与统计快照（`AiRoutingStatusDto`）：

- **`DecisionSlot`（System 1 快速决策槽位）**：
  - `LayaSidecarSlot`：本地回环 HTTP/Sidecar（兼容 Apple Silicon MLX 与跨平台 ONNX Runtime）；
  - `JevApiSlot`：HTTPS 托管决策 API（API Key 使用 `Zeroizing` + 脱敏 `Debug`）；
  - `LightweightLlmDecisionSlot`：未配置专用决策模型或专用模型离线时，无缝降级至轻量 LLM 结构化输出。
- **`GenerativeSlot`（System 2 生成式槽位）**：
  - `DirectApiSlot`：100% 平台无关直连 API 抽象（`OpenAi` / `Anthropic` / `OpenAiCompatible` / `Ollama`）；
  - `AiCliSlot`（**`#[cfg(feature = "ai-cli")]` 隔离**）：仅桌面端开启，支持 `Agy` / `Pi` / `Codex` / `Custom`；移动端关闭 `ai-cli` feature 时零子进程依赖干净编译。
- **`AgentBackend` Trait（v2 预留）**：明确在 v1 不实现 ACP，仅保留统一 trait 签名供 v2 直接对接 Ruum 统一封装的 ACP 模块。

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

### 7.1 Tauri v2 薄壳设计 (`tuulik-app`) 与 Day-1 前后端契约
- **窗口生命周期**：启动主窗口时加载本地打包的 TanStack Start 纯 SPA 静态产物（开发态 `devUrl = "http://localhost:1420"`，发布态 `frontendDist = "../../apps/web/dist"`）；当用户点击关闭窗口按钮（且启用托盘常驻）时，**显式销毁主 WebView 窗口**（而非仅 `hide()` 滞留内存），确保后台 WebView 进程归零。
- **Day-1 首批 Tauri Commands（全量 `camelCase` JSON 序列化，薄转发至 `TuulikService`）**：
  1. `get_daemon_status` → `{ connected, daemonVersion, rssBytes, activeAccounts, nextDistillationAt, pendingApprovalCount }`
  2. `list_accounts` → `AccountSummaryDto[]`
  3. `list_categories` → `CategorySummaryDto[]`（含 `id`, `name`, `defaultUrgency`, `unreadCount`, `totalCount`, `colorToken`）
  4. `list_pending_approvals` → `ApprovalProposalSummaryDto[]`（含 `id`, `kind`, `title`, `affectedCount`, `source`, `createdAt`, `scheduledWindow`）
  5. `get_ai_routing_status` → `{ decisionProvider, generativeProvider, l0HitRate30d, aiCalls30d }`
- **无 `apps/web/dist` 时的 CI 编译策略**：`crates/tuulik-app/Cargo.toml` 将 `custom-protocol = ["tauri/custom-protocol"]` 设为可选 feature（默认关闭），配合 `tauri.conf.json` 中的 `devUrl = "http://localhost:1420"`，确保并行研发阶段未构建 `apps/web/dist` 时 `cargo check/clippy/test` 与 `cargo xtask ci` 全部绿灯，同时发布构建启用 `--features custom-protocol` 即可零改动嵌入 `../../apps/web/dist`。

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

## 8. `tuulik mcp [--read-only]` 三级权限与定时合并审批 (ADR-002)

完全对齐 Ruum `crates/ruum-core/src/mcp.rs` 的无头 `stdio` JSON-RPC 2.0 规范（`PROTOCOL_VERSION = "2024-11-05"`、`MAX_LINE = 1 MiB`、诊断日志写往 `stderr`），并按 **ADR-002** 落地三级权限分层与 `BatchedApprovalPolicy`：

### 8.1 MCP 工具三级权限矩阵

| 权限层级 | 工具集合 | `--read-only` 行为 | 执行与安全护栏 |
| --- | --- | --- | --- |
| **L1 只读类** | `list_accounts`、`list_categories`、`search_messages`、`get_message`、`get_digest_summary`、`list_rules`、`get_analysis_stats`、`plan_cleanup`、`list_pending_approvals` | **始终可用** | 零写副作用；绝不暴露密码或 OAuth2 Token |
| **L2 分类与可逆写操作** | `create_category`、`update_category`、`classify_messages`、`mark_rule`、`archive_messages`、`trash_messages` | **Fail-Closed 禁用** | 全量写入 `audit_logs`，支持一键撤销并受星标/白名单护栏约束 |
| **L3 高危不可逆操作** | `expunge_messages`、`bulk_cross_category_delete`、`high_risk_unsubscribe` | **Fail-Closed 禁用** | 默认落库 `approval_queue`（状态 `pending_batch_review`），不立即打断用户；仅在配置的合并审阅窗口（如 `12:30` / `18:30`）或达到队列阈值时统一弹窗审阅，永久删除叠加 `OsAuthVerifier` OS 原生验证；显式 `urgent_interactive = true` 受策略开关与全局冷却防抖约束，无桌面会话一律 Fail-Closed |

### 8.2 L3 定时合并审批与 Fail-Closed 确认链

```mermaid
flowchart LR
    Call["MCP 调用 L3 工具\n(expunge_messages 等)"] --> RO{"--read-only ?"}
    RO -- "是" --> Reject["Fail-Closed 拒绝\n(零副作用)"]
    RO -- "否" --> Policy{"urgent_interactive &\n策略与冷却允许?"}
    Policy -- "否 (默认)" --> Queue["写入 approval_queue\nstatus = pending_batch_review\n返回 proposal_id + 预计审阅窗口"]
    Queue --> Window["tuulik-daemon 调度\n到达 12:30/18:30 或队列阈值 N"]
    Policy -- "是" --> Review["ApprovalPrompter\n合并/即时 Mark-and-Review 窗口"]
    Window --> Review
    Review -- "取消 / 超时 / 无桌面会话" --> Reject
    Review -- "人类逐条勾选放行" --> Auth["OsAuthVerifier (OS 原生鉴权)\nTouch ID / zenity-pkexec / Windows Hello"]
    Auth -- "失败 / 取消" --> Reject
    Auth -- "鉴权通过" --> Exec["更新状态 + 写 audit_logs\n(os_auth_verified = 1)"]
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

> 最高优先级正式决议见 [docs/ARCHITECTURE_DECISIONS.md](./ARCHITECTURE_DECISIONS.md)（**ADR-001** 跨端复用边界、**ADR-002** MCP 三级权限与定时合并审批、**ADR-003** 统一 `tuulik-ai` 6-Crate 架构及 Day-1 契约）。

| ADR | 决策主题 | 选定方案 | 核心理由与权衡 |
| --- | --- | --- | --- |
| **ADR-001** | 多邮箱与跨端复用边界 | 100% 纯 Rust 核心（`tuulik-core` + `tuulik-mail` + `tuulik-ai`）+ 6 个 `PlatformAdapters` Trait + 桌面层（`tuulik-daemon` + `tuulik-app`） | 桌面首期零 WebView 后台常驻（`< 40 MB`），同时保证未来 Flutter 移动端通过 `flutter_rust_bridge` / UniFFI 直接复用全部核心业务逻辑与 DTO。 |
| **ADR-002** | MCP 三级权限与合并审批 | L1 只读 + L2 分类/可逆写（审计）+ L3 `approval_queue` 定时合并窗口 + Fail-Closed OS 鉴权 | 兼顾 Agent 整理邮箱的实用性与防弹窗打扰，永久删除保持零误删防线。 |
| **ADR-003** | 统一多 AI 引擎与 6-Crate DAG | 合并决策模型与生成式模型为 `crates/tuulik-ai`（`AiRouter` + `DecisionSlot` + `GenerativeSlot` + `ai-cli` feature + v2 `AgentBackend` 预留） | 统一配置、路由降级与成本统计；关闭 `ai-cli` 即可零子进程编译到移动端；v2 无痛接入 Ruum ACP。 |
| **ADR-02** | 凭据存储方案 | 单根密钥入 `KeyStore` + 本地 `AES-256-GCM` 密文库（继承 Ruum `LazyCredentialStore`） | 单根密钥 + 用户绑定 AAD 兼具安全性与零打扰体验，文件不存在时零钥匙串调用短路。 |
| **ADR-05** | HTML 邮件安全阅读 | Rust 清洗 + Tauri 自定义协议严格 CSP + `<iframe sandbox>` | 兼顾富排版还原与双层封死 XSS 和追踪像素。 |
| **ADR-06** | SQLite FTS5 中文分词 | 默认采用 SQLite 原生 `trigram` tokenizer | 零外部词典体积开销，兼顾中英文子串毫秒级检索。 |
