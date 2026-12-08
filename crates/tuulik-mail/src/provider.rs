//! Domestic and international email [`ProviderRegistry`].
//!
//! Encodes battle-tested server defaults and quirk flags (`NetEase` RFC 2971
//! IMAP ID, QQ concurrency limits & Modified UTF-7 folders, Sina/Sohu/139
//! `GB18030` charset fallback, Gmail `X-GM-EXT-1` extensions, Outlook `OAuth2`
//! PKCE, Yahoo, iCloud, and Fastmail JMAP readiness).

use serde::{Deserialize, Serialize};
use tuulik_core::{AuthMode, ProviderDetectionDto, ProviderRegion};

use crate::error::MailError;

/// Canonical mailbox role mapped from localized provider folder names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CanonicalFolderRole {
    Inbox,
    Sent,
    Drafts,
    Trash,
    Spam,
    Archive,
    Custom,
}

/// Optional user-specified server and auth overrides layered on top of
/// auto-detected provider settings.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerOverrides {
    pub provider_id: Option<String>,
    pub imap_host: Option<String>,
    pub imap_port: Option<u16>,
    pub smtp_host: Option<String>,
    pub smtp_port: Option<u16>,
    pub auth_mode: Option<AuthMode>,
}

/// Custom domain-to-provider rule hook allowing enterprise or self-hosted
/// mappings without modifying built-in profiles.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CustomProviderRule {
    pub domain: String,
    pub detection: ProviderDetectionDto,
}

/// Static capability profile for a known email provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderProfile {
    pub id: &'static str,
    pub display_name: &'static str,
    pub region: ProviderRegion,
    pub domains: &'static [&'static str],
    pub mx_suffixes: &'static [&'static str],
    pub imap_host: &'static str,
    pub imap_port: u16,
    pub smtp_host: &'static str,
    pub smtp_port: u16,
    pub auth_modes: &'static [AuthMode],
    /// `NetEase` family requires RFC 2971 `ID` immediately after login to avoid
    /// `NO SELECT Unsafe Login`.
    pub requires_rfc2971_id: bool,
    /// Gmail exposes `X-GM-EXT-1` (`X-GM-THRID`, `X-GM-LABELS`).
    pub use_gmail_extensions: bool,
    /// QQ/Tencent Exmail and legacy CN servers use Modified UTF-7 folder names.
    pub uses_modified_utf7_folders: bool,
    /// Fastmail/Stalwart support future JMAP transport (v2).
    pub supports_jmap: bool,
    /// Maximum concurrent IMAP connections allowed per account.
    pub max_concurrent_conns: u8,
    /// `IMAP IDLE` renewal cadence in seconds.
    pub idle_renew_secs: u64,
    /// Legacy charset fallback for broken headers/bodies (e.g. `GB18030`).
    pub fallback_charset: Option<&'static str>,
    /// Concise onboarding hint surfaced to the frontend account wizard.
    pub setup_hint: &'static str,
    /// Official provider documentation URL for app passwords / IMAP setup.
    pub auth_help_url: Option<&'static str>,
    /// Official provider documentation / console URL for `OAuth2` client setup.
    pub oauth_help_url: Option<&'static str>,
    pub folder_aliases: &'static [(&'static str, CanonicalFolderRole)],
}

impl ProviderProfile {
    /// Return the primary recommended authentication mechanism for this
    /// provider.
    pub fn recommended_auth(&self) -> AuthMode {
        self.auth_modes
            .first()
            .copied()
            .unwrap_or(AuthMode::BasicTls)
    }

    /// Convert this static profile into the Phase 2 cross-platform
    /// [`ProviderDetectionDto`].
    pub fn to_detection_dto(&self) -> ProviderDetectionDto {
        ProviderDetectionDto {
            provider_id: self.id.to_owned(),
            display_name: self.display_name.to_owned(),
            region: self.region,
            imap_host: self.imap_host.to_owned(),
            imap_port: self.imap_port,
            smtp_host: self.smtp_host.to_owned(),
            smtp_port: self.smtp_port,
            recommended_auth: self.recommended_auth(),
            supported_auth_modes: self.auth_modes.to_vec(),
            oauth_supported: self.auth_modes.contains(&AuthMode::Oauth2Pkce),
            auth_help_url: self.auth_help_url.map(str::to_owned),
            oauth_help_url: self.oauth_help_url.map(str::to_owned),
            requires_rfc2971_id: self.requires_rfc2971_id,
            max_concurrent_connections: self.max_concurrent_conns,
            setup_hint: self.setup_hint.to_owned(),
        }
    }
}

pub(crate) const DEFAULT_CN_ALIASES: &[(&str, CanonicalFolderRole)] = &[
    ("INBOX", CanonicalFolderRole::Inbox),
    ("收件箱", CanonicalFolderRole::Inbox),
    ("已发送", CanonicalFolderRole::Sent),
    ("已发送邮件", CanonicalFolderRole::Sent),
    ("Sent", CanonicalFolderRole::Sent),
    ("Sent Messages", CanonicalFolderRole::Sent),
    ("Sent Items", CanonicalFolderRole::Sent),
    ("草稿箱", CanonicalFolderRole::Drafts),
    ("草稿", CanonicalFolderRole::Drafts),
    ("Drafts", CanonicalFolderRole::Drafts),
    ("已删除", CanonicalFolderRole::Trash),
    ("垃圾箱", CanonicalFolderRole::Trash),
    ("回收站", CanonicalFolderRole::Trash),
    ("Trash", CanonicalFolderRole::Trash),
    ("Deleted Messages", CanonicalFolderRole::Trash),
    ("Deleted Items", CanonicalFolderRole::Trash),
    ("垃圾邮件", CanonicalFolderRole::Spam),
    ("垃圾信箱", CanonicalFolderRole::Spam),
    ("Junk", CanonicalFolderRole::Spam),
    ("Spam", CanonicalFolderRole::Spam),
    ("归档", CanonicalFolderRole::Archive),
    ("Archive", CanonicalFolderRole::Archive),
];

const BUILTIN_PROVIDERS: &[ProviderProfile] = &[
    ProviderProfile {
        id: "gmail",
        display_name: "Gmail / Google Workspace",
        region: ProviderRegion::Overseas,
        domains: &["gmail.com", "googlemail.com"],
        mx_suffixes: &["google.com", "googlemail.com"],
        imap_host: "imap.gmail.com",
        imap_port: 993,
        smtp_host: "smtp.gmail.com",
        smtp_port: 465,
        auth_modes: &[AuthMode::Oauth2Pkce, AuthMode::AppPassword],
        requires_rfc2971_id: false,
        use_gmail_extensions: true,
        uses_modified_utf7_folders: false,
        supports_jmap: false,
        max_concurrent_conns: 4,
        idle_renew_secs: 300,
        fallback_charset: None,
        setup_hint: "Sign in with Google OAuth2 (PKCE) or generate an App Password with 2-Step Verification enabled.",
        auth_help_url: Some("https://support.google.com/mail/answer/185833"),
        oauth_help_url: Some("https://console.cloud.google.com/auth/clients"),
        folder_aliases: &[
            ("INBOX", CanonicalFolderRole::Inbox),
            ("[Gmail]/Sent Mail", CanonicalFolderRole::Sent),
            ("[Gmail]/Drafts", CanonicalFolderRole::Drafts),
            ("[Gmail]/Trash", CanonicalFolderRole::Trash),
            ("[Gmail]/Spam", CanonicalFolderRole::Spam),
            ("[Gmail]/All Mail", CanonicalFolderRole::Archive),
        ],
    },
    ProviderProfile {
        id: "outlook",
        display_name: "Outlook / Microsoft 365",
        region: ProviderRegion::Overseas,
        domains: &[
            "outlook.com",
            "hotmail.com",
            "live.com",
            "msn.com",
            "office365.com",
        ],
        mx_suffixes: &["protection.outlook.com", "mail.eo.outlook.com"],
        imap_host: "outlook.office365.com",
        imap_port: 993,
        smtp_host: "smtp.office365.com",
        smtp_port: 587,
        auth_modes: &[AuthMode::Oauth2Pkce],
        requires_rfc2971_id: false,
        use_gmail_extensions: false,
        uses_modified_utf7_folders: false,
        supports_jmap: false,
        max_concurrent_conns: 3,
        idle_renew_secs: 300,
        fallback_charset: None,
        setup_hint: "Sign in with Microsoft OAuth2 (PKCE); modern auth is required for Outlook.com and Microsoft 365.",
        auth_help_url: Some(
            "https://support.microsoft.com/en-us/office/modern-authentication-methods-now-needed-to-continue-syncing-outlook-email-in-non-microsoft-email-apps-c5d65390-9676-4763-b41f-d7986499a90d",
        ),
        oauth_help_url: Some("https://entra.microsoft.com/"),
        folder_aliases: &[
            ("INBOX", CanonicalFolderRole::Inbox),
            ("Sent", CanonicalFolderRole::Sent),
            ("Sent Items", CanonicalFolderRole::Sent),
            ("Drafts", CanonicalFolderRole::Drafts),
            ("Deleted", CanonicalFolderRole::Trash),
            ("Deleted Items", CanonicalFolderRole::Trash),
            ("Junk", CanonicalFolderRole::Spam),
            ("Junk Email", CanonicalFolderRole::Spam),
            ("Archive", CanonicalFolderRole::Archive),
        ],
    },
    ProviderProfile {
        id: "icloud",
        display_name: "Apple iCloud Mail",
        region: ProviderRegion::Overseas,
        domains: &["icloud.com", "me.com", "mac.com"],
        mx_suffixes: &["mail.icloud.com"],
        imap_host: "imap.mail.me.com",
        imap_port: 993,
        smtp_host: "smtp.mail.me.com",
        smtp_port: 587,
        auth_modes: &[AuthMode::AppPassword],
        requires_rfc2971_id: false,
        use_gmail_extensions: false,
        uses_modified_utf7_folders: false,
        supports_jmap: false,
        max_concurrent_conns: 3,
        idle_renew_secs: 300,
        fallback_charset: None,
        setup_hint: "Create an app-specific password at appleid.apple.com under Sign-In and Security.",
        auth_help_url: Some("https://support.apple.com/en-us/102654"),
        oauth_help_url: None,
        folder_aliases: &[
            ("INBOX", CanonicalFolderRole::Inbox),
            ("Sent Messages", CanonicalFolderRole::Sent),
            ("Drafts", CanonicalFolderRole::Drafts),
            ("Deleted Messages", CanonicalFolderRole::Trash),
            ("Junk", CanonicalFolderRole::Spam),
            ("Archive", CanonicalFolderRole::Archive),
        ],
    },
    ProviderProfile {
        id: "fastmail",
        display_name: "Fastmail",
        region: ProviderRegion::Overseas,
        domains: &["fastmail.com", "fastmail.fm"],
        mx_suffixes: &["messagingengine.com"],
        imap_host: "imap.fastmail.com",
        imap_port: 993,
        smtp_host: "smtp.fastmail.com",
        smtp_port: 465,
        auth_modes: &[AuthMode::AppPassword],
        requires_rfc2971_id: false,
        use_gmail_extensions: false,
        uses_modified_utf7_folders: false,
        supports_jmap: true,
        max_concurrent_conns: 4,
        idle_renew_secs: 300,
        fallback_charset: None,
        setup_hint: "Generate a Fastmail app password with IMAP/SMTP access in Settings -> Privacy & Security.",
        auth_help_url: Some(
            "https://www.fastmail.help/hc/en-us/articles/360058752854-App-passwords",
        ),
        oauth_help_url: None,
        folder_aliases: &[
            ("INBOX", CanonicalFolderRole::Inbox),
            ("Sent", CanonicalFolderRole::Sent),
            ("Drafts", CanonicalFolderRole::Drafts),
            ("Trash", CanonicalFolderRole::Trash),
            ("Spam", CanonicalFolderRole::Spam),
            ("Archive", CanonicalFolderRole::Archive),
        ],
    },
    ProviderProfile {
        id: "yahoo",
        display_name: "Yahoo Mail",
        region: ProviderRegion::Overseas,
        domains: &["yahoo.com", "ymail.com", "rocketmail.com"],
        mx_suffixes: &["yahoodns.net"],
        imap_host: "imap.mail.yahoo.com",
        imap_port: 993,
        smtp_host: "smtp.mail.yahoo.com",
        smtp_port: 465,
        auth_modes: &[AuthMode::AppPassword, AuthMode::Oauth2Pkce],
        requires_rfc2971_id: false,
        use_gmail_extensions: false,
        uses_modified_utf7_folders: false,
        supports_jmap: false,
        max_concurrent_conns: 3,
        idle_renew_secs: 300,
        fallback_charset: None,
        setup_hint: "Generate a Yahoo third-party app password in Account Security settings.",
        auth_help_url: Some(
            "https://help.yahoo.com/kb/generate-manage-third-party-passwords-sln15241.html",
        ),
        oauth_help_url: Some("https://developer.yahoo.com/"),
        folder_aliases: &[
            ("INBOX", CanonicalFolderRole::Inbox),
            ("Sent", CanonicalFolderRole::Sent),
            ("Draft", CanonicalFolderRole::Drafts),
            ("Drafts", CanonicalFolderRole::Drafts),
            ("Trash", CanonicalFolderRole::Trash),
            ("Bulk", CanonicalFolderRole::Spam),
            ("Bulk Mail", CanonicalFolderRole::Spam),
            ("Archive", CanonicalFolderRole::Archive),
        ],
    },
    ProviderProfile {
        id: "netease_163",
        display_name: "NetEase 163 Mail",
        region: ProviderRegion::China,
        domains: &["163.com", "vip.163.com", "188.com"],
        mx_suffixes: &[
            "163mx01.mxmail.netease.com",
            "163mx02.mxmail.netease.com",
            "mxmail.netease.com",
        ],
        imap_host: "imap.163.com",
        imap_port: 993,
        smtp_host: "smtp.163.com",
        smtp_port: 465,
        auth_modes: &[AuthMode::AppPassword],
        requires_rfc2971_id: true,
        use_gmail_extensions: false,
        uses_modified_utf7_folders: true,
        supports_jmap: false,
        max_concurrent_conns: 3,
        idle_renew_secs: 360,
        fallback_charset: Some("GB18030"),
        setup_hint: "Enable IMAP/SMTP in NetEase Webmail settings and use the client authorization code; Tuulik sends RFC 2971 ID automatically.",
        auth_help_url: Some(
            "https://help.mail.163.com/faqDetail.do?code=d7a5dc8471cd0c0e8b4b8f4f8e49998b374173cfe9171305fa1ce630d7f67ac2cda80145a1742516",
        ),
        oauth_help_url: None,
        folder_aliases: DEFAULT_CN_ALIASES,
    },
    ProviderProfile {
        id: "netease_126",
        display_name: "NetEase 126 Mail",
        region: ProviderRegion::China,
        domains: &["126.com"],
        mx_suffixes: &["126mx01.mxmail.netease.com"],
        imap_host: "imap.126.com",
        imap_port: 993,
        smtp_host: "smtp.126.com",
        smtp_port: 465,
        auth_modes: &[AuthMode::AppPassword],
        requires_rfc2971_id: true,
        use_gmail_extensions: false,
        uses_modified_utf7_folders: true,
        supports_jmap: false,
        max_concurrent_conns: 3,
        idle_renew_secs: 360,
        fallback_charset: Some("GB18030"),
        setup_hint: "Enable IMAP/SMTP in 126 Webmail settings and enter the authorization code; RFC 2971 ID is sent automatically.",
        auth_help_url: Some(
            "https://help.mail.163.com/faqDetail.do?code=d7a5dc8471cd0c0e8b4b8f4f8e49998b374173cfe9171305fa1ce630d7f67ac2cda80145a1742516",
        ),
        oauth_help_url: None,
        folder_aliases: DEFAULT_CN_ALIASES,
    },
    ProviderProfile {
        id: "netease_yeah",
        display_name: "NetEase Yeah Mail",
        region: ProviderRegion::China,
        domains: &["yeah.net"],
        mx_suffixes: &["yeahmx01.mxmail.netease.com"],
        imap_host: "imap.yeah.net",
        imap_port: 993,
        smtp_host: "smtp.yeah.net",
        smtp_port: 465,
        auth_modes: &[AuthMode::AppPassword],
        requires_rfc2971_id: true,
        use_gmail_extensions: false,
        uses_modified_utf7_folders: true,
        supports_jmap: false,
        max_concurrent_conns: 3,
        idle_renew_secs: 360,
        fallback_charset: Some("GB18030"),
        setup_hint: "Enable IMAP/SMTP in Yeah.net settings and enter the authorization code; RFC 2971 ID is sent automatically.",
        auth_help_url: Some(
            "https://help.mail.163.com/faqDetail.do?code=d7a5dc8471cd0c0e8b4b8f4f8e49998b374173cfe9171305fa1ce630d7f67ac2cda80145a1742516",
        ),
        oauth_help_url: None,
        folder_aliases: DEFAULT_CN_ALIASES,
    },
    ProviderProfile {
        id: "netease_qiye",
        display_name: "NetEase Enterprise Mail",
        region: ProviderRegion::China,
        domains: &["qiye.163.com", "ym.163.com"],
        mx_suffixes: &["qiye.163.com", "hzmx01.mxmail.netease.com"],
        imap_host: "imaphz.qiye.163.com",
        imap_port: 993,
        smtp_host: "smtphz.qiye.163.com",
        smtp_port: 465,
        auth_modes: &[AuthMode::AppPassword, AuthMode::BasicTls],
        requires_rfc2971_id: true,
        use_gmail_extensions: false,
        uses_modified_utf7_folders: true,
        supports_jmap: false,
        max_concurrent_conns: 3,
        idle_renew_secs: 360,
        fallback_charset: Some("GB18030"),
        setup_hint: "Use your NetEase Enterprise client dedicated password; RFC 2971 ID is sent automatically.",
        auth_help_url: Some("https://qiye.163.com/help/client-profile.html"),
        oauth_help_url: None,
        folder_aliases: DEFAULT_CN_ALIASES,
    },
    ProviderProfile {
        id: "qq",
        display_name: "QQ Mail",
        region: ProviderRegion::China,
        domains: &["qq.com", "foxmail.com"],
        mx_suffixes: &["mx1.qq.com", "mx2.qq.com", "mx3.qq.com"],
        imap_host: "imap.qq.com",
        imap_port: 993,
        smtp_host: "smtp.qq.com",
        smtp_port: 465,
        auth_modes: &[AuthMode::AppPassword],
        requires_rfc2971_id: false,
        use_gmail_extensions: false,
        uses_modified_utf7_folders: true,
        supports_jmap: false,
        max_concurrent_conns: 2,
        idle_renew_secs: 300,
        fallback_charset: Some("GB18030"),
        setup_hint: "Enable IMAP/SMTP in QQ Mail Settings -> Account and use the 16-char authorization code (max 2 concurrent connections enforced).",
        auth_help_url: Some(
            "https://wx.mail.qq.com/list/readtemplate?name=app_intro.html#/agreement/authorizationCode",
        ),
        oauth_help_url: None,
        folder_aliases: DEFAULT_CN_ALIASES,
    },
    ProviderProfile {
        id: "tencent_exmail",
        display_name: "Tencent Exmail",
        region: ProviderRegion::China,
        domains: &["exmail.qq.com"],
        mx_suffixes: &["mxbiz1.qq.com", "mxbiz2.qq.com"],
        imap_host: "imap.exmail.qq.com",
        imap_port: 993,
        smtp_host: "smtp.exmail.qq.com",
        smtp_port: 465,
        auth_modes: &[AuthMode::AppPassword, AuthMode::BasicTls],
        requires_rfc2971_id: false,
        use_gmail_extensions: false,
        uses_modified_utf7_folders: true,
        supports_jmap: false,
        max_concurrent_conns: 2,
        idle_renew_secs: 300,
        fallback_charset: Some("GB18030"),
        setup_hint: "Use your Tencent Exmail client dedicated password (max 2 concurrent connections enforced).",
        auth_help_url: Some("https://open.work.weixin.qq.com/help2/pc/19886"),
        oauth_help_url: None,
        folder_aliases: DEFAULT_CN_ALIASES,
    },
    ProviderProfile {
        id: "aliyun_personal",
        display_name: "Aliyun Personal Mail",
        region: ProviderRegion::China,
        domains: &["aliyun.com"],
        mx_suffixes: &["mx2.mail.aliyun.com"],
        imap_host: "imap.aliyun.com",
        imap_port: 993,
        smtp_host: "smtp.aliyun.com",
        smtp_port: 465,
        auth_modes: &[AuthMode::AppPassword, AuthMode::BasicTls],
        requires_rfc2971_id: false,
        use_gmail_extensions: false,
        uses_modified_utf7_folders: true,
        supports_jmap: false,
        max_concurrent_conns: 3,
        idle_renew_secs: 360,
        fallback_charset: Some("GB18030"),
        setup_hint: "Enable IMAP/SMTP in Aliyun Mail settings and use your TLS 993/465 password or dedicated client password.",
        auth_help_url: Some(
            "https://help.aliyun.com/zh/mail/use-cases/enable-imap-and-smtp-service",
        ),
        oauth_help_url: None,
        folder_aliases: DEFAULT_CN_ALIASES,
    },
    ProviderProfile {
        id: "alimail_qiye",
        display_name: "Alibaba Enterprise / DingTalk Mail",
        region: ProviderRegion::China,
        domains: &["alibaba-inc.com", "dingtalk.com", "qiye.aliyun.com"],
        mx_suffixes: &[
            "mxn.mxhichina.com",
            "mxw.mxhichina.com",
            "dingtalk.com",
        ],
        imap_host: "imap.qiye.aliyun.com",
        imap_port: 993,
        smtp_host: "smtp.qiye.aliyun.com",
        smtp_port: 465,
        auth_modes: &[AuthMode::AppPassword, AuthMode::BasicTls],
        requires_rfc2971_id: false,
        use_gmail_extensions: false,
        uses_modified_utf7_folders: true,
        supports_jmap: false,
        max_concurrent_conns: 3,
        idle_renew_secs: 360,
        fallback_charset: Some("GB18030"),
        setup_hint: "Enable third-party client password in Alibaba Enterprise / DingTalk Mail security settings.",
        auth_help_url: Some(
            "https://help.aliyun.com/zh/mail/user-guide/third-party-client-security-password",
        ),
        oauth_help_url: None,
        folder_aliases: DEFAULT_CN_ALIASES,
    },
    ProviderProfile {
        id: "feishu",
        display_name: "Feishu Mail",
        region: ProviderRegion::China,
        domains: &["feishu.cn"],
        mx_suffixes: &["mx1.feishu.cn", "mx2.feishu.cn"],
        imap_host: "imap.feishu.cn",
        imap_port: 993,
        smtp_host: "smtp.feishu.cn",
        smtp_port: 465,
        auth_modes: &[AuthMode::AppPassword, AuthMode::Oauth2Pkce],
        requires_rfc2971_id: false,
        use_gmail_extensions: false,
        uses_modified_utf7_folders: false,
        supports_jmap: false,
        max_concurrent_conns: 3,
        idle_renew_secs: 360,
        fallback_charset: None,
        setup_hint: "Generate a Feishu Mail third-party client password in Mail Settings -> Third-party Clients (TLS 993/465).",
        auth_help_url: Some(
            "https://www.feishu.cn/hc/zh-CN/articles/360049067857",
        ),
        oauth_help_url: Some("https://open.feishu.cn/"),
        folder_aliases: DEFAULT_CN_ALIASES,
    },
    ProviderProfile {
        id: "lark",
        display_name: "Lark Mail",
        region: ProviderRegion::Overseas,
        domains: &["larksuite.com"],
        mx_suffixes: &[
            "mx1.larksuite.com",
            "mx2.larksuite.com",
            "larksuite.com",
        ],
        imap_host: "imap.larksuite.com",
        imap_port: 993,
        smtp_host: "smtp.larksuite.com",
        smtp_port: 465,
        auth_modes: &[AuthMode::AppPassword, AuthMode::Oauth2Pkce],
        requires_rfc2971_id: false,
        use_gmail_extensions: false,
        uses_modified_utf7_folders: false,
        supports_jmap: false,
        max_concurrent_conns: 3,
        idle_renew_secs: 300,
        fallback_charset: None,
        setup_hint: "Generate a Lark Mail third-party client password in Mail Settings -> Third-party Clients (TLS 993/465).",
        auth_help_url: Some(
            "https://www.larksuite.com/hc/en-US/articles/360049067857",
        ),
        oauth_help_url: Some("https://open.larksuite.com/"),
        folder_aliases: DEFAULT_CN_ALIASES,
    },
    ProviderProfile {
        id: "sina",
        display_name: "Sina Mail",
        region: ProviderRegion::China,
        domains: &["sina.com", "sina.cn", "vip.sina.com"],
        mx_suffixes: &["freemx1.sinamail.sina.com.cn"],
        imap_host: "imap.sina.com",
        imap_port: 993,
        smtp_host: "smtp.sina.com",
        smtp_port: 465,
        auth_modes: &[AuthMode::AppPassword],
        requires_rfc2971_id: false,
        use_gmail_extensions: false,
        uses_modified_utf7_folders: true,
        supports_jmap: false,
        max_concurrent_conns: 2,
        idle_renew_secs: 360,
        fallback_charset: Some("GB18030"),
        setup_hint: "Enable IMAP/SMTP and generate an authorization code in Sina Mail Settings -> Client POP/IMAP/SMTP.",
        auth_help_url: Some(
            "https://help.sina.com.cn/comquestiondetail/view/160/",
        ),
        oauth_help_url: None,
        folder_aliases: DEFAULT_CN_ALIASES,
    },
    ProviderProfile {
        id: "sohu",
        display_name: "Sohu Mail",
        region: ProviderRegion::China,
        domains: &["sohu.com", "vip.sohu.com"],
        mx_suffixes: &["sohumx.h.a.sohu.com", "sohu.com"],
        imap_host: "imap.sohu.com",
        imap_port: 993,
        smtp_host: "smtp.sohu.com",
        smtp_port: 465,
        auth_modes: &[AuthMode::AppPassword],
        requires_rfc2971_id: false,
        use_gmail_extensions: false,
        uses_modified_utf7_folders: true,
        supports_jmap: false,
        max_concurrent_conns: 2,
        idle_renew_secs: 360,
        fallback_charset: Some("GB18030"),
        setup_hint: "Enable IMAP/SMTP in Sohu Mail settings and use your independent client password.",
        auth_help_url: Some("https://mail.sohu.com/fe/#/help"),
        oauth_help_url: None,
        folder_aliases: DEFAULT_CN_ALIASES,
    },
    ProviderProfile {
        id: "mail_139",
        display_name: "China Mobile 139 Mail",
        region: ProviderRegion::China,
        domains: &["139.com"],
        mx_suffixes: &["mx1.mail.139.com", "mx2.mail.139.com"],
        imap_host: "imap.139.com",
        imap_port: 993,
        smtp_host: "smtp.139.com",
        smtp_port: 465,
        auth_modes: &[AuthMode::AppPassword],
        requires_rfc2971_id: false,
        use_gmail_extensions: false,
        uses_modified_utf7_folders: true,
        supports_jmap: false,
        max_concurrent_conns: 2,
        idle_renew_secs: 360,
        fallback_charset: Some("GB18030"),
        setup_hint: "Enable IMAP/SMTP in 139 Mail settings and enter the client authorization code.",
        auth_help_url: Some(
            "https://help.mail.10086.cn/statichtml/0/Content/1013.html",
        ),
        oauth_help_url: None,
        folder_aliases: DEFAULT_CN_ALIASES,
    },
];

/// Registry of built-in domestic and international mail providers.
#[derive(Clone, Copy, Debug, Default)]
pub struct ProviderRegistry;

impl ProviderRegistry {
    /// Return all built-in provider profiles.
    pub const fn all() -> &'static [ProviderProfile] {
        BUILTIN_PROVIDERS
    }

    /// Look up a provider profile by its canonical ID (e.g. `"netease_163"`).
    pub fn by_id(id: &str) -> Option<&'static ProviderProfile> {
        let needle = id.trim().to_ascii_lowercase();
        BUILTIN_PROVIDERS.iter().find(|p| p.id == needle)
    }

    /// Detect a provider profile from a domain name (case-insensitive).
    pub fn detect_by_domain(domain: &str) -> Option<&'static ProviderProfile> {
        let normalized =
            domain.trim().trim_end_matches('.').to_ascii_lowercase();
        if normalized.is_empty() {
            return None;
        }
        BUILTIN_PROVIDERS
            .iter()
            .find(|profile| profile.domains.iter().any(|d| *d == normalized))
    }

    /// Detect a provider profile from an email address (`local@domain`).
    pub fn detect_by_email(
        email: &str,
    ) -> Result<Option<&'static ProviderProfile>, MailError> {
        let domain = extract_email_domain(email)?;
        Ok(Self::detect_by_domain(&domain))
    }

    /// Detect an enterprise provider by MX host suffix (for custom corporate
    /// domains hosted on Google Workspace, M365, Tencent Exmail, `NetEase`
    /// Qiye, Alimail, or Feishu).
    pub fn detect_by_mx_host(
        mx_host: &str,
    ) -> Option<&'static ProviderProfile> {
        let normalized =
            mx_host.trim().trim_end_matches('.').to_ascii_lowercase();
        if normalized.is_empty() {
            return None;
        }
        BUILTIN_PROVIDERS.iter().find(|profile| {
            profile.mx_suffixes.iter().any(|suffix| {
                normalized == *suffix
                    || normalized.ends_with(&format!(".{suffix}"))
            })
        })
    }

    /// Detect provider settings for `email` directly as a
    /// [`ProviderDetectionDto`] (falling back to a custom server profile when
    /// no built-in provider matches).
    pub fn detect_provider_dto(
        email: &str,
    ) -> Result<ProviderDetectionDto, MailError> {
        Self::detect_provider_dto_with_hooks(email, &[], &[], None)
    }

    /// Detect provider settings with optional MX records, custom domain rules,
    /// and explicit user server/auth overrides.
    pub fn detect_provider_dto_with_hooks(
        email: &str,
        mx_hosts: &[String],
        custom_rules: &[CustomProviderRule],
        overrides: Option<&ServerOverrides>,
    ) -> Result<ProviderDetectionDto, MailError> {
        let domain = extract_email_domain(email)?;

        let mut dto = if let Some(override_id) = overrides
            .and_then(|o| o.provider_id.as_deref())
            .and_then(Self::by_id)
        {
            override_id.to_detection_dto()
        } else if let Some(rule) = custom_rules
            .iter()
            .find(|r| r.domain.trim().eq_ignore_ascii_case(&domain))
        {
            rule.detection.clone()
        } else if let Some(profile) = Self::detect_by_domain(&domain) {
            profile.to_detection_dto()
        } else if let Some(profile) = mx_hosts
            .iter()
            .find_map(|host| Self::detect_by_mx_host(host))
        {
            profile.to_detection_dto()
        } else {
            custom_provider_dto(&domain)
        };

        if let Some(ov) = overrides {
            if let Some(host) = &ov.imap_host
                && !host.trim().is_empty()
            {
                dto.imap_host.clear();
                dto.imap_host.push_str(host.trim());
            }
            if let Some(port) = ov.imap_port
                && port > 0
            {
                dto.imap_port = port;
            }
            if let Some(host) = &ov.smtp_host
                && !host.trim().is_empty()
            {
                dto.smtp_host.clear();
                dto.smtp_host.push_str(host.trim());
            }
            if let Some(port) = ov.smtp_port
                && port > 0
            {
                dto.smtp_port = port;
            }
            if let Some(auth) = ov.auth_mode {
                dto.recommended_auth = auth;
            }
        }

        Ok(dto)
    }

    /// Resolve a provider folder name into a canonical folder role.
    pub fn map_folder_role(
        profile: &ProviderProfile,
        folder_name: &str,
    ) -> CanonicalFolderRole {
        let trimmed = folder_name.trim();
        if let Some((_, role)) = profile
            .folder_aliases
            .iter()
            .find(|(alias, _)| alias.eq_ignore_ascii_case(trimmed))
        {
            return *role;
        }
        map_generic_folder_role(trimmed)
    }
}

/// Normalize any decoded folder name (Chinese or English) into a canonical
/// mailbox role.
pub fn map_generic_folder_role(folder_name: &str) -> CanonicalFolderRole {
    let trimmed = folder_name.trim();
    let leaf = trimmed.rsplit(['/', '.']).next().map_or(trimmed, str::trim);

    for candidate in [trimmed, leaf] {
        let lower = candidate.to_ascii_lowercase();
        match lower.as_str() {
            "inbox" | "收件箱" => return CanonicalFolderRole::Inbox,
            "sent" | "sent mail" | "sent messages" | "sent items"
            | "已发送" | "已发送邮件" | "发件箱" => {
                return CanonicalFolderRole::Sent;
            }
            "draft" | "drafts" | "草稿" | "草稿箱" => {
                return CanonicalFolderRole::Drafts;
            }
            "trash" | "deleted" | "deleted messages" | "deleted items"
            | "bin" | "已删除" | "已删除邮件" | "垃圾箱" | "废纸篓"
            | "回收站" => {
                return CanonicalFolderRole::Trash;
            }
            "junk" | "junk email" | "spam" | "bulk" | "bulk mail"
            | "垃圾邮件" | "垃圾信箱" => {
                return CanonicalFolderRole::Spam;
            }
            "archive" | "all mail" | "归档" | "所有邮件" => {
                return CanonicalFolderRole::Archive;
            }
            _ => {}
        }
    }
    CanonicalFolderRole::Custom
}

/// Extract and validate the normalized lowercase domain from `email`.
pub fn extract_email_domain(email: &str) -> Result<String, MailError> {
    let trimmed = email.trim();
    let Some((local, domain)) = trimmed.split_once('@') else {
        return Err(MailError::InvalidEmail(trimmed.to_owned()));
    };
    let domain = domain.trim_end_matches('.');
    if local.is_empty()
        || domain.is_empty()
        || domain.contains('@')
        || !domain.contains('.')
        || trimmed.chars().any(char::is_whitespace)
        || trimmed.chars().any(char::is_control)
    {
        return Err(MailError::InvalidEmail(trimmed.to_owned()));
    }
    Ok(domain.to_ascii_lowercase())
}

fn custom_provider_dto(domain: &str) -> ProviderDetectionDto {
    ProviderDetectionDto {
        provider_id: "custom".to_owned(),
        display_name: format!("Custom Mail ({domain})"),
        region: ProviderRegion::Custom,
        imap_host: format!("imap.{domain}"),
        imap_port: 993,
        smtp_host: format!("smtp.{domain}"),
        smtp_port: 465,
        recommended_auth: AuthMode::BasicTls,
        supported_auth_modes: vec![AuthMode::AppPassword, AuthMode::BasicTls],
        oauth_supported: false,
        auth_help_url: None,
        oauth_help_url: None,
        requires_rfc2971_id: false,
        max_concurrent_connections: 2,
        setup_hint: "Enter your IMAP/SMTP host, port, and password (TLS 993/465 recommended).".to_owned(),
    }
}

/// Format an RFC 2971 IMAP `ID` command string compliant with `NetEase`
/// servers.
///
/// Rejects `"`, `\`, `\r`, `\n`, and control characters in `version` to
/// prevent IMAP command injection.
pub fn build_rfc2971_id_command(version: &str) -> Result<String, MailError> {
    let trimmed = version.trim();
    if trimmed.is_empty()
        || trimmed
            .bytes()
            .any(|b| b == b'"' || b == b'\\' || b < 0x20 || b == 0x7f)
    {
        return Err(MailError::Transport(
            "RFC 2971 version contains forbidden IMAP characters".to_owned(),
        ));
    }
    Ok(format!(
        "ID (\"name\" \"Tuulik\" \"version\" \"{trimmed}\" \"vendor\" \"Tuulik\" \"contact\" \"https://github.com/JsonLee12138/Tuulik\")"
    ))
}
