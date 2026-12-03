# Tuulik — 架构与产品规格书 (SPEC)

> **Tuulik**（风铃）：风过时，只在该响的那一刻清脆一响，其余杂讯归于沉静。
>
> 开源跨平台智能邮箱客户端与后台守护引擎，参考 [Ruum](file:///Users/jsonlee/Projects/Ruum/README.md) 的工程架构与安全哲学，采用 **`GPL-3.0-only`** 协议。

---

## 1. 核心目标与设计原则

1. **彻底解决系统自带邮箱的后台与通知痛点**
   - 独立轻量的纯 Rust 后台守护进程（`tuulik-daemon`，零 WebView 内存占用），支持 macOS `launchd`/`SMAppService`、Linux `systemd --user`、Windows 后台服务与三端系统托盘常驻。
   - 按邮局画像自动维护 `IMAP IDLE` 长连接心跳、休眠唤醒重连与网络切换恢复，关闭主窗口依然稳定在线。
2. **「风铃式」分级实时性智能通知**
   - 打破传统邮箱「全量弹窗轰炸」或「统一固定延迟」的粗糙逻辑：
     - **`Instant`（秒级直达）**：验证码、登录验证、账号激活、安全告警、VIP 联系人、用户标记为高优的邮件，毫秒级研判后立刻推送（支持一键复制验证码）。
     - **`Digest`（智能合并推送）**：工作通知、GitHub/协作动态、订单物流等按账号/主题/分类在用户设定的聚合窗口内合并为一条摘要通知。
     - **`Silent`（完全静默入箱）**：营销推广、订阅周报、普通账单——不弹窗不打扰，仅归类入箱，想看时打开浏览或一键批量清理。
3. **双系统 AI 引擎（System 1 极速决策 + System 2 深度生成）**
   - **System 1（`Jev` / `Laya` 决策模型）**：不生成文本，单次前向传播毫秒级输出结构化决策（分类、实时性级别、是否合并、垃圾/验证码判定），隐私可控（Laya Apache 2.0 支持本地运行）且零 JSON 解析幻觉。
   - **System 2（对齐 Ruum 双轨 AI）**：直连 API（`tuulik-adk`）+ 本地 AI CLI（`Agy` / `Pi` / `Codex` / `Custom`），负责合并摘要、长邮件总结、低置信度语义兜底与自然语言偏好理解。
   - **ACP 预留**：v1 保持与 Ruum 一致的 AI 架构；在 `tuulik-adk` 抽象 `AgentBackend` trait，便于后续直接接入 Ruum 统一封装的 ACP 模块。
4. **安全、可预览的批量清理（继承 Ruum Mark-and-Review 哲学）**
   - 垃圾箱一键清理、任意 AI 分类下按时间/发件人/状态批量清理，全部遵循「勾选/筛选 -> Review 预览与白名单保护 -> 确认执行 -> 异步幂等回写服务端」。
5. **原生 Agent 友好（Headless MCP Server）**
   - v1 内置 `tuulik mcp [--read-only]`（`stdio` JSON-RPC 2.0，零 GUI 启动），让 Orca / 各类 Bot 直接检索、汇总与发起受安全护栏约束的清理任务。

---

## 2. 总体技术架构

```mermaid
flowchart TB
    subgraph OS["OS 原生集成 (Tri-Platform Factory + Adapter)"]
        Tray["系统托盘 / Menu Bar"]
        Notify["OS 原生通知 (含验证码快捷操作)"]
        Autostart["launchd / systemd --user / HKCU Run"]
        Keychain["系统钥匙串 (keyring + zeroize)"]
    end

    subgraph Daemon["tuulik-daemon (纯 Rust 常驻守护进程 · 零 WebView)"]
        Sync["tuulik-mail (IMAP IDLE / SMTP / OAuth2 / Provider Registry)"]
        Pipeline["三层分类与风铃通知管道 (L0 硬规则 -> L1 Jev/Laya -> L2 ADK/CLI)"]
        Queue["离线幂等回写与批量清理队列"]
    end

    subgraph Core["tuulik-core (领域层 & 持久化)"]
        DB["SQLite (rusqlite + FTS5 全文索引 + 规则/纠错记忆库)"]
        Guard["清理安全护栏 (Mark-and-Review / 白名单 / 审计日志)"]
        IPC["Local IPC (interprocess)"]
    end

    subgraph UI["tuulik-app (Tauri v2 壳) + apps/web"]
        SPA["TanStack Start 纯 SPA (React 19 + Tailwind v4)"]
        Jolio["@jolio 组件库 (Base UI + Animate UI + Motion)"]
        Sandbox["沙盒邮件阅读区 (iframe sandbox · 禁JS · 防追踪像素)"]
    end

    subgraph Agent["外部生态接入"]
        MCP["tuulik mcp (headless stdio JSON-RPC 2.0)"]
        CLI["tuulik CLI"]
    end

    Sync <--> DB
    Sync --> Pipeline
    Pipeline --> DB
    Pipeline --> Notify
    Queue <--> Sync
    Queue <--> Guard
    Daemon <--> IPC
    UI <--> IPC
    UI --> SPA
    SPA --> Jolio
    SPA --> Sandbox
    MCP <--> Core
    CLI <--> Core
    Daemon --> Tray
    Daemon --> Autostart
    Core --> Keychain
```

---

## 3. 仓库目录与 Rust Workspace 结构（对齐 Ruum）

本地路径：`/Users/jsonlee/Projects/Tuulik`

```text
Tuulik/
├── Cargo.toml                  # Workspace (edition = "2024", license = "GPL-3.0-only", Ruum 级严苛 lints)
├── rust-toolchain.toml
├── rustfmt.toml                # 80 列、stable options
├── LICENSE                     # GPL-3.0-only
├── AGENTS.md                   # 开发契约、门禁与不变量（参考 Ruum）
├── Makefile                    # build / dev / lint / test / bundle / ci
├── crates/
│   ├── tuulik-core/            # 领域模型、SQLite+FTS5、硬规则与纠错记忆、清理安全护栏、keyring、三端 Adapter、MCP Server
│   ├── tuulik-mail/            # Provider Registry、IMAP/IDLE、SMTP、OAuth2 PKCE、MIME 解析与编码兜底、双向同步引擎
│   ├── tuulik-decision/        # System 1 决策模型层：Laya 本地推理(MLX/ONNX/HTTP sidecar) + Jev API + 统一 Decision trait
│   ├── tuulik-adk/             # System 2 生成式 AI 门面（对齐 ruum-adk，支持直连 API + AI CLI；预留 ACP Backend trait）
│   ├── tuulik-daemon/          # 独立无头后台守护进程 + 风铃分级通知调度器 + IPC 服务端
│   └── tuulik-app/             # Tauri v2 桌面入口（src-tauri）：托盘、窗口生命周期、安全自定义邮件协议、Tauri Commands
├── apps/
│   └── web/                    # TanStack Start 纯 SPA 前端 (pnpm + Vite + React 19 + Tailwind v4 + @jolio)
├── xtask/                      # cargo xtask lint / test / bundle（对齐 Ruum）
└── packaging/                  # macOS / Linux / Windows 打包清单与图标资源
```

### 工程质量门禁（沿用 Ruum 标准）
- `unsafe_code = "deny"`，`clippy::all = "deny"`，`clippy::pedantic = "deny"`，`clippy::nursery = "warn"`，通过 `cargo xtask lint` 强制 `-D warnings`。
- 三端平台能力（通知、开机自启、钥匙串、托盘、OS 验证）统一封装为 `<Domain>Os` + `<Domain>Adapter` trait + `<Domain>Factory`，保持全平台条件无关编译与单元测试。

---

## 4. 国内外主流邮箱协议适配（`tuulik-mail`）

内置 **Provider Registry（邮箱预设画像表）**，用户输入邮箱地址即可自动匹配服务器、认证方式与协议兼容策略：

| 邮局分类 | 覆盖对象 | 认证方式 | 协议与实战避坑策略 |
| --- | --- | --- | --- |
| **海外主流** | Gmail / Google Workspace | OAuth2 (`XOAUTH2`) / App Password | 支持 `X-GM-EXT-1`（`X-GM-THRID` 线程归并、`X-GM-LABELS` 同步） |
| **海外主流** | Outlook / Microsoft 365 / Hotmail | OAuth2 PKCE (`XOAUTH2`) | 强制 OAuth2（禁用基础密码）；后续可扩展 Microsoft Graph Delta API |
| **海外主流** | iCloud / Fastmail / Yahoo / Zoho / 自建邮局 | App Password / 标准认证 | 标准 IMAP/SMTP；Fastmail/Stalwart 预留 JMAP 接口 |
| **中国主流** | 网易邮箱（163 / 126 / yeah.net / 网易企业邮） | 授权码 / 客户端密码 | 连接后**自动发送 `RFC 2971 IMAP ID`**，规避 `Unsafe Login` 拦截 |
| **中国主流** | QQ 邮箱 / 腾讯企业邮（Exmail） | 授权码 | 限制单账号最大并发连接数、Modified UTF-7 文件夹名解码与映射 |
| **中国主流** | 阿里邮箱 / 钉钉企业邮 / 飞书邮箱 | 专属客户端安全密码 | 标准 TLS IMAP/SMTP（993/465）+ 自动识别中文系统文件夹别名 |
| **中国主流** | 新浪 / 搜狐 / 139 等传统邮局 | 授权码 | `mail-parser` + `encoding_rs` 全量兜底 `GB18030` / `GBK` / 非标准 MIME 头 |

**连接保活机制**：按 Provider 画像独立配置 `IMAP IDLE` 续期心跳（国内邮局默认 5–8 分钟主动 `DONE` → `NOOP` → 重入 `IDLE`），并监听系统睡眠唤醒与网络接口切换，指数退避无缝重连。

---

## 5. 智能分类、用户标记闭环与「风铃」通知引擎

### 5.1 三层混合分类管道

```mermaid
flowchart LR
    Mail["新邮件到达"] --> L0["L0 确定性本地规则\n(SQLite 硬规则 + 验证码/激活特征)\n< 5ms · 0 算力"]
    L0 -- "命中" --> Route["风铃通知路由\n(Instant / Digest / Silent)"]
    L0 -- "未命中" --> L1["L1 System 1 决策模型\n(Laya 本地 / Jev API)\n毫秒级 typed Choice/Bool/Score"]
    L1 -- "高置信度" --> Route
    L1 -- "低置信度 / 需摘要" --> L2["L2 System 2 生成式 AI\n(tuulik-adk / ai_cli)\n注入分类 Prompt + Top-K 纠错记忆"]
    L2 --> Route
```

1. **L0 本地硬规则层（0 算力、毫秒级）**
   - 匹配用户已固定的发件人、域名、`List-Id`、主题关键词规则；同时内置高准确率验证码/激活邮件启发式初筛，确保验证码不被慢路径阻塞。
2. **L1 System 1 决策模型层（`tuulik-decision`：支持 Laya / Jev）**
   - 统一抽象 `DecisionEngine` trait，支持：
     - **Laya（本地优先，Apache 2.0，ModernBERT/mmBERT 322M–421M）**：单次前向推理输出结构化概率，中文+英文混合邮件原生可用，邮件正文不出本机。
     - **Jev（托管 API）**：适合无本地推理环境时的超低延迟云端决策。
     - **Fallback**：若用户未启用 Laya/Jev，自动无缝回退到 L2（轻量 LLM 快速模型）。
   - 单次研判同时给出 4 个结构化维度：
     - `category`（如：验证码与安全 / 重要工作 / 账单财务 / 协作通知 / 订单物流 / 订阅资讯 / 营销推广 / 垃圾邮件 / 用户自定义分类）
     - `urgency`（`instant` / `digest` / `silent`）
     - `merge_eligible`（是否允许按同类/同主题合并推送）
     - `confidence`（置信度，低于阈值时升级至 L2 复判）
3. **L2 System 2 生成式 AI 层（`tuulik-adk` + `ai_cli`）**
   - 完全对齐 Ruum 的配置体验：支持 OpenAI / Anthropic / OpenAI-compatible / Ollama 直连，也支持 `Agy` / `Pi` / `Codex` / `Custom` 本地 CLI 及模型连通性/延迟测速。
   - **Prompt 动态组装**（杜绝 Prompt 无限膨胀）：
     - 固定输出 Schema + 每个分类的用户自定义自然语言说明
     - 用户全局偏好提示词
     - 从 SQLite `correction_memory` 中按域名/主题/关键词检索出的 **Top-K 历史纠错 Few-Shot 示例**

### 5.2 「标记下次分类 + 实时性」闭环

用户对任意邮件或发件人点击**「调整分类 / 提醒方式」**时，可同时设定两项：
- **下次归类为**：`<目标分类>`
- **下次推送策略**：`立刻通知 (Instant)` / `合并摘要 (Digest)` / `完全静默 (Silent)` / `跟随分类默认`

并选择生效范围：
- **按发件人/域名固定生效** → 写入 L0 本地硬规则（100% 稳定、0 Token）。
- **教给 AI 记住这类语义** → 写入 `correction_memory`（可附一句自然语言原因，如「阿里云的欠费告警立刻通知，活动推广静默」），动态注入 L1/L2 决策上下文。

### 5.3 分析记录沉淀与多层次规则蒸馏（降低 AI 成本 + 越用越准）

为持续压缩 AI 推理成本、提升命中速度并让分类与通知策略逐步贴合当前用户习惯，建立**「全量分析台账 + 日/周/月多层次规则蒸馏（Rule Distillation）」**机制：

1. **全量分析台账（SQLite `analysis_records`）**
   - 每一次 **用户手动标记** 与 **AI 分析（L1 决策 / L2 生成）** 均持久化结构化记录：发件人、域名、`List-Id`、主题结构指纹、判定来源（`user_mark` / `l0_rule` / `l1_decision` / `l2_llm`）、预测分类、实时性策略、置信度、是否发生用户纠错、耗时与 Token 消耗。
   - 同步记录轻量行为信号（是否打开阅读、是否快速清理/忽略），为后续蒸馏提供客观依据。
2. **三周期分层规则蒸馏（由 `tuulik-daemon` 定时触发，支持手动执行）**

| 蒸馏层级 | 周期 | 输入数据 | 蒸馏目标与产出 | 生效策略 |
| --- | --- | --- | --- | --- |
| **战术层（日蒸馏）** | 每天 1 次 | 当天高频新发件人、重复模式邮件、用户当天标记/纠错记录 | 将高置信度且模式一致的发件人/域名/`List-Id` 固化为 **L0 本地硬规则**，次日起 0 算力毫秒命中 | 低风险分类规则可自动加入（带来源追踪与一键撤销）；高优/降级变更生成待确认提案 |
| **策略层（周蒸馏）** | 每周 1 次 | 近 7 天 `analysis_records` + `correction_memory` + 规则命中/纠错率 | 抽象跨发件人的共性模式（主题模板、Header 组合、多账号同类通知）；**淘汰或降权被用户多次纠错的失效规则**；去重压缩 Few-Shot 记忆库 | 生成周度「规则优化提案」列表，支持一键批量采纳或逐条微调 |
| **画像层（月蒸馏）** | 每月 1 次 | 整月分析台账 + 打开率/清理率/退订率统计 | 提炼精简的 **「用户邮件偏好画像（User Profile Prompt）」** 注入 L2；合并冗余 L0 规则；识别连续 30 天未读且常被清理的来源，建议自动降级为 `Silent` 或一键退订；输出月度 **AI 成本节省报表**（L0 规则拦截率 vs AI 调用率） | 生成月度审阅卡片，用户确认后更新画像与静默/清理规则 |

3. **效果闭环**：使用时间越长，L0 本地规则拦截率越高、AI 调用次数与 Token 成本越低，且规则体系通过「日固化 → 周纠偏 → 月校准」持续收敛到当前用户的真实阅读习惯。

### 5.4 风铃通知策略

| 级别 | 触发场景（默认，均支持用户标记覆写） | 推送行为 |
| --- | --- | --- |
| **`Instant`** | 验证码、登录验证、账号激活、安全告警、VIP 联系人、用户指定高优 | **0 延迟秒推**；验证码邮件自动提取码值并附「一键复制」动作 |
| **`Digest`** | 工作往来、GitHub/Linear 等协作通知、账单/物流 | 按分类/账号/主题在用户自定义窗口（如每 15 分钟 / 每小时 / 定时段）**合并为一条摘要通知** |
| **`Silent`** | 营销广告、Newsletter、常规系统通知、垃圾邮件 | **不弹任何通知**，仅静默归类与计数，随时在界面浏览或一键批量清理 |

---

## 6. 垃圾箱一键清理与分类批量清理

直接沿用 Ruum 的 **Mark-and-Review** 安全交互：
- **垃圾箱一键清理**：一键呼出 Review 面板，展示待清理总数、Top 发件人分布与自动排除项（星标/白名单联系人），支持移入回收站或二次确认后服务端 `UID EXPUNGE` 彻底清空。
- **分类内批量清理**：在任意 AI 分类下，支持按时间（7 天前 / 30 天前 / 90 天前）、发件人、未读/已读、无星标快速圈选，批量执行：
  - 归档（Archive）
  - 移至垃圾箱（Move to Trash）
  - 彻底删除（Expunge，强制显式确认）
  - 一键退订（自动识别 `List-Unsubscribe` / `RFC 8058`）
- **合并收件箱（Unified Inbox）**：支持全部账号合并视图、按账号筛选、按 AI 分类视图，以及同主题跨账号/同线程折叠聚合。

---

## 7. 前端技术栈（`apps/web`）

- **框架**：**TanStack Start（纯 SPA 模式）** + React 19 + TypeScript + Vite + Tailwind CSS v4 + `pnpm`。
- **组件库**：直接接入 [`@jolio`](https://github.com/JsonLee12138/jolio)（`https://jolio.jsonlee12138.com/r/{name}.json`，基于 Base UI + Animate UI + Motion + Tailwind v4）：
  - 三栏可拖拽布局：`@jolio/sidebar` + `@jolio/resizable` + `@jolio/scroll-area`
  - 邮件列表与批量清理 Review：`@jolio/data-table` + `@jolio/checkbox` + `@jolio/badge` + `@jolio/context-menu` + `@jolio/alert-dialog`
  - 全局命令面板与快捷键：`@jolio/command` + `@jolio/kbd`
  - 分类/实时性标记浮层与通知反馈：`@jolio/popover` + `@jolio/select` + `@jolio/toast` + `@jolio/sheet`
  - AI 摘要与附件展示：`@jolio/attachment` + `@jolio/bubble` + `@jolio/card`
- **HTML 邮件安全阅读器**：通过 Tauri 自定义本地协议 + `<iframe sandbox>` 渲染清洗后的邮件 HTML（默认禁 JS、禁外部追踪像素、按需点击加载远程图片），兼顾 100% 排版还原与隐私安全。

---

## 8. MCP Server（v1）与 ACP 预留（v2）

### 8.1 `tuulik mcp [--read-only]`（v1 必做，对齐 `ruum mcp`）
无头 `stdio` JSON-RPC 2.0 服务，零 GUI 启动，方便现有 Bot（如 Orca `root` 等）直接读取与协助处理邮箱：

| MCP Tool | 模式 | 说明与安全边界 |
| --- | --- | --- |
| `list_accounts` | 只读 | 列出已配置邮箱账号、同步健康状态与未读统计（绝不返回凭据） |
| `list_categories` | 只读 | 列出 AI 分类、对应默认通知实时性及各分类未读/总数 |
| `search_messages` | 只读 | 基于 SQLite FTS5 按关键词/账号/分类/时间/状态检索邮件摘要 |
| `get_message` | 只读 | 读取单封邮件清洗后正文、附件列表、AI 分类与提取的结构化信息 |
| `get_digest_summary` | 只读 | 获取指定时间窗口内按分类聚合的邮件简报 |
| `list_rules` | 只读 | 查看当前 L0 本地硬规则、AI 分类提示词、纠错记忆与规则蒸馏提案 |
| `get_analysis_stats` | 只读 | 查看分析台账统计（L0 拦截率 vs L1/L2 AI 调用占比、周期蒸馏记录） |
| `plan_cleanup` | 只读 | Dry-run 规划清理清单（返回数量、发件人分布、白名单排除项，不删数据） |
| `mark_rule` | 读写 | 禁用 `--read-only`；新增/更新发件人或语义分类与实时性策略 |
| `trash_messages` | 读写 | 禁用 `--read-only`；移至垃圾箱（可恢复，需通过安全护栏校验） |
| `expunge_messages` | 高危读写 | 禁用 `--read-only`；彻底删除，**强制触发 GUI 确认弹窗 + OS 原生验证**，无交互会话则 Fail-Closed 拒绝 |

### 8.2 ACP 预留边界（v2）
- `tuulik-adk` 中定义统一的 `AgentBackend` trait：
  - v1 实现：`DirectApiBackend`、`AiCliBackend`
  - v2 扩展：直接接入你在 Ruum 中完成封装的 `AcpBackend`，上层分类、摘要与 MCP 调度零改动。

---

## 9. 分阶段实施路线图

- **Phase 1 — 骨架与基础工程**：建仓 `/Users/jsonlee/Projects/Tuulik`（`GPL-3.0-only`）、Workspace 7 Crate + `apps/web`（TanStack Start SPA + `@jolio`）、`AGENTS.md`、`xtask lint/test` 全绿、SQLite Schema + `keyring` 凭据存储。
- **Phase 2 — 邮件引擎与常驻守护**：`tuulik-mail`（国内外主流邮箱 Provider Registry、OAuth2 + 授权码、IMAP IDLE 心跳与休眠重连、MIME/GB18030 解码）+ `tuulik-daemon` + 托盘 + 合并收件箱 UI。
- **Phase 3 — 双系统 AI、风铃通知与多层次规则蒸馏**：接入 `tuulik-decision`（Laya 本地 / Jev API）与 `tuulik-adk` / `ai_cli`、三层分类管道、「下次分类 + 实时性」标记闭环、`analysis_records` 分析台账与**日/周/月多层次规则蒸馏**引擎、`Instant`（含验证码一键复制）/ `Digest` / `Silent` 原生通知引擎。
- **Phase 4 — 安全批量清理与 MCP**：垃圾箱一键清理、分类批量清理 Mark-and-Review 面板、RFC 8058 一键退订、`tuulik mcp [--read-only]`、三端打包（`xtask bundle`）。
