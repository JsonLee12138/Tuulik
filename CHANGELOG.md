# Changelog

All notable changes to Tuulik are documented in this file.

## [1.4.1-beta.4] - 2026-12-25

### Features

- Add a one-click "Copy AI setup prompt" (`复制配置提示词`) action on the MCP Integrations settings page (`apps/web/src/lib/mcp-prompt.ts`, `McpSettingsPanel`) with `zh-CN` / `en` / `ja` / `ko` localization and JSON-escaped stdio `mcpServers` config so external AI assistants can configure Tuulik MCP directly without invoking a CLI installer.

### Improvements

- Upgrade `ai-dock` from `0.2.0` to `0.2.1` and bump workspace Rust toolchain/MSRV from `1.97` to `1.100.1`; align MCP integration client paths (`agy`, `trae`, `codebuddy`, `kimi`, `cline`, `opencode.jsonc`) and split desktop `WorkBuddy` (`ProvisionTarget::app("workbuddy")`) from `CodeBuddy`.

## [1.4.1-beta.3] - 2026-12-25

### Features

- Add full Japanese (`ja`) and Korean (`ko`) UI locales across all 13 web i18n namespaces, `x18n` checks, General Settings language selector, system locale normalization, and BCP 47 time formatting (`#1`).

### Fixes

- Preserve localized Japanese (Kanji) error fallback messages in sync and cleanup error formatters instead of discarding them to generic fallbacks (`formatUserFacingSyncError`, `formatCleanupError`).

## [1.4.1-beta.2] - 2026-12-24

### Improvements

- Hydrate rich read-time `payloadPreview` metadata across all approval kinds in `tuulik-core` (`highRiskRuleChange`, `highRiskUnsubscribe`, `expungeMessages`, `bulkCrossCategoryDelete`, `updateCategory`, `deleteCategory`, and `sendEmail`) so existing queued proposals display resolved category names/colors, urgency diffs, rule hit/correction stats, risk reasons, and real sample emails without requiring DB migrations or breaking dedup/cooldown.
- Upgrade `ActionConfirmPreview` and `ApprovalReviewView` with localized human-readable titles, structured match/effect/reason blocks, `List-Id` name/address splitting, accurate scope badges, context-aware non-batch/non-destructive banners, collapsible reviewer notes, and full `zh-CN` / `en` localization.
- Add cross-window `focus_message_in_main_window` Tauri command and `NotificationNavigationProvider.navigateToMessage` so clicking any sample email in an approval card jumps directly to that message in the workbench (both in-app dialog and standalone `approval-review` window).

### Fixes

- Fix `highRiskUnsubscribe` approval preview missing `fromEmail` for monthly distillation `suggest_unsub` payloads (`senderEmail`).
- Build macOS `x86_64` release artifacts natively on `macos-15-intel` (`1ed1489`).

## [1.4.1-beta.1] - 2026-12-23

### Features

- Add MCP `send_email` tool with ADR-002 L3 human approval and lock-free SMTP dispatch.
- Add persisted A2UI card action state (`actionState` / `alreadyExecuted`) with backend idempotency, atomic undo rollback in `BEGIN IMMEDIATE` transactions, terminal action-button hiding, and `/_tuulik` data model projection.
- Add shared `ActionConfirmPreview`, direct A2UI `ActionConfirm` execution (`confirmedInUi: true`), tolerant `send_email` parameter normalization, and inline `AI 修复` repair flow for failed/unsupported A2UI components (PII-scrubbed Sentry reporting, local `audit_logs` lessons, and automatic repair turn).
- Add dedicated `approval-review` window with direct native RPCs, unified `--read-only` MCP handling via `ai-dock`, and cross-window `tuulik://approvals-resolved` sync to refresh the main StatusBar badge and tray tooltip immediately.
- Add IME composition `Enter` guards in `Input` / `Textarea` (including macOS WKWebView `keyCode === 229` and same-tick `compositionend` races).
- Relax A2UI v1.0 catalog validation, add basic view components (`a2ui-basic-views.tsx`), and remove default `max_output_tokens` caps for assistant and translation calls.

### Fixes

- Remove the duplicate top-right "关闭窗口" button in the dedicated `approval-review` window (relying on native OS window controls).
- Fix main window StatusBar `待审批` badge staying stale after resolving approvals in the standalone `approval-review` window.
- Handle permanently deleted (expunged) selected messages gracefully in the reading pane: stop retrying not-found reads, fall back to the first remaining message, or display an empty state when no messages remain.
- Fix empty `<p></p>` HTML MIME generation on send (`build_compose_rfc5322`) and add visible-content HTML fallback (`html_has_visible_content`) on read so empty-shell HTML renders as plain text.
- Fix macOS 27 release bundle failure (`error[E0463]: can't find crate for zerofrom_derive`) by setting `CARGO_PROFILE_RELEASE_BUILD_OVERRIDE_STRIP=none` in `xtask/src/bundle.rs`.

### Improvements

- Publish `site/releases.json` to Cloudflare R2 on release and schedule (`e7d335f`).

## [1.4.0] - 2026-12-22

### Features

- Smart AI Assistant dock & panel: draggable right-edge dock (`interact.js`), session restore and history popover, Markdown rendering, prompt attachments with image preview, quick suggestions, chain-of-thought pairing, soft-rollback and scroll-to-bottom control, and a minimized running status popover.
- A2UI v1.0 & Tuulik catalog: `StatusBadge` (with `Badge` alias), `EmailCard`, `ActionConfirm`, `RuleForm`, and `OtpChip` components with deterministic recursive tree flattening (preserving templates and business IDs) and silent degradation on validation errors.
- Threaded email reading, smart OTP folding, and background AI translation: Gmail-style reply threads combining sent and received messages, sender avatars, configurable OTP display masking (copy-safe in UI, redacted in MCP), and background AI translation with a localized target language selector.
- Interactive cross-page Onboarding Tour v2: 9-step playable spotlight tour spanning the workbench and AI Settings (explaining Decision vs. Generative model roles), live in-tour control interaction with Pause & Resume across blocking dialogs, AI Assistant trials, and manual navigation, dual-state cold-start translation preview, `⌘K` Command Palette replay entry, and storage migration to `tuulik.onboardingTour.v2`.
- AI CLI and ACP login status detection with guided authentication flow in Settings.
- Unified diagnostics and Sentry error reporting: single Rust egress in `tuulik-app` (`ureq`/`rustls`) with PII scrubbing, allowlisted event codes, rate limiting, a Privacy toggle (Schema V23, enabled by default), local `.env` injection in `build.rs`, and CI/CD dotenv isolation with `apps/web/dist` secret scanning.

### Fixes

- Fix WKWebView spinner stutter by removing `content-visibility: auto` / `contain-content` from `MessageScroller` and hardening `.animate-spin` with GPU-composited `tuulik-spin` keyframes.

## [1.3.1-beta.2] - 2026-12-19

### Improvements

- Trigger the `tuulik-site` Cloudflare Deploy Hook (`SITE_DEPLOY_HOOK`) at the end of `.github/workflows/release.yml` after GitHub Release publication and R2 upload so static website assets stay in sync automatically.

## [1.3.1-beta.1] - 2026-12-19

### Improvements

- Optimize CI and Release workflows: set `CARGO_INCREMENTAL=0`, lower `[profile.dev]` `opt-level` to `0`, remove redundant `check-core` / `rustfmt` / pre-build `cargo test` work, parallelize macOS `aarch64` and `x86_64` release builds, add `tuulik --version` release smoke checks, pin `wrangler@4.176.0`, and enforce `cargo-machete` in Linux CI.
- Consolidate 18 Rust integration test binaries into 5, extract `TestDaemonHarness` in `tuulik-app`, and simplify/parallelize `apps/web` tests (42 -> 41 files, 289 -> 234 tests, -4,111 test LOC) while preserving contract and security invariants.
- Enforce `/rust-lint` workspace quality gates (`dead_code`, `unreachable_pub`, `unfulfilled_lint_expectations`, anti-slop `unwrap`/`expect`/`panic`/`todo`/`unimplemented`/`dbg_macro`/`wildcard_imports`/`indexing_slicing`, `#[expect(..., reason = "...")]`-only suppressions, `clippy.toml` test allowances, and `lefthook.yml`), removing 98 stale lint suppressions, 275 production indexing/slicing sites, and unused `tuulik-mail` dev-dependency `tempfile`.

### Fixes

- Detect partial `BufReader` IDLE lines and synchronize IDLE interrupt tests in `tuulik-mail` (`c61ffaf`).

## [1.3.0] - 2026-12-18

### Features

- Add the reusable tri-platform signed self-update crate (`r-updater`) and in-app Software Updates experience (`tuulik-app` updater commands, Schema V20 `update_settings`, General Settings update card, and workbench update dialog) with strict Ed25519 manifest verification, streaming SHA-256 checks, GitHub Releases fallback, and opt-in Beta prerelease channel semantics where newer stable releases supersede beta builds.
- Add a zero-dependency local System 2 LLM runtime (`local_llm_manager` + `LocalLlmBridge`) powered by prebuilt `llama-server` and 3-tier `Qwen3.5` GGUF presets (`0.8B` Lite / `2B` Balanced / `4B` Pro) with resumable ModelScope, HF-Mirror, and HuggingFace downloads, SHA-256 verification, lazy on-demand startup, idle memory unload, and `localLlm` as the default generative AI provider.
- Wire `TUULIK_UPDATE_BASE_URL` and `TUULIK_UPDATE_PUBLIC_KEY` into Linux, macOS, and Windows release builds in `.github/workflows/release.yml`.

### Improvements

- Reorganize Settings navigation into grouped sections (`Workspace`, `Intelligence`, `Triage & Governance`), streamline General Settings into Appearance, Reading & Privacy, Software Updates, and System & Maintenance sections, and upgrade Base UI primitives (`combobox`, `select`, `command`, `alert-dialog`, `collapsible`, `spinner`, `tag`), scroll-fade styling, and `@animateicons/react` animated icons across the workbench and settings UI.
- Migrate `apps/web` to Vite+ (`vp check`, `@buildkitgg/oxlint-plugin-anti-slop`, and `knip`), remove ESLint and unused frontend exports/files, switch Vitest from `jsdom` to `happy-dom`, and simplify redundant/brittle frontend tests.

### Fixes

- Fix Windows Clippy `clippy::missing_const_for_fn` failure in `tuulik-daemon::local_llm_manager::set_executable_if_unix` by splitting Unix and non-Unix implementations, and handle Intel macOS (`x86_64`) without prebuilt `llama-server` archives gracefully in `local_llm_manager` unit tests.
- Fix flaky macOS `sync_supervisor_e2e` mock IMAP test race by tracking `INBOX_DONE` with a shared `AtomicBool` across accepted TCP connections.
- Update `@jolio` Toast and Tooltip UI primitives (`DEFAULT_DESCRIPTION_MAX_LINES = 3`, text wrapping, overflow containment, tooltip `z-[150]` layering) and prevent OAuth unit tests from triggering real OS browser opens.
- Update `.github/workflows/ci.yml` and `.github/workflows/release.yml` to run `pnpm@12`, `pnpm check`, and `pnpm knip` matching `apps/web/pnpm-lock.yaml`, and increase Vitest timeout headroom to `30_000` ms.

## [1.2.1] - 2026-12-17

### Fixes

- Add `"create": false` to `packaging/tauri/tauri.dev.conf.json` and `packaging/tauri/tauri.stable.conf.json` so bundled desktop builds do not auto-create `main` before `build_main_window` attaches `on_navigation` and `on_new_window` external-link interception hooks.
- Expand zero-script email link detection and normalization across HTML and plain-text views (protocol-relative `//`, `www.` domains, bare URLs and email addresses in text nodes, `href` whitespace cleanup, `<button>`/`<form>` wrapper preservation, `<map>`/`<area>` image maps, clickable plain-text reader links, and `Cache-Control: no-store` on `tuulik-mail://`).

### Features

- Add a "Clear Message Cache & Resync" (`reset_message_cache`) action in General Settings to reset sync checkpoints (preserving `__absent__:` sentinels and triage metadata) and re-fetch/re-sanitize cached emails on demand.

## [1.2.0] - 2026-12-16

### Features

- Migrate generative AI Direct API (`AdkRuntime`), local AI CLI (`CliRuntime`), ACP agents (`AcpRuntime`), local tool detection, and MCP/Skills provisioning (`EnvProvisioner`) to `ai-dock 0.2.0`.
- Filter AI CLI, ACP, and MCP settings lists to show only locally installed/detected tools plus Custom, keeping an active legacy preset visible only when already selected.
- Upgrade ACP settings with dynamic model discovery and selection (`list_acp_models`), permission policies (`denyAll` / `allowReadOnly` / `allowAll`), test event dispatch (`send_acp_test_event`) with output preview, collapsible advanced launch settings, and Schema V19 (`acp_config.model`, `acp_config.permission_policy`).
- Add an external link confirmation dialog, configurable external link action preference (`ask` / `open` / `copy`) in General Settings, and `mailto:` support for safe OS URL opening.

### Improvements

- Reject `--model` / `-m` flags in AI CLI extra arguments across backend validation (`is_cli_model_flag`) and frontend settings UI so model selection is managed solely by the dedicated model selector.

## [1.1.0] - 2026-12-12

### Features

- Upgrade zero-script email rendering with `cssparser`-backed `<style>` & inline CSS sanitization, expanded safe HTML tags/attributes, and tracking-pixel hiding class detection while keeping `script-src 'none'`.
- Sync application light/dark theme to `tuulik-mail://` using a light paper card canvas for HTML emails in dark mode and native dark/light styling for plain-text emails.
- Inline raster `cid:` images (`png`/`jpeg`/`gif`/`webp`/`bmp`, <= 512 KiB/image, <= 2 MiB/message) during RFC 5322 parsing and omit inlined parts from the attachment bar.
- Enable zero-script external link opening (`target="_blank"`, `rel="noopener noreferrer"`, native `title` URL preview, `allow-popups allow-popups-to-escape-sandbox`, and Tauri `on_new_window`/`on_navigation` guards).
- Add one-time Schema V18 sync checkpoint reset with silent existing-UID re-sync filtering so previously cached emails refresh HTML styles and inline images without duplicate notifications or re-triage.

### Fixes

- Remove `body { word-break: break-word; }` from the email wrapper stylesheet so multi-column HTML table layouts render without collapsing.

## [1.0.0] - 2026-12-11

### Features

- Ship the first stable **Tuulik 1.0.0** release featuring the 6-crate cross-platform Rust architecture, headless `tuulik-daemon` background sync, Tauri v2 + React 19 desktop shell, Wind-Chime 3-tier notifications, `L0`/`L1`/`L2` hybrid AI classification pipeline, MCP stdio server, and global/China IMAP/SMTP/OAuth2 provider support.
- Support editable AI distillation prompt overrides with a Lexical rich-text prompt editor and content-first `[CUSTOM]` category priority in `L2` prompt construction.
- Add an interactive workbench onboarding tour and surface batch AI triage failure/warning notifications via UI toasts.
- Add automated release-notes extraction, Ed25519-signed release manifests (`manifest.json` + `manifest.json.sig`), and Cloudflare R2 edge distribution with one-line `install.sh` / `install.ps1` installers (`tuulik-updates.jsonlee12138.com`).

### Fixes

- Switch generative AI direct API calls to SSE/NDJSON streaming with a `60s` connect timeout and `300s` per-read idle watchdog, omit implicit `max_tokens` caps for reasoning/self-hosted models, and apply a unified `RetryPolicy` that honors `Retry-After` without retrying `504` or `300s` read stalls.
- Separate deterministic email body cleaning from AI inference with a versioned Schema V17 clean-body cache (`triage_body_clean`), HTML fallback extraction, and long tracking URL collapsing.
- Make batch `L2` failures non-destructive so failed runs never overwrite existing classifications or pollute `analysis_records`, and bisect `ResponseTruncated` / `InvalidResponse` batches instead of dropping messages.
- Refine browser OAuth2 authorization, IMAP parsing/mutations, and desktop notification delivery polish.

### Improvements

- Reorganize legacy sprint-named DTO modules and integration test suites into clean business-domain modules across `tuulik-core`, `tuulik-daemon`, `tuulik-mail`, and `apps/web`.

## [0.1.0-beta.4] - 2026-12-09

### Fixes

- Keep Lexical compose toolbar tooltips non-blocking on single click.
- Include `msn.com` in mock Outlook provider detection and regression coverage.

## [0.1.0-beta.3] - 2026-12-09

### Fixes

- Make the Lexical compose editor responsive with instant toolbar feedback.
- Preserve user data across beta migration and ad-hoc macOS upgrades, and improve cross-platform `acp`, `mcp_install`, and daemon test stability.

## [0.1.0-beta.2] - 2026-12-08

### Features

- Add Lexical rich-text email compose, `Laya` ONNX local triage, MCP client installers, unified beta install identity with stable `tuulik` channels, and UI polish.

## [0.1.0-beta.1] - 2026-12-08

### Features

- Initial public beta release of Tuulik desktop app, headless daemon, CLI (`tuulik`), and MCP server.
