import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { afterEach, describe, expect, it } from "vite-plus/test";
import {
  countExecutableInlineScripts,
  externalizeInlineScripts,
  isExecutableScriptAttrs,
} from "../../scripts/finalize-spa-dist.mjs";

const tempDirs: string[] = [];

function createTempDist(html: string) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "tuulik-finalize-test-"));
  tempDirs.push(dir);
  const indexHtmlPath = path.join(dir, "index.html");
  fs.writeFileSync(indexHtmlPath, html, "utf8");

  return { dir, indexHtmlPath };
}

afterEach(() => {
  while (tempDirs.length > 0) {
    const dir = tempDirs.pop();

    if (dir && fs.existsSync(dir)) {
      fs.rmSync(dir, { recursive: true, force: true });
    }
  }
});

describe("finalize-spa-dist externalizeInlineScripts", () => {
  it("classifies executable JS script types vs non-executable data block MIME types", () => {
    expect(isExecutableScriptAttrs("")).toBe(true);
    expect(isExecutableScriptAttrs(' type=""')).toBe(true);
    expect(isExecutableScriptAttrs(' type="module"')).toBe(true);
    expect(isExecutableScriptAttrs(' type="text/javascript"')).toBe(true);
    expect(isExecutableScriptAttrs(' type="application/javascript; charset=utf-8"')).toBe(true);

    expect(isExecutableScriptAttrs(' type="application/json"')).toBe(false);
    expect(isExecutableScriptAttrs(' type="application/ld+json"')).toBe(false);
    expect(isExecutableScriptAttrs(' type="importmap"')).toBe(false);
    expect(isExecutableScriptAttrs(' type="speculationrules"')).toBe(false);
  });

  it("externalizes executable inline scripts while leaving external and non-executable data scripts untouched", () => {
    const inputHtml = [
      "<!DOCTYPE html><html><head>",
      '<script src="/theme-init.js"></script>',
      '<script type="importmap">{"imports":{"a":"/assets/a.js"}}</script>',
      '<script type="application/json" id="boot-data">{"ok":true}</script>',
      '<script type="speculationrules">{"prerender":[]}</script>',
      "</head><body>",
      '<script data-tsr-stream-part="">window.__BOOT__=1;</script>',
      '<script type="module">console.info("mod");</script>',
      '<script type="module" src="/assets/app.js"></script>',
      "</body></html>",
    ].join("");

    const { dir, indexHtmlPath } = createTempDist(inputHtml);
    const extractedCount = externalizeInlineScripts(indexHtmlPath, dir);

    expect(extractedCount).toBe(2);

    const outputHtml = fs.readFileSync(indexHtmlPath, "utf8");
    expect(countExecutableInlineScripts(outputHtml)).toBe(0);

    // Existing external scripts and non-executable data blocks remain intact
    expect(outputHtml).toContain('<script src="/theme-init.js"></script>');
    expect(outputHtml).toContain(
      '<script type="importmap">{"imports":{"a":"/assets/a.js"}}</script>',
    );
    expect(outputHtml).toContain(
      '<script type="application/json" id="boot-data">{"ok":true}</script>',
    );
    expect(outputHtml).toContain('<script type="speculationrules">{"prerender":[]}</script>');
    expect(outputHtml).toContain('<script type="module" src="/assets/app.js"></script>');

    // Extracted scripts exist under assets/ and preserve attributes
    const extractedFiles = fs.readdirSync(path.join(dir, "assets"));
    expect(extractedFiles).toHaveLength(2);
    expect(outputHtml).toMatch(
      /<script data-tsr-stream-part="" src="\/assets\/spa-boot-[a-f0-9]{12}\.js"><\/script>/,
    );
    expect(outputHtml).toMatch(
      /<script type="module" src="\/assets\/spa-boot-[a-f0-9]{12}\.js"><\/script>/,
    );

    const combinedContent = extractedFiles
      .map((file) => fs.readFileSync(path.join(dir, "assets", file), "utf8"))
      .join("\n");

    expect(combinedContent).toContain("window.__BOOT__=1;");
    expect(combinedContent).toContain('console.info("mod");');
  });
});
