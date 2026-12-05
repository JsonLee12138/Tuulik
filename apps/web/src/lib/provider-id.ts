/**
 * Canonical mail provider identifiers shared across Rust backend detection
 * (`crates/tuulik-mail/src/provider.rs`) and web UI components.
 */
export const CANONICAL_MAIL_PROVIDER_IDS = [
  "gmail",
  "qq",
  "netease_163",
  "netease_126",
  "netease_yeah",
  "netease_qiye",
  "outlook",
  "icloud",
  "tencent_exmail",
  "alimail_qiye",
  "aliyun_personal",
  "feishu",
  "sina",
  "sohu",
  "yahoo",
  "mail_139",
  "fastmail",
  "custom",
] as const;

export type CanonicalMailProviderId =
  (typeof CANONICAL_MAIL_PROVIDER_IDS)[number];

const PROVIDER_ID_ALIAS_MAP: ReadonlyMap<string, CanonicalMailProviderId> =
  new Map([
    ["gmail", "gmail"],
    ["qq", "qq"],
    ["netease_163", "netease_163"],
    ["netease163", "netease_163"],
    ["netease_126", "netease_126"],
    ["netease126", "netease_126"],
    ["netease_yeah", "netease_yeah"],
    ["neteaseyeah", "netease_yeah"],
    ["netease_qiye", "netease_qiye"],
    ["neteaseqiye", "netease_qiye"],
    ["outlook", "outlook"],
    ["icloud", "icloud"],
    ["tencent_exmail", "tencent_exmail"],
    ["tencentexmail", "tencent_exmail"],
    ["exmail", "tencent_exmail"],
    ["alimail_qiye", "alimail_qiye"],
    ["alimailqiye", "alimail_qiye"],
    ["alimail", "alimail_qiye"],
    ["aliyun_personal", "aliyun_personal"],
    ["aliyunpersonal", "aliyun_personal"],
    ["feishu", "feishu"],
    ["lark", "feishu"],
    ["sina", "sina"],
    ["sohu", "sohu"],
    ["yahoo", "yahoo"],
    ["mail_139", "mail_139"],
    ["mail139", "mail_139"],
    ["fastmail", "fastmail"],
    ["custom", "custom"],
  ]);

/**
 * Normalizes raw provider identifiers from Rust profiles, frontend presets,
 * or legacy aliases (case-insensitive, trimmed, hyphen/underscore normalized)
 * into a {@link CanonicalMailProviderId}, falling back to `"custom"`.
 */
export function normalizeMailProviderId(
  rawId: string | null | undefined,
): CanonicalMailProviderId {
  if (typeof rawId !== "string") {
    return "custom";
  }

  const normalized = rawId
    .trim()
    .toLowerCase()
    .replace(/[\s-]+/g, "_")
    .replace(/^_+|_+$/g, "");

  if (normalized.length === 0) {
    return "custom";
  }

  return PROVIDER_ID_ALIAS_MAP.get(normalized) ?? "custom";
}
