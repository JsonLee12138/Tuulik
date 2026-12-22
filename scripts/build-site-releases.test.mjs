import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import { fileURLToPath } from "node:url";
import {
  buildSiteReleasesPayload,
  classifyAsset,
  normalizeRawRelease,
  parseChangelogMarkdown,
} from "./build-site-releases.mjs";

const SCRIPT_PATH = fileURLToPath(new URL("./build-site-releases.mjs", import.meta.url));

function makeRelease(tag, prerelease = false) {
  const version = tag.replace(/^v/, "");
  return {
    tag_name: tag,
    name: `Tuulik ${version}`,
    published_at: "2026-12-22T08:23:58Z",
    prerelease,
    draft: false,
    html_url: `https://github.com/JsonLee12138/Tuulik/releases/tag/${tag}`,
    body: "## Features\n- Added smart assistant\n\n## Fixes\n- Fixed spinner\n",
    assets: [
      {
        name: `tuulik-${version}-aarch64-macos.dmg`,
        browser_download_url: `https://example.com/${tag}/mac.dmg`,
        size: 60_000_000,
      },
      {
        name: `tuulik-${version}-aarch64-macos.dmg.sha256`,
        browser_download_url: `https://example.com/${tag}/mac.dmg.sha256`,
        size: 96,
      },
      {
        name: `tuulik-${version}-x86_64.AppImage`,
        browser_download_url: `https://example.com/${tag}/linux.AppImage`,
        size: 55_000_000,
      },
      {
        name: `tuulik-${version}-x86_64-windows-setup.exe`,
        browser_download_url: `https://example.com/${tag}/win-setup.exe`,
        size: 50_000_000,
      },
      {
        name: "SHA256SUMS",
        browser_download_url: `https://example.com/${tag}/SHA256SUMS`,
        size: 1024,
      },
      {
        name: "manifest.json",
        browser_download_url: `https://example.com/${tag}/manifest.json`,
        size: 4096,
      },
    ],
  };
}

test("classifyAsset ignores checksum/metadata files and maps desktop platforms", () => {
  assert.equal(classifyAsset({ name: "SHA256SUMS", browser_download_url: "u", size: 1 }), null);
  assert.equal(classifyAsset({ name: "a.dmg.sha256", browser_download_url: "u", size: 1 }), null);
  assert.equal(classifyAsset({ name: "manifest.json", browser_download_url: "u", size: 1 }), null);

  const dmg = classifyAsset({
    name: "tuulik-1.4.0-aarch64-macos.dmg",
    browser_download_url: "https://example.com/mac.dmg",
    size: 123,
  });
  assert.deepEqual(dmg, {
    os: "macos",
    arch: "aarch64",
    format: ".dmg",
    label: "Disk Image (.dmg)",
    filename: "tuulik-1.4.0-aarch64-macos.dmg",
    url: "https://example.com/mac.dmg",
    sha256Url: null,
    size: 123,
  });
});

test("parseChangelogMarkdown extracts version entries and links matching GitHub releases", () => {
  const md = [
    "# Changelog",
    "",
    "## [1.4.0] - 2026-12-22",
    "### Features",
    "- Smart AI Assistant",
    "### Fixes",
    "- WKWebView spinner fix",
    "",
    "## [1.3.1-beta.2] - 2026-12-19",
    "### Highlights",
    "- Deploy hook trigger",
  ].join("\n");

  const entries = parseChangelogMarkdown(md, "JsonLee12138/Tuulik", new Map());
  assert.equal(entries.length, 2);
  assert.equal(entries[0].tag, "v1.4.0");
  assert.equal(entries[0].prerelease, false);
  assert.deepEqual(entries[0].sections.features, ["Smart AI Assistant"]);
  assert.deepEqual(entries[0].sections.fixes, ["WKWebView spinner fix"]);
  assert.equal(entries[1].tag, "v1.3.1-beta.2");
  assert.equal(entries[1].prerelease, true);
  assert.deepEqual(entries[1].sections.improvements, ["Deploy hook trigger"]);
});

test("buildSiteReleasesPayload emits canonical ReleasesPayload matching tuulik-site contract", async () => {
  const payload = await buildSiteReleasesPayload({
    repo: "JsonLee12138/Tuulik",
    token: "ghs_test",
    now: "2026-12-22T09:00:00.000Z",
    changelogText: "## [1.4.0] - 2026-12-22\n### Features\n- Onboarding tour v2\n",
    fetchImpl: async (url, init) => {
      assert.equal(init?.headers?.Authorization, "Bearer ghs_test");
      if (url.endsWith("/repos/JsonLee12138/Tuulik")) {
        return new Response(JSON.stringify({ stargazers_count: 123 }), { status: 200 });
      }
      if (url.includes("/releases?")) {
        return new Response(
          JSON.stringify([makeRelease("v1.4.0", false), makeRelease("v1.5.0-beta.1", true)]),
          { status: 200 },
        );
      }
      return new Response("", { status: 404 });
    },
  });

  assert.equal(payload.generatedAt, "2026-12-22T09:00:00.000Z");
  assert.equal(payload.stars, 123);
  assert.equal(payload.stable?.tag, "v1.4.0");
  assert.equal(payload.beta?.tag, "v1.5.0-beta.1");
  assert.equal(payload.stable?.downloads.macos[0].sha256Url, "https://example.com/v1.4.0/mac.dmg.sha256");
  assert.equal(payload.stable?.sha256sumsUrl, "https://example.com/v1.4.0/SHA256SUMS");
  assert.deepEqual(payload.changelog[0].sections.features, ["Onboarding tour v2"]);
  assert.ok(normalizeRawRelease(makeRelease("v1.4.0")));
});

test("build-site-releases CLI rejects gracefully on invalid API response without writing partial file", () => {
  const tmpDir = mkdtempSync(path.join(os.tmpdir(), "tuulik-site-releases-"));
  const outPath = path.join(tmpDir, "site-releases.json");
  const changelogPath = path.join(tmpDir, "CHANGELOG.md");
  writeFileSync(changelogPath, "## [1.0.0] - 2026-12-11\n### Features\n- Init\n", "utf8");

  try {
    // Pass an unreachable repo path and verify failure throws non-zero without leaving output file
    assert.throws(() => {
      execFileSync(
        process.execPath,
        [SCRIPT_PATH, "--out", outPath, "--changelog", changelogPath, "--repo", "invalid/does-not-exist-tuulik-xyz"],
        { env: { ...process.env, GH_TOKEN: "", GITHUB_TOKEN: "" }, stdio: "pipe" },
      );
    });
    assert.throws(() => readFileSync(outPath, "utf8"));
  } finally {
    rmSync(tmpDir, { recursive: true, force: true });
  }
});
