import assert from "node:assert/strict";
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import test from "node:test";
import {
  analyzeDiffSignals,
  applyVersionToFiles,
  classifyCommit,
  determineBump,
  incrementSemver,
  parseSemver,
} from "./bump-version.mjs";

test("parseSemver and incrementSemver handle major/minor/patch/none", () => {
  assert.deepEqual(parseSemver("0.1.7"), { major: 0, minor: 1, patch: 7 });
  assert.equal(incrementSemver("0.1.7", "patch"), "0.1.8");
  assert.equal(incrementSemver("0.1.7", "minor"), "0.2.0");
  assert.equal(incrementSemver("0.1.7", "major"), "1.0.0");
  assert.equal(incrementSemver("0.1.7", "none"), "0.1.7");
  assert.throws(() => parseSemver("v0.1.7"));
});

test("classifyCommit detects conventional and fallback commit types", () => {
  assert.equal(classifyCommit("feat(player): persist queue state").level, "minor");
  assert.equal(classifyCommit("fix(window): hide reg.exe console").level, "patch");
  assert.equal(classifyCommit("security: encrypt cookies with DPAPI").level, "patch");
  assert.equal(classifyCommit("perf(cache): use spawn_blocking").level, "patch");
  assert.equal(classifyCommit("docs: update README").level, "none");
  assert.equal(classifyCommit("chore: add LICENSE").level, "none");
  assert.equal(classifyCommit("feat!: redesign IPC schema").level, "major");
  assert.equal(classifyCommit("refactor: split db", "BREAKING CHANGE: drops v1").level, "major");
  assert.equal(classifyCommit("Add equalizer presets").level, "minor");
  assert.equal(classifyCommit("Fix crash on startup").level, "patch");
});

test("determineBump picks highest impact and supports pre1 mode", () => {
  const minorDecision = determineBump({
    currentVersion: "0.1.7",
    commits: [
      { hash: "1111111", subject: "chore: add LICENSE", body: "" },
      { hash: "2222222", subject: "security: encrypt cookies", body: "" },
      { hash: "3333333", subject: "feat(player): persist queue", body: "" },
    ],
  });
  assert.equal(minorDecision.level, "minor");
  assert.equal(minorDecision.nextVersion, "0.2.0");

  const patchDecision = determineBump({
    currentVersion: "0.1.7",
    commits: [
      { hash: "1111111", subject: "security: harden CORS", body: "" },
      { hash: "2222222", subject: "perf: non-blocking disk cache", body: "" },
    ],
  });
  assert.equal(patchDecision.level, "patch");
  assert.equal(patchDecision.nextVersion, "0.1.8");

  const docsOnly = determineBump({
    currentVersion: "0.1.7",
    commits: [{ hash: "1111111", subject: "docs: update CONTRIBUTING.md", body: "" }],
  });
  assert.equal(docsOnly.level, "none");
  assert.equal(docsOnly.nextVersion, "0.1.7");

  const breakingPre1 = determineBump({
    currentVersion: "0.1.7",
    commits: [{ hash: "1111111", subject: "feat!: new audio pipeline", body: "" }],
    pre1: true,
  });
  assert.equal(breakingPre1.level, "minor");
  assert.equal(breakingPre1.nextVersion, "0.2.0");
});

test("analyzeDiffSignals promotes new commands/views to minor and runtime edits to patch", () => {
  const cmdDiff = analyzeDiffSignals({
    changedFiles: [{ status: "M", path: "src-tauri/src/commands.rs" }],
    addedLines: "+#[tauri::command]\n+pub async fn app_check_tools() {}",
  });
  assert.equal(cmdDiff.level, "minor");

  const docsDiff = analyzeDiffSignals({
    changedFiles: [{ status: "M", path: "README.md" }],
    addedLines: "",
  });
  assert.equal(docsDiff.level, "none");

  const runtimeDiff = analyzeDiffSignals({
    changedFiles: [{ status: "M", path: "src/lib/audio/engine.ts" }],
    addedLines: "",
  });
  assert.equal(runtimeDiff.level, "patch");
});

test("applyVersionToFiles updates package.json, tauri.conf.json, Cargo.toml, and Cargo.lock", () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), "neiro-ver-"));
  fs.mkdirSync(path.join(dir, "src-tauri"), { recursive: true });

  fs.writeFileSync(path.join(dir, "package.json"), '{\n  "name": "neiro",\n  "version": "0.1.7"\n}\n');
  fs.writeFileSync(path.join(dir, "src-tauri/tauri.conf.json"), '{\n  "productName": "Neiro",\n  "version": "0.1.7"\n}\n');
  fs.writeFileSync(path.join(dir, "src-tauri/Cargo.toml"), '[package]\nname = "neiro"\nversion = "0.1.7"\n');
  fs.writeFileSync(
    path.join(dir, "src-tauri/Cargo.lock"),
    '[[package]]\nname = "serde"\nversion = "1.0.0"\n\n[[package]]\nname = "neiro"\nversion = "0.1.7"\n',
  );

  const changed = applyVersionToFiles(dir, "0.2.0");
  assert.equal(changed.length, 4);
  assert.match(fs.readFileSync(path.join(dir, "package.json"), "utf8"), /"version": "0.2.0"/);
  assert.match(fs.readFileSync(path.join(dir, "src-tauri/tauri.conf.json"), "utf8"), /"version": "0.2.0"/);
  assert.match(fs.readFileSync(path.join(dir, "src-tauri/Cargo.toml"), "utf8"), /version = "0.2.0"/);
  const lock = fs.readFileSync(path.join(dir, "src-tauri/Cargo.lock"), "utf8");
  assert.match(lock, /name = "neiro"\nversion = "0.2.0"/);
  assert.match(lock, /name = "serde"\nversion = "1\.0\.0"/);

  fs.rmSync(dir, { recursive: true, force: true });
});
