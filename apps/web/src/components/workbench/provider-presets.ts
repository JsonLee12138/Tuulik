import type { AccountAuthMode, ProviderRegion } from "@/services/transport";

export interface ProviderPreset {
  providerId: string;
  title: string;
  subtitle: string;
  region: ProviderRegion;
  domainHint: string;
  defaultEmailPlaceholder: string;
  imapHost: string;
  imapPort: number;
  smtpHost: string;
  smtpPort: number;
  recommendedAuth: AccountAuthMode;
  supportedAuthModes: AccountAuthMode[];
  oauthSupported: boolean;
  authHelpUrl: string | null;
  requiresRfc2971Id: boolean;
  setupHint: string;
  badgeText: string;
}

export const PROVIDER_QUICK_PRESETS: ReadonlyArray<ProviderPreset> = [
  {
    providerId: "gmail",
    title: "Gmail",
    subtitle: "Google OAuth2 / 应用专用密码",
    region: "overseas",
    domainHint: "gmail.com",
    defaultEmailPlaceholder: "name@gmail.com",
    imapHost: "imap.gmail.com",
    imapPort: 993,
    smtpHost: "smtp.gmail.com",
    smtpPort: 465,
    recommendedAuth: "oauth2Pkce",
    supportedAuthModes: ["oauth2Pkce", "appPassword"],
    oauthSupported: true,
    authHelpUrl: "https://support.google.com/accounts/answer/185833",
    requiresRfc2971Id: false,
    setupHint:
      "推荐通过 Google OAuth2 (PKCE) 浏览器安全授权登录，或在 Google 账号开启两步验证后生成 16 位应用专用密码连接。",
    badgeText: "OAuth2 推荐",
  },
  {
    providerId: "outlook",
    title: "Outlook",
    subtitle: "Microsoft 365 / Hotmail",
    region: "overseas",
    domainHint: "outlook.com",
    defaultEmailPlaceholder: "name@outlook.com",
    imapHost: "outlook.office365.com",
    imapPort: 993,
    smtpHost: "smtp.office365.com",
    smtpPort: 587,
    recommendedAuth: "oauth2Pkce",
    supportedAuthModes: ["oauth2Pkce", "appPassword"],
    oauthSupported: true,
    authHelpUrl:
      "https://support.microsoft.com/account-billing/using-app-passwords-with-apps-that-don-t-support-two-step-verification-5896ed9b-4263-e681-128a-a6f2979a7944",
    requiresRfc2971Id: false,
    setupHint:
      "支持 Microsoft OAuth2 (PKCE) 浏览器安全授权或应用专用密码连接；已预置 Office365 IMAP/STARTTLS 端口。",
    badgeText: "OAuth2 推荐",
  },
  {
    providerId: "qq",
    title: "QQ 邮箱",
    subtitle: "QQ / Foxmail 客户端授权码",
    region: "china",
    domainHint: "qq.com",
    defaultEmailPlaceholder: "123456@qq.com",
    imapHost: "imap.qq.com",
    imapPort: 993,
    smtpHost: "smtp.qq.com",
    smtpPort: 465,
    recommendedAuth: "appPassword",
    supportedAuthModes: ["appPassword"],
    oauthSupported: false,
    authHelpUrl: "https://service.mail.qq.com/detail/0/75",
    requiresRfc2971Id: false,
    setupHint:
      "请前往 QQ 邮箱「设置 → 账户 → POP3/IMAP/SMTP」开启 IMAP/SMTP 服务，并填写 16 位邮箱授权码，而非 QQ 登录密码。",
    badgeText: "16 位授权码",
  },
  {
    providerId: "netease_163",
    title: "网易 163",
    subtitle: "163 / 126 / Yeah · RFC 2971",
    region: "china",
    domainHint: "163.com",
    defaultEmailPlaceholder: "demo@163.com",
    imapHost: "imap.163.com",
    imapPort: 993,
    smtpHost: "smtp.163.com",
    smtpPort: 465,
    recommendedAuth: "appPassword",
    supportedAuthModes: ["appPassword"],
    oauthSupported: false,
    authHelpUrl:
      "https://help.mail.163.com/faqDetail.do?code=d7a5dc8471cd0c0e8b4b8f4f8e49998b374173cfe9171305fa1ce630d7f67ac2a5feb28b66796d3b",
    requiresRfc2971Id: true,
    setupHint:
      "已自动启用 RFC 2971 IMAP ID 兼容；请前往网易邮箱网页端「设置 → POP3/SMTP/IMAP」开启服务并填写 16 位客户端授权码（非登录密码）。",
    badgeText: "RFC 2971",
  },
  {
    providerId: "icloud",
    title: "iCloud",
    subtitle: "Apple App 专用密码",
    region: "overseas",
    domainHint: "icloud.com",
    defaultEmailPlaceholder: "name@icloud.com",
    imapHost: "imap.mail.me.com",
    imapPort: 993,
    smtpHost: "smtp.mail.me.com",
    smtpPort: 587,
    recommendedAuth: "appPassword",
    supportedAuthModes: ["appPassword"],
    oauthSupported: false,
    authHelpUrl: "https://support.apple.com/102654",
    requiresRfc2971Id: false,
    setupHint:
      "请前往 Apple 账户（account.apple.com）开启双重认证并生成 App 专用密码，请勿直接填写 Apple ID 登录密码。",
    badgeText: "App 专用密码",
  },
  {
    providerId: "custom",
    title: "企业邮 & 其他 IMAP",
    subtitle: "自建 / 阿里 / 飞书 / 腾讯企业邮",
    region: "custom",
    domainHint: "",
    defaultEmailPlaceholder: "name@company.com",
    imapHost: "",
    imapPort: 993,
    smtpHost: "",
    smtpPort: 465,
    recommendedAuth: "basicTls",
    supportedAuthModes: ["appPassword", "basicTls"],
    oauthSupported: false,
    authHelpUrl: null,
    requiresRfc2971Id: false,
    setupHint:
      "支持任意标准 IMAP/SMTP TLS 邮局与企业邮箱。请填写完整邮箱地址并在下方核对 IMAP/SMTP 主机与端口。",
    badgeText: "自定义 TLS",
  },
];

export function getProviderPresetById(
  providerId: string | null | undefined,
): ProviderPreset | null {
  if (!providerId) {
    return null;
  }
  return (
    PROVIDER_QUICK_PRESETS.find((preset) => preset.providerId === providerId) ?? null
  );
}

const PRESET_DOMAIN_ALIASES: Record<string, ReadonlySet<string>> = {
  gmail: new Set(["gmail.com", "googlemail.com"]),
  outlook: new Set([
    "outlook.com",
    "hotmail.com",
    "live.com",
    "msn.com",
    "office365.com",
  ]),
  qq: new Set(["qq.com", "foxmail.com"]),
  netease_163: new Set(["163.com", "126.com", "yeah.net"]),
  icloud: new Set(["icloud.com", "me.com", "mac.com"]),
};

export function doesPresetMatchEmail(
  preset: ProviderPreset | null,
  normalizedEmail: string,
): boolean {
  if (!preset) {
    return false;
  }
  const atIndex = normalizedEmail.lastIndexOf("@");
  if (atIndex < 0) {
    return true;
  }
  const domain = normalizedEmail.slice(atIndex + 1).trim();
  if (!domain || !domain.includes(".")) {
    return true;
  }
  if (preset.providerId === "custom") {
    return true;
  }
  const aliases = PRESET_DOMAIN_ALIASES[preset.providerId];
  return aliases ? aliases.has(domain) : domain === preset.domainHint;
}

export function getSafeHelpUrl(url: string | null | undefined): string | null {
  if (!url || typeof url !== "string") {
    return null;
  }
  const trimmed = url.trim();
  if (!trimmed) {
    return null;
  }
  try {
    const parsed = new URL(trimmed);
    return parsed.protocol === "https:" ? parsed.toString() : null;
  } catch {
    return null;
  }
}

export function getAuthModeChoiceLabel(authMode: AccountAuthMode): string {
  switch (authMode) {
    case "oauth2Pkce":
      return "OAuth2 浏览器授权";
    case "appPassword":
      return "客户端授权码 / 应用密码";
    case "basicTls":
      return "邮箱密码 (TLS)";
  }
}

export interface SecretFieldCopy {
  label: string;
  placeholder: string;
  guidanceTitle: string;
  guidanceText: string;
}

export function getSecretFieldCopy(
  providerId: string | undefined,
  authMode: AccountAuthMode,
  setupHint?: string,
): SecretFieldCopy {
  if (authMode === "basicTls") {
    return {
      label: "邮箱密码",
      placeholder: "输入邮箱登录密码或企业邮专用密码（提交后立即清空）",
      guidanceTitle: "TLS 账密连接说明",
      guidanceText:
        setupHint ||
        "若企业邮局启用了安全登录或二次验证，请优先确认是否需要使用客户端专用密码。",
    };
  }

  if (providerId === "qq") {
    return {
      label: "客户端授权码",
      placeholder: "输入 16 位 QQ 邮箱授权码（提交后立即清空）",
      guidanceTitle: "QQ 邮箱授权码专项提示",
      guidanceText:
        "请填写 16 位邮箱授权码，而非 QQ 登录密码。可在 QQ 邮箱网页端「设置 → 账户 → POP3/IMAP/SMTP」生成。",
    };
  }

  if (
    providerId === "netease_163" ||
    providerId === "netease_126" ||
    providerId === "netease_yeah"
  ) {
    return {
      label: "客户端授权码",
      placeholder: "输入 16 位网易邮箱客户端授权密码（提交后立即清空）",
      guidanceTitle: "网易邮箱客户端授权密码提示",
      guidanceText:
        "请填写 16 位客户端授权密码（非网页登录密码）。Tuulik 已自动启用 RFC 2971 IMAP ID 握手兼容。",
    };
  }

  if (providerId === "icloud") {
    return {
      label: "应用专用密码",
      placeholder: "输入 xxxx-xxxx-xxxx-xxxx 格式 Apple App 专用密码",
      guidanceTitle: "iCloud App 专用密码提示",
      guidanceText:
        "请前往 Apple 账户「登录与安全性 → App 专用密码」生成独立密码，请勿直接使用 Apple ID 主密码。",
    };
  }

  if (providerId === "gmail" || providerId === "outlook") {
    return {
      label: "应用专用密码",
      placeholder: "输入 16 位应用专用密码（提交后立即清空）",
      guidanceTitle:
        providerId === "gmail"
          ? "Gmail 应用专用密码说明"
          : "Outlook 应用密码说明",
      guidanceText:
        setupHint ||
        "请在账号安全设置中开启两步验证并生成 16 位应用专用密码。",
    };
  }

  return {
    label: "客户端授权码",
    placeholder: "输入 16 位 IMAP/SMTP 客户端授权码（提交后立即清空）",
    guidanceTitle: "客户端授权码说明",
    guidanceText:
      setupHint ||
      "请前往邮箱网页端开启 IMAP/SMTP 服务，并填写生成的客户端授权码或应用专用密码。",
  };
}
