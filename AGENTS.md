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
cargo xtask machete     # check unused Rust deps (optional locally; enforced in CI)
cargo xtask ci          # lint + test + check-core + check-secrets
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

1. **Zero `unsafe`, Strict Clippy & `#[expect]`-Only Suppressions**:
   `unsafe_code = "deny"`, `dead_code = "deny"`, `unreachable_pub = "warn"`,
   `unfulfilled_lint_expectations = "deny"`, `clippy::all = "deny"`,
   `clippy::pedantic = "deny"`, `clippy::nursery = "warn"`, anti-slop lints
   (`unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented`, `dbg_macro`,
   `wildcard_imports` as `deny`; `indexing_slicing = "warn"`), and `-D warnings`.
   `clippy.toml` enables `allow-{unwrap,expect,indexing-slicing,panic}-in-tests`
   for `#[test]` functions. Never use `#[allow(...)]`—always use
   `#[expect(..., reason = "...")]` (enforced via `allow_attributes` and
   `allow_attributes_without_reason` as `deny`). `cargo-machete` runs in CI
   `check-linux` (locally via `cargo xtask machete`), and `lefthook.yml` runs
   `fmt` + `clippy` on pre-commit.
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
8. **Two-Step Serial Releases (Test Once in CI, Ship in CD)**: Push code,
   version bumps, and `CHANGELOG.md` changes to `main` and wait for the `CI`
   workflow to finish with `success` (confirming real Rust/Web verification
   jobs ran and passed, not only a skipped version-only run). Only after `CI`
   is green, run `cargo xtask release-tag <version> --push` (or push the `v*`
   tag alone) to trigger `Release`. Never push code changes and a `v*` tag
   concurrently, and never pass `--skip-ci-check` for normal releases. `Release`
   builds `--release --locked` artifacts and runs packaging/signing/secret/`tuulik --version`
   smoke checks without re-running unit tests.
9. **Contract-First Testing Standards (Anti-Bloat)**:
   - **Layering**: Default to **70–80% boundary integration** (real
     SQLite/FTS5/service/IPC/validation; mock only external network, OS, or
     clock I/O) and **≤10% mock-free pure unit tests** (deterministic parsers,
     sanitizers, triage/state reducers). Do **not** add tests for thin CRUD/IPC
     pass-through wrappers, trivial getters/setters, framework behavior, or
     mock-testing-mock.
   - **Living Spec Organization**: Group tests by capability/domain and update
     existing files in place—do not spawn additive `new-features*`, `phaseN`,
     or ticket-numbered files. Keep new Rust integration tests consolidated
     under a single integration test entry per crate rather than adding
     single-test `tests/*.rs` binaries.
   - **Determinism & Pure-Presentation Frontend**: Avoid wall-clock `sleep()`
     synchronization in new async tests (use channels/`Notify`/`Barrier`/injected
     clocks). In `apps/web`, limit new tests to pure `lib/` logic,
     cache/optimistic rollback invariants, and high-risk UI
     security/race/confirmation guards—never assert static copy snapshots or
     `BrowserMockTransport` internal state.
