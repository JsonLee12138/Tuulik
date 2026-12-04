//! Compile-time built-in `OAuth2` credentials (`option_env!`) and atomic
//! pair-scoped 4-tier credential resolution (ADR-001).

use std::fmt;

use tuulik_core::AuthMode;
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::provider::ProviderRegistry;

/// Built-in `(client_id, client_secret)` credential pair baked at compile time
/// via `crates/tuulik-mail/build.rs`.
#[derive(Clone, PartialEq, Eq, Zeroize, ZeroizeOnDrop)]
pub struct BuiltinOAuthClientCredentials {
    #[zeroize(skip)]
    pub client_id: String,
    pub client_secret: Option<String>,
}

impl fmt::Debug for BuiltinOAuthClientCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BuiltinOAuthClientCredentials")
            .field("client_id", &self.client_id)
            .field(
                "client_secret",
                &self.client_secret.as_ref().map(|_| "[REDACTED]"),
            )
            .finish()
    }
}

/// Resolution tier that supplied an effective `OAuth2` client credential pair.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OAuthCredentialSource {
    ByoOverride,
    RuntimeEnv,
    Builtin,
}

/// Atomically resolved `(client_id, client_secret)` pair from a single tier
/// (never mixed across BYO / Runtime Env / Built-in tiers).
#[derive(Clone, PartialEq, Eq, Zeroize, ZeroizeOnDrop)]
pub struct ResolvedOAuthClientCredentials {
    #[zeroize(skip)]
    pub client_id: String,
    pub client_secret: Option<String>,
    #[zeroize(skip)]
    pub source: OAuthCredentialSource,
}

impl fmt::Debug for ResolvedOAuthClientCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ResolvedOAuthClientCredentials")
            .field("client_id", &self.client_id)
            .field(
                "client_secret",
                &self.client_secret.as_ref().map(|_| "[REDACTED]"),
            )
            .field("source", &self.source)
            .finish()
    }
}

/// Error returned by [`resolve_oauth_client_credentials`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OAuthCredentialResolutionError {
    UnsupportedProvider { provider_id: String },
    MissingClientIdOverrideForSecret,
    ClientIdRequired { provider_id: String },
}

impl fmt::Display for OAuthCredentialResolutionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedProvider { provider_id } => write!(
                f,
                "OAuth2 PKCE login is not supported for provider `{provider_id}`"
            ),
            Self::MissingClientIdOverrideForSecret => write!(
                f,
                "clientSecretOverride requires a matching clientIdOverride"
            ),
            Self::ClientIdRequired { provider_id } => write!(
                f,
                "No OAuth2 Client ID is configured for `{provider_id}`. Enter a custom Client ID to sign in via browser."
            ),
        }
    }
}

impl std::error::Error for OAuthCredentialResolutionError {}

/// Return the environment variable prefix (`GMAIL`, `OUTLOOK`, `YAHOO`,
/// `FEISHU`, `LARK`) when `provider_id` supports [`AuthMode::Oauth2Pkce`].
pub fn oauth_provider_env_prefix(provider_id: &str) -> Option<&'static str> {
    let profile = ProviderRegistry::by_id(provider_id.trim())?;
    if !profile.auth_modes.contains(&AuthMode::Oauth2Pkce) {
        return None;
    }
    match profile.id {
        "gmail" => Some("GMAIL"),
        "outlook" => Some("OUTLOOK"),
        "yahoo" => Some("YAHOO"),
        "feishu" => Some("FEISHU"),
        "lark" => Some("LARK"),
        _ => None,
    }
}

/// Read compile-time built-in `OAuth2` credentials for `provider_id` emitted by
/// `build.rs` via `option_env!`.
pub fn builtin_oauth_credentials(
    provider_id: &str,
) -> Option<BuiltinOAuthClientCredentials> {
    let prefix = oauth_provider_env_prefix(provider_id)?;
    let (raw_id, raw_secret) = match prefix {
        "GMAIL" => (
            option_env!("TUULIK_OAUTH_BUILTIN_GMAIL_CLIENT_ID"),
            option_env!("TUULIK_OAUTH_BUILTIN_GMAIL_CLIENT_SECRET"),
        ),
        "OUTLOOK" => (
            option_env!("TUULIK_OAUTH_BUILTIN_OUTLOOK_CLIENT_ID"),
            option_env!("TUULIK_OAUTH_BUILTIN_OUTLOOK_CLIENT_SECRET"),
        ),
        "YAHOO" => (
            option_env!("TUULIK_OAUTH_BUILTIN_YAHOO_CLIENT_ID"),
            option_env!("TUULIK_OAUTH_BUILTIN_YAHOO_CLIENT_SECRET"),
        ),
        "FEISHU" => (
            option_env!("TUULIK_OAUTH_BUILTIN_FEISHU_CLIENT_ID"),
            option_env!("TUULIK_OAUTH_BUILTIN_FEISHU_CLIENT_SECRET"),
        ),
        "LARK" => (
            option_env!("TUULIK_OAUTH_BUILTIN_LARK_CLIENT_ID"),
            option_env!("TUULIK_OAUTH_BUILTIN_LARK_CLIENT_SECRET"),
        ),
        _ => return None,
    };

    let client_id = trim_non_empty(raw_id)?;
    let client_secret = trim_non_empty(raw_secret);
    Some(BuiltinOAuthClientCredentials {
        client_id,
        client_secret,
    })
}

/// Resolve `OAuth2` client credentials using strict atomic pair-scoped 4-tier
/// precedence:
///
/// - **Pre-guard**: empty `override_id` with non-empty `override_secret` ->
///   [`OAuthCredentialResolutionError::MissingClientIdOverrideForSecret`]
/// - **Tier 1 (BYO Override)**: `(override_id, override_secret)`
/// - **Tier 2 (Runtime Env)**: `(TUULIK_OAUTH_<P>_CLIENT_ID, _CLIENT_SECRET)`
///   — never falls back to built-in secret
/// - **Tier 3 (Built-in)**: `builtin_reader(provider_id)`
/// - **Tier 4 (Missing)**:
///   [`OAuthCredentialResolutionError::ClientIdRequired`]
pub fn resolve_oauth_client_credentials<E, B>(
    provider_id: &str,
    override_id: Option<&str>,
    override_secret: Option<&str>,
    env_reader: E,
    builtin_reader: B,
) -> Result<ResolvedOAuthClientCredentials, OAuthCredentialResolutionError>
where
    E: Fn(&str) -> Option<String>,
    B: Fn(&str) -> Option<BuiltinOAuthClientCredentials>,
{
    let trimmed_provider = provider_id.trim();
    let Some(env_prefix) = oauth_provider_env_prefix(trimmed_provider) else {
        return Err(OAuthCredentialResolutionError::UnsupportedProvider {
            provider_id: trimmed_provider.to_owned(),
        });
    };

    let clean_override_id = trim_non_empty(override_id);
    let clean_override_secret = trim_non_empty(override_secret);

    if clean_override_id.is_none() && clean_override_secret.is_some() {
        return Err(
            OAuthCredentialResolutionError::MissingClientIdOverrideForSecret,
        );
    }

    if let Some(client_id) = clean_override_id {
        return Ok(ResolvedOAuthClientCredentials {
            client_id,
            client_secret: clean_override_secret,
            source: OAuthCredentialSource::ByoOverride,
        });
    }

    if let Some(env_client_id) = trim_non_empty(
        env_reader(&format!("TUULIK_OAUTH_{env_prefix}_CLIENT_ID")).as_deref(),
    ) {
        let env_client_secret = trim_non_empty(
            env_reader(&format!("TUULIK_OAUTH_{env_prefix}_CLIENT_SECRET"))
                .as_deref(),
        );
        return Ok(ResolvedOAuthClientCredentials {
            client_id: env_client_id,
            client_secret: env_client_secret,
            source: OAuthCredentialSource::RuntimeEnv,
        });
    }

    if let Some(builtin) = builtin_reader(trimmed_provider)
        && let Some(builtin_client_id) =
            trim_non_empty(Some(builtin.client_id.as_str()))
    {
        let builtin_client_secret =
            trim_non_empty(builtin.client_secret.as_deref());
        return Ok(ResolvedOAuthClientCredentials {
            client_id: builtin_client_id,
            client_secret: builtin_client_secret,
            source: OAuthCredentialSource::Builtin,
        });
    }

    Err(OAuthCredentialResolutionError::ClientIdRequired {
        provider_id: trimmed_provider.to_owned(),
    })
}

fn trim_non_empty(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map_env<'a>(
        pairs: &'a [(&'a str, &'a str)],
    ) -> impl Fn(&str) -> Option<String> + 'a {
        move |key| {
            pairs
                .iter()
                .find_map(|(k, v)| (*k == key).then(|| (*v).to_owned()))
        }
    }

    fn map_builtin(
        provider: &'static str,
        cid: &'static str,
        secret: Option<&'static str>,
    ) -> impl Fn(&str) -> Option<BuiltinOAuthClientCredentials> {
        move |pid| {
            (pid == provider).then(|| BuiltinOAuthClientCredentials {
                client_id: cid.to_owned(),
                client_secret: secret.map(str::to_owned),
            })
        }
    }

    #[test]
    fn resolves_full_four_tier_precedence_and_prevents_cross_tier_mixing() {
        let env_both = map_env(&[
            ("TUULIK_OAUTH_GMAIL_CLIENT_ID", "env-cid"),
            ("TUULIK_OAUTH_GMAIL_CLIENT_SECRET", "env-sec"),
        ]);
        let env_id_only =
            map_env(&[("TUULIK_OAUTH_GMAIL_CLIENT_ID", "env-cid-only")]);
        let env_empty = map_env(&[]);
        let builtin_both =
            map_builtin("gmail", "builtin-cid", Some("builtin-sec"));
        let builtin_none = |_: &str| None;

        // Tier 1: BYO override takes precedence over env & built-in without
        // inheriting secrets from lower tiers.
        let tier1 = resolve_oauth_client_credentials(
            "gmail",
            Some(" byo-cid "),
            None,
            &env_both,
            &builtin_both,
        )
        .expect("tier1");
        assert_eq!(tier1.source, OAuthCredentialSource::ByoOverride);
        assert_eq!(tier1.client_id, "byo-cid");
        assert_eq!(tier1.client_secret, None);

        // Tier 1 with matching override secret.
        let tier1_with_sec = resolve_oauth_client_credentials(
            "gmail",
            Some("byo-cid"),
            Some(" byo-sec "),
            &env_both,
            &builtin_both,
        )
        .expect("tier1 with secret");
        assert_eq!(tier1_with_sec.source, OAuthCredentialSource::ByoOverride);
        assert_eq!(tier1_with_sec.client_secret.as_deref(), Some("byo-sec"));

        // Pre-guard: secret override without client_id override is rejected.
        let orphan = resolve_oauth_client_credentials(
            "gmail",
            Some("   "),
            Some("orphan-sec"),
            &env_both,
            &builtin_both,
        )
        .expect_err("orphan secret must fail");
        assert_eq!(
            orphan,
            OAuthCredentialResolutionError::MissingClientIdOverrideForSecret
        );

        // Tier 2: Runtime env ID only must NEVER inherit built-in secret.
        let tier2_no_mix = resolve_oauth_client_credentials(
            "gmail",
            None,
            None,
            &env_id_only,
            &builtin_both,
        )
        .expect("tier2 no mix");
        assert_eq!(tier2_no_mix.source, OAuthCredentialSource::RuntimeEnv);
        assert_eq!(tier2_no_mix.client_id, "env-cid-only");
        assert_eq!(tier2_no_mix.client_secret, None);

        // Tier 2 with env secret beats built-in.
        let tier2_full = resolve_oauth_client_credentials(
            "gmail",
            None,
            None,
            &env_both,
            &builtin_both,
        )
        .expect("tier2 full");
        assert_eq!(tier2_full.source, OAuthCredentialSource::RuntimeEnv);
        assert_eq!(tier2_full.client_id, "env-cid");
        assert_eq!(tier2_full.client_secret.as_deref(), Some("env-sec"));

        // Tier 3: Built-in used when BYO and runtime env are absent.
        let tier3 = resolve_oauth_client_credentials(
            "gmail",
            None,
            None,
            &env_empty,
            &builtin_both,
        )
        .expect("tier3");
        assert_eq!(tier3.source, OAuthCredentialSource::Builtin);
        assert_eq!(tier3.client_id, "builtin-cid");
        assert_eq!(tier3.client_secret.as_deref(), Some("builtin-sec"));

        // Tier 4: Missing everywhere returns ClientIdRequired.
        let tier4 = resolve_oauth_client_credentials(
            "gmail",
            None,
            None,
            &env_empty,
            builtin_none,
        )
        .expect_err("tier4");
        assert_eq!(
            tier4,
            OAuthCredentialResolutionError::ClientIdRequired {
                provider_id: "gmail".to_owned(),
            }
        );

        // Unsupported provider fails cleanly even if overrides are supplied.
        let unsupported = resolve_oauth_client_credentials(
            "qq",
            Some("cid"),
            None,
            &env_empty,
            builtin_none,
        )
        .expect_err("unsupported");
        assert_eq!(
            unsupported,
            OAuthCredentialResolutionError::UnsupportedProvider {
                provider_id: "qq".to_owned(),
            }
        );
    }

    #[test]
    fn debug_redacts_builtin_and_resolved_secrets() {
        let builtin = BuiltinOAuthClientCredentials {
            client_id: "cid-1".to_owned(),
            client_secret: Some("super-secret-value".to_owned()),
        };
        let b_dbg = format!("{builtin:?}");
        assert!(b_dbg.contains("cid-1"));
        assert!(b_dbg.contains("[REDACTED]"));
        assert!(!b_dbg.contains("super-secret-value"));

        let resolved = ResolvedOAuthClientCredentials {
            client_id: "cid-1".to_owned(),
            client_secret: Some("super-secret-value".to_owned()),
            source: OAuthCredentialSource::Builtin,
        };
        let r_dbg = format!("{resolved:?}");
        assert!(r_dbg.contains("cid-1"));
        assert!(r_dbg.contains("[REDACTED]"));
        assert!(!r_dbg.contains("super-secret-value"));
    }

    #[test]
    #[ignore = "verified in CI with a temporary stray .env under CI=true"]
    fn ci_ignores_stray_dotenv_in_compiled_builtins() {
        for provider in ["gmail", "outlook", "yahoo", "feishu", "lark"] {
            assert_eq!(
                builtin_oauth_credentials(provider),
                None,
                "CI build must not bake `{provider}` credentials from stray .env"
            );
        }
    }
}
