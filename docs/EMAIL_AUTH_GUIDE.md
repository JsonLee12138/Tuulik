# Tuulik — 邮箱 OAuth2 Client ID 与各平台登录凭据获取指南

> [!IMPORTANT]
> **先看结论：真正需要自己申请 OAuth2 Client ID 的只有极少数海外/现代认证邮箱。**
> - **唯一强制需要 OAuth2**：**Outlook / Microsoft 365**（微软已全面禁用个人账号及标准 IMAP/SMTP 的纯密码基础认证）。
> - **支持 OAuth2，但个人也可直接用「应用专用密码」免申请接入**：**Gmail**（开启两步验证生成 16 位应用专用密码，或自建 Desktop OAuth2 客户端）、**Yahoo**（推荐直接生成第三方应用密码）、**飞书 / Lark**（强烈推荐直接生成第三方客户端专用密码）。
> - **完全不需要 OAuth2 Client ID（占 13 个内置平台）**：QQ 邮箱、Foxmail、腾讯企业邮、网易 163 / 126 / Yeah / 网易企业邮、Apple iCloud、Fastmail、阿里个人 / 企业邮箱、新浪、搜狐、139 邮箱，以及自建企业 IMAP/SMTP，全部直接使用**授权码 / 应用专用密码 / 客户端密码**即可。

---

## 一、全平台认证模式与 OAuth2 需求总览（18 个内置 + 自定义 IMAP）

下表严格对应 Tuulik 引擎内建的 18 个邮箱档案（`crates/tuulik-mail/src/provider.rs`）与 OAuth2 PKCE 运行时（`crates/tuulik-mail/src/oauth.rs`、`crates/tuulik-daemon/src/oauth_login.rs`）：

| `providerId` | 邮箱平台 | 识别域名 | IMAP / SMTP | 支持的认证模式 | 是否需要 OAuth2 Client ID | 个人日常推荐方案 | 官方指引链接 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `outlook` | Outlook / Microsoft 365 | `outlook.com`, `hotmail.com`, `live.com`, `msn.com`, `office365.com` | `outlook.office365.com:993` / `smtp.office365.com:587` | 仅 `OAuth2 PKCE` | **必须** | 在 Microsoft Entra ID 免费注册公共桌面应用获取 Client ID（无需 Client Secret） | [Microsoft 现代认证说明](https://support.microsoft.com/en-us/office/modern-authentication-methods-now-needed-to-continue-syncing-outlook-email-in-non-microsoft-email-apps-c5d65390-9676-4763-b41f-d7986499a90d) |
| `gmail` | Gmail / Google Workspace | `gmail.com`, `googlemail.com` | `imap.gmail.com:993` / `smtp.gmail.com:465` | `OAuth2 PKCE`, `应用专用密码` | 可选（OAuth2 时需要） | 个人最快用「两步验证 + 应用专用密码」；如需 OAuth2 可用 Google Cloud 测试模式 | [Google 应用专用密码](https://support.google.com/mail/answer/185833) |
| `yahoo` | Yahoo Mail | `yahoo.com`, `ymail.com`, `rocketmail.com` | `imap.mail.yahoo.com:993` / `smtp.mail.yahoo.com:465` | `应用专用密码`, `OAuth2 PKCE` | 仅 OAuth2 时需要 | **强烈推荐应用专用密码**（Yahoo OAuth2 审核与固定端口回调较严格） | [Yahoo 应用密码指引](https://help.yahoo.com/kb/generate-manage-third-party-passwords-sln15241.html) |
| `feishu` | 飞书邮箱 | `feishu.cn` | `imap.feishu.cn:993` / `smtp.feishu.cn:465` | `应用专用密码`, `OAuth2 PKCE` | 仅 OAuth2 时需要 | **强烈推荐第三方客户端专用密码**（原因见第二节说明） | [飞书第三方客户端配置](https://www.feishu.cn/hc/zh-CN/articles/360049067857) |
| `lark` | Lark Mail | `larksuite.com` | `imap.larksuite.com:993` / `smtp.larksuite.com:465` | `应用专用密码`, `OAuth2 PKCE` | 仅 OAuth2 时需要 | **强烈推荐第三方客户端专用密码**（原因见第二节说明） | [Lark 第三方客户端配置](https://www.larksuite.com/hc/en-US/articles/360049067857) |
| `icloud` | Apple iCloud Mail | `icloud.com`, `me.com`, `mac.com` | `imap.mail.me.com:993` / `smtp.mail.me.com:587` | `应用专用密码` | 不需要 | 在 Apple ID 安全设置生成 App 专用密码 | [Apple App 专用密码](https://support.apple.com/en-us/102654) |
| `fastmail` | Fastmail | `fastmail.com`, `fastmail.fm` | `imap.fastmail.com:993` / `smtp.fastmail.com:465` | `应用专用密码` | 不需要 | Privacy & Security 生成带 IMAP/SMTP 权限的 App Password | [Fastmail App 密码](https://www.fastmail.help/hc/en-us/articles/360058752854-App-passwords) |
| `qq` | QQ 邮箱 | `qq.com`, `foxmail.com` | `imap.qq.com:993` / `smtp.qq.com:465` | `授权码` (`AppPassword`) | 不需要 | 开启 IMAP/SMTP 后使用 **16 位授权码**（非 QQ 登录密码，并发上限 2） | [QQ 邮箱授权码说明](https://wx.mail.qq.com/list/readtemplate?name=app_intro.html#/agreement/authorizationCode) |
| `tencent_exmail` | 腾讯企业邮 | `exmail.qq.com` | `imap.exmail.qq.com:993` / `smtp.exmail.qq.com:465` | `授权码`, `基础 TLS` | 不需要 | 使用腾讯企业邮客户端专用密码（并发上限 2） | [腾讯企业邮客户端密码](https://open.work.weixin.qq.com/help2/pc/19886) |
| `netease_163` | 网易 163 邮箱 | `163.com`, `vip.163.com`, `188.com` | `imap.163.com:993` / `smtp.163.com:465` | `授权码` | 不需要 | 网页端开启 IMAP/SMTP 获取客户端授权码（Tuulik 自动发 RFC 2971 ID） | [网易邮箱授权码指引](https://help.mail.163.com/faqDetail.do?code=d7a5dc8471cd0c0e8b4b8f4f8e49998b374173cfe9171305fa1ce630d7f67ac2cda80145a1742516) |
| `netease_126` | 网易 126 邮箱 | `126.com` | `imap.126.com:993` / `smtp.126.com:465` | `授权码` | 不需要 | 同 163 邮箱，开启 IMAP/SMTP 后填写授权码 | [网易邮箱授权码指引](https://help.mail.163.com/faqDetail.do?code=d7a5dc8471cd0c0e8b4b8f4f8e49998b374173cfe9171305fa1ce630d7f67ac2cda80145a1742516) |
| `netease_yeah` | 网易 Yeah 邮箱 | `yeah.net` | `imap.yeah.net:993` / `smtp.yeah.net:465` | `授权码` | 不需要 | 同 163 邮箱，开启 IMAP/SMTP 后填写授权码 | [网易邮箱授权码指引](https://help.mail.163.com/faqDetail.do?code=d7a5dc8471cd0c0e8b4b8f4f8e49998b374173cfe9171305fa1ce630d7f67ac2cda80145a1742516) |
| `netease_qiye` | 网易企业邮 | `qiye.163.com`, `ym.163.com` | `imaphz.qiye.163.com:993` / `smtphz.qiye.163.com:465` | `授权码`, `基础 TLS` | 不需要 | 使用网易企业邮客户端专用密码 | [网易企业邮配置说明](https://qiye.163.com/help/client-profile.html) |
| `aliyun_personal` | 阿里云个人邮箱 | `aliyun.com` | `imap.aliyun.com:993` / `smtp.aliyun.com:465` | `授权码`, `基础 TLS` | 不需要 | 开启 IMAP/SMTP 后使用客户端密码或邮箱密码（TLS 993/465） | [阿里云邮箱 IMAP 开启](https://help.aliyun.com/zh/mail/use-cases/enable-imap-and-smtp-service) |
| `alimail_qiye` | 阿里企业 / 钉钉邮箱 | `alibaba-inc.com`, `dingtalk.com`, `qiye.aliyun.com` | `imap.qiye.aliyun.com:993` / `smtp.qiye.aliyun.com:465` | `授权码`, `基础 TLS` | 不需要 | 在安全设置中生成第三方客户端安全密码 | [阿里企业邮安全密码](https://help.aliyun.com/zh/mail/user-guide/third-party-client-security-password) |
| `sina` | 新浪邮箱 | `sina.com`, `sina.cn`, `vip.sina.com` | `imap.sina.com:993` / `smtp.sina.com:465` | `授权码` | 不需要 | 在「客户端 POP/IMAP/SMTP」开启服务并生成授权码 | [新浪邮箱授权码说明](https://help.sina.com.cn/comquestiondetail/view/160/) |
| `sohu` | 搜狐邮箱 | `sohu.com`, `vip.sohu.com` | `imap.sohu.com:993` / `smtp.sohu.com:465` | `授权码` | 不需要 | 在设置中开启 IMAP/SMTP 并生成独立客户端密码 | [搜狐邮箱帮助中心](https://mail.sohu.com/fe/#/help) |
| `mail_139` | 中国移动 139 邮箱 | `139.com` | `imap.139.com:993` / `smtp.139.com:465` | `授权码` | 不需要 | 在 139 邮箱设置开启 IMAP/SMTP 并填写授权码 | [139 邮箱客户端帮助](https://help.mail.10086.cn/statichtml/0/Content/1013.html) |
| 自定义 | 自建 / 企业域名 IMAP | 任意域名 | 手动填写 Host & Port | `授权码`, `基础 TLS` | 不需要 | 填写邮件服务商提供的 IMAP/SMTP 服务器与账号密码 | — |

---

## 二、需要 OAuth2 Client ID 的平台详细获取教程

Tuulik 桌面端采用 **OAuth2 Authorization Code + PKCE (`S256`) + 本地临时回环回调**（监听随机空闲端口 `http://127.0.0.1:<port>/oauth/callback`）。支持**纯 Rust 编译期内置凭据（`.env` / CI Secrets）**与**自备 Client ID（BYO Client ID）**；按 B1 安全边界，公开版本默认仅在条件就绪时内置 Outlook Public Client，Gmail / Yahoo / 飞书 / Lark 仍支持通过自备凭据、本地 `.env` 或应用专用密码接入。以下为各平台的准确配置步骤：

### 1. Outlook / Hotmail / Live / Microsoft 365（必看，唯一强制 OAuth2）

Microsoft 账号**免费**即可在 Entra 管理中心创建自己的个人桌面应用 Client ID，无需信用卡，**不需要 Client Secret**。

#### 获取步骤（Microsoft Entra 管理中心）
1. 登录 **Microsoft Entra Admin Center**（[https://entra.microsoft.com/](https://entra.microsoft.com/)）或 Azure Portal（[https://portal.azure.com/](https://portal.azure.com/)）。
2. 进入左侧菜单 **Identity → Applications → App registrations（应用注册）→ New registration（新注册）**。
3. 填写基本信息：
   - **Name（名称）**：例如 `Tuulik Desktop`
   - **Supported account types（受支持的账户类型）**：**务必选择**
     > `Accounts in any organizational directory (Any Microsoft Entra ID tenant - Multitenant) and personal Microsoft accounts (e.g. Skype, Xbox)`
     （对应 Tuulik 使用的 `/common/oauth2/v2.0` 端点；若只选单租户，个人 `@outlook.com` / `@hotmail.com` 将无法登录）
   - **Redirect URI（重定向 URI）**：
     - 平台类型选 **Public client/native (mobile & desktop)（公共客户端/本机）**
     - URI 填写：`http://127.0.0.1/oauth/callback`
     > [!TIP]
     > Microsoft 遵循 RFC 8252，对于配置为 **Mobile and desktop applications** 的 `http://127.0.0.1/oauth/callback`，会自动放行任意临时端口（如 `http://127.0.0.1:54321/oauth/callback`），无需提前写死端口号。
4. 点击 **Register（注册）** 后，在应用 **Overview（概述）** 页面复制 **Application (client) ID（应用程序(客户端) ID）**（UUID 格式，如 `xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx`）。
5. **配置公共客户端与权限**：
   - 进入 **Authentication（身份验证）** → 确认下方的 **Allow public client flows（允许公共客户端流）** 已设为 **Yes**（如有修改点击 Save）。
   - 进入 **API permissions（API 权限）** → **Add a permission** → **Microsoft Graph** → **Delegated permissions（委托权限）**，勾选并添加：
     - `IMAP.AccessAsUser.All`
     - `SMTP.Send`
     - `offline_access`
     - `openid`
     - `email`
   - 点击 **Add permissions**（个人用途无需管理员同意）。
6. **在 Tuulik 中使用**：
   - **Client ID**：粘贴上述 Application (client) ID
   - **Client Secret**：**留空不填**（公共客户端不得填写 Secret，否则 Microsoft token 端点会按机密客户端要求鉴权失败）。

---

### 2. Gmail / Google Workspace

Gmail 在 Tuulik 中提供 **两种** 登录方式，推荐先评估方案 A，有明确 OAuth2 需求再按方案 B 配置。

#### 方案 A（推荐个人最快）：两步验证 + 16 位应用专用密码（无需 Google Cloud）
1. 前往 Google 账号安全页（[https://myaccount.google.com/security](https://myaccount.google.com/security)），确认已开启 **两步验证（2-Step Verification）**。
2. 访问 **应用专用密码**（[https://myaccount.google.com/apppasswords](https://myaccount.google.com/apppasswords) 或官方指引 [answer/185833](https://support.google.com/mail/answer/185833)）。
3. 输入应用名称（如 `Tuulik`）生成 16 位字符密码（`xxxx xxxx xxxx xxxx`）。
4. 在 Tuulik 加账号弹窗点击 **「改用应用专用密码」**，直接粘贴该 16 位密码并可先点「测试连接」验证。
   - **优点**：永久有效（除非手动吊销），无需自建 Google Cloud 项目，不受测试模式 7 天过期限制。

#### 方案 B：Google Cloud Console 获取自用 OAuth2 Client ID + Client Secret
1. 登录 **Google Cloud Console**（[https://console.cloud.google.com/](https://console.cloud.google.com/)）。
2. 顶部创建一个新项目（例如 `tuulik-personal-mail`），确认选中该项目。
3. 启用 Gmail API：进入 **APIs & Services → Library（库）**，搜索 **Gmail API** → 点击 **Enable（启用）**。
4. 配置 **Google Auth Platform（OAuth 同意屏幕）**：
   - 应用名称填写 `Tuulik`，填写自己的支持邮箱和开发者联系邮箱。
   - **Audience（受众）**：选择 **External（外部）**。
   - **保持在 `Testing（测试中）` 状态，不要点击 Publish App！**（`Testing` 模式下个人使用无需通过付费 CASA 安全审计）。
   - 进入 **Audience → Test users（测试用户）→ Add users**，把自己要登录的 Gmail / Workspace 邮箱地址加入白名单（最多支持 100 个测试账号）。
   - 进入 **Data Access（或 Scopes）**：确保包含 Tuulik 请求的 scope：`https://mail.google.com/`、`openid`、`email`（或测试期勾选 Gmail 全权限）。
5. 创建桌面端凭据：
   - 进入 **Google Auth Platform → Clients（客户端）→ Create client（创建客户端）**（旧版路径为 Credentials → Create Credentials → OAuth client ID）。
   - **Application type（应用类型）**：**务必选择 `Desktop app（桌面应用）`**（不要选 Web application，因为只有 Desktop app 会自动放行 `http://127.0.0.1:<随机端口>/oauth/callback`）。
   - 名称填写 `Tuulik Desktop` → 点击 Create。
6. 复制保存弹窗中的 **Client ID**（`xxx.apps.googleusercontent.com`）与 **Client Secret**。

> [!WARNING]
> **Google Desktop App 与 Testing 模式的两点重要注意事项：**
> 1. **必须同时填写 `OAuth2 Client Secret`**：虽然 Google 桌面端启用了 PKCE，但 Google 的 `/token` 端点对 Desktop 类型客户端仍然要求附带 `client_secret`（Tuulik 已在请求表单中支持传入）。
> 2. **Testing 模式 Refresh Token 7 天过期**：Google 对未发布的 `Testing` 应用签发的刷新令牌会在 **7 天后自动失效**（界面会同步提示过期）；到期后点击账号或向导中的 **「重新授权登录」** 即可续期。如果希望免于每周重登，个人强烈建议直接使用 **方案 A（应用专用密码）**。

---

### 3. Yahoo Mail（推荐直接用应用密码）

- **强烈推荐路径**：直接登录 Yahoo 账号安全设置生成 **第三方应用密码（App Password）**，参考官方说明 [Generate and manage third-party app passwords](https://help.yahoo.com/kb/generate-manage-third-party-passwords-sln15241.html)，在 Tuulik 选择「应用专用密码」输入即可。
- **如坚持使用 OAuth2**：需在 Yahoo Developer Network（[https://developer.yahoo.com/](https://developer.yahoo.com/)）创建应用、勾选 Mail 权限（`mail-w` / `openid` / `email`），且 Yahoo 对本地回环动态端口校验严格、通常需审核邮件读写权限，个人接入成本远高于应用密码。

---

### 4. 飞书邮箱（`feishu`）与 Lark 邮箱（`lark`）

> [!CAUTION]
> **v1 明确建议：飞书与 Lark 邮箱请直接使用「第三方客户端专用密码」，暂不推荐使用 OAuth2 登录！**
> 原因与代码实情如下：
> 1. **重定向端口限制**：飞书开放平台要求在后台「安全设置」配置完全匹配的固定重定向 URL（不允许 `127.0.0.1` 任意随机端口），而 Tuulik 当前本地回调统一监听 `127.0.0.1:0`（每次随机分配空闲端口）。
> 2. **IMAP 协议凭据差异**：飞书客户端 IMAP/SMTP 收发（`imap.feishu.cn:993` / `smtp.feishu.cn:465`）使用飞书邮箱生成的「第三方客户端专用密码」，而代码中预置的 OAuth2 scope（`mail:user_mailbox.message:readonly`）仅对应飞书开放平台 HTTP API。

**飞书 / Lark 正确获取步骤**：
1. 打开飞书或 Lark 网页版 / 客户端邮箱 → 进入 **邮箱设置 → 第三方邮箱客户端**（[飞书帮助文档](https://www.feishu.cn/hc/zh-CN/articles/360049067857) / [Lark Help](https://www.larksuite.com/hc/en-US/articles/360049067857)）。
2. 开启 IMAP/SMTP 服务并点击生成 **第三方客户端专用密码**。
3. 在 Tuulik 中选择「应用专用密码」，输入该专用密码并通过「测试连接」保存。

---

## 三、无需 OAuth2 的国内外平台（授权码 / 应用专用密码获取速查）

其余 **13 个内置平台** 以及自定义域名邮箱均走 **TLS 993 (IMAP) + TLS 465/587 (SMTP)**，绝不需要申请开发者 Client ID，只需区分 **登录密码** 与 **客户端授权码**：

1. **QQ 邮箱 / Foxmail（`qq`）**
   - 登录网页版 QQ 邮箱 → **设置 → 账户 → POP3/IMAP/SMTP/Exchange/CardDAV/CalDAV 服务** → 开启 **IMAP/SMTP 服务**，按短信验证后获得 **16 位字母授权码**。
   - **切勿填写 QQ 登录密码**；QQ 限制单账号最大 2 条 IMAP 并发连接，Tuulik 已内置限流保护。
2. **网易 163 / 126 / Yeah 邮箱（`netease_163` / `netease_126` / `netease_yeah`）**
   - 登录网页端 → **设置 → POP3/SMTP/IMAP → 开启「IMAP/SMTP 服务」** → 新增并复制 **客户端授权密码**。
   - **切勿填写网页登录密码**。网易严格校验客户端身份否则会报 `NO SELECT Unsafe Login`，Tuulik 已自动在登录后发送 RFC 2971 `IMAP ID`，无需用户手工配置。
3. **Apple iCloud 邮箱（`icloud`）**
   - 前往 [https://account.apple.com/](https://account.apple.com/) 登录 → **登录与安全 → App 专用密码** → 点击 `+` 生成一次性专用密码（前提：Apple 账户须已启用双重认证）。
   - 注意若你的 Apple ID 绑定的是第三方邮箱但同时开通了 `@icloud.com`，建议用 `@icloud.com` 地址添加账号；认证方式仍填写该 App 专用密码。
4. **Fastmail（`fastmail`）**
   - 登录 Fastmail 网页端 → **Settings → Privacy & Security → Integrations → New App Password** → Access 勾选 `Mail (IMAP/SMTP)`（若需快速响应可全选标准邮件读写）并生成密码。
5. **腾讯企业邮（`tencent_exmail`）**
   - 若企业管理员开启了微信/安全登录强制保护，需在企业邮网页版 **设置 → 微信绑定/安全设置 → 客户端专用密码** 中生成新密码（若企业未开启强制安全登录，部分旧策略可直接使用邮箱密码）。
6. **网易企业邮（`netease_qiye`）**
   - 登录后在 **设置 → 客户端设置 / 账号安全** 查看是否启用了「客户端专用密码」，启用后须生成专用密码；未启用时可使用账号密码。
7. **阿里云个人邮箱 / 阿里企业（钉钉）邮箱（`aliyun_personal` / `alimail_qiye`）**
   - 个人邮箱：`设置 → 账户与安全 → 第三方客户端安全密码`，或开启 IMAP/SMTP 后使用 TLS 993/465 登录；
   - 阿里企业 / 钉钉邮箱：管理员需在域管开启三方客户端支持，个人在网页版安全设置中生成 **第三方客户端安全密码**。
8. **新浪 / 搜狐 / 139 邮箱（`sina` / `sohu` / `mail_139`）**
   - 均需先进入网页邮箱设置开启 IMAP/SMTP 服务，并按页面提示生成客户端授权码/独立密码；Tuulik 已为这些服务器自动适配 `GB18030` 中文编码回退与 Modified UTF-7 文件夹映射。
9. **自建 / 其它企业域名 IMAP（`custom`）**
   - 选择「企业邮 & 其他 IMAP」快捷卡片，向公司 IT 或邮件服务商索取：IMAP 主机与端口（常见 `993` SSL/TLS）、SMTP 主机与端口（常见 `465` SSL/TLS 或 `587` STARTTLS），以及客户端密码或常规登录密码，点击 **「测试连接」** 验证通过后保存。

---

## 四、在 Tuulik 中填写 Client ID 的两种方式与底层机制

### 方式一：界面填写（推荐普通用户与临时切换）
1. 在「添加账号向导」点击 **Gmail / Outlook** 快捷卡片或输入邮箱后，选择 **OAuth2 PKCE 浏览器安全授权**，点击 **「使用浏览器授权登录」**。
2. 当本地未预先配置默认 Client ID 时，后端返回 `clientIdRequired` 并在面板中展开：
   - **OAuth2 Client ID**：必填
   - **OAuth2 Client Secret（可选）**：Gmail 桌面端需要填写，Outlook 桌面端保持留空
3. 点击 **「使用自备凭据重试授权」**，Tuulik 会自动拉起系统默认浏览器进入官方授权页；授权成功后，Client ID / Client Secret / Access Token / Refresh Token 会一并加密保存在系统凭据存储（`tuulik.mail` 服务命名空间）中，后续静默续期自动生效。

### 方式二：通过环境变量或工作区 `.env` 注入（适合本地开发、本地打包与 CI Secrets 内置）

Tuulik 支持**纯 Rust 编译期内置（`crates/tuulik-mail/build.rs` + `option_env!`）**与**运行时环境变量**双路径，**绝不将任何 `TUULIK_OAUTH_*` 注入 `apps/web` 前端包**。

- **运行时严格 4 级 Pair-Scoped 覆盖优先级**（同层成对生效，严禁跨层混配 `clientId` 与 `clientSecret`）：
  1. **Tier 1 — 界面 BYO 覆盖**：`clientIdOverride`（及匹配的 `clientSecretOverride`；若仅填 `clientSecretOverride` 而无 `clientIdOverride`，直接返回 `failed`）。
  2. **Tier 2 — 运行时进程环境变量**：`TUULIK_OAUTH_<PROVIDER>_CLIENT_ID`（及同层 `_CLIENT_SECRET`，绝不回落内置 Secret）。
  3. **Tier 3 — 编译期内置凭据（`tuulik_mail::oauth_builtin`）**：桌面 GUI 直接双击 `.app` 启动无终端环境时自动生效。
  4. **Tier 4 — 缺失引导**：返回 `clientIdRequired`，引导用户填写 BYO 凭据或改用应用专用密码。

- **本地 `.env` 与 CI/Release 门控策略（选项 B1）**：
  - **本地开发 / 本地打包（非 CI）**：复制根目录 `.env.example` 为 `.env` 并填入测试应用凭据即可（`.env` 已被 `.gitignore` 忽略且不会打入 `tauri.conf.json` 资源）；构建进程显式环境变量优先级高于根目录 `.env`。
  - **公开 Release CI / 正式门控（`CI=true` 或 `TUULIK_OAUTH_DISABLE_DOTENV=1`）**：`build.rs` **强制跳过根目录 `.env`**，仅读取 CI Secrets。默认仅内置 **Outlook Public Client**（PKCE，无需 Secret）；**Gmail 内置受显式构建开关 `TUULIK_OAUTH_ALLOW_PUBLIC_GMAIL_BUILTIN=1` 门控**——未显式开启时，即使构建环境存在 Gmail 变量也不会编译进二进制，运行时保持引导 BYO 或应用专用密码。

| `providerId` | Client ID 环境变量 | Client Secret 环境变量（可选） |
| --- | --- | --- |
| `gmail` | `TUULIK_OAUTH_GMAIL_CLIENT_ID` | `TUULIK_OAUTH_GMAIL_CLIENT_SECRET` |
| `outlook` | `TUULIK_OAUTH_OUTLOOK_CLIENT_ID` | `TUULIK_OAUTH_OUTLOOK_CLIENT_SECRET`（建议不设） |
| `yahoo` | `TUULIK_OAUTH_YAHOO_CLIENT_ID` | `TUULIK_OAUTH_YAHOO_CLIENT_SECRET` |
| `feishu` | `TUULIK_OAUTH_FEISHU_CLIENT_ID` | `TUULIK_OAUTH_FEISHU_CLIENT_SECRET` |
| `lark` | `TUULIK_OAUTH_LARK_CLIENT_ID` | `TUULIK_OAUTH_LARK_CLIENT_SECRET` |

### 底层技术参数备忘（调试 OAuth2 时核对）
- **回调地址格式**：每次发起授权时临时绑定 `127.0.0.1:0`，生成 `http://127.0.0.1:<ephemeral_port>/oauth/callback`
- **PKCE 与防护**：强制 `S256` (`code_challenge_method=S256`) + CSRF `state` 常量时间比对
- **超时时间**：3 分钟（`DEFAULT_OAUTH_CALLBACK_TIMEOUT`），超时后返回 `cancelled`
- **各平台请求端点与 Scope（`crates/tuulik-mail/src/oauth.rs`）**：
  - **Gmail**：`auth_url=https://accounts.google.com/o/oauth2/v2/auth`，`token_url=https://oauth2.googleapis.com/token`，固定附加 `access_type=offline&prompt=consent`，scopes = `https://mail.google.com/ openid email`
  - **Outlook**：`auth_url=https://login.microsoftonline.com/common/oauth2/v2.0/authorize`，`token_url=https://login.microsoftonline.com/common/oauth2/v2.0/token`，scopes = `https://outlook.office.com/IMAP.AccessAsUser.All https://outlook.office.com/SMTP.Send offline_access openid email`
  - **Yahoo**：`auth_url=https://api.login.yahoo.com/oauth2/request_auth`，`token_url=https://api.login.yahoo.com/oauth2/get_token`，scopes = `mail-w openid email`

---

## 五、常见问题排查与未来面向所有用户发布说明

### 1. 常见错误速查表

| 错误现象 | 常见原因 | 解决方法 |
| --- | --- | --- |
| `redirect_uri_mismatch` | Google 误创建了 `Web application` 类型，或 Microsoft Entra 没选 `Mobile and desktop applications` | 重新检查应用类型：Google 必须选 **Desktop app**；Microsoft 必须在 **Mobile and desktop applications** 下登记 `http://127.0.0.1/oauth/callback` |
| `invalid_client` / Token 交换 401 | Gmail 漏填 `Client Secret`，或 Outlook 公共客户端错填了多余 Secret | Gmail 桌面应用**要填** `Client Secret`；Outlook **不要填** `Client Secret` 且打开 `Allow public client flows` |
| Google 页面显示「Access blocked / App has not completed Google verification」 | 应用处于 `Testing` 模式，但当前登录的 Gmail 未加入 Test users | 在 Google Cloud Console → Google Auth Platform → Audience → **Test users** 中添加当前要登录的邮箱 |
| Gmail OAuth 过几天提示认证失效（`AuthExpired`） | `Testing` 模式下 Google Refresh Token 固定 7 天失效 | 点击重新授权登录，或直接改用 **Google 两步验证 + 16 位应用专用密码** 持久化登录 |
| 网易 163/126 报 `NO SELECT Unsafe Login` | 误用了网页密码或旧客户端未发 IMAP ID | 确认填入的是「客户端授权码」而非登录密码（Tuulik 会自动发 RFC 2971 ID） |
| QQ 邮箱偶发连接拒绝/限流 | 同账号活跃连接超过 QQ 限制 | 关闭其它高频轮询客户端；Tuulik 已内置最多 2 并发限流 |

### 2. 未来公开发布桌面版（免用户自备 Client ID）的规划与安全边界说明（策略 B1）
- **Outlook / Microsoft 365**：RFC 8252 Public Client（PKCE，无需内置 Secret），打包时在 Release CI Secrets 中注入 `TUULIK_OAUTH_OUTLOOK_CLIENT_ID` 即可默认支持所有用户一键登录。
- **Gmail / Google Workspace**：因桌面端 OAuth `/token` 要求携带 `client_secret`（Google 明示桌面原生二进制内文字面量可被提取），且请求完整读写邮件的 `https://mail.google.com/` 属于 Google **Restricted Scope（受限权限）**（未过 Brand Verification 与年度 **CASA Tier 2** 审计前，Testing 模式限 100 名测试用户且 Refresh Token 7 天失效）：
  - **公开 Release CI 默认关闭 Gmail 内置**（受 `TUULIK_OAUTH_ALLOW_PUBLIC_GMAIL_BUILTIN=1` 显式开关门控）；未开启时即使构建环境存在 Gmail 变量也不会编译入二进制，运行时引导用户使用 **BYO 自备凭据** 或 **16 位应用专用密码**；
  - 个人本地开发 / 私有打包可通过 `.env` 全量内置调试，待完成 Google 审核与 CASA 审计后再于 Release CI 开启 `TUULIK_OAUTH_ALLOW_PUBLIC_GMAIL_BUILTIN=1`。
- **Yahoo / 飞书 / Lark**：飞书/Lark 不允许动态回环端口 `127.0.0.1:0` 且标准 OAuth Scope 面向 OpenAPI 而非 IMAP `XOAUTH2`，Yahoo 审核严苛且需固定回调；公开桌面版不内置其 OAuth 凭据，继续以 **应用专用密码 / 授权码** 为主、BYO 为辅。
