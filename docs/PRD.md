# Tuulik（风铃）产品需求文档 (PRD)

| 字段 | 内容 |
| --- | --- |
| **产品名称** | **Tuulik**（风铃，爱沙尼亚语意象：风过时，只在该响的那一刻清脆一响，其余杂讯归于沉静） |
| **文档版本** | `v1.0.0` |
| **文档状态** | 正式评审基线（对齐 `.artifacts/SPEC.md` 与 `docs/ARCHITECTURE.md`） |
| **开源协议** | `GPL-3.0-only`（与标杆项目 Ruum 保持一致） |
| **目标平台** | macOS / Linux / Windows（三端一等公民，Desktop + Headless Daemon + CLI + MCP） |
| **Linear 项目** | Workspace `JsonLee` / Team `JSO` / Project [`Tuulik`](https://linear.app/jsonlee/project/tuulik-a086d09b6ad7) |
| **关联文档** | [系统架构文档 (ARCHITECTURE.md)](./ARCHITECTURE.md) · [初稿规格书 (SPEC.md)](../.artifacts/SPEC.md) |

---

## 1. 执行摘要 (Executive Summary)

我们正在为同时管理国内外多个邮箱的高频开发者、知识工作者以及 AI Agent 自动化用户，构建开源跨平台智能邮箱客户端与后台守护引擎 **Tuulik（风铃）**。针对系统自带邮箱普遍存在的**后台失联/延迟、无差别通知轰炸、国内主流邮局兼容踩坑、跨账号杂讯清理困难**以及**纯 LLM 分类成本高且越用越不准**五大痛点，Tuulik 以纯 Rust 零 WebView 后台守护进程保障全天候 `IMAP IDLE` 在线，以**「风铃式」三级实时性智能通知（`Instant` / `Digest` / `Silent`）**重塑提醒体验，结合 **L0 硬规则 → L1 System 1 决策模型（`Laya`/`Jev`）→ L2 System 2 生成式 AI（`tuulik-adk`/`ai_cli`）** 与 **日/周/月多层次规则蒸馏**机制让本地命中率持续攀升、AI 成本持续下降，并继承 Ruum 的 **Mark-and-Review 安全清理哲学**与 **Headless `stdio` MCP Server（`tuulik mcp`）**，实现「关键邮件秒达、日常杂讯沉静、批量清理安心、Agent 协同可控」。

---

## 2. 问题陈述与核心痛点 (Problem Statement)

### 2.1 谁在承受这些问题？
同时拥有 **2–6 个国内外邮箱账号**（典型组合：Gmail / Google Workspace、Outlook / M365、网易 163/126/企业邮、QQ 邮箱/腾讯企业邮、阿里/钉钉/飞书邮箱及自建邮局）的开发者、独立创作者、技术管理者与重度知识工作者，以及希望将个人/工作邮箱安全接入本地 AI Agent 体系（如 Orca Bots）的效率用户。

### 2.2 现有客户端的核心痛点

| 痛点维度 | 现状表现 | 对用户的真实伤害 |
| --- | --- | --- |
| **1. 后台失联与推送迟滞** | Apple Mail / Thunderbird / Electron 客户端关闭窗口后停止同步，或休眠/切换 Wi-Fi 后 `IMAP IDLE` 假死不重连；国内邮局普遍在 5–10 分钟静默后静默断链。 | 登录验证码、安全告警、紧急工单迟到数分钟甚至收不到，用户被迫手动打开网页版刷新。 |
| **2. 通知两极化轰炸** | 要么每封营销/Newsletter/GitHub 评论都弹窗打断心流，要么「一刀切」关闭全部通知或拉长轮询间隔（如 15 分钟统一拉取）。 | 心流频繁被打断（注意力税高昂），或关通知后错过真正紧急的验证码与 VIP 邮件。 |
| **3. 国内邮局实战避坑缺失** | 海外主流客户端普遍忽略中国邮局特异协议：网易 `RFC 2971 IMAP ID`（触发 `Unsafe Login` 拒登）、QQ 并发连接限流与 Modified UTF-7 文件夹乱码、新浪/139 等 `GB18030`/`GBK` 非标准 Header 乱码。 | 添加国内邮箱频繁报错、系统文件夹重复（出现多个「已发送/垃圾邮件」）、中文邮件正文或附件名乱码。 |
| **4. 传统 AI 邮箱贵、慢、不隐私且不收敛** | 商业 AI 邮箱通常要求将全量邮件托管至云端服务器，按月收取高额订阅费，且每封邮件都调大模型，延迟高、成本随邮件量线性增长、难以稳定记住个人习惯。 | 敏感邮件隐私外泄担忧；自配 API 账单失控；同一类推广邮件反复被误判、纠错后很快遗忘。 |
| **5. 批量清理心智负担重 & Agent 接入无安全边界** | 邮箱日积月累数万封促销与通知邮件，手动勾选费时，一键清空又怕误删重要账单/星标邮件；若直接给 AI Agent 开放 IMAP 凭据，则面临失控删除风险。 | 邮箱变成「数字垃圾场」；不敢让现有 Bot 自动检索或协助整理邮箱。 |

### 2.3 关键基线假设 `[ASSUMPTION]`
- `[ASSUMPTION-01]` 目标核心用户平均维护 **3 个以上**活跃邮箱账号，且至少包含 1 个中国主流邮局（网易/QQ/阿里/飞书等）和 1 个海外主流邮局（Gmail/Outlook/iCloud 等）。
- `[ASSUMPTION-02]` 用户日常收到的邮件中，**70% 以上**属于周期性、重复发件人/域名/`List-Id` 的机器触发邮件（验证码、账单、协作通知、营销推广、Newsletter），具备极高的规则蒸馏潜力。
- `[ASSUMPTION-03]` 商业隐私与本地主权对目标用户至关重要：默认将邮件正文与凭据留在用户本机（SQLite + OS Keychain 单根密钥加密），并提供开源本地决策模型（Laya）选项，是用户愿意长期托付主邮箱的前提。

---

## 3. 目标用户画像与 JTBD (Target Personas & Jobs-to-be-Done)

### 3.1 用户画像 (Proto-Personas)

#### Primary Persona A：多邮箱全栈开发者 & 独立创作者（Alex）
- **背景**：同时使用 macOS 与 Linux（或 Windows 开发机），拥有 Gmail（个人/海外服务）、企业邮/Outlook（工作）、163/QQ（国内银行/运营商/云厂商通知），日收邮件 80–200 封。
- **核心诉求**：
  - 验证码、服务器欠费/安全告警必须 **3 秒内弹出并一键复制验证码**，即使主窗口已关闭；
  - GitHub PR/Issue、Linear 通知希望按小时/半小时**合并成一条摘要**，绝不逐条弹窗；
  - 营销广告、周报、常规回执完全**静默入箱**，每周五花 10 秒安全批量清理。
- **痛点与底线**：痛恨 Electron 动辄 800MB+ 后台内存占用；不接受邮件正文强制上传第三方商业服务器；愿意用本地模型或自带 API/CLI（Agy/Pi/Codex）。

#### Primary Persona B：AI Agent 深度协同用户（Jason）
- **背景**：日常通过 Orca 等多 Agent 编排系统处理研发与事务管理，希望 Agent 能在早上自动汇总未读重要邮件、检索某供应商历史往来账单、起草清理计划。
- **核心诉求**：
  - 零配置或一行 JSON 接入 `tuulik mcp [--read-only]`；
  - Agent 只能通过结构化只读工具检索与规划清理，**任何永久删除（Expunge）都必须由本人通过 GUI 复选框 + OS 原生生物/密码验证放行**，绝不信任「静默自动删信」。

#### Secondary Persona C：隐私敏感的跨平台效率用户（Lin）
- **背景**：长期使用 Thunderbird 或 Apple Mail，关注开源协议（`GPL-3.0-only`）、数据可迁移性与防追踪像素阅读体验。
- **核心诉求**：无厂商锁定、本地 FTS5 极速全文检索、默认禁用 HTML 邮件 JS 与 1×1 追踪像素、界面现代克制（三栏可拖拽 + 全局命令面板 `⌘K`/`Ctrl+K`）。

### 3.2 Jobs-to-be-Done (JTBD)

| Job 类型 | JTBD 声明 | 当前挫败 (Pains) | 期望收益 (Gains) |
| --- | --- | --- | --- |
| **核心功能 Job 1** | 当我在写代码或开会、邮箱窗口已关闭时，我希望**仅在验证码或真正紧急的邮件到达时秒级收到提醒**，其余邮件不打断我。 | 后台停同步收不到验证码；或被促销/系统邮件不断弹窗打断。 | 关窗零 WebView 常驻；验证码 3 秒内到达且通知栏一键复制；杂讯零打扰。 |
| **核心功能 Job 2** | 当我每天收到上百封来自不同账号的同类邮件时，我希望**系统自动按我习惯的分类和实时性处理，并且我只纠错一次它就越用越准、越用越省钱**。 | 手动维护几十条传统 IMAP 过滤规则极其繁琐；纯 LLM 每次推理慢且烧钱。 | 「标记下次分类 + 实时性」一键闭环；日/周/月自动蒸馏沉淀为 0 算力 L0 硬规则。 |
| **核心功能 Job 3** | 当我每月面对数千封已读促销、过期通知或垃圾邮件时，我希望**能按分类/时间/发件人快速预览并安全清理或一键退订，确保绝不误删星标和重要联系人**。 | 不敢一键全删；服务端同步删除慢或卡死界面；退订流程繁琐。 | Mark-and-Review 预览面板 + 白名单/星标自动排除 + 异步幂等回写 + RFC 8058 一键退订。 |
| **核心功能 Job 4** | 当我让 AI Bot 帮我查邮件、出早报或整理收件箱时，我希望**在不交出邮箱密码的前提下提供最小权限的标准化接口**。 | 给 Bot 账号密码风险极大；缺乏面向邮件领域的安全只读与受控清理协议。 | `tuulik mcp [--read-only]` 零 GUI 启动，读/规划/写/高危删除严格分层且 Fail-Closed。 |

---

## 4. 战略背景与竞品对比 (Strategic Context & Competitive Snapshot)

### 4.1 竞品差异化矩阵

| 能力维度 | Apple Mail | Thunderbird | Spark / Superhuman | Mimestream | **Tuulik（风铃）** |
| --- | --- | --- | --- | --- | --- |
| **跨平台（macOS/Linux/Win）** | 仅 Apple | 全平台 | 无 Linux | 仅 macOS | **三端一等公民（Factory+Adapter）** |
| **后台常驻内存开销** | 中（强绑定系统） | 高（需开主界面） | 高（Electron/重壳） | 中 | **极低（独立纯 Rust 守护，0 WebView）** |
| **中国主流邮局深度避坑** | 基础（常遇 163/QQ 坑） | 基础（需手动配） | 弱 | 仅 Gmail | **内置 Provider Registry 原生适配** |
| **通知分级实时性** | 无（全量/VIP 二选一） | 无 | 有限（依赖云端） | 仅标签过滤 | **`Instant`（秒达+一键复制）/ `Digest` / `Silent` 三级风铃** |
| **AI 引擎与成本收敛** | Apple Intelligence（封闭） | 无 | 云端订阅贵、隐私外泄 | 无 | **L0 硬规则 + L1 Laya/Jev + L2 ADK/CLI + 日/周/月规则蒸馏** |
| **批量安全清理** | 弱 | 弱 | 基础 | 基础 | **继承 Ruum Mark-and-Review + 白名单 + RFC 8058 退订** |
| **原生 Agent MCP Server** | 无 | 无 | 无 | 无 | **v1 内置 `tuulik mcp [--read-only]` + Fail-Closed 鉴权** |
| **开源与数据主权** | 闭源 | 开源 (MPL) | 闭源云中继 | 闭源 | **`GPL-3.0-only` + 纯本地优先** |

### 4.2 为什么是现在 (Why Now?)
1. **System 1 非自回归决策模型成熟**：Laya（Apache 2.0，ModernBERT/mmBERT 架构）与 Jev 证明「分类/紧急度/合并判定」不需要自回归大模型逐 token 生成 JSON，单次前向传播即可在毫秒级完成且零格式幻觉，真正使「本地、免费、秒级」智能邮件分流成为可能。
2. **Ruum 工程底座可复用**：主人开源项目 Ruum 已验证 Rust Workspace 严格门禁、`ruum-adk` + `ai_cli` 双轨 AI、`LazyCredentialStore` 单根密钥加密、三端 `Factory + Adapter`、Mark-and-Review 交互以及 Fail-Closed `stdio` MCP Server，Tuulik 可直接承袭其高可靠工程标准。
3. **AI Agent 生态爆发**：越来越多开发者希望本地 Bot（如 Orca）能够读取邮件上下文与辅助归档，但市面上缺少「安全边界清晰、无需泄露凭据、破坏性操作强制人类 OS 鉴权」的开源邮箱 MCP 基础设施。

---

## 5. 产品方案全景与功能需求 (Solution Overview & Functional Requirements)

### 5.1 功能优先级矩阵 (MoSCoW)

| 优先级 | 模块 | v1 核心交付范围 |
| --- | --- | --- |
| **Must Have (P0)** | **基础架构与安全底座** | Rust 7-Crate Workspace、Tauri v2 + TanStack Start 纯 SPA + `@jolio`、SQLite + FTS5、`LazyCredentialStore`（OS Keychain 单根密钥 + AES-256-GCM）、`xtask lint/test/ci` 门禁。 |
| **Must Have (P0)** | **国内外邮箱全覆盖与守护进程** | Provider Registry（Gmail/Outlook/iCloud/Fastmail/Zoho/自建 + 网易 163/126/企业邮 `RFC 2971` + QQ/腾讯企业邮 + 阿里/钉钉/飞书 + 新浪/搜狐/139 `GB18030/GBK`）、独立无头 `tuulik-daemon`、`IMAP IDLE` 分邮局心跳与休眠重连、三端托盘与开机自启、合并收件箱（Unified Inbox）、沙盒 HTML 阅读器（`<iframe sandbox>` 禁 JS 防追踪像素）。 |
| **Must Have (P0)** | **风铃分级实时性智能通知** | `Instant`（0 延迟直达 + 验证码提取与一键复制）、`Digest`（按分类/账号/主题可配置时间窗合并摘要）、`Silent`（完全静默入箱无弹窗）、OS 原生通知与免打扰时段。 |
| **Must Have (P0)** | **双系统 AI 引擎与标记闭环** | L0 本地硬规则 + 验证码特征预检 → L1 `tuulik-decision`（Laya 本地 / Jev API / Fallback）→ L2 `tuulik-adk` + `ai_cli`（直连 OpenAI/Anthropic/Ollama + 本地 `Agy`/`Pi`/`Codex`/`Custom` + 延迟测速）；用户独立标记「下次分类 + 下次实时性」与「固定规则 / 教给 AI 语义」双作用域。 |
| **Must Have (P0)** | **全量台账与日/周/月规则蒸馏** | SQLite `analysis_records` 全量分析台账 + 行为信号；每日固化高频发件人 L0 规则（可撤销）、每周抽象跨发件人模板/淘汰失效规则/压缩 Few-Shot、每月提炼 User Profile Prompt/合并冗余规则/静默退订建议/AI 成本节省统计报表。 |
| **Must Have (P0)** | **Mark-and-Review 安全批量清理** | 垃圾箱一键清理、任意分类按时间/发件人/已读未读/无星标批量清理、白名单与星标自动排除、归档/移入垃圾箱/二次确认 `UID EXPUNGE`、`RFC 8058` 一键退订、异步幂等回写与审计日志。 |
| **Must Have (P0)** | **Headless MCP Server（v1）** | `tuulik mcp [--read-only]`（stdio JSON-RPC 2.0，零 GUI 启动），8 个只读工具 + 2 个常规读写工具 + 1 个高危 `expunge_messages`（强制 GUI 复选框确认 + OS 原生认证，Fail-Closed）。 |
| **Should Have (P1)** | **收发完整体验增强** | 简洁富文本/Markdown 撰写与回复/转发（含附件与草稿自动保存）、键盘优先全局快捷键与 `@jolio/command` 命令面板、中英双语（`zh`/`en`）i18n。 |
| **Could Have (P2 / v2)** | **后续演进预留** | 通过 `AgentBackend` trait 接入 Ruum 统一封装的 **ACP（Agent Client Protocol）**、Fastmail/Stalwart **JMAP** 原生协议、Microsoft Graph Delta API、S/MIME & PGP 加密、日历/联系人扩展。 |
| **Won't Have (v1 Non-Goals)** | **明确不做** | v1 不做 ACP 实现（仅预留 trait 边界）；不做 iOS/Android 移动端；不做自建云端邮件中继服务器；不做群发营销/CRM 追踪功能；不做内置聊天/日历模块。 |

---

### 5.2 核心能力详述

#### 5.2.1 国内外主流邮箱全覆盖（Provider Registry）
用户输入邮箱地址后，Tuulik 自动识别所属邮局并填充主机、端口、TLS 模式、认证方式与专属兼容策略（同时支持用户高级覆写）：
1. **海外主流**：
   - **Gmail / Google Workspace**：OAuth2（`XOAUTH2`）优先，兼容 App Password；启用 `X-GM-EXT-1` 扩展，通过 `X-GM-THRID` 实现与 Gmail 一致的原生会话归并，并同步 `X-GM-LABELS`。
   - **Outlook / Microsoft 365 / Hotmail**：强制 OAuth2 PKCE（`XOAUTH2`），遵循微软禁用 Basic Auth 要求，引导式浏览器回调授权。
   - **iCloud / Fastmail / Yahoo / Zoho / 自建邮局（Dovecot/Stalwart/Postfix）**：支持 App Password / 标准密码认证；预留 JMAP 接口适配层。
2. **中国主流（实战避坑内置）**：
   - **网易邮箱（163 / 126 / yeah.net / 网易企业邮）**：使用授权码登录，TLS 连接后自动发送合规 `RFC 2971 IMAP ID`（客户端名、版本、厂商），根治 `NO SELECT Unsafe Login` 拦截。
   - **QQ 邮箱 / 腾讯企业邮（Exmail）**：使用授权码登录；单账号并发连接数硬限制（默认 `<= 2` 防止频控踢线）；自动处理 Modified UTF-7 文件夹名编解码与中文系统文件夹规范映射。
   - **阿里邮箱 / 钉钉企业邮 / 飞书邮箱**：标准 TLS IMAP/SMTP（993/465）预设 + 客户端专属密码引导 + 中文系统文件夹别名自动归一化。
   - **新浪 / 搜狐 / 139 等传统邮局**：`mail-parser` + `encoding_rs` 深度兜底 `GB18030` / `GBK` / `HZ-GB-2312` 及非标准裸中文 MIME Header / 附件名。
3. **常驻守护与连接保活**：
   - `tuulik-daemon` 独立运行于系统后台（macOS `launchd` / Linux `systemd --user` / Windows `HKCU Run` 无 UAC 隐藏进程），关闭主窗口时释放全部 WebView 内存。
   - 按 Provider 画像差异化维护 `IMAP IDLE` 心跳（国内邮局默认 5–8 分钟主动 `DONE -> NOOP -> IDLE` 续期，海外邮局 15–25 分钟），监听 OS 睡眠唤醒与网络接口切换事件，采用指数退避 + Jitter 自动重连并增量追平遗漏邮件。

#### 5.2.2 「风铃式」分级实时性智能通知策略
打破传统客户端「全量弹窗」或「固定 15 秒/15 分钟一刀切」的做法，将每封邮件的提醒行为解耦为 **分类（Category）** 与 **实时性级别（Urgency）** 两个正交维度：

| 实时性级别 | 典型默认场景（均可被用户独立覆写） | 推送行为与交互 |
| --- | --- | --- |
| **`Instant`（秒级直达）** | 验证码（OTP）、登录验证、账号激活、安全/欠费告警、VIP 联系人、用户明确标记高优的发件人/主题 | **0 延迟秒推**（目标 P95 < 3s）；验证码邮件自动提取码值，在 OS 原生通知附带**「一键复制验证码」**快捷动作按钮，点击即写入剪贴板并可选自动标为已读。 |
| **`Digest`（周期合并摘要）** | 日常工作往来、GitHub / Linear / Jira 协作动态、电商订单与物流变更、账单通知 | 暂存至聚合窗口（用户可按全局或分类配置：每 15 分钟 / 每 30 分钟 / 每小时 / 每日定时如 09:00 & 18:00），按**账号 / 分类 / 同主题**合并为一条精炼摘要通知（由 L2 生成一句话汇总或结构化计数），点击直达对应聚合视图。 |
| **`Silent`（完全静默入箱）** | 营销推广、品牌 Newsletter、活动促销、常规系统回执、垃圾邮件 | **完全不弹任何通知、不发声、不触发角标红点焦虑**（仅在对应分类显示柔和静默计数），供用户随时在合并收件箱或分类视图查阅或批量清理。 |

- **免打扰（DND / Focus Mode）规则**：用户可设定专注时段（如 23:00–08:00），期间 `Digest` 延后至时段结束后统一汇总；用户可单独勾选「免打扰期间仍允许 `Instant` 验证码与安全告警穿透」（默认开启）。

#### 5.2.3 双系统 AI 引擎与用户标记闭环
采用认知科学「System 1 快思考 + System 2 慢思考」与确定性规则结合的三层漏斗架构：

```mermaid
flowchart LR
    In["新邮件入库"] --> L0["L0 本地硬规则层\nSQLite 确定性规则 + 验证码特征预检\n< 5ms · 0 Token"]
    L0 -- "命中" --> Ledger["写入 analysis_records\n全量分析台账"]
    L0 -- "未命中" --> L1["L1 System 1 决策模型\nLaya 本地(Apache 2.0) / Jev API\n毫秒级输出 category / urgency / merge / confidence"]
    L1 -- "高置信度 ≥ 阈值\n且无需摘要" --> Ledger
    L1 -- "低置信度 / 未启用 L1 /\n需长文或合并摘要" --> L2["L2 System 2 生成式 AI\ntuulik-adk (直连 API) + ai_cli (Agy/Pi/Codex/Custom)\n动态注入分类 Prompt + 用户画像 + Top-K 纠错记忆"]
    L2 --> Ledger
    Ledger --> Bell["风铃通知路由\nInstant / Digest / Silent"]
```

1. **L0 本地硬规则层**：基于发件人地址、域名、`List-Id`、特定 Header 或主题模式执行确定性匹配（< 5ms，0 Token）；并内置高精度多语言验证码/登录激活特征预检器（提取 4–8 位 OTP 与有效期），确保验证码永不被慢路径阻塞。
2. **L1 System 1 决策模型层（`tuulik-decision`）**：
   - 支持 **Laya（本地运行优先，Apache 2.0 开源非自回归编码器）** 与 **Jev（低延迟托管 API）**；
   - 单次前向传播输出严格类型化的 `category`、`urgency`、`merge_eligible`、`is_spam`、`is_verification` 与 `confidence` 概率分，无 JSON 语法幻觉，且 Laya 模式下邮件正文完全不出本机；
   - 未启用 L1 时平滑降级至 L2 轻量模型。
3. **L2 System 2 生成式 AI 层（`tuulik-adk` + `ai_cli`）**：
   - v1 **完全对齐 Ruum 的双轨 AI 配置体验**：支持 OpenAI / Anthropic / OpenAI-compatible / Ollama 直连 API，也支持本地 AI CLI（`Agy` / `Pi` / `Codex` / `Custom`），提供「测试连通性」「拉取模型列表」「单模型与全模型延迟测速」；
   - **Prompt 动态有界组装**：仅注入「固定输出 Schema + 用户各分类自然语言说明 + 月度用户偏好画像 Prompt + 按发件人/域名/关键词检索的 Top-K `correction_memory` 纠错示例」，杜绝上下文无限膨胀；
   - **ACP 预留**：v1 明确不做 ACP，在 `tuulik-adk` 抽象 `AgentBackend` trait，为 v2 接入 Ruum 统一封装的 ACP 保留零入侵扩展位。
4. **用户标记闭环（「下次归类 + 实时性」独立可控）**：
   - 用户可在任意邮件行右键菜单、阅读器顶栏或通知卡片上点击**「调整分类 / 提醒方式」**：
     - **下次归类为**：`<任意内置或自定义分类>`
     - **下次推送实时性**：`立刻通知 (Instant)` / `合并摘要 (Digest)` / `完全静默 (Silent)` / `跟随分类默认`
     - **生效范围（二选一或组合）**：
       - **固定为本地硬规则（按发件人 / 域名 / List-Id）**：立即写入 L0 规则表，下次 100% 确定命中且 0 Token；
       - **教给 AI 记住这类语义**：写入 `correction_memory`，支持用户输入一句自然语言理由（例如：「阿里云的欠费/安全告警归入安全告警并立刻通知，促销活动归入营销推广并静默」），立即参与后续 L1/L2 决策。

#### 5.2.4 全量分析台账与日/周/月多层次规则蒸馏（越用越准 & 越用越省）
为解决 AI 推理成本随时间累积与用户偏好随时间漂移的问题，Tuulik 建立完整的数据闭环：

1. **全量分析台账（`analysis_records`）**：
   - 每一次 AI 分析（L0/L1/L2）与每一次用户手动标记均落盘为一条不可篡改的结构化分析记录：发件人、域名、`List-Id`、主题结构指纹（去数字/订单号归一化）、判定来源（`user_mark` / `l0_rule` / `l1_decision` / `l2_llm`）、预测分类、实时性、置信度、是否被用户纠错、推理耗时与 Token 消耗；
   - 同步采集轻量隐式行为信号：邮件是否被打开阅读（`opened_at`）、阅读停留级别、是否未读即被批量清理（`cleaned_at`）。
2. **三周期分层规则蒸馏（`tuulik-daemon` 定时调度 + 支持用户手动触发）**：

| 蒸馏层级 | 触发周期 | 核心输入 | 蒸馏动作与产出 | 安全生效与回滚机制 |
| --- | --- | --- | --- | --- |
| **战术层（每日蒸馏）** | 每日空闲时段 1 次（默认凌晨 03:00） | 当日高频新发件人/域名/`List-Id`、重复模式邮件、当日用户标记与纠错记录 | 识别连续高置信度且分类/实时性完全一致（如 `>= 3` 封且无纠错冲突）的来源，自动固化为 **L0 本地硬规则**，次日起 0 算力毫秒命中。 | 低风险归类固化可按用户开关自动生效（打标 `source = daily_distill` 并支持一键撤销）；涉及提升至 `Instant` 或降级至 `Silent` 的高影响规则生成待确认提案。 |
| **策略层（每周蒸馏）** | 每周 1 次（默认周日 04:00） | 近 7 天 `analysis_records` + `correction_memory` + L0 规则命中与纠错统计 | ① 抽象跨发件人的模板共性（如统一的主题前缀/Header 组合）；② **降权或自动淘汰被用户纠错率超阈值（如 `>= 2` 次或纠错率 `> 20%`）的失效 L0 规则**；③ 去重与聚类压缩 `correction_memory` 保持 Few-Shot 精炼高质量。 | 生成周度「规则优化提案」卡片，展示每条建议的依据样例邮件数，支持一键全部采纳、逐条勾选或忽略；所有变更保留快照可回滚。 |
| **画像层（每月蒸馏）** | 每月 1 次（默认每月 1 日 04:30） | 整月 `analysis_records` + 打开率/未读清理率/退订率统计 | ① 调用 L2 提炼精简版本化的 **「用户邮件偏好画像 Prompt（`<= 500` tokens）」** 校准 L2 语义判断；② 合并冗余或被父域名覆盖的 L0 规则；③ 识别连续 30 天**打开率为 0 且频繁被清理**的发件人/订阅，建议一键降级为 `Silent` 或触发 `RFC 8058` 退订；④ 输出月度 **AI 成本节省报表**（L0 拦截率趋势、节省 Token 与预估费用）。 | 生成月度审阅报告卡片，用户确认后发布新版偏好画像（支持回退历史版本）并执行批量静默/退订。 |

#### 5.2.5 安全批量清理（Mark-and-Review）与合并收件箱
直接继承 Ruum 广受认可的 **「标记绝不破坏 -> Review 预览确认 -> 异步执行与验证」** 交互哲学：
1. **合并收件箱（Unified Inbox）**：支持全部账号合并视图、单账号过滤、按 AI 分类视图、按未读/星标/附件筛选，以及基于 `Message-ID`/`References`/`In-Reply-To`/`X-GM-THRID` 的会话折叠聚合。
2. **垃圾箱一键清理**：点击垃圾箱顶部「一键清理」后不直接删除，而是打开 **Mark-and-Review 面板**，清晰展示待清理邮件总数、释放体积估算、Top 发件人分布以及**自动排除项**（星标邮件、白名单发件人/域名、近 N 天内标记保护项）；用户选择「移至回收站」或二次确认后服务端 `UID EXPUNGE` 永久清除。
3. **分类内批量清理**：在任意 AI 分类（尤其是 `营销推广`、`订阅资讯`、`协作通知`、`账单财务`）中，提供快捷圈选条件：
   - 时间范围：7 天前 / 30 天前 / 90 天前 / 自定义
   - 状态筛选：全部 / 仅已读 / 仅未读 / 排除星标（默认勾选）
   - 发件人/域名快速多选
   - 支持批量动作：**归档（Archive）**、**移入垃圾箱（Move to Trash）**、**彻底删除（Expunge，强制显式二次确认）**、**一键退订（自动解析 `List-Unsubscribe` 与 `List-Unsubscribe-Post` RFC 8058 一键 POST 退订）**。
4. **异步幂等回写与审计日志**：所有批量操作先即时更新本地 UI 与 SQLite 状态并落入持久化 `mutation_queue`，后台守护进程按各邮局限流策略分批幂等同步至远端 IMAP 服务端；失败可重试，全程写入可查阅的 `audit_logs`。

#### 5.2.6 沙盒安全 HTML 邮件阅读器
- 所有 HTML 邮件正文先在 Rust 核心层经严格清洗（移除 `<script>`、事件处理器 `on*`、`<object>`/`<embed>`、表单提交、外部隐藏 1×1 追踪像素）；
- 前端通过 Tauri 安全自定义协议 + `<iframe sandbox>` 渲染并施加严格 CSP，**默认 100% 禁止 JS 执行、默认阻断全部远程图片加载**；
- 顶部提供「加载本封远程图片」与「始终信任此发件人的远程图片」开关，兼顾 100% 排版还原与反追踪隐私安全。

#### 5.2.7 Headless MCP Server（`tuulik mcp [--read-only]`，v1 必做）
完全对齐 `ruum mcp` 的零 GUI `stdio` JSON-RPC 2.0 服务规范，方便 Orca 及任意 MCP 客户端直接协同处理邮箱：

| MCP Tool | 权限等级 | 说明与安全边界 |
| --- | --- | --- |
| `list_accounts` | 只读 | 返回已配置邮箱账号、Provider、同步健康状态与未读计数（**绝不返回密码/Token**） |
| `list_categories` | 只读 | 返回所有内置/自定义分类、默认 `urgency` 策略与各分类总数/未读数 |
| `search_messages` | 只读 | 基于 SQLite FTS5 按关键词、账号、分类、发件人、时间范围、已读状态分页检索邮件摘要 |
| `get_message` | 只读 | 读取单封邮件清洗后的纯文本/Markdown 正文、附件清单、AI 分类结果、提取的验证码/关键实体 |
| `get_digest_summary` | 只读 | 生成或读取指定时间窗口内按分类/账号聚合的邮件简报 |
| `list_rules` | 只读 | 列出 L0 本地硬规则、分类自然语言 Prompt、Top 纠错记忆与待审阅蒸馏提案 |
| `get_analysis_stats` | 只读 | 返回 `analysis_records` 统计报表（L0 拦截率 vs L1/L2 调用占比、Token 消耗、周期蒸馏成效） |
| `plan_cleanup` | 只读 | Dry-run 规划清理清单（返回命中数量、Top 发件人、白名单/星标排除项，**不产生任何写副作用**） |
| `mark_rule` | 常规读写 | `--read-only` 下禁用；新增或更新发件人/域名规则或语义纠错记忆（分类 + 实时性） |
| `trash_messages` | 常规读写 | `--read-only` 下禁用；将指定邮件移至垃圾箱（可恢复，强制经过白名单/星标护栏与批量上限校验） |
| `expunge_messages` | 高危读写 | `--read-only` 下禁用；永久删除（`UID EXPUNGE`），**强制触发 GUI Mark-and-Review 确认弹窗 + OS 原生生物/密码验证**；无交互桌面会话、超时或取消一律 **Fail-Closed 拒绝** |

---

## 6. 成功指标与护栏指标 (Success Metrics & Guardrails)

### 6.1 核心北极星指标 (Primary Metrics)

| 指标名称 | 衡量口径 | v1 目标值 | 验证窗口 |
| --- | --- | --- | --- |
| **验证码/高优邮件 `Instant` 送达延迟 (P95)** | 邮件到达远端收件箱至 OS 原生通知弹出的端到端耗时 | **`<= 3.0 秒`**（在线 IDLE 状态下） | 上线后持续本地指标采集 |
| **30 天后 L0 硬规则本地拦截率** | `L0 命中邮件数 / 总新到达邮件数` | **`>= 70%`**（较首日提升 `>= 40pp`，AI Token 成本下降 `>= 65%`） | 活跃使用 30 天（经历 30 次日蒸馏 + 4 次周蒸馏 + 1 次月蒸馏） |
| **通知降噪率 & 零误静音率** | 弹窗通知较全量通知减少比例；验证码/安全告警被误判为 `Silent` 的比例 | **弹窗减少 `>= 75%`**，且验证码误静音率 **`< 0.5%`** | 活跃使用 14 天抽样评估 |

### 6.2 次级指标 (Secondary Metrics)
- **后台资源占用**：关闭主窗口后 `tuulik-daemon` 常驻内存 **`<= 40 MB RSS`**（WebView 进程数为 `0`），空闲 CPU 占用 **`< 0.5%`**。
- **休眠/断网恢复速度**：设备唤醒或切换网络后，全账号重连并追平增量邮件耗时 **`<= 10 秒`**。
- **国内外主流邮局首次配置成功率**：预设列表内邮局（含网易 163/126、QQ、阿里、飞书、Gmail、Outlook）首次添加并成功拉取邮件比例 **`>= 98%`**。
- **用户纠错收敛速度**：用户对某发件人标记「固定为 L0 规则」后同类复现错误率为 **`0%`**；标记「教给 AI 记住语义」后同场景复现错误率 **`< 5%`**。

### 6.3 护栏指标 (Guardrail Metrics — 绝不可退化)
- **安全零事故**：未经显式确认的永久删除事件数为 **`0`**；日志/DB/MCP 输出中明文凭据泄露事件数为 **`0`**；邮件阅读器 JS 逃逸执行事件数为 **`0`**。
- **数据完整性**：离线幂等队列因崩溃或断网导致的操作丢失率为 **`0%`**。
- **工程门禁**：`cargo xtask ci`（`fmt --check` + `clippy --all-targets -D warnings` + `workspace test`）在 macOS/Linux/Windows 三端保持 **100% 绿灯**。

---

## 7. Epic 假设与垂直切片用户故事 (Epics & Vertically Sliced User Stories)

> 所有故事严格遵循 **Humanizing Work 垂直切片原则**（禁止按前端/后端水平拆分），使用 **Mike Cohn 格式 + Gherkin 验收标准 + INVEST 校验**，并与 Linear `Tuulik` 项目中的 Epic / Story 层级一一对应。

### 用户故事地图概览 (User Story Map)

| 阶段 | Epic | 核心用户活动 | 垂直切片 Stories |
| --- | --- | --- | --- |
| **Phase 1** | **E1 · 跨平台工程骨架、凭据安全与桌面壳** | 安装启动、安全保管凭据 | `P1-S1`, `P1-S2` |
| **Phase 2** | **E2 · 国内外邮箱适配、常驻守护与合并收件箱** | 添加多邮局、后台保活、安全阅读与检索 | `P2-S1`, `P2-S2`, `P2-S3`, `P2-S4` |
| **Phase 3A** | **E3 · 双系统 AI 分类、标记闭环与风铃通知** | 配置 AI、自动分级分流、风铃提醒、纠错反馈 | `P3A-S1`, `P3A-S2`, `P3A-S3`, `P3A-S4` |
| **Phase 3B** | **E4 · 全量分析台账与日/周/月规则蒸馏** | 洞察成本、日固化、周纠偏、月画像 | `P3B-S1`, `P3B-S2`, `P3B-S3`, `P3B-S4` |
| **Phase 4A** | **E5 · Mark-and-Review 安全批量清理** | 垃圾箱一键清、分类批量清、退订与审计 | `P4A-S1`, `P4A-S2` |
| **Phase 4B** | **E6 · Headless MCP Server 与三端打包发布** | Agent 只读协同、受控清理、三端安装分发 | `P4B-S1`, `P4B-S2`, `P4B-S3` |

---

### Epic 1 (Phase 1): 跨平台工程骨架、安全凭据存储与桌面壳基础
- **Epic Hypothesis**：我们相信通过先交付「Tauri v2 + `@jolio` 三栏桌面壳 + 纯 Rust 守护进程 IPC 联通 + `LazyCredentialStore` 单根密钥加密 + `xtask` 严苛质量门禁」的垂直主干，能确保后续所有邮件、AI 与清理能力建立在三端一致、零明文凭据与零 WebView 常驻的稳固基石上。

#### Story P1-S1：启动轻量桌面应用并查看三栏工作台与守护进程连接状态
- **Use Case**：As a 注重性能与极简体验的桌面用户，I want to 启动 Tuulik 后立即看到 `@jolio` 三栏布局及后台 `tuulik-daemon` 的健康连接状态，so that 我能确认邮件引擎已在本地就绪且工程基础稳定可靠。
- **Acceptance Criteria (Gherkin)**：
  - **Scenario**: 首次冷启动应用并完成本地 Daemon IPC 握手
    - **Given**: 本地尚未初始化 Tuulik SQLite 数据库，且 `tuulik-daemon` 尚未运行
    - **When**: 用户启动 Tuulik 桌面应用
    - **Then**: 应用自动拉起 `tuulik-daemon`、完成带随机 `ipc.token` 的本地 IPC 握手、初始化 SQLite Schema（含内置默认分类），并在三栏界面左下角显示「守护进程在线」状态；同时关闭主窗口后 WebView 退出且守护进程继续存活。
- **Edge Cases & Non-Goals**：若 Daemon 启动失败或 IPC 握手超时，界面须展示明确诊断提示与「重试连接」按钮；本 Story 不包含真实 IMAP 连接逻辑。

#### Story P1-S2：通过单根密钥钥匙串安全保存与管理邮箱及 AI 凭据
- **Use Case**：As a 隐私敏感的多账号用户，I want to 让 Tuulik 仅向操作系统钥匙串申请一次根密钥，并将所有邮箱授权码、OAuth2 Token 与 AI API Key 加密落盘，so that 我既不必反复被系统钥匙串弹窗打扰，又能确保本机不存在任何明文凭据。
- **Acceptance Criteria (Gherkin)**：
  - **Scenario**: 首次保存敏感凭据触发单根密钥加密落盘
    - **Given**: `<config_dir>/tuulik/device-credentials.enc` 尚未创建
    - **When**: 用户在设置中保存一条测试凭据（如 AI API Key）并重启应用重新读取
    - **Then**: 系统仅在 OS Keychain 写入唯一一条 32 字节根密钥（`tuulik.desktop` / `root-secret-v1`），凭据密文以 `AES-256-GCM` + OS 用户绑定 AAD 写入 `device-credentials.enc`，重启后正确解密还原，且磁盘文件与日志中不含明文内容。
- **Edge Cases & Non-Goals**：若尚未保存任何凭据（`device-credentials.enc` 不存在），`get`/`delete` 必须零钥匙串调用直接短路返回；内存中密钥结构体析构时必须经 `zeroize` 清零。

---

### Epic 2 (Phase 2): 国内外主流邮箱适配、常驻守护进程与合并收件箱
- **Epic Hypothesis**：我们相信通过内置覆盖国内外主流邮局的 Provider Registry、独立 `tuulik-daemon` 分邮局心跳保活，以及沙盒 HTML 合并收件箱，可以将多邮箱首次配置成功率提升至 `>= 98%` 并彻底消除后台失联与中文乱码痛点。

#### Story P2-S1：通过 Provider Registry 一键接入海外主流邮箱并完成同步
- **Use Case**：As a 同时使用海外邮箱的开发者，I want to 输入 Gmail / Outlook / iCloud / Fastmail / 自建邮箱地址后自动匹配服务器与认证流程（OAuth2 PKCE / App Password），so that 我无需手查端口和加密参数即可快速拉取历史与新增邮件。
- **Acceptance Criteria (Gherkin)**：
  - **Scenario**: 添加 Gmail 或 Outlook 账号并完成首次增量同步
    - **Given**: 用户在「添加账号」向导中输入一个 `@gmail.com` 或 `@outlook.com` 地址
    - **When**: 用户点击「继续」并在浏览器完成 OAuth2 PKCE 授权回调
    - **Then**: Provider Registry 自动识别邮局画像、将加密 Token 存入 `LazyCredentialStore`、建立 TLS IMAP 连接（Gmail 自动启用 `X-GM-EXT-1` 映射 `X-GM-THRID` 会话与 `X-GM-LABELS`），并在合并收件箱展示最新同步的邮件列表。
- **Edge Cases & Non-Goals**：支持手动展开「高级服务器设置」覆盖主机/端口（适配自建邮局）；v1 暂不实现 JMAP 与 Microsoft Graph Delta，仅保留 `MailTransport` trait 扩展点。

#### Story P2-S2：一键接入中国主流邮箱并自动规避协议与编码兼容坑
- **Use Case**：As a 使用中国主流邮局的用户，I want to 直接添加网易（163/126/企业邮）、QQ/腾讯企业邮、阿里/钉钉/飞书或新浪/139 邮箱且不遇报错或乱码，so that 国内重要验证码、银行账单与工作邮件能稳定收发。
- **Acceptance Criteria (Gherkin)**：
  - **Scenario**: 添加网易 163 邮箱与 QQ 邮箱并同步中文邮件
    - **Given**: 用户分别输入 163 邮箱授权码与 QQ 邮箱授权码
    - **When**: `tuulik-mail` 建立连接并拉取含中文主题、中文文件夹名与 `GB18030`/`GBK` 编码正文的邮件
    - **Then**: 连接网易邮箱时自动发送合法 `RFC 2971 IMAP ID` 成功避开 `Unsafe Login`；连接 QQ 邮箱时严格遵守并发连接上限并正确解码 Modified UTF-7 文件夹名；含 `GB18030`/`GBK` 或非标准裸中文 Header 的邮件正文与附件名均无乱码。
- **Edge Cases & Non-Goals**：授权码填写错误或未开启 IMAP 服务时，须按对应邮局展示精准中文指引（而非原始 IMAP 英文错误码）。

#### Story P2-S3：独立无头守护进程后台保活、休眠唤醒重连与系统托盘常驻
- **Use Case**：As a 习惯关闭主窗口以保持桌面清爽的用户，I want to 让 `tuulik-daemon` 在后台零 WebView 常驻并自动维护 `IMAP IDLE` 心跳与断网/休眠重连，so that 即使我关掉主界面或合盖休眠再打开，新邮件依然秒级同步不掉线。
- **Acceptance Criteria (Gherkin)**：
  - **Scenario**: 关闭主窗口并经历网络中断/系统休眠后自动恢复同步
    - **Given**: 用户已启用系统托盘常驻并关闭 Tuulik 主窗口，至少连接 1 个国内邮局与 1 个海外邮局
    - **When**: 系统经历休眠唤醒或断开网络 60 秒后恢复联网，期间各收到 1 封新邮件
    - **Then**: 关窗期间 WebView 进程已释放、守护进程常驻内存 `<= 40 MB`；联网恢复后 10 秒内按指数退避自动重连并追平两封遗漏邮件；托盘图标实时更新未读状态，且支持开机自启（macOS `launchd` / Linux `systemd --user` / Windows `HKCU Run`）。
- **Edge Cases & Non-Goals**：国内邮局在静默达到画像心跳周期（5–8 分钟）时自动执行 `DONE -> NOOP -> IDLE` 续期，防止运营商 NAT 或邮局静默断链。

#### Story P2-S4：在合并收件箱中聚合浏览、极速全文检索并安全沙盒阅读 HTML 邮件
- **Use Case**：As a 每日处理大量跨账号邮件的用户，I want to 在合并收件箱按账号/分类/会话浏览、通过本地 FTS5 毫秒级检索，并在禁 JS、防追踪像素的沙盒中阅读 HTML 邮件，so that 我能高效定位信息且不被恶意脚本或营销像素追踪。
- **Acceptance Criteria (Gherkin)**：
  - **Scenario**: 搜索并阅读含外链追踪像素与内联脚本的 HTML 邮件
    - **Given**: 本地 SQLite FTS5 已索引来自多个账号的邮件，其中一封 HTML 邮件包含 `<script>` 标签、1×1 远程追踪图片与外链
    - **When**: 用户在命令面板或搜索框输入中文/英文关键词打开该邮件
    - **Then**: 搜索结果在 200ms 内返回；阅读器通过 Tauri 自定义协议与 `<iframe sandbox>` 渲染清洗后的 HTML，`<script>` 被彻底剥离不执行，远程图片默认阻断并展示「加载远程图片 / 信任此发件人」提示条，点击外链时在系统默认浏览器打开。
- **Edge Cases & Non-Goals**：支持按发件人维度持久化「信任远程图片」；支持附件预览元数据与安全下载至本地。

---

### Epic 3 (Phase 3A): 双系统 AI 分类引擎、用户标记闭环与风铃分级通知
- **Epic Hypothesis**：我们相信通过「L0 硬规则 → L1 `Laya`/`Jev` 决策模型 → L2 `tuulik-adk`/`ai_cli` 生成式 AI」三层管道与「风铃三级实时性通知 + 用户独立标记分类与实时性」闭环，可以将干扰弹窗减少 `>= 75%`，同时保持验证码等关键邮件 `<= 3s` 极速送达。

#### Story P3A-S1：配置 L1 决策模型（Laya / Jev）与 L2 生成式 AI（直连 API / 本地 CLI 测速）
- **Use Case**：As a 对速度、成本与隐私有不同偏好的用户，I want to 在设置中自由启用 L1 决策模型（本地 Laya 或云端 Jev）与 L2 生成式 AI（直连 OpenAI/Anthropic/Ollama 或本地 `Agy`/`Pi`/`Codex`/`Custom` CLI）并一键测速，so that 我能挑选最快、最省钱且符合我隐私偏好的推理组合。
- **Acceptance Criteria (Gherkin)**：
  - **Scenario**: 配置 L1 Laya 与 L2 AI CLI 并执行连通性与延迟测速
    - **Given**: 用户打开「设置 > AI 引擎」页面
    - **When**: 用户选择 L1 为 Laya（本地服务/模型）或 Jev API，并在 L2 选择 `Agy`/`Pi`/`Codex`/`Custom` CLI 或直连 API 后点击「测试连接与测速」
    - **Then**: 系统校验连通性、拉取可用模型列表并展示单模型往返延迟（ms）；保存配置后所有 API Key 经 `LazyCredentialStore` 加密存储，且未启用 L1 时明确提示自动降级至 L2 轻量模型。
- **Edge Cases & Non-Goals**：明确声明 v1 不提供 ACP 选项，但底层代码须通过 `AgentBackend` trait 隔离，避免上层耦合特定后端。

#### Story P3A-S2：新邮件经 L0→L1→L2 三层管道自动完成分类、实时性研判与摘要
- **Use Case**：As a 每天收到数十封杂乱邮件的开发者，I want to 让新到达邮件自动依次经过 L0 硬规则、L1 毫秒级决策模型与 L2 深度语义兜底，so that 常见邮件零成本瞬间归类，复杂邮件也能获得精准分类与高质量摘要。
- **Acceptance Criteria (Gherkin)**：
  - **Scenario**: 三类典型邮件分别命中 L0、L1、L2 路径
    - **Given**: 系统已配置 1 条 L0 发件人规则、已启用 L1（置信度阈值 `0.85`）与 L2，并存在若干用户纠错记忆
    - **When**: 依次到达：① 命中 L0 规则的邮件；② L1 输出置信度 `0.93` 的 GitHub 通知；③ L1 输出置信度 `0.62` 的复杂合作邮件
    - **Then**: ① 在 `< 5ms` 内 0 Token 完成归类；② 经 L1 单次推理完成归类与实时性判定且不触发 L2；③ 自动升级至 L2，动态注入分类自然语言 Prompt、用户偏好画像与 Top-K 相关 `correction_memory`，输出结构化分类、实时性与一句话摘要。
- **Edge Cases & Non-Goals**：若 L1 与 L2 同时不可用（如断网且无本地模型），邮件须安全落入默认「待分类」队列并遵循保守通知策略，待恢复后补算，绝不阻塞收信。

#### Story P3A-S3：按风铃三级策略（Instant / Digest / Silent）推送原生通知并一键复制验证码
- **Use Case**：As a 需要保护深度工作心流的用户，I want to 仅对验证码、安全告警与 VIP 邮件秒级弹窗（验证码支持通知栏一键复制），对协作/账单邮件按周期合并为一条摘要通知，对营销与 Newsletter 完全静默，so that 风过时只在该响的那一刻清脆一响。
- **Acceptance Criteria (Gherkin)**：
  - **Scenario**: 不同实时性邮件到达时触发对应风铃推送行为
    - **Given**: 用户已开启风铃通知，且 `Digest` 聚合窗口设为 15 分钟
    - **When**: 在 2 分钟内依次到达：1 封含 6 位验证码的登录邮件（`Instant`）、4 封 GitHub PR 通知（`Digest`）、3 封电商促销邮件（`Silent`）
    - **Then**: 验证码邮件在 `<= 3s` 内弹出 OS 原生通知并附「复制验证码 `123456`」按钮，点击后验证码写入系统剪贴板；4 封 GitHub 通知不立即弹窗，而在 15 分钟窗口到期时合并为 1 条摘要通知；3 封促销邮件零弹窗静默入箱。
- **Edge Cases & Non-Goals**：支持设置免打扰时段（DND）及「允许 `Instant` 穿透免打扰」独立开关；macOS/Linux/Windows 三端通知动作若遇 OS 限制（如精简 Linux 桌面不支持按钮），须优雅降级为点击通知即复制或直达邮件。

#### Story P3A-S4：独立标记邮件「下次分类」与「下次推送实时性」并选择生效范围
- **Use Case**：As a 希望客户端迅速适应个人习惯的用户，I want to 对任意邮件同时修改「下次归类为 X」与「下次推送实时性（Instant/Digest/Silent/跟随分类）」，并选择固定为本地规则或教给 AI 记住语义原因，so that 同类邮件下次严格按我的意图处理。
- **Acceptance Criteria (Gherkin)**：
  - **Scenario**: 用户纠正一封云厂商通知邮件的分类与实时性
    - **Given**: 一封来自 `notify@aliyun.com` 的欠费提醒被误归入「营销推广 / `Silent`」
    - **When**: 用户打开「调整分类 / 提醒方式」浮层，将分类改为「安全与告警」、实时性改为 `Instant`，选择「教给 AI 记住这类语义」并填入「阿里云欠费和故障告警立刻通知，活动促销静默」
    - **Then**: 当前邮件立即移动到「安全与告警」，记录同步写入 `correction_memory` 与 `analysis_records`（标记 `was_corrected = true`）；后续再收到阿里云欠费提醒时注入该纠错示例并正确判为 `Instant`，若用户选择「按发件人/域名固定生效」则立即写入 `l0_rules` 实现下次 0 Token 命中。
- **Edge Cases & Non-Goals**：同一发件人同时发多种性质邮件（如 `noreply@aliyun.com` 既发告警又发促销）时，UI 应提示用户优先选择「教给 AI 记住语义」或带主题特征的规则，避免粗粒度域名硬规则误伤。

---

### Epic 4 (Phase 3B): 全量分析台账与日/周/月多层次规则蒸馏引擎
- **Epic Hypothesis**：我们相信通过持久化全量分析台账与用户阅读/清理行为信号，并运行日（战术固化）/ 周（策略纠偏）/ 月（画像校准）三层规则蒸馏，可以在 30 天内将 L0 硬规则拦截率提升至 `>= 70%`、降低 AI Token 成本 `>= 65%`，同时避免规则腐化与过拟合。

#### Story P3B-S1：沉淀全量分析台账与行为信号并展示成本节省统计看板
- **Use Case**：As a 关注 AI 花费与分类准确率的效率用户，I want to 查看每封邮件的判定来源（L0/L1/L2/人工）、置信度、Token 消耗及时间维度上的 L0 拦截率趋势，so that 我能清楚看到规则蒸馏为我省下了多少算力与费用。
- **Acceptance Criteria (Gherkin)**：
  - **Scenario**: 查阅过去 7 天/30 天的分析台账与成本报表
    - **Given**: 系统已处理来自 L0、L1、L2 与人工标记的多封邮件，且部分邮件被用户阅读或批量清理
    - **When**: 用户打开「智能规则 > 洞察与成本」看板
    - **Then**: `analysis_records` 完整记录每封邮件的判定来源、耗时、Token 消耗、纠错状态与阅读/清理时间戳；看板准确展示 L0 拦截率、L1/L2 调用占比、纠错率与估算节省的 Token 数量。
- **Edge Cases & Non-Goals**：台账表须按发件人/域名/时间建立索引并支持可配置保留周期（默认 365 天归档聚合），避免 SQLite 体积无限增长。

#### Story P3B-S2：每日战术蒸馏固化高频一致来源为 L0 硬规则并支持一键撤销
- **Use Case**：As a 每天收到大量固定来源邮件的用户，I want to 让后台守护进程每天自动把反复高置信度一致归类的发件人/域名/`List-Id` 固化为 L0 硬规则，且随时可一键撤销，so that 隔天起这类邮件零 Token 毫秒级分类。
- **Acceptance Criteria (Gherkin)**：
  - **Scenario**: 每日蒸馏任务运行并固化新发件人规则
    - **Given**: 某新发件人 `digest@weekly.dev` 近 3 天内收到 3 封邮件，均被 L1/L2 以置信度 `>= 0.90` 判为「订阅资讯 / `Silent`」且 0 次用户纠错
    - **When**: `tuulik-daemon` 触发每日蒸馏任务（定时或用户点击「立即蒸馏」）
    - **Then**: 蒸馏引擎生成来源为 `daily_distill` 的 L0 规则（低风险归类按配置自动生效或进入待确认提案，高风险 `Instant`/`Silent` 升级变更进入提案队列）；任务写入 `distillation_runs`，用户在「规则变更记录」点击「撤销」可一键回滚并恢复原状。
- **Edge Cases & Non-Goals**：对于已知多用途发件人（同一发件人历史曾出现 `>= 2` 种不同分类），每日蒸馏必须跳过纯发件人固化，交由每周蒸馏做主题/Header 细分。

#### Story P3B-S3：每周策略蒸馏抽象跨发件人模板、淘汰失效规则并压缩纠错记忆
- **Use Case**：As a 长期使用 Tuulik 的用户，I want to 每周收到一份精炼的「规则优化提案」，自动帮我识别跨发件人共性模式、淘汰被我反复纠正的过时规则并精简纠错记忆库，so that 规则库不会越积越乱、越用越僵化。
- **Acceptance Criteria (Gherkin)**：
  - **Scenario**: 每周蒸馏检测失效 L0 规则并生成优化提案
    - **Given**: 某条既有 L0 规则在近 7 天内命中 10 次但被用户手动改分类 3 次（纠错率 30% > 20% 阈值），同时 `correction_memory` 中存在 5 条针对不同子域名促销邮件的相似纠错
    - **When**: 每周蒸馏任务执行完成
    - **Then**: 系统生成周度提案：① 建议降权/停用该高纠错率 L0 规则并展示误判样例；② 建议将相似纠错去重压缩为 1 条高质量跨发件人模式/记忆；用户可一键批量采纳或逐条审核生效。
- **Edge Cases & Non-Goals**：被用户手动锁定（`pinned = true`）的 L0 规则不会被自动停用，仅在提案中提示存在纠错冲突供用户决断。

#### Story P3B-S4：每月画像蒸馏提炼用户偏好 Prompt、建议静默退订并生成月报
- **Use Case**：As a 希望邮箱能真正理解自己阅读习惯的用户，I want to 每月获得一次「用户邮件偏好画像」校准、冗余规则合并以及对长期未读且常被清理来源的静默/退订建议，so that 系统持续贴合我当下的关注重点并减少无效订阅。
- **Acceptance Criteria (Gherkin)**：
  - **Scenario**: 每月蒸馏生成月度审阅卡片并发布新版偏好画像
    - **Given**: 已累计 30 天 `analysis_records`，其中发件人 `promo@shop.example` 累计到达 18 封、打开率 0% 且被批量清理 15 封
    - **When**: 每月蒸馏任务运行并经用户在月度审阅卡片点击「确认应用」
    - **Then**: 系统生成版本化的精简 `user_profile_prompts`（`<= 500` tokens）注入后续 L2 推理、合并被父域名覆盖的冗余 L0 规则、将 `promo@shop.example` 纳入一键降级 `Silent` 或 `RFC 8058` 退订清单，并展示当月 AI 成本节省报表（支持回滚至上一版本画像）。
- **Edge Cases & Non-Goals**：若某月用户活跃邮件数不足最小样本量（默认 `< 30` 封），则跳过画像重写，仅输出基础月度统计，避免小样本噪声污染 Prompt。

---

### Epic 5 (Phase 4A): Mark-and-Review 安全批量清理、退订与幂等回写
- **Epic Hypothesis**：我们相信将 Ruum 的 Mark-and-Review 安全交互、白名单/星标自动排除与异步幂等回写引入邮箱批量清理，可以让用户在 10 秒内安心清空数千封垃圾与促销邮件，彻底消除误删焦虑。

#### Story P4A-S1：垃圾箱一键清理与白名单/星标防误删 Review 预览
- **Use Case**：As a 担心手滑误删重要邮件的用户，I want to 点击垃圾箱「一键清理」后先看到包含总数、Top 发件人与白名单/星标自动排除项的 Review 面板，经明确确认后再执行清空，so that 我能放心地彻底清理垃圾邮件。
- **Acceptance Criteria (Gherkin)**：
  - **Scenario**: 垃圾箱一键清理触发 Review 预览与二次确认 Expunge
    - **Given**: 垃圾箱中共有 120 封邮件，其中 2 封带有星标、3 封来自白名单域名 `bank.example`
    - **When**: 用户点击「一键清理垃圾箱」，在 Review 面板中检查清单并勾选「彻底永久删除（Expunge）」完成二次确认
    - **Then**: Review 面板默认排除 5 封受保护邮件（清晰列出排除原因），仅对其余 115 封生成幂等回写任务执行服务端 `UID EXPUNGE` 并写入 `audit_logs`；受保护的 5 封邮件毫发无损。
- **Edge Cases & Non-Goals**：若用户在离线状态下确认清理，任务进入 `mutation_queue` 并在本地即时反映状态，联网后自动按批次补发至远端 IMAP 服务端；严禁跳过二次确认直接 Expunge。

#### Story P4A-S2：任意 AI 分类内按条件批量清理与 RFC 8058 一键退订
- **Use Case**：As a 希望定期大扫除「营销推广」与「订阅资讯」分类的用户，I want to 在任意分类下按时间（7/30/90 天前）、发件人、已读/未读和无星标快速圈选，预览后批量归档、移垃圾箱、彻底删除或一键退订，so that 收件箱长期保持清爽。
- **Acceptance Criteria (Gherkin)**：
  - **Scenario**: 批量清理 30 天前未读营销邮件并一键退订发件人
    - **Given**: 「营销推广」分类下存在 85 封 30 天前且未加星标的邮件，其中来自 `news@brand.example` 的邮件包含 `List-Unsubscribe` 与 `List-Unsubscribe-Post: List-Unsubscribe=One-Click` Header
    - **When**: 用户选择「30 天前 + 无星标」筛选，打开 Mark-and-Review 面板选择「移至垃圾箱」并勾选对 `news@brand.example` 执行「一键退订」后确认
    - **Then**: 系统异步将 85 封邮件幂等移至对应账号的远端垃圾箱，同时向 `List-Unsubscribe` 端点发送合规的 `RFC 8058` POST 退订请求（不支持 RFC 8058 时降级提示 `mailto:` 或网页退订链接），并在审计日志记录全部执行结果。
- **Edge Cases & Non-Goals**：对于跨多账号的统一分类批量清理，须在 `mutation_queue` 中按 `account_id` 自动拆批并遵守各邮局的 IMAP 速率限制，单账号失败不影响其他账号执行。

---

### Epic 6 (Phase 4B): Headless MCP Server（v1）、Fail-Closed 护栏与三端打包发布
- **Epic Hypothesis**：我们相信提供对齐 `ruum mcp` 安全模型的 `tuulik mcp [--read-only]` 与三端一键发布/CLI PATH 注册，可以让 Orca 等外部 AI Agent 在零凭据暴露、高危操作 Fail-Closed 的前提下无缝协同邮箱工作流。

#### Story P4B-S1：通过 `tuulik mcp --read-only` 为外部 Agent 提供只读检索、摘要、台账与清理规划
- **Use Case**：As a 使用 Orca 或其他 MCP 客户端的自动化用户，I want to 以 `--read-only` 模式启动无头 `tuulik mcp` 服务，让 Agent 检索邮件、获取聚合简报、查阅规则/成本统计并做 Dry-run 清理规划，so that Agent 能辅助我处理信息而绝无修改邮箱的风险。
- **Acceptance Criteria (Gherkin)**：
  - **Scenario**: MCP 客户端以 `--read-only` 连接并调用只读工具与尝试调用写工具
    - **Given**: 用户通过 `tuulik mcp --read-only` 启动 `stdio` JSON-RPC 2.0 服务（不启动任何 GUI 窗口）
    - **When**: MCP 客户端依次调用 `tools/list`、`list_accounts`、`search_messages`、`get_message`、`get_digest_summary`、`list_rules`、`get_analysis_stats`、`plan_cleanup`，并尝试调用 `trash_messages`
    - **Then**: 8 个只读工具全部返回干净合规的 JSON-RPC 响应（`list_accounts` 绝不含任何密码/Token，`plan_cleanup` 仅返回预览与白名单排除清单）；`trash_messages`/`mark_rule`/`expunge_messages` 在 `--read-only` 下被严格拒绝并返回明确错误码；整个过程零 GUI 弹窗、零污染 `stdout` 非协议日志。
- **Edge Cases & Non-Goals**：单行 JSON-RPC 输入强制受 `MAX_LINE = 1 MiB` 上限保护，超限直接拒绝。

#### Story P4B-S2：通过 `tuulik mcp` 执行受安全护栏与 GUI+OS 鉴权保护的写操作与永久删除
- **Use Case**：As a 希望 Agent 不仅能规划、还能在我亲自确认后执行归档/移垃圾箱/清理规则的效率用户，I want to 在非只读模式下允许 Agent 发起 `mark_rule`、`trash_messages` 与 `expunge_messages`，且永久删除必须经过 GUI 确认弹窗与 OS 原生生物/密码验证，so that 即使 Agent 发生幻觉也绝不会在后台静默删毁我的邮件。
- **Acceptance Criteria (Gherkin)**：
  - **Scenario**: Agent 调用 `expunge_messages` 触发双重 Fail-Closed 确认
    - **Given**: `tuulik mcp` 以默认读写模式运行，且目标邮件列表中包含 10 封非白名单邮件
    - **When**: MCP 客户端调用 `expunge_messages`
    - **Then**: 系统先经 `CleanupGuard` 过滤白名单/星标项，再通过 IPC 弹出 GUI 确认窗口展示逐项清单与发件人，用户勾选确认后再调起 OS 原生鉴权（macOS Touch ID/密码、Linux `zenity`/`kdialog`/`pkexec`、Windows 原生鉴权）；仅当两重确认全部通过才执行 `UID EXPUNGE` 并记录审计日志；若无桌面会话、用户取消或鉴权超时，一律 Fail-Closed 拒绝且零数据变更。
- **Edge Cases & Non-Goals**：`trash_messages` 虽然可恢复，仍必须经过白名单/星标排除护栏、单次批量上限校验，并可配置是否同样要求 GUI 确认（默认超过安全阈值即要求确认）。

#### Story P4B-S3：完成 macOS / Linux / Windows 三端打包、CLI PATH 注册与发布校验流水线
- **Use Case**：As a 跨操作系统用户，I want to 通过对应平台的原生安装包安装 Tuulik 桌面端与后台守护进程，并在设置中一键将 `tuulik` CLI 注册到系统 `PATH`，so that 我在任何终端或 MCP 客户端中都能直接运行 `tuulik mcp` 与命令行工具。
- **Acceptance Criteria (Gherkin)**：
  - **Scenario**: 三端构建产物、校验和与一键安装 CLI 命令
    - **Given**: 代码通过 `cargo xtask ci` 全绿门禁
    - **When**: 执行 `cargo xtask bundle` / `package` 生成 macOS（`.app`/`.dmg`/`.zip`）、Linux（AppImage/`.deb`/tarball）、Windows（setup/MSI/zip）产物与 `SHA256SUMS`，并在桌面端点击「安装 CLI 命令到 PATH」
    - **Then**: 三端产物结构完整并通过 SHA-256 校验；点击注册后在 macOS（`/usr/local/bin/tuulik`）、Linux（`~/.local/bin/tuulik`）、Windows（`%LOCALAPPDATA%\Programs\tuulik\bin` 并更新用户 `Path`）均可直接执行 `tuulik --version` 与 `tuulik mcp --read-only`。
- **Edge Cases & Non-Goals**：Windows 所有后台子进程与帮助脚本必须附加 `CREATE_NO_WINDOW`（`0x0800_0000`），避免闪烁控制台黑窗。

---

## 8. 非功能需求与隐私安全基线 (NFRs, Privacy & Security)

| 维度 | 具体要求 |
| --- | --- |
| **性能与资源** | 后台守护 `tuulik-daemon` 零 WebView，常驻内存 `<= 40 MB RSS`；L0 规则匹配 `< 5 ms`；L1 本地决策推理 P95 `< 150 ms`；FTS5 本地 10 万封邮件全文检索 P95 `< 200 ms`；主窗口冷启动至可交互 `< 1.5 s`。 |
| **可靠性与离线韧性** | SQLite 启用 WAL 模式防锁争用；所有写回操作（已读/星标/归档/移垃圾箱/Expunge/退订）经持久化幂等队列执行，支持应用异常崩溃后恢复重放且不重复操作。 |
| **凭据与数据安全** | 单根密钥入 OS Keychain + 本地 `AES-256-GCM` 密文凭据库（`zeroize` 清零）；所有日志自动脱敏屏蔽 Token/密码/验证码正文；`unsafe_code = "deny"`。 |
| **邮件渲染安全** | Rust 侧 HTML 白名单清洗 + Tauri 自定义协议严格 CSP + `<iframe sandbox>`；默认零 JS、零外部追踪像素请求、防 `javascript:` / `data:` XSS 协议注入。 |
| **AI 隐私边界** | L0 与 L1（Laya 本地模式）100% 本地运行，正文不出本机；使用外部 API（Jev / OpenAI / Anthropic）或 AI CLI 时，发送前剥离内联附件二进制并裁剪正文长度上限，并在 UI 清晰提示数据外发状态。 |
| **三端一致性** | macOS / Linux / Windows 三端遵循 `Factory + Adapter` 架构，无平台被静默降级为 `Unsupported`；所有快捷键自动适配 `⌘`（macOS）与 `Ctrl`（Linux/Windows）。 |
| **国际化与可用性** | 内置 `zh-CN` 与 `en-US` 双语；支持全键盘导航（`j`/`k`、`e` 归档、`#` 删除、`l` 改分类与实时性、`⌘K`/`Ctrl+K` 命令面板）及深色/浅色主题自适应。 |

---

## 9. 分期里程碑与准出标准 (Phased Roadmap & Exit Criteria)

| 阶段 | 核心目标 | 对应 Epic | 准出标准 (Exit Criteria) |
| --- | --- | --- | --- |
| **Phase 1：骨架与基础工程** | 搭建 Rust 7-Crate Workspace + Tauri v2 + TanStack Start SPA + `@jolio` + SQLite + `LazyCredentialStore` + `xtask` 门禁 | `E1` | `cargo xtask ci` 三端全绿；桌面壳可拉起 `tuulik-daemon` 并完成加密 IPC 握手；凭据读写通过单根密钥加密单测。 |
| **Phase 2：邮件引擎与常驻守护** | 打通国内外主流邮局 Provider Registry、IMAP IDLE 保活与休眠重连、合并收件箱与沙盒阅读器 | `E2` | 实测 Gmail、Outlook、163、QQ、阿里/飞书邮箱首次接入并收信成功；关窗后 WebView 归零且休眠唤醒 10s 内恢复同步；沙盒阅读器通过 XSS 与追踪像素拦截测试。 |
| **Phase 3：双系统 AI、风铃通知与多层次规则蒸馏** | 交付 L0→L1(`Laya`/`Jev`)→L2(`ADK`/`CLI`) 管道、风铃三级通知、标记闭环与日/周/月规则蒸馏 | `E3`, `E4` | 验证码 `Instant` 推送 P95 `< 3s` 且支持一键复制；`Digest` 合并摘要与 `Silent` 静默验证通过；日/周/月蒸馏在模拟 30 天数据集上 L0 拦截率提升至 `>= 70%` 且支持一键回滚。 |
| **Phase 4：安全批量清理、MCP 与三端发布** | 交付 Mark-and-Review 批量清理与 RFC 8058 退订、`tuulik mcp [--read-only]` 及三端打包发布 | `E5`, `E6` | 批量清理白名单/星标保护单测与集成测试 100% 通过；`tuulik mcp` 11 工具与 Fail-Closed 鉴权验证通过；三端安装包与 CLI PATH 注册验收通过。 |

---

## 10. 风险、缓解策略与开放问题 (Risks, Assumptions & Open Questions)

### 10.1 关键风险与缓解

| 风险 | 影响 | 缓解策略 |
| --- | --- | --- |
| **国内邮局非标 IMAP 行为变化（如网易风控升级、QQ 突发频控）** | 导致同步失败或账号被暂时限制登录 | 将 Provider Registry 策略数据化、配置化（支持独立调节并发数、IDLE 续期秒数、ID 报文与退避曲线），并在 `tuulik-mail` 建立针对国内邮局协议响应的回放测试集。 |
| **Laya 本地模型在无 GPU / 低配 Windows/Linux 机器上的推理速度与分发体积** | 影响用户体验与安装包体积 | 安装包不强捆绑模型权重，采用按需引导下载（附 SHA-256 校验）；支持 MLX（Apple Silicon）/ ONNX Runtime CPU / 本地 HTTP Sidecar 多后端；低配设备可无缝切换 Jev API 或 L2 轻量模型。 |
| **日/周自动规则蒸馏误固化多用途发件人（如 `noreply@aliyun.com`）** | 导致紧急告警被误静音（最严重的用户信任危机） | ① 严格限制「多分类历史发件人」禁止纯发件人固化；② 任何降级为 `Silent` 或涉及安全/验证码类别的变更必须生成提案由用户确认；③ 验证码快速启发式预检优先级高于普通 `Silent` 规则（防误静音兜底）。 |
| **OAuth2 Client ID 审核（Google / Microsoft）** | Google 限制敏感 Gmail Scope（`https://mail.google.com/`）的公开审核周期 | v1 开源自编译用户支持填入自定义 OAuth Client ID（BYO OAuth App）或 App Password；官方正式发行版提前启动 Google Restricted Scope 与 Microsoft Entra 应用验证流程。 |

### 10.2 待确认假设与开放问题 (`[OPEN QUESTION]`)
- `[OPEN QUESTION-01]` **OAuth2 发行策略**：v1 开源初期面向社区分发时，Gmail / Outlook 是否采用「内置官方已验证 OAuth Client ID + 允许设置页自定义 Client ID」双轨，还是先以 BYO Client ID + App Password 启动内测？
- `[OPEN QUESTION-02]` **Laya 本地推理首期默认运行时**：在 `tuulik-decision` 中，v1 首期是优先落地「内置 `ort` (ONNX Runtime) 进程内推理 + HTTP Sidecar（兼容 MLX）」，还是优先以独立 HTTP Sidecar 方式解耦二进制依赖？（架构文档已给出推荐方案供拍板）
- `[OPEN QUESTION-03]` **v1 写信/发信（SMTP）交互范围**：v1 阶段是否仅需「基础回复/转发/撰写（纯文本 + 简单 Markdown + 附件）」，将复杂富文本排版、定时发送与多签名模板延后至 v1.1？
- `[OPEN QUESTION-04]` **验证码安全兜底优先级**：当某发件人被用户显式标为 `Silent`，但该发件人某天发送了一封高置信度登录验证码邮件时，默认是否允许「验证码特征穿透 `Silent` 触发 `Instant`」？（建议默认开启并可在设置关闭）
