import assert from "node:assert/strict";
import test from "node:test";
import {
  classifyChanges,
  isCargoLockWorkspaceVersionOnly,
  isCargoTomlVersionOnly,
  isJsonVersionOnly,
} from "./ci-classify-changes.mjs";

test("docs-only and version-only release bumps skip heavy CI jobs", () => {
  const result = classifyChanges({
    eventName: "push",
    changedFiles: [
      "Cargo.toml",
      "Cargo.lock",
      "crates/tuulik-app/tauri.conf.json",
      "apps/web/package.json",
      "README.md",
    ],
    cargoTomlVersionOnly: true,
    cargoLockWorkspaceVersionOnly: true,
    tauriConfVersionOnly: true,
    webPackageJsonVersionOnly: true,
  });

  assert.equal(result.run_web, false);
  assert.equal(result.run_rust, false);
  assert.equal(result.run_macos_bundle, false);
  assert.equal(result.run_ci_scripts, false);
});

test("web-only changes trigger only web job", () => {
  const result = classifyChanges({
    eventName: "pull_request",
    changedFiles: ["apps/web/src/components/workbench/reading-pane.tsx"],
  });

  assert.equal(result.run_web, true);
  assert.equal(result.run_rust, false);
  assert.equal(result.run_macos_bundle, false);
});

test("packaging and workflow changes trigger macos bundle and full checks", () => {
  const result = classifyChanges({
    eventName: "push",
    changedFiles: [".github/workflows/release.yml"],
  });

  assert.equal(result.run_web, true);
  assert.equal(result.run_rust, true);
  assert.equal(result.run_macos_bundle, true);
  assert.equal(result.run_ci_scripts, true);
});

test("version-only detectors allow prerelease semver and reject extra edits", () => {
  const oldCargo = `[workspace]\nmembers = ["xtask"]\n\n[workspace.package]\nversion = "0.1.0"\n`;
  const newCargo = `[workspace]\nmembers = ["xtask"]\n\n[workspace.package]\nversion = "0.1.0-beta.1"\n`;
  assert.equal(isCargoTomlVersionOnly(oldCargo, newCargo), true);

  const oldJson = `{\n  "productName": "Tuulik",\n  "version": "0.1.0"\n}\n`;
  const newJson = `{\n  "productName": "Tuulik",\n  "version": "0.1.0-beta.1"\n}\n`;
  assert.equal(isJsonVersionOnly(oldJson, newJson), true);
  assert.equal(
    isJsonVersionOnly(oldJson, newJson.replace("Tuulik", "Tuulik Beta")),
    false,
  );

  const oldLock = `[[package]]\nname = "tuulik-app"\nversion = "0.1.0"\n`;
  const newLock = `[[package]]\nname = "tuulik-app"\nversion = "0.1.0-beta.1"\n`;
  assert.equal(
    isCargoLockWorkspaceVersionOnly(oldLock, newLock, new Set(["tuulik-app"])),
    true,
  );
});

test("update-worker changes trigger only ci-scripts job", () => {
  const result = classifyChanges({
    eventName: "push",
    changedFiles: ["infra/update-worker/src/core.mjs"],
  });

  assert.equal(result.run_web, false);
  assert.equal(result.run_rust, false);
  assert.equal(result.run_macos_bundle, false);
  assert.equal(result.run_ci_scripts, true);
});
