# Tuulik Update Worker (`infra/update-worker`)

Cloudflare Worker + private R2 (`tuulik-releases`) edge distribution proxy and installer script server for Tuulik.

## Endpoints

- `GET /health` — Health check (`{"ok":true,"service":"tuulik-update-worker"}`).
- `GET /v1/check?channel=<stable|beta>&include_beta=<true|false>&os=<os>&arch=<arch>&pkg=<pkg>&ver=<ver>&lang=<lang>&entry=<gui|cli>` — Edge-cached (`300s` / 5 min) raw byte-for-byte passthrough (`200`) of the winning signed `manifest.json` with `X-Tuulik-Signature`, `X-Tuulik-Channel` (actual winning channel), and `X-Tuulik-Channel-Policy` (`stable-only` or `include-beta`).
  - `channel=stable` (default): serves `channels/stable/manifest.json` only.
  - `channel=beta` or `include_beta=true` (opt-in beta): compares `channels/stable/manifest.json` and `channels/beta/manifest.json` by SemVer 2.0.0 precedence and returns the raw bytes + signature of whichever release is newer (ties prefer `stable`).
  - When no release is published yet on the eligible slot(s), returns **`204 No Content`** (`Cache-Control: public, max-age=60`); when any eligible slot is partially published or has an invalid signature/version, fails closed with **`502`**.
- `GET /v1/download/<path>` — Streams R2 objects under `releases/` — including installers, `.AppImage`, `.AppImage.zsync`, `.sha256`, and `SHA256SUMS` — with `Accept-Ranges: bytes`, `Range` (`206`), `If-None-Match` (`304`), `ETag`, and `Cache-Control: public, max-age=31536000, immutable`.
- `GET /install.sh` — Dynamic macOS/Linux installer supporting `--cli-only`, `--version`, `--channel`, `--include-beta`, `--prefix`, `--yes`, and `TUULIK_INSTALL_DIR`.
- `GET /install.ps1` — Dynamic Windows PowerShell installer supporting `-Channel`, `-IncludeBeta`, `-Version`, `-InstallDir`, SHA256 verification, and User `Path` registration.

## Local Tests

Zero `npm install` required (uses built-in Node test runner):

```sh
node --test infra/update-worker/tests/worker.test.mjs
```

## Deployment

1. Create the private R2 bucket once in Cloudflare Dashboard or `cf`/`wrangler`:

   ```sh
   cf r2 buckets create --name tuulik-releases
   ```

2. Deploy from `infra/update-worker/`:

   ```sh
   cd infra/update-worker
   npx wrangler deploy
   ```

3. Required GitHub Actions Repository Secrets & Variables (for `.github/workflows/release.yml`):
   - **Secret `CF_ACCOUNT_ID`**: Cloudflare Account ID.
   - **Secret `CF_API_TOKEN`**: API Token scoped to `Workers Scripts:Edit` and `Workers R2 Storage:Edit`.
   - **Secret `TUULIK_UPDATE_SIGNING_KEY`**: Ed25519 private signing key (used offline in CI to sign `manifest.json`).
   - **Variable `TUULIK_UPDATE_BASE_URL`**: Deployed Worker base URL (`https://tuulik-updates.jsonlee12138.com`).
   - **Variable `TUULIK_UPDATE_PUBLIC_KEY`**: Base64 Ed25519 public key matching `TUULIK_UPDATE_SIGNING_KEY`.
   - **Variable `GITHUB_REPO`** (in `wrangler.toml` `[vars]`): Upstream fallback repository (`JsonLee12138/Tuulik`).
