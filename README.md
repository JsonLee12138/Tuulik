# Tuulik

[![License: GPL-3.0](https://img.shields.io/badge/License-GPL--3.0-blue.svg)](./LICENSE)
[![Rust](https://img.shields.io/badge/Rust-2024%20Edition-orange.svg)](./Cargo.toml)
[![Tauri v2](https://img.shields.io/badge/Tauri-v2-24C8D8.svg)](./crates/tuulik-app)
[![MCP Server](https://img.shields.io/badge/MCP-stdio%20Server-black.svg)](./crates/tuulik-daemon)

**Quiet, privacy-first, cross-platform AI email client and headless Rust background daemon.**

Tuulik brings calm AI convenience to everyday email — keeping your inbox synced in the background with zero WebView idle overhead, surfacing only what truly matters right away, distilling repetitive noise into fast local rules, and exposing safe agent controls over MCP.

> **Status**: Stable release (`v1.0.0`). See [`CHANGELOG.md`](./CHANGELOG.md) for release notes and [`tuulik.jsonlee12138.com`](https://tuulik.jsonlee12138.com) for downloads.

### Quick Install

**macOS / Linux:**

```sh
curl -fsSL https://tuulik-updates.jsonlee12138.com/install.sh | sh
```

**Windows (PowerShell):**

```powershell
irm https://tuulik-updates.jsonlee12138.com/install.ps1 | iex
```

---

## Why "Tuulik"?

**Tuulik** (*wind chime / windmill*) captures how email notifications should feel: when the wind blows, it rings crisply only at the moment that matters — and leaves the rest of the noise in silence.

Instead of turning your inbox into a cloud-hosted SaaS subscription or flooding your screen with every promotional alert, Tuulik keeps your credentials and mail local by default and lets lightweight AI work quietly in the background for you.

---

## Key Features

- **Headless Rust Background Daemon (`tuulik-daemon`)**: Pure Rust background process with zero WebView memory overhead when the window is closed. Maintains persistent `IMAP IDLE` connections, sleep/wake recovery, and native OS tray & autostart integration across **macOS**, **Linux**, and **Windows**.
- **Wind-Chime 3-Tier Smart Notifications**:
  - **Instant**: OTPs, verification codes, security alerts, VIP senders, and high-priority mail delivered immediately.
  - **Digest**: Work updates, collaboration threads, and order notifications batched into calm summaries.
  - **Silent**: Newsletters, promotions, and routine broadcasts filed quietly without interrupting your day.
- **Hybrid Local-First AI & Multi-Layer Rule Distillation**:
  - Tiered decision pipeline (`L0` deterministic local rules → `L1` System 1 fast decision models such as `Laya` / `Jev` → `L2` generative AI APIs or local AI CLI).
  - Continuously distills repetitive senders and user corrections into zero-token local rules so accuracy improves while latency and API cost drop.
- **Global & China Mainstream Mail Providers**: First-class provider presets and protocol handling for **Gmail**, **Outlook**, **iCloud**, **Fastmail**, **NetEase (163/126)**, **QQ Mail**, **Alimail / DingTalk / Feishu**, **Sina**, and **139 Mail**, with local SQLite + FTS5 storage and OS Keychain credential protection (`keyring` + `zeroize`).
- **Safe Mark-and-Review Bulk Cleanup**: Preview, filter, protect whitelisted senders, and confirm before executing idempotent server-side cleanup.
- **Headless MCP Server for AI Agents**: Built-in `stdio` JSON-RPC 2.0 MCP server with 3-tier permissions and batched confirmation policy for high-risk actions, so AI agents can search, summarize, and assist safely without direct IMAP credentials.
- **Cross-Platform Reusable Core**: 100% GUI-free Rust core crates (`tuulik-core`, `tuulik-mail`, `tuulik-ai`) cleanly decoupled from the Tauri v2 + React 19 / TanStack Start SPA desktop shell — designed for future mobile targets.

---

## Architecture Overview

Tuulik is organized as a 6-crate Rust workspace paired with a pure-presentation web frontend:

| Layer | Path | Responsibility |
| --- | --- | --- |
| Core (Cross-Platform) | `crates/tuulik-core` | Domain models, `PlatformAdapters` traits, SQLite + FTS5 storage, `TuulikService` facade, MCP permissions & batched approval |
| Mail (Cross-Platform) | `crates/tuulik-mail` | Provider registry (global & domestic quirks), IMAP/SMTP transports, OAuth2, sync engine |
| AI (Cross-Platform) | `crates/tuulik-ai` | Unified `AiRouter`, System 1 decision slot (`Laya`/`Jev`), System 2 generative & local CLI slots, rule distillation |
| Daemon (Desktop) | `crates/tuulik-daemon` | Background `IMAP IDLE` service, IPC server, OS keychain/tray/notifications, headless MCP server |
| App (Desktop) | `crates/tuulik-app` | Tauri v2 desktop host shell |
| Web UI | `apps/web` | React 19 + TanStack Start pure SPA (Base UI, Tailwind CSS v4, Motion) |
| Automation | `xtask` | Workspace lint, test, and feature-isolation CI gates |

For deep architectural and design specs, see:
- [Product Requirements Document (`docs/PRD.md`)](./docs/PRD.md)
- [System Architecture (`docs/ARCHITECTURE.md`)](./docs/ARCHITECTURE.md)
- [Architecture Decisions (`docs/ARCHITECTURE_DECISIONS.md`)](./docs/ARCHITECTURE_DECISIONS.md)
- [Email OAuth2 & Provider Auth Guide (`docs/EMAIL_AUTH_GUIDE.md`)](./docs/EMAIL_AUTH_GUIDE.md)

---

## Development

### Prerequisites

- Rust toolchain matching [`rust-toolchain.toml`](./rust-toolchain.toml)
- Node.js + [`pnpm`](https://pnpm.io/) (for `apps/web`)

### Rust Workspace & CI Gates

```sh
make build       # Compile the Rust workspace
make lint        # rustfmt --check + clippy --workspace --all-targets -- -D warnings
make test        # Run workspace unit & integration tests
make check-core  # Verify cross-platform core & feature isolation
make ci          # Run full lint + test + check-core gate
```

### Frontend (`apps/web`)

```sh
cd apps/web
pnpm install
pnpm dev         # Start local Vite dev server on port 1420
pnpm typecheck   # TypeScript type checking
pnpm lint        # ESLint
pnpm test        # Vitest unit tests
```

---

## License

Licensed under the [GNU General Public License v3.0 (GPL-3.0-only)](./LICENSE).
