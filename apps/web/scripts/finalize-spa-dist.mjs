import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const rootDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const defaultDistDir = path.join(rootDir, "dist");

const EXECUTABLE_SCRIPT_TYPES = new Set([
  "",
  "module",
  "text/javascript",
  "application/javascript",
  "text/ecmascript",
  "application/ecmascript",
  "application/x-javascript",
  "text/x-javascript",
  "text/javascript1.0",
  "text/javascript1.1",
  "text/javascript1.2",
  "text/javascript1.3",
  "text/javascript1.4",
  "text/javascript1.5",
  "text/jscript",
  "text/livescript",
  "text/x-ecmascript",
  "application/x-ecmascript",
]);

const SCRIPT_TAG_REGEX = /<script\b([^>]*)>([\s\S]*?)<\/script>/gi;

/**
 * Returns `true` when `<script>` attributes describe an executable browser
 * script (omitted `type`, empty `type`, `module`, or standard JS MIME type),
 * and `false` for non-executable data blocks such as `application/json`,
 * `importmap`, or `speculationrules`.
 */
export function isExecutableScriptAttrs(rawAttrs) {
  const attrs = String(rawAttrs ?? "");
  const typeMatch = attrs.match(
    /\btype\s*=\s*(?:"([^"]*)"|'([^']*)'|([^\s"'=<>`]+))/i,
  );
  if (!typeMatch) {
    return true;
  }
  const rawType = (typeMatch[1] ?? typeMatch[2] ?? typeMatch[3] ?? "").trim().toLowerCase();
  const mimeType = rawType.split(";")[0]?.trim() ?? "";
  return EXECUTABLE_SCRIPT_TYPES.has(mimeType);
}

/**
 * Counts executable inline `<script>` tags (executable type, no `src`, non-empty body).
 */
export function countExecutableInlineScripts(html) {
  let count = 0;
  for (const match of html.matchAll(SCRIPT_TAG_REGEX)) {
    const attrs = String(match[1] ?? "");
    const body = String(match[2] ?? "");
    if (!/\bsrc\s*=/i.test(attrs) && isExecutableScriptAttrs(attrs) && body.trim().length > 0) {
      count += 1;
    }
  }
  return count;
}

/**
 * Extracts any framework-emitted executable inline `<script>` blocks (such as
 * TanStack Router hydration/scroll-restoration bootstrap scripts) into external
 * same-origin files under `<distDir>/assets/` so the final SPA shell strictly
 * satisfies Tauri's `script-src 'self'` CSP with zero executable inline scripts.
 *
 * Non-executable data script blocks (e.g. `application/json`, `importmap`,
 * `speculationrules`) are left untouched.
 */
export function externalizeInlineScripts(indexHtmlPath, distDir = path.dirname(indexHtmlPath)) {
  const html = fs.readFileSync(indexHtmlPath, "utf8");
  const assetsDir = path.join(distDir, "assets");
  fs.mkdirSync(assetsDir, { recursive: true });

  let extractedCount = 0;
  const rewritten = html.replace(SCRIPT_TAG_REGEX, (fullMatch, rawAttrs, rawBody) => {
    const attrs = String(rawAttrs ?? "");
    const body = String(rawBody ?? "");
    if (
      /\bsrc\s*=/i.test(attrs) ||
      !isExecutableScriptAttrs(attrs) ||
      body.trim().length === 0
    ) {
      return fullMatch;
    }

    const digest = crypto.createHash("sha256").update(body).digest("hex").slice(0, 12);
    const fileName = `spa-boot-${digest}.js`;
    const outputPath = path.join(assetsDir, fileName);
    fs.writeFileSync(outputPath, body, "utf8");
    extractedCount += 1;

    const normalizedAttrs = attrs.trim().length > 0 ? ` ${attrs.trim()}` : "";
    return `<script${normalizedAttrs} src="/assets/${fileName}"></script>`;
  });

  const remainingExecutableInline = countExecutableInlineScripts(rewritten);
  if (remainingExecutableInline > 0) {
    throw new Error(
      `CSP violation guard: ${remainingExecutableInline} executable inline <script> tag(s) remain in ${indexHtmlPath}`,
    );
  }

  if (extractedCount > 0) {
    fs.writeFileSync(indexHtmlPath, rewritten, "utf8");
  }
  return extractedCount;
}

export function promoteClientSpaBundle(distDir = defaultDistDir) {
  const clientDir = path.join(distDir, "client");
  const serverDir = path.join(distDir, "server");

  if (!fs.existsSync(distDir)) {
    throw new Error(`Expected Vite output directory at ${distDir}`);
  }

  let tempRoot = null;
  let backupDistDir = null;
  let movedDistToBackup = false;

  try {
    if (fs.existsSync(clientDir)) {
      tempRoot = fs.mkdtempSync(path.join(path.dirname(distDir), ".dist-spa-tmp-"));
      const stagedClientDir = path.join(tempRoot, "client");
      backupDistDir = path.join(tempRoot, "dist-backup");

      // Move client assets out on the same filesystem before swapping dist/
      fs.renameSync(clientDir, stagedClientDir);
      fs.renameSync(distDir, backupDistDir);
      movedDistToBackup = true;

      fs.renameSync(stagedClientDir, distDir);
      movedDistToBackup = false;
    } else if (fs.existsSync(serverDir)) {
      fs.rmSync(serverDir, { recursive: true, force: true });
    }

    const indexHtmlPath = path.join(distDir, "index.html");
    const shellHtmlPath = path.join(distDir, "_shell.html");

    if (!fs.existsSync(indexHtmlPath) && fs.existsSync(shellHtmlPath)) {
      fs.copyFileSync(shellHtmlPath, indexHtmlPath);
    }

    if (!fs.existsSync(indexHtmlPath)) {
      throw new Error(
        `SPA build did not produce ${indexHtmlPath}. Found: ${fs.readdirSync(distDir).join(", ")}`,
      );
    }

    const themeInitPath = path.join(distDir, "theme-init.js");
    if (!fs.existsSync(themeInitPath)) {
      throw new Error(`Expected external theme boot script at ${themeInitPath}`);
    }

    const extractedCount = externalizeInlineScripts(indexHtmlPath, distDir);

    console.log(
      `[tuulik-web] Pure SPA bundle ready at ${indexHtmlPath} (externalized ${extractedCount} framework bootstrap script(s))`,
    );
  } catch (error) {
    if (
      movedDistToBackup &&
      backupDistDir &&
      fs.existsSync(backupDistDir) &&
      !fs.existsSync(distDir)
    ) {
      try {
        fs.renameSync(backupDistDir, distDir);
      } catch (rollbackError) {
        console.error("[tuulik-web] Failed to restore dist/ backup:", rollbackError);
      }
    }
    throw error;
  } finally {
    if (tempRoot && fs.existsSync(tempRoot)) {
      fs.rmSync(tempRoot, { recursive: true, force: true });
    }
  }
}

const invokedPath = process.argv[1] ? path.resolve(process.argv[1]) : null;
if (invokedPath === fileURLToPath(import.meta.url)) {
  promoteClientSpaBundle();
}
