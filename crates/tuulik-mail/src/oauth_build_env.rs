//! Shared pure-`std` `.env` parser and B1 build-time `OAuth2` credential
//! resolution logic used by `crates/tuulik-mail/build.rs` and unit-tested
//! directly under `tuulik_mail`.

use std::collections::{BTreeMap, HashMap};

pub(crate) const CI_ENV_KEY: &str = "CI";
pub(crate) const DISABLE_DOTENV_KEY: &str = "TUULIK_OAUTH_DISABLE_DOTENV";
pub(crate) const ALLOW_PUBLIC_GMAIL_BUILTIN_KEY: &str =
    "TUULIK_OAUTH_ALLOW_PUBLIC_GMAIL_BUILTIN";

pub(crate) const OAUTH_PROVIDER_ENV_PREFIXES: &[&str] =
    &["GMAIL", "OUTLOOK", "YAHOO", "FEISHU", "LARK"];

pub(crate) const RERUN_ENV_KEYS: &[&str] = &[
    CI_ENV_KEY,
    DISABLE_DOTENV_KEY,
    ALLOW_PUBLIC_GMAIL_BUILTIN_KEY,
    "TUULIK_OAUTH_GMAIL_CLIENT_ID",
    "TUULIK_OAUTH_GMAIL_CLIENT_SECRET",
    "TUULIK_OAUTH_OUTLOOK_CLIENT_ID",
    "TUULIK_OAUTH_OUTLOOK_CLIENT_SECRET",
    "TUULIK_OAUTH_YAHOO_CLIENT_ID",
    "TUULIK_OAUTH_YAHOO_CLIENT_SECRET",
    "TUULIK_OAUTH_FEISHU_CLIENT_ID",
    "TUULIK_OAUTH_FEISHU_CLIENT_SECRET",
    "TUULIK_OAUTH_LARK_CLIENT_ID",
    "TUULIK_OAUTH_LARK_CLIENT_SECRET",
];

/// Return `true` when an environment flag is explicitly enabled (`"1"` or
/// case-insensitive `"true"`).
pub(crate) fn is_truthy_flag(value: &str) -> bool {
    let trimmed = value.trim();
    trimmed == "1" || trimmed.eq_ignore_ascii_case("true")
}

/// Return `true` when build-time `.env` loading must be skipped (`CI=true` or
/// `TUULIK_OAUTH_DISABLE_DOTENV=1`).
pub(crate) fn should_skip_dotenv<F>(process_env: &F) -> bool
where
    F: Fn(&str) -> Option<String>,
{
    let is_ci = process_env(CI_ENV_KEY).is_some_and(|v| is_truthy_flag(&v));
    let disable_dotenv =
        process_env(DISABLE_DOTENV_KEY).is_some_and(|v| is_truthy_flag(&v));
    is_ci || disable_dotenv
}

fn is_whitelisted_dotenv_key(key: &str) -> bool {
    if key == ALLOW_PUBLIC_GMAIL_BUILTIN_KEY {
        return true;
    }
    OAUTH_PROVIDER_ENV_PREFIXES.iter().any(|prefix| {
        let cid_key = format!("TUULIK_OAUTH_{prefix}_CLIENT_ID");
        let sec_key = format!("TUULIK_OAUTH_{prefix}_CLIENT_SECRET");
        key == cid_key || key == sec_key
    })
}

/// Parse whitelisted `TUULIK_OAUTH_*` keys from a workspace `.env` file.
///
/// Supports `KEY=val`, `export KEY=val`, single/double quotes (preserving `#`
/// inside quotes), and `#` comments. Non-whitelisted keys are ignored.
pub(crate) fn parse_whitelisted_dotenv(
    contents: &str,
) -> HashMap<String, String> {
    let mut vars = HashMap::new();
    for (idx, raw_line) in contents.lines().enumerate() {
        let line = if idx == 0 {
            raw_line.strip_prefix('\u{feff}').unwrap_or(raw_line)
        } else {
            raw_line
        };
        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let without_export = trimmed
            .strip_prefix("export")
            .filter(|rest| rest.starts_with([' ', '\t']))
            .map_or(trimmed, str::trim_start);

        let Some((raw_key, raw_val)) = without_export.split_once('=') else {
            continue;
        };
        let key = raw_key.trim();
        if !is_whitelisted_dotenv_key(key) {
            continue;
        }

        let parsed = parse_dotenv_value(raw_val);
        let value_trimmed = parsed.trim();
        if value_trimmed.is_empty() {
            vars.remove(key);
        } else {
            vars.insert(key.to_owned(), value_trimmed.to_owned());
        }
    }
    vars
}

fn parse_dotenv_value(raw_val: &str) -> String {
    let val = raw_val.trim_start();
    if let Some(rest) = val.strip_prefix('"') {
        let mut out = String::new();
        let mut chars = rest.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => break,
                }
            } else if ch == '"' {
                break;
            } else {
                out.push(ch);
            }
        }
        return out;
    }

    if let Some(rest) = val.strip_prefix('\'') {
        if let Some((inner, _)) = rest.split_once('\'') {
            return inner.to_owned();
        }
        return rest.to_owned();
    }

    let before_comment = val.split('#').next().unwrap_or("");
    before_comment.trim_end().to_owned()
}

/// Resolve compile-time `TUULIK_OAUTH_BUILTIN_*` env pairs according to the B1
/// security policy:
/// - In gated mode (`CI=true` or `TUULIK_OAUTH_DISABLE_DOTENV=1`), `.env` is
///   strictly ignored, and Gmail credentials are emitted ONLY when
///   `TUULIK_OAUTH_ALLOW_PUBLIC_GMAIL_BUILTIN=1` is explicitly set in the build
///   process environment.
/// - In local non-CI mode, process environment overrides workspace `.env`
///   atomically per provider: if `TUULIK_OAUTH_<P>_CLIENT_ID` is set in the
///   build process env, its matching secret is read ONLY from the build process
///   env (never mixed with `.env`); otherwise both ID and secret come from
///   `.env` (never borrowing an orphan process env secret).
/// - Client secrets are only emitted when their matching provider client ID is
///   present and non-empty.
pub(crate) fn resolve_build_time_oauth_vars<F>(
    process_env: &F,
    dotenv_contents: Option<&str>,
) -> BTreeMap<String, String>
where
    F: Fn(&str) -> Option<String>,
{
    let gated_mode = should_skip_dotenv(process_env);
    let dotenv_vars = if gated_mode {
        HashMap::new()
    } else {
        dotenv_contents
            .map(parse_whitelisted_dotenv)
            .unwrap_or_default()
    };

    let read_process = |key: &str| -> Option<String> {
        process_env(key).and_then(|val| {
            let trimmed = val.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        })
    };

    let read_dotenv = |key: &str| -> Option<String> {
        if gated_mode {
            return None;
        }
        dotenv_vars.get(key).and_then(|val| {
            let trimmed = val.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        })
    };

    let allow_public_gmail = read_process(ALLOW_PUBLIC_GMAIL_BUILTIN_KEY)
        .or_else(|| read_dotenv(ALLOW_PUBLIC_GMAIL_BUILTIN_KEY))
        .is_some_and(|v| is_truthy_flag(&v));
    let gmail_allowed = !gated_mode || allow_public_gmail;

    let mut out = BTreeMap::new();
    for &prefix in OAUTH_PROVIDER_ENV_PREFIXES {
        if prefix == "GMAIL" && !gmail_allowed {
            continue;
        }
        let cid_env_key = format!("TUULIK_OAUTH_{prefix}_CLIENT_ID");
        let sec_env_key = format!("TUULIK_OAUTH_{prefix}_CLIENT_SECRET");

        let (client_id, client_secret) =
            if let Some(proc_cid) = read_process(&cid_env_key) {
                // Atomic pair-scoped resolution: process env CLIENT_ID never
                // mixes with `.env` CLIENT_SECRET.
                (proc_cid, read_process(&sec_env_key))
            } else if let Some(dotenv_cid) = read_dotenv(&cid_env_key) {
                // Likewise, `.env` CLIENT_ID never borrows an orphan process
                // env CLIENT_SECRET.
                (dotenv_cid, read_dotenv(&sec_env_key))
            } else {
                continue;
            };

        out.insert(
            format!("TUULIK_OAUTH_BUILTIN_{prefix}_CLIENT_ID"),
            client_id,
        );
        if let Some(secret) = client_secret {
            out.insert(
                format!("TUULIK_OAUTH_BUILTIN_{prefix}_CLIENT_SECRET"),
                secret,
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_from<'a>(
        pairs: &'a [(&'a str, &'a str)],
    ) -> impl Fn(&str) -> Option<String> + 'a {
        move |key| {
            pairs
                .iter()
                .find_map(|(k, v)| (*k == key).then(|| (*v).to_owned()))
        }
    }

    #[test]
    fn dotenv_parser_supports_export_quotes_and_comments() {
        let raw = "\u{feff}# leading comment\n\
            UNRELATED_KEY=should-be-ignored\n\
            export TUULIK_OAUTH_OUTLOOK_CLIENT_ID=\"outlook-id-#1\" # trailing\n\
            TUULIK_OAUTH_GMAIL_CLIENT_ID = 'gmail-id-plain' # inline\n\
            export   TUULIK_OAUTH_GMAIL_CLIENT_SECRET=\"sec\\\"#quoted\"\n\
            TUULIK_OAUTH_YAHOO_CLIENT_ID=yahoo-unquoted # comment\n\
            TUULIK_OAUTH_FEISHU_CLIENT_ID=feishu-1\n\
            TUULIK_OAUTH_LARK_CLIENT_ID=   \n";
        let parsed = parse_whitelisted_dotenv(raw);
        assert!(!parsed.contains_key("UNRELATED_KEY"));
        assert_eq!(
            parsed
                .get("TUULIK_OAUTH_OUTLOOK_CLIENT_ID")
                .map(String::as_str),
            Some("outlook-id-#1")
        );
        assert_eq!(
            parsed
                .get("TUULIK_OAUTH_GMAIL_CLIENT_ID")
                .map(String::as_str),
            Some("gmail-id-plain")
        );
        assert_eq!(
            parsed
                .get("TUULIK_OAUTH_GMAIL_CLIENT_SECRET")
                .map(String::as_str),
            Some("sec\"#quoted")
        );
        assert_eq!(
            parsed
                .get("TUULIK_OAUTH_YAHOO_CLIENT_ID")
                .map(String::as_str),
            Some("yahoo-unquoted")
        );
        assert_eq!(
            parsed
                .get("TUULIK_OAUTH_FEISHU_CLIENT_ID")
                .map(String::as_str),
            Some("feishu-1")
        );
        assert!(!parsed.contains_key("TUULIK_OAUTH_LARK_CLIENT_ID"));
    }

    #[test]
    fn non_ci_process_env_overrides_dotenv_atomically_per_provider() {
        let dotenv = "\
            TUULIK_OAUTH_GMAIL_CLIENT_ID=dotenv-gmail-cid\n\
            TUULIK_OAUTH_GMAIL_CLIENT_SECRET=dotenv-gmail-sec\n\
            TUULIK_OAUTH_OUTLOOK_CLIENT_ID=dotenv-outlook-cid\n\
            TUULIK_OAUTH_YAHOO_CLIENT_ID=dotenv-yahoo-cid\n\
            TUULIK_OAUTH_YAHOO_CLIENT_SECRET=dotenv-yahoo-sec\n\
            TUULIK_OAUTH_FEISHU_CLIENT_ID=dotenv-feishu-cid\n\
            TUULIK_OAUTH_LARK_CLIENT_ID=dotenv-lark-cid\n";
        let proc_env = env_from(&[
            ("TUULIK_OAUTH_GMAIL_CLIENT_ID", "proc-gmail-cid"),
            (
                "TUULIK_OAUTH_OUTLOOK_CLIENT_SECRET",
                "orphan-proc-outlook-sec",
            ),
            ("TUULIK_OAUTH_YAHOO_CLIENT_ID", "proc-yahoo-cid"),
            ("TUULIK_OAUTH_YAHOO_CLIENT_SECRET", "proc-yahoo-sec"),
        ]);

        let resolved = resolve_build_time_oauth_vars(&proc_env, Some(dotenv));
        // Process env CLIENT_ID without secret MUST NOT borrow `.env` secret.
        assert_eq!(
            resolved
                .get("TUULIK_OAUTH_BUILTIN_GMAIL_CLIENT_ID")
                .map(String::as_str),
            Some("proc-gmail-cid")
        );
        assert!(
            !resolved.contains_key("TUULIK_OAUTH_BUILTIN_GMAIL_CLIENT_SECRET"),
            "process env CLIENT_ID must never mix with .env CLIENT_SECRET"
        );
        // `.env` CLIENT_ID without secret MUST NOT borrow orphan process env secret.
        assert_eq!(
            resolved
                .get("TUULIK_OAUTH_BUILTIN_OUTLOOK_CLIENT_ID")
                .map(String::as_str),
            Some("dotenv-outlook-cid")
        );
        assert!(
            !resolved
                .contains_key("TUULIK_OAUTH_BUILTIN_OUTLOOK_CLIENT_SECRET"),
            ".env CLIENT_ID must never mix with orphan process env CLIENT_SECRET"
        );
        // Full process env pair overrides full `.env` pair.
        assert_eq!(
            resolved
                .get("TUULIK_OAUTH_BUILTIN_YAHOO_CLIENT_ID")
                .map(String::as_str),
            Some("proc-yahoo-cid")
        );
        assert_eq!(
            resolved
                .get("TUULIK_OAUTH_BUILTIN_YAHOO_CLIENT_SECRET")
                .map(String::as_str),
            Some("proc-yahoo-sec")
        );
        assert_eq!(
            resolved
                .get("TUULIK_OAUTH_BUILTIN_FEISHU_CLIENT_ID")
                .map(String::as_str),
            Some("dotenv-feishu-cid")
        );
        assert_eq!(
            resolved
                .get("TUULIK_OAUTH_BUILTIN_LARK_CLIENT_ID")
                .map(String::as_str),
            Some("dotenv-lark-cid")
        );
    }

    #[test]
    fn ci_mode_ignores_dotenv_and_gates_gmail_without_explicit_flag() {
        let dotenv = "\
            TUULIK_OAUTH_ALLOW_PUBLIC_GMAIL_BUILTIN=1\n\
            TUULIK_OAUTH_OUTLOOK_CLIENT_ID=dotenv-outlook-should-skip\n\
            TUULIK_OAUTH_GMAIL_CLIENT_ID=dotenv-gmail-should-skip\n\
            TUULIK_OAUTH_GMAIL_CLIENT_SECRET=dotenv-gmail-sec-should-skip\n";
        let proc_env = env_from(&[
            ("CI", "true"),
            ("TUULIK_OAUTH_OUTLOOK_CLIENT_ID", "ci-outlook-cid"),
            ("TUULIK_OAUTH_GMAIL_CLIENT_ID", "ci-gmail-cid"),
            ("TUULIK_OAUTH_GMAIL_CLIENT_SECRET", "ci-gmail-sec"),
        ]);

        let resolved = resolve_build_time_oauth_vars(&proc_env, Some(dotenv));
        assert_eq!(
            resolved
                .get("TUULIK_OAUTH_BUILTIN_OUTLOOK_CLIENT_ID")
                .map(String::as_str),
            Some("ci-outlook-cid")
        );
        assert!(
            !resolved.contains_key("TUULIK_OAUTH_BUILTIN_GMAIL_CLIENT_ID"),
            "CI without TUULIK_OAUTH_ALLOW_PUBLIC_GMAIL_BUILTIN=1 must omit Gmail ID"
        );
        assert!(
            !resolved.contains_key("TUULIK_OAUTH_BUILTIN_GMAIL_CLIENT_SECRET"),
            "CI without TUULIK_OAUTH_ALLOW_PUBLIC_GMAIL_BUILTIN=1 must omit Gmail secret"
        );
    }

    #[test]
    fn disable_dotenv_skips_dotenv_and_allows_gmail_only_when_flag_enabled() {
        let dotenv = "\
            TUULIK_OAUTH_OUTLOOK_CLIENT_ID=dotenv-outlook-should-skip\n\
            TUULIK_OAUTH_YAHOO_CLIENT_ID=dotenv-yahoo-should-skip\n";

        let gated_off = env_from(&[
            ("TUULIK_OAUTH_DISABLE_DOTENV", "1"),
            ("TUULIK_OAUTH_ALLOW_PUBLIC_GMAIL_BUILTIN", "0"),
            ("TUULIK_OAUTH_GMAIL_CLIENT_ID", "env-gmail-cid"),
            ("TUULIK_OAUTH_GMAIL_CLIENT_SECRET", "env-gmail-sec"),
        ]);
        let res_off = resolve_build_time_oauth_vars(&gated_off, Some(dotenv));
        assert!(res_off.is_empty());

        let gated_on = env_from(&[
            ("TUULIK_OAUTH_DISABLE_DOTENV", "1"),
            ("TUULIK_OAUTH_ALLOW_PUBLIC_GMAIL_BUILTIN", "1"),
            ("TUULIK_OAUTH_GMAIL_CLIENT_ID", "env-gmail-cid"),
            ("TUULIK_OAUTH_GMAIL_CLIENT_SECRET", "env-gmail-sec"),
            ("TUULIK_OAUTH_OUTLOOK_CLIENT_ID", "env-outlook-cid"),
        ]);
        let res_on = resolve_build_time_oauth_vars(&gated_on, Some(dotenv));
        assert_eq!(
            res_on
                .get("TUULIK_OAUTH_BUILTIN_GMAIL_CLIENT_ID")
                .map(String::as_str),
            Some("env-gmail-cid")
        );
        assert_eq!(
            res_on
                .get("TUULIK_OAUTH_BUILTIN_GMAIL_CLIENT_SECRET")
                .map(String::as_str),
            Some("env-gmail-sec")
        );
        assert_eq!(
            res_on
                .get("TUULIK_OAUTH_BUILTIN_OUTLOOK_CLIENT_ID")
                .map(String::as_str),
            Some("env-outlook-cid")
        );
        assert!(!res_on.contains_key("TUULIK_OAUTH_BUILTIN_YAHOO_CLIENT_ID"));
    }

    #[test]
    fn orphan_secret_without_client_id_is_not_emitted() {
        let proc_env =
            env_from(&[("TUULIK_OAUTH_GMAIL_CLIENT_SECRET", "orphan-sec")]);
        let resolved = resolve_build_time_oauth_vars(&proc_env, None);
        assert!(resolved.is_empty());
    }

    #[test]
    fn rerun_env_keys_cover_all_gating_and_provider_keys() {
        assert!(RERUN_ENV_KEYS.contains(&CI_ENV_KEY));
        assert!(RERUN_ENV_KEYS.contains(&DISABLE_DOTENV_KEY));
        assert!(RERUN_ENV_KEYS.contains(&ALLOW_PUBLIC_GMAIL_BUILTIN_KEY));
        for prefix in OAUTH_PROVIDER_ENV_PREFIXES {
            let cid = format!("TUULIK_OAUTH_{prefix}_CLIENT_ID");
            let sec = format!("TUULIK_OAUTH_{prefix}_CLIENT_SECRET");
            assert!(RERUN_ENV_KEYS.contains(&cid.as_str()));
            assert!(RERUN_ENV_KEYS.contains(&sec.as_str()));
        }
        assert_eq!(RERUN_ENV_KEYS.len(), 13);
    }
}
