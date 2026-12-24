import i18next, { type Resource } from "i18next";
import { initReactI18next } from "react-i18next";
import { isDataRecord, type DataRecord } from "@/lib/utils";

export const SUPPORTED_LOCALES = ["zh-CN", "en", "ja", "ko"] as const;

export type SupportedLocale = (typeof SUPPORTED_LOCALES)[number];

export type LanguagePreference = SupportedLocale | "system";

export const DEFAULT_LOCALE: SupportedLocale = "zh-CN";
const DEFAULT_LANGUAGE_PREFERENCE: LanguagePreference = "system";
const LANGUAGE_STORAGE_KEY = "tuulik.locale";

type LocaleModule = DataRecord | { default?: DataRecord };

interface BuiltLocaleResources {
  resources: Resource;
  namespaces: string[];
}

const localeModules = import.meta.glob<LocaleModule>("../locales/*/*.json", {
  eager: true,
});

function buildLocaleResources(): BuiltLocaleResources {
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

    const payload = isDataRecord(mod) && isDataRecord(mod.default) ? mod.default : mod;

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
  const lower = trimmed.toLowerCase();

  if (trimmed === "en" || lower.startsWith("en-")) {
    return "en";
  }

  if (trimmed === "ja" || lower.startsWith("ja-")) {
    return "ja";
  }

  if (trimmed === "ko" || lower.startsWith("ko-")) {
    return "ko";
  }

  if (trimmed === "zh-CN" || lower.startsWith("zh")) {
    return "zh-CN";
  }

  return DEFAULT_LOCALE;
}

/** Maps a UI locale onto a BCP 47 tag for `Intl` date/time formatting. */
export function toBcp47Locale(raw: string | null | undefined): string {
  switch (normalizeSupportedLocale(raw)) {
    case "en":
      return "en-US";
    case "ja":
      return "ja-JP";
    case "ko":
      return "ko-KR";
    default:
      return "zh-CN";
  }
}

function resolveSystemLocale(): SupportedLocale {
  if (typeof navigator === "undefined") {
    return DEFAULT_LOCALE;
  }

  const primary =
    Array.isArray(navigator.languages) && navigator.languages.length > 0
      ? navigator.languages[0]
      : navigator.language;

  return normalizeSupportedLocale(primary);
}

export function readLanguagePreference(): LanguagePreference {
  if (typeof window === "undefined") {
    return DEFAULT_LANGUAGE_PREFERENCE;
  }

  try {
    const raw = window.localStorage.getItem(LANGUAGE_STORAGE_KEY);

    if (!raw || raw.trim() === "" || raw === "system") {
      return DEFAULT_LANGUAGE_PREFERENCE;
    }

    return normalizeSupportedLocale(raw);
  } catch {
    return DEFAULT_LANGUAGE_PREFERENCE;
  }
}

export function readStoredLanguage(): SupportedLocale {
  const pref = readLanguagePreference();

  return pref === "system" ? resolveSystemLocale() : pref;
}

export function applyDocumentLanguage(locale: SupportedLocale): void {
  if (typeof document === "undefined") {
    return;
  }

  document.documentElement.lang = locale;
}

export function setAppLanguage(next: LanguagePreference): SupportedLocale {
  const pref: LanguagePreference = next === "system" ? "system" : normalizeSupportedLocale(next);
  const resolved: SupportedLocale = pref === "system" ? resolveSystemLocale() : pref;

  if (typeof window !== "undefined") {
    try {
      window.localStorage.setItem(LANGUAGE_STORAGE_KEY, pref);
    } catch {
      // Ignore restricted storage environments.
    }
  }

  applyDocumentLanguage(resolved);

  if (i18n.language !== resolved) {
    void i18n.changeLanguage(resolved);
  }

  return resolved;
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

if (typeof window !== "undefined") {
  window.addEventListener("languagechange", () => {
    if (readLanguagePreference() === "system") {
      const next = resolveSystemLocale();
      applyDocumentLanguage(next);

      if (i18n.language !== next) {
        void i18n.changeLanguage(next);
      }
    }
  });
}
