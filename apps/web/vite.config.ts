import { fileURLToPath, URL } from "node:url";
import antiSlop from "@buildkitgg/oxlint-plugin-anti-slop/recommended";
import tailwindcss from "@tailwindcss/vite";
import { tanstackStart } from "@tanstack/react-start/plugin/vite";
import viteReact from "@vitejs/plugin-react";
import { defineConfig, lazyPlugins } from "vite-plus";

export default defineConfig({
  fmt: {
    ignorePatterns: [
      "dist/**",
      ".output/**",
      ".tanstack/**",
      "src/routeTree.gen.ts",
      "src/components/ui/**",
      "src/lib/options.ts",
      "src/lib/utils.ts",
      "src/lib/animated-icons.tsx",
      "src/hooks/use-animated-icon.ts",
      "src/hooks/use-mobile.ts",
      "src/locales/**",
      "pnpm-lock.yaml",
    ],
  },
  lint: {
    extends: [antiSlop],
    plugins: ["oxc", "typescript", "unicorn"],
    categories: {
      correctness: "warn",
    },
    env: {
      builtin: true,
    },
    ignorePatterns: [
      "dist/**",
      ".output/**",
      ".tanstack/**",
      "node_modules/**",
      "src/routeTree.gen.ts",
      "src/components/ui/**",
      "src/lib/options.ts",
      "src/lib/utils.ts",
      "src/lib/animated-icons.tsx",
      "src/hooks/use-animated-icon.ts",
      "src/hooks/use-mobile.ts",
    ],
    rules: {
      "no-array-constructor": "error",
      "no-unused-expressions": "error",
      "typescript/no-explicit-any": "error",
      "typescript/ban-ts-comment": "error",
      "vite-plus/prefer-vite-plus-imports": "error",
    },
    overrides: [
      {
        files: ["**/*.ts", "**/*.tsx", "**/*.mts", "**/*.cts"],
        rules: {
          "no-var": "error",
          "prefer-const": "error",
          "prefer-rest-params": "error",
          "prefer-spread": "error",
        },
      },
      {
        files: ["src/**/*.{ts,tsx}"],
        env: {
          browser: true,
          es2022: true,
        },
        plugins: ["react"],
        rules: {
          "no-unused-vars": [
            "error",
            {
              argsIgnorePattern: "^_",
              varsIgnorePattern: "^_",
            },
          ],
          "react/rules-of-hooks": "error",
          "react/exhaustive-deps": "warn",
          "react/only-export-components": [
            "warn",
            {
              allowConstantExport: true,
              allowExportNames: ["Route", "getRouter", "useTheme", "useTuulikTransport"],
            },
          ],
        },
      },
      {
        files: ["src/routes/**/*.{ts,tsx}"],
        plugins: ["react"],
        rules: {
          "react/only-export-components": "off",
        },
      },
      {
        files: ["public/**/*.js"],
        env: {
          browser: true,
          es2022: true,
        },
      },
      {
        files: ["scripts/**/*.mjs", "vite.config.ts", "x18n.config.ts"],
        env: {
          es2022: true,
          node: true,
        },
      },
    ],
    options: {
      typeAware: true,
      typeCheck: true,
    },
    jsPlugins: [
      {
        name: "vite-plus",
        specifier: "vite-plus/oxlint-plugin",
      },
    ],
  },
  staged: {
    "*": "vp check --fix",
  },
  test: {
    environment: "happy-dom",
    globals: true,
    setupFiles: ["./src/test/setup.ts"],
    include: ["src/**/*.test.{ts,tsx}"],
    css: false,
    testTimeout: 30_000,
  },
  resolve: {
    alias: {
      "@": fileURLToPath(new URL("./src", import.meta.url)),
    },
  },
  server: {
    port: 1420,
    strictPort: true,
  },
  preview: {
    port: 1420,
    strictPort: true,
  },
  plugins: lazyPlugins(() => [
    tailwindcss(),
    tanstackStart({
      spa: {
        enabled: true,
        prerender: {
          enabled: true,
          outputPath: "/index.html",
          crawlLinks: false,
        },
      },
    }),
    viteReact(),
  ]),
});
