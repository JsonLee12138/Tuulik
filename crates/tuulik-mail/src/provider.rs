//! Domestic and international email [`ProviderRegistry`].
//!
//! Encodes battle-tested server defaults and quirk flags (`NetEase` RFC 2971
//! IMAP ID, QQ concurrency limits & Modified UTF-7 folders, Sina/139 GB18030
//! charset fallback, Gmail extensions, Outlook `OAuth2` PKCE, and Fastmail JMAP
//! readiness).

use serde::{Deserialize, Serialize};
use tuulik_core::AuthMode;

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

/// Static capability profile for a known email provider.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderProfile {
    pub id: &'static str,
    pub display_name: &'static str,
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
    /// QQ/Tencent Exmail require Modified UTF-7 handling for localized folders.
    pub uses_modified_utf7_folders: bool,
    /// Fastmail/Stalwart support future JMAP transport (v2).
    pub supports_jmap: bool,
    /// Maximum concurrent IMAP connections allowed per account.
    pub max_concurrent_conns: u8,
    /// `IMAP IDLE` renewal cadence in seconds.
    pub idle_renew_secs: u64,
    /// Legacy charset fallback for broken headers/bodies (e.g. `GB18030`).
    pub fallback_charset: Option<&'static str>,
    pub folder_aliases: &'static [(&'static str, CanonicalFolderRole)],
}

const DEFAULT_CN_ALIASES: &[(&str, CanonicalFolderRole)] = &[
    ("INBOX", CanonicalFolderRole::Inbox),
    ("已发送", CanonicalFolderRole::Sent),
    ("Sent Messages", CanonicalFolderRole::Sent),
    ("草稿箱", CanonicalFolderRole::Drafts),
    ("Drafts", CanonicalFolderRole::Drafts),
    ("已删除", CanonicalFolderRole::Trash),
    ("Deleted Messages", CanonicalFolderRole::Trash),
    ("垃圾邮件", CanonicalFolderRole::Spam),
    ("Junk", CanonicalFolderRole::Spam),
];

const BUILTIN_PROVIDERS: &[ProviderProfile] = &[
    ProviderProfile {
        id: "gmail",
        display_name: "Gmail / Google Workspace",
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
        idle_renew_secs: 1200,
        fallback_charset: None,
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
        idle_renew_secs: 1200,
        fallback_charset: None,
        folder_aliases: &[
            ("INBOX", CanonicalFolderRole::Inbox),
            ("Sent", CanonicalFolderRole::Sent),
            ("Drafts", CanonicalFolderRole::Drafts),
            ("Deleted", CanonicalFolderRole::Trash),
            ("Junk", CanonicalFolderRole::Spam),
            ("Archive", CanonicalFolderRole::Archive),
        ],
    },
    ProviderProfile {
        id: "icloud",
        display_name: "Apple iCloud Mail",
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
        idle_renew_secs: 900,
        fallback_charset: None,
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
        idle_renew_secs: 1200,
        fallback_charset: None,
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
        id: "netease_163",
        display_name: "NetEase 163 Mail",
        domains: &["163.com"],
        mx_suffixes: &[
            "163mx01.mxmail.netease.com",
            "163mx02.mxmail.netease.com",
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
        folder_aliases: DEFAULT_CN_ALIASES,
    },
    ProviderProfile {
        id: "netease_126",
        display_name: "NetEase 126 Mail",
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
        folder_aliases: DEFAULT_CN_ALIASES,
    },
    ProviderProfile {
        id: "netease_yeah",
        display_name: "NetEase Yeah Mail",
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
        folder_aliases: DEFAULT_CN_ALIASES,
    },
    ProviderProfile {
        id: "netease_qiye",
        display_name: "NetEase Enterprise Mail",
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
        folder_aliases: DEFAULT_CN_ALIASES,
    },
    ProviderProfile {
        id: "qq",
        display_name: "QQ Mail",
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
        folder_aliases: DEFAULT_CN_ALIASES,
    },
    ProviderProfile {
        id: "tencent_exmail",
        display_name: "Tencent Exmail",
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
        folder_aliases: DEFAULT_CN_ALIASES,
    },
    ProviderProfile {
        id: "aliyun_personal",
        display_name: "Aliyun Personal Mail",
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
        folder_aliases: DEFAULT_CN_ALIASES,
    },
    ProviderProfile {
        id: "alimail_qiye",
        display_name: "Alibaba Enterprise / DingTalk Mail",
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
        folder_aliases: DEFAULT_CN_ALIASES,
    },
    ProviderProfile {
        id: "feishu",
        display_name: "Feishu Mail",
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
        folder_aliases: DEFAULT_CN_ALIASES,
    },
    ProviderProfile {
        id: "lark",
        display_name: "Lark Mail",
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
        idle_renew_secs: 360,
        fallback_charset: None,
        folder_aliases: DEFAULT_CN_ALIASES,
    },
    ProviderProfile {
        id: "sina",
        display_name: "Sina Mail",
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
        folder_aliases: DEFAULT_CN_ALIASES,
    },
    ProviderProfile {
        id: "mail_139",
        display_name: "China Mobile 139 Mail",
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
        let trimmed = email.trim();
        let Some((local, domain)) = trimmed.split_once('@') else {
            return Err(MailError::InvalidEmail(trimmed.to_owned()));
        };
        if local.is_empty() || domain.is_empty() || domain.contains('@') {
            return Err(MailError::InvalidEmail(trimmed.to_owned()));
        }
        Ok(Self::detect_by_domain(domain))
    }

    /// Detect an enterprise provider by MX host suffix (for custom corporate
    /// domains hosted on Google Workspace, M365, Tencent Exmail, `NetEase` Qiye,
    /// Alimail, or Feishu).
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

    /// Resolve a provider folder name into a canonical folder role.
    pub fn map_folder_role(
        profile: &ProviderProfile,
        folder_name: &str,
    ) -> CanonicalFolderRole {
        profile
            .folder_aliases
            .iter()
            .find(|(alias, _)| alias.eq_ignore_ascii_case(folder_name))
            .map_or(CanonicalFolderRole::Custom, |(_, role)| *role)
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
