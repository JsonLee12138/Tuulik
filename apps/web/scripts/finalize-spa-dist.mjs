import crypto from "node:crypto";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const rootDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const distDir = path.join(rootDir, "dist");
const clientDir = path.join(distDir, "client");
const serverDir = path.join(distDir, "server");

/**
 * Extracts any framework-emitted inline `<script>` blocks (such as TanStack
 * Router hydration/scroll-restoration bootstrap scripts) into external
 * same-origin files under `dist/assets/` so the final SPA shell strictly
 * satisfies Tauri's `script-src 'self'` CSP with zero inline script execution.
 */
function externalizeInlineScripts(indexHtmlPath) {
  const html = fs.readFileSync(indexHtmlPath, "utf8");
  const assetsDir = path.join(distDir, "assets");
  fs.mkdirSync(assetsDir, { recursive: true });

  let extractedCount = 0;
  const rewritten = html.replace(
    /<script\b([^>]*)>([\s\S]*?)<\/script>/gi,
    (fullMatch, rawAttrs, rawBody) => {
      const attrs = String(rawAttrs ?? "");
      const body = String(rawBody ?? "");
      if (/\bsrc\s*=/i.test(attrs) || body.trim().length === 0) {
        return fullMatch;
      }

      const digest = crypto.createHash("sha256").update(body).digest("hex").slice(0, 12);
      const fileName = `spa-boot-${digest}.js`;
      const outputPath = path.join(assetsDir, fileName);
      fs.writeFileSync(outputPath, body, "utf8");
      extractedCount += 1;

      const normalizedAttrs = attrs.trim().length > 0 ? ` ${attrs.trim()}` : "";
      return `<script${normalizedAttrs} src="/assets/${fileName}"></script>`;
    },
  );

  if (extractedCount > 0) {
    fs.writeFileSync(indexHtmlPath, rewritten, "utf8");
  }
  return extractedCount;
}

function promoteClientSpaBundle() {
  if (!fs.existsSync(distDir)) {
    throw new Error(`Expected Vite output directory at ${distDir}`);
  }

  let tempRoot = null;
  let backupDistDir = null;
  let movedDistToBackup = false;

  try {
    if (fs.existsSync(clientDir)) {
      tempRoot = fs.mkdtempSync(path.join(rootDir, ".dist-spa-tmp-"));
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

    const extractedCount = externalizeInlineScripts(indexHtmlPath);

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

promoteClientSpaBundle();
