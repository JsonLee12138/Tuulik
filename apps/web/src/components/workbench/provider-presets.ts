import { i18n } from "@/lib/i18n";
import type { AccountAuthMode, ProviderRegion } from "@/services/transport";

export interface ProviderPreset {
  providerId: string;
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
  oauthHelpUrl: string | null;
  requiresRfc2971Id: boolean;
}

export interface LocalizedProviderPresetCopy {
  title: string;
  subtitle: string;
  badgeText: string;
  setupHint: string;
}

export const PROVIDER_QUICK_PRESETS: ReadonlyArray<ProviderPreset> = [
  {
    providerId: "gmail",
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
    authHelpUrl: "https://support.google.com/mail/answer/185833",
    oauthHelpUrl: "https://console.cloud.google.com/auth/clients",
    requiresRfc2971Id: false,
  },
  {
    providerId: "outlook",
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
      "https://support.microsoft.com/en-us/office/modern-authentication-methods-now-needed-to-continue-syncing-outlook-email-in-non-microsoft-email-apps-c5d65390-9676-4763-b41f-d7986499a90d",
    oauthHelpUrl: "https://entra.microsoft.com/",
    requiresRfc2971Id: false,
  },
  {
    providerId: "qq",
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
    authHelpUrl:
      "https://wx.mail.qq.com/list/readtemplate?name=app_intro.html#/agreement/authorizationCode",
    oauthHelpUrl: null,
    requiresRfc2971Id: false,
  },
  {
    providerId: "netease_163",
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
      "https://help.mail.163.com/faqDetail.do?code=d7a5dc8471cd0c0e8b4b8f4f8e49998b374173cfe9171305fa1ce630d7f67ac2cda80145a1742516",
    oauthHelpUrl: null,
    requiresRfc2971Id: true,
  },
  {
    providerId: "icloud",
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
    authHelpUrl: "https://support.apple.com/en-us/102654",
    oauthHelpUrl: null,
    requiresRfc2971Id: false,
  },
  {
    providerId: "custom",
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
    oauthHelpUrl: null,
    requiresRfc2971Id: false,
  },
];

export function getLocalizedProviderPresetCopy(
  providerId: string,
): LocalizedProviderPresetCopy {
  switch (providerId) {
    case "gmail":
      return {
        title: i18n.t("dialogs:addAccount.presets.items.gmail.title"),
        subtitle: i18n.t("dialogs:addAccount.presets.items.gmail.subtitle"),
        badgeText: i18n.t("dialogs:addAccount.presets.items.gmail.badge"),
        setupHint: i18n.t("dialogs:addAccount.presets.items.gmail.setupHint"),
      };
    case "outlook":
      return {
        title: i18n.t("dialogs:addAccount.presets.items.outlook.title"),
        subtitle: i18n.t("dialogs:addAccount.presets.items.outlook.subtitle"),
        badgeText: i18n.t("dialogs:addAccount.presets.items.outlook.badge"),
        setupHint: i18n.t("dialogs:addAccount.presets.items.outlook.setupHint"),
      };
    case "qq":
      return {
        title: i18n.t("dialogs:addAccount.presets.items.qq.title"),
        subtitle: i18n.t("dialogs:addAccount.presets.items.qq.subtitle"),
        badgeText: i18n.t("dialogs:addAccount.presets.items.qq.badge"),
        setupHint: i18n.t("dialogs:addAccount.presets.items.qq.setupHint"),
      };
    case "netease_163":
      return {
        title: i18n.t("dialogs:addAccount.presets.items.netease_163.title"),
        subtitle: i18n.t("dialogs:addAccount.presets.items.netease_163.subtitle"),
        badgeText: i18n.t("dialogs:addAccount.presets.items.netease_163.badge"),
        setupHint: i18n.t("dialogs:addAccount.presets.items.netease_163.setupHint"),
      };
    case "icloud":
      return {
        title: i18n.t("dialogs:addAccount.presets.items.icloud.title"),
        subtitle: i18n.t("dialogs:addAccount.presets.items.icloud.subtitle"),
        badgeText: i18n.t("dialogs:addAccount.presets.items.icloud.badge"),
        setupHint: i18n.t("dialogs:addAccount.presets.items.icloud.setupHint"),
      };
    case "custom":
    default:
      return {
        title: i18n.t("dialogs:addAccount.presets.items.custom.title"),
        subtitle: i18n.t("dialogs:addAccount.presets.items.custom.subtitle"),
        badgeText: i18n.t("dialogs:addAccount.presets.items.custom.badge"),
        setupHint: i18n.t("dialogs:addAccount.presets.items.custom.setupHint"),
      };
  }
}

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
    return parsed.protocol === "https:" || parsed.protocol === "http:"
      ? parsed.toString()
      : null;
  } catch {
    return null;
  }
}

export function getAuthModeChoiceLabel(authMode: AccountAuthMode): string {
  switch (authMode) {
    case "oauth2Pkce":
      return i18n.t("dialogs:addAccount.authChoices.oauth2Pkce");
    case "appPassword":
      return i18n.t("dialogs:addAccount.authChoices.appPassword");
    case "basicTls":
      return i18n.t("dialogs:addAccount.authChoices.basicTls");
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
      label: i18n.t("dialogs:addAccount.secretFields.basicTls.label"),
      placeholder: i18n.t("dialogs:addAccount.secretFields.basicTls.placeholder"),
      guidanceTitle: i18n.t("dialogs:addAccount.secretFields.basicTls.guidanceTitle"),
      guidanceText:
        setupHint ||
        i18n.t("dialogs:addAccount.secretFields.basicTls.guidanceText"),
    };
  }

  if (providerId === "qq") {
    return {
      label: i18n.t("dialogs:addAccount.secretFields.qq.label"),
      placeholder: i18n.t("dialogs:addAccount.secretFields.qq.placeholder"),
      guidanceTitle: i18n.t("dialogs:addAccount.secretFields.qq.guidanceTitle"),
      guidanceText: i18n.t("dialogs:addAccount.secretFields.qq.guidanceText"),
    };
  }

  if (
    providerId === "netease_163" ||
    providerId === "netease_126" ||
    providerId === "netease_yeah"
  ) {
    return {
      label: i18n.t("dialogs:addAccount.secretFields.netease.label"),
      placeholder: i18n.t("dialogs:addAccount.secretFields.netease.placeholder"),
      guidanceTitle: i18n.t("dialogs:addAccount.secretFields.netease.guidanceTitle"),
      guidanceText: i18n.t("dialogs:addAccount.secretFields.netease.guidanceText"),
    };
  }

  if (providerId === "icloud") {
    return {
      label: i18n.t("dialogs:addAccount.secretFields.icloud.label"),
      placeholder: i18n.t("dialogs:addAccount.secretFields.icloud.placeholder"),
      guidanceTitle: i18n.t("dialogs:addAccount.secretFields.icloud.guidanceTitle"),
      guidanceText: i18n.t("dialogs:addAccount.secretFields.icloud.guidanceText"),
    };
  }

  if (providerId === "gmail") {
    return {
      label: i18n.t("dialogs:addAccount.secretFields.gmail.label"),
      placeholder: i18n.t("dialogs:addAccount.secretFields.gmail.placeholder"),
      guidanceTitle: i18n.t("dialogs:addAccount.secretFields.gmail.guidanceTitle"),
      guidanceText:
        setupHint ||
        i18n.t("dialogs:addAccount.secretFields.gmail.guidanceText"),
    };
  }

  if (providerId === "outlook") {
    return {
      label: i18n.t("dialogs:addAccount.secretFields.outlook.label"),
      placeholder: i18n.t("dialogs:addAccount.secretFields.outlook.placeholder"),
      guidanceTitle: i18n.t("dialogs:addAccount.secretFields.outlook.guidanceTitle"),
      guidanceText:
        setupHint ||
        i18n.t("dialogs:addAccount.secretFields.outlook.guidanceText"),
    };
  }

  return {
    label: i18n.t("dialogs:addAccount.secretFields.default.label"),
    placeholder: i18n.t("dialogs:addAccount.secretFields.default.placeholder"),
    guidanceTitle: i18n.t("dialogs:addAccount.secretFields.default.guidanceTitle"),
    guidanceText:
      setupHint ||
      i18n.t("dialogs:addAccount.secretFields.default.guidanceText"),
  };
}
