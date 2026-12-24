import { defineConfig } from "@x18n/cli";

export default defineConfig({
  sourceLocale: "zh-CN",
  locales: ["zh-CN", "en", "ja", "ko"],
  presets: ["react-i18next"],
  resources: [
    {
      pattern: "src/locales/{locale}/{namespace}.json",
    },
  ],
  namespace: {
    default: "common",
  },
  usage: {
    include: ["src/**/*.{ts,tsx}"],
    exclude: ["src/**/*.test.{ts,tsx}", "src/routeTree.gen.ts"],
  },
  checks: {
    "missing-key": "error",
    "missing-translation": "error",
    "empty-translation": "error",
    "unused-key": "error",
    "placeholder-mismatch": "error",
  },
});
