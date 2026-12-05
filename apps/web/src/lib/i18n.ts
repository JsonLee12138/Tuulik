import i18next, { type Resource } from "i18next";
import { initReactI18next } from "react-i18next";

export const SUPPORTED_LOCALES = ["zh-CN", "en"] as const;
export type SupportedLocale = (typeof SUPPORTED_LOCALES)[number];

export const DEFAULT_LOCALE: SupportedLocale = "zh-CN";
export const LANGUAGE_STORAGE_KEY = "tuulik.locale";

type LocaleModule = Record<string, unknown> | { default?: Record<string, unknown> };

const localeModules = import.meta.glob<LocaleModule>("../locales/*/*.json", {
  eager: true,
});

function buildLocaleResources(): { resources: Resource; namespaces: string[] } {
  const resources: Resource = {};
  const namespaceSet = new Set<string>();

  for (const [modulePath, mod] of Object.entries(localeModules)) {
    const match = /\.\.\/locales\/([^/]+)\/([^/]+)\.json$/.exec(modulePath);
    if (!match) {
      continue;
    }
    const locale = match[1];
    const namespace = match[2];
    if (!locale || !namespace) {
      continue;
    }
    const payload =
      mod && typeof mod === "object" && "default" in mod && mod.default
        ? mod.default
        : (mod as Record<string, unknown>);
    resources[locale] ??= {};
    resources[locale][namespace] = payload;
    namespaceSet.add(namespace);
  }

  return {
    resources,
    namespaces: Array.from(namespaceSet).sort(),
  };
}

export function normalizeSupportedLocale(raw: string | null | undefined): SupportedLocale {
  if (!raw) {
    return DEFAULT_LOCALE;
  }
  const trimmed = raw.trim();
  if (trimmed === "en" || trimmed.toLowerCase().startsWith("en-")) {
    return "en";
  }
  if (trimmed === "zh-CN" || trimmed.toLowerCase().startsWith("zh")) {
    return "zh-CN";
  }
  return DEFAULT_LOCALE;
}

export function readStoredLanguage(): SupportedLocale {
  if (typeof window === "undefined") {
    return DEFAULT_LOCALE;
  }
  try {
    return normalizeSupportedLocale(window.localStorage.getItem(LANGUAGE_STORAGE_KEY));
  } catch {
    return DEFAULT_LOCALE;
  }
}

export function applyDocumentLanguage(locale: SupportedLocale): void {
  if (typeof document === "undefined") {
    return;
  }
  document.documentElement.lang = locale;
}

export function setAppLanguage(next: SupportedLocale): SupportedLocale {
  const normalized = normalizeSupportedLocale(next);
  if (typeof window !== "undefined") {
    try {
      window.localStorage.setItem(LANGUAGE_STORAGE_KEY, normalized);
    } catch {
      // Ignore restricted storage environments.
    }
  }
  applyDocumentLanguage(normalized);
  if (i18n.language !== normalized) {
    void i18n.changeLanguage(normalized);
  }
  return normalized;
}

const { resources, namespaces } = buildLocaleResources();
const initialLocale = readStoredLanguage();

export const i18n = i18next.createInstance();

void i18n.use(initReactI18next).init({
  resources,
  lng: initialLocale,
  fallbackLng: DEFAULT_LOCALE,
  defaultNS: "common",
  ns: namespaces.length > 0 ? namespaces : ["common"],
  interpolation: {
    escapeValue: false,
  },
  react: {
    useSuspense: false,
  },
});

applyDocumentLanguage(initialLocale);

i18n.on("languageChanged", (lng) => {
  applyDocumentLanguage(normalizeSupportedLocale(lng));
});

export default i18n;
