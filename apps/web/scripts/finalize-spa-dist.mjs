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

  if (fs.existsSync(clientDir)) {
    const tempDir = path.join(rootDir, ".dist-spa-tmp");
    fs.rmSync(tempDir, { recursive: true, force: true });
    fs.cpSync(clientDir, tempDir, { recursive: true });

    // Remove nested client/server outputs and promote pure SPA bundle to apps/web/dist
    fs.rmSync(distDir, { recursive: true, force: true });
    fs.renameSync(tempDir, distDir);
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
}

promoteClientSpaBundle();
