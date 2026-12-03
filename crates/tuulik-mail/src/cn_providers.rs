//! Compatibility policy matrix for mainstream China email providers
//! (`NetEase`, QQ/Foxmail/Tencent Exmail, Alibaba/DingTalk, Feishu vs Lark,
//! Sina, Sohu, and China Mobile 139).

use tokio::io::{AsyncRead, AsyncWrite};

use crate::error::MailError;
use crate::imap_sync::{
    AccountConcurrencyLimiter, ImapCredentials, sync_imap_stream,
};
use crate::mime_decode::parse_cn_tolerant_message;
use crate::mutf7::{decode_mutf7_lossy, normalize_cn_folder_role};
use crate::provider::{CanonicalFolderRole, ProviderProfile, ProviderRegistry};
use crate::transport::{SyncBatch, SyncCheckpoint};

/// Protocol quirk family for domestic China and cross-border Chinese providers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CnProviderFamily {
    /// `163.com` / `126.com` / `yeah.net` / `vip.163.com` / `188.com` /
    /// `NetEase` Enterprise: requires RFC 2971 IMAP `ID` immediately after
    /// login.
    NetEase,
    /// `qq.com` / `foxmail.com` / `exmail.qq.com`: enforces `<= 2` concurrent
    /// IMAP connections per account + Modified UTF-7 folder normalization.
    TencentQq,
    /// `aliyun.com` / `qiye.aliyun.com` / `dingtalk.com`: TLS 993/465 with
    /// dedicated client passwords and Chinese folder normalization.
    AlibabaDingTalk,
    /// Domestic `feishu.cn` (`imap.feishu.cn`:993 / `smtp.feishu.cn`:465).
    FeishuDomestic,
    /// Overseas `larksuite.com` (`imap.larksuite.com`:993 /
    /// `smtp.larksuite.com`:465).
    LarkOverseas,
    /// `sina.com` / `sina.cn` / `sohu.com` / `139.com`: legacy `GB18030` /
    /// `GBK` / `Big5` / `HZ-GB-2312` and RFC 2231 recovery.
    LegacyCn,
}

/// Concrete protocol compatibility policy resolved for a provider profile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CnProviderPolicy {
    pub profile: &'static ProviderProfile,
    pub family: CnProviderFamily,
    pub requires_rfc2971_id: bool,
    pub max_concurrent_connections: u8,
    pub uses_modified_utf7: bool,
    pub fallback_charset: Option<&'static str>,
    pub idle_renew_secs: u64,
}

impl CnProviderPolicy {
    /// Normalize a raw IMAP folder name (handling Modified UTF-7) using this
    /// provider's alias matrix.
    pub fn normalize_folder(
        &self,
        raw_folder: &str,
    ) -> (String, CanonicalFolderRole) {
        let display = if self.uses_modified_utf7 {
            decode_mutf7_lossy(raw_folder)
        } else {
            raw_folder.to_owned()
        };
        let role = normalize_cn_folder_role(&display);
        (display, role)
    }
}

/// Resolve the [`CnProviderPolicy`] for a static [`ProviderProfile`], if it
/// belongs to a domestic/cross-border China provider family.
pub fn resolve_cn_policy(
    profile: &'static ProviderProfile,
) -> Option<CnProviderPolicy> {
    let family = match profile.id {
        "netease_163" | "netease_126" | "netease_yeah" | "netease_qiye" => {
            CnProviderFamily::NetEase
        }
        "qq" | "tencent_exmail" => CnProviderFamily::TencentQq,
        "aliyun_personal" | "alimail_qiye" => CnProviderFamily::AlibabaDingTalk,
        "feishu" => CnProviderFamily::FeishuDomestic,
        "lark" => CnProviderFamily::LarkOverseas,
        "sina" | "sohu" | "mail_139" => CnProviderFamily::LegacyCn,
        _ => return None,
    };

    Some(CnProviderPolicy {
        profile,
        family,
        requires_rfc2971_id: profile.requires_rfc2971_id,
        max_concurrent_connections: profile.max_concurrent_conns,
        uses_modified_utf7: profile.uses_modified_utf7_folders,
        fallback_charset: profile.fallback_charset,
        idle_renew_secs: profile.idle_renew_secs,
    })
}

/// Resolve a [`CnProviderPolicy`] directly from an email address.
pub fn resolve_cn_policy_by_email(
    email: &str,
) -> Result<Option<CnProviderPolicy>, MailError> {
    let Some(profile) = ProviderRegistry::detect_by_email(email)? else {
        return Ok(None);
    };
    Ok(resolve_cn_policy(profile))
}

/// Execute an IMAP sync pass using the resolved China compatibility policy.
///
/// Applies per-account concurrency limiting (`<= 2` for QQ), automatic RFC
/// 2971 `ID` (`NetEase`), and legacy charset / bare-header / RFC 2231 tolerant
/// MIME parsing.
pub async fn sync_cn_imap_stream<S: AsyncRead + AsyncWrite + Unpin + Send>(
    stream: S,
    account_id: &str,
    policy: &CnProviderPolicy,
    creds: &ImapCredentials,
    checkpoint: &SyncCheckpoint,
    limiter: &AccountConcurrencyLimiter,
) -> Result<SyncBatch, MailError> {
    sync_imap_stream(
        stream,
        account_id,
        policy.profile,
        creds,
        checkpoint,
        limiter,
        Some(parse_cn_tolerant_message),
    )
    .await
}
