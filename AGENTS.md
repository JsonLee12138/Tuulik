# Tuulik — Agent Engineering Guide

Tuulik (风铃) is a cross-platform, privacy-first intelligent email client and
headless daemon built with a 6-crate Rust workspace, Tauri v2 desktop shell,
and a pure-presentation TanStack Start SPA (`apps/web`).

Read `docs/ARCHITECTURE_DECISIONS.md` (highest priority), `docs/ARCHITECTURE.md`,
and `docs/PRD.md` before changing architecture or contracts.

## Commands

```sh
cargo xtask lint        # rustfmt --check + clippy --workspace --all-targets -- -D warnings
cargo xtask fmt         # rustfmt --check
cargo xtask fmt-fix     # rustfmt --all in place
cargo xtask clippy      # clippy --workspace --all-targets -- -D warnings
cargo xtask test        # cargo test --workspace
cargo xtask check-core  # verify cross-platform core + ai-cli feature isolation
cargo xtask ci          # lint + test + check-core
make ci                 # shortcut for cargo xtask ci
```

`cargo xtask ci` is the required local and CI gate. `lint` never modifies files.
Enabling `--all-features` or `tuulik-app`'s `custom-protocol` feature requires
building `apps/web/dist` first; `cargo xtask ci` therefore verifies desktop
`tuulik-ai --features ai-cli` separately from default workspace checks.

## 6-Crate Workspace & Cross-Platform Reuse Boundary (ADR-001 ~ ADR-003)

### 100% Cross-Platform Reusable Core (Future Flutter Mobile Ready)
Zero desktop GUI, Tauri, tray, or desktop-only OS dependencies allowed:

| Crate | Ownership |
| --- | --- |
| `crates/tuulik-core` | Domain models, `PlatformAdapters` trait bundle, SQLite + FTS5 10-table storage, `TuulikService` facade, camelCase Day-1 DTOs, MCP 3-tier permissions + `BatchedApprovalPolicy`, `LazyCredentialStore` |
| `crates/tuulik-mail` | Domestic & international `ProviderRegistry` (Gmail, Outlook, iCloud, Fastmail, NetEase RFC 2971, QQ Modified UTF-7 + concurrency cap, Alimail/DingTalk/Feishu, Sina/139 GB18030), `MailTransport` / `SyncEngine` traits |
| `crates/tuulik-ai` | Unified multi-AI engine (`AiRouter`, `DecisionSlot` for Laya/Jev/fallback, `GenerativeSlot` for Direct API + `ai-cli` feature-gated desktop CLI, v2 `AgentBackend` trait reservation) |

### Desktop-Only Layer (Implements Core Traits)

| Crate | Ownership |
| --- | --- |
| `crates/tuulik-daemon` | Headless daemon binary (`tuulik-daemon`), tri-platform `Factory + Adapter` implementations of `PlatformAdapters`, periodic distillation & batched approval scheduler, local IPC server |
| `crates/tuulik-app` | Thin Tauri v2 desktop shell (`devUrl = http://localhost:1420`, `frontendDist = ../../apps/web/dist`), thin Day-1 Tauri Commands forwarding directly to `TuulikService` |
| `xtask` | Workspace quality gates (`fmt`, `clippy`, `lint`, `test`, `check-core`, `ci`) |

### Pure Presentation Frontend
- `apps/web`: TanStack Start pure SPA (`pnpm`). Zero email protocol, AI triage,
  distillation, or destructive cleanup guard logic in TypeScript.

## House Rules & Invariants

1. **Zero `unsafe` & Strict Clippy**: `unsafe_code = "deny"`, `clippy::all = "deny"`,
   `clippy::pedantic = "deny"`, `clippy::nursery = "warn"`, and `-D warnings`.
   Every intentional allowance must state its reason.
2. **80-Column Formatting**: `rustfmt.toml` enforces `max_width = 80` using
   stable-only options.
3. **Cross-Platform Core Purity**: `tuulik-core`, `tuulik-mail`, and default
   `tuulik-ai` must compile with `--no-default-features` and zero desktop/Tauri
   dependencies. Local CLI execution in `tuulik-ai` stays strictly gated behind
   `#[cfg(feature = "ai-cli")]`.
4. **Tri-Platform `Factory + Adapter` Parity**: macOS, Linux, and Windows
   adapters in `tuulik-daemon` compile unconditionally on every host so clippy
   and unit tests verify all three OSes without scattering `cfg!(target_os)`.
5. **Lazy Single-Root Credentials**: `LazyCredentialStore` stores only one
   32-byte root secret in `KeyStore`, encrypts per-service secrets locally with
   `AES-256-GCM` + `HMAC-SHA256` subkey + user-bound AAD, zeroizes secrets on
   drop, and short-circuits `get`/`delete` with zero `KeyStore` calls when the
   encrypted file does not exist.
6. **Fail-Closed High-Risk MCP & Batched Approvals (ADR-002)**: L1 read-only
   tools always work; L2 classification & reversible writes are disabled under
   `--read-only` and audited; L3 high-risk operations enqueue into
   `approval_queue` (`pending_batch_review`) for scheduled review windows and
   require OS auth verification on destructive execution.
7. **Zero WebView Background Footprint**: Closing the desktop window destroys
   WebView; background sync and scheduling remain inside headless `tuulik-daemon`.
