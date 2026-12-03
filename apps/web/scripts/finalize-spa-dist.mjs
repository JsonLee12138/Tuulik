import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const rootDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const distDir = path.join(rootDir, "dist");
const clientDir = path.join(distDir, "client");
const serverDir = path.join(distDir, "server");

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

    console.log(`[tuulik-web] Pure SPA bundle ready at ${indexHtmlPath}`);
  } catch (error) {
    if (movedDistToBackup && backupDistDir && fs.existsSync(backupDistDir) && !fs.existsSync(distDir)) {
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
