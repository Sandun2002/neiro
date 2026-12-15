#!/usr/bin/env node
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";

const BUMP_RANK = { none: 0, patch: 1, minor: 2, major: 3 };

/**
 * Parse a strict X.Y.Z semver string.
 */
export function parseSemver(version) {
  const match = /^(\d+)\.(\d+)\.(\d+)$/.exec(String(version).trim());
  if (!match) {
    throw new Error(`Invalid semver version "${version}" (expected X.Y.Z)`);
  }
  return {
    major: Number(match[1]),
    minor: Number(match[2]),
    patch: Number(match[3]),
  };
}

/**
 * Compute the next X.Y.Z version for a given bump level.
 */
export function incrementSemver(version, level) {
  const { major, minor, patch } = parseSemver(version);
  switch (level) {
    case "major":
      return `${major + 1}.0.0`;
    case "minor":
      return `${major}.${minor + 1}.0`;
    case "patch":
      return `${major}.${minor}.${patch + 1}`;
    case "none":
      return `${major}.${minor}.${patch}`;
    default:
      throw new Error(`Unknown bump level "${level}"`);
  }
}

/**
 * Classify a single commit (subject + optional body) into impact level and category.
 */
export function classifyCommit(subject, body = "") {
  const cleanSubject = String(subject ?? "").trim();
  const cleanBody = String(body ?? "").trim();
  const fullText = cleanBody ? `${cleanSubject}\n${cleanBody}` : cleanSubject;

  const hasBreakingFooter = /^BREAKING[ -]CHANGE\s*:/m.test(cleanBody);
  const ccMatch = /^([a-zA-Z]+)(?:\(([^)]+)\))?(!)?:\s*(.+)$/.exec(cleanSubject);

  if (ccMatch) {
    const type = ccMatch[1].toLowerCase();
    const scope = ccMatch[2] ?? null;
    const bang = Boolean(ccMatch[3]);
    const description = ccMatch[4].trim();

    if (bang || hasBreakingFooter) {
      return { level: "major", category: "breaking", type, scope, description };
    }
    if (type === "feat") {
      return { level: "minor", category: "feature", type, scope, description };
    }
    if (["fix", "perf", "security", "sec", "refactor", "revert", "deps"].includes(type)) {
      return { level: "patch", category: type === "sec" ? "security" : type, type, scope, description };
    }
    if (["build", "ci", "chore", "docs", "style", "test"].includes(type)) {
      return { level: "none", category: type, type, scope, description };
    }
  }

  // Fallback heuristics for non-conventional commit messages
  if (hasBreakingFooter || /\bbreaking\b/i.test(fullText)) {
    return {
      level: "major",
      category: "breaking",
      type: null,
      scope: null,
      description: cleanSubject,
    };
  }
  if (/^(add|implement|introduce|support|enable|wire)\b/i.test(cleanSubject)) {
    return {
      level: "minor",
      category: "feature",
      type: null,
      scope: null,
      description: cleanSubject,
    };
  }
  if (/\b(fix|bug|crash|security|encrypt|harden|perf|optimiz|leak|race|patch|hotfix)\b/i.test(cleanSubject)) {
    return {
      level: "patch",
      category: "fix",
      type: null,
      scope: null,
      description: cleanSubject,
    };
  }
  if (/^(docs?|readme|license|changelog|chore|test|style)\b/i.test(cleanSubject)) {
    return {
      level: "none",
      category: "chore",
      type: null,
      scope: null,
      description: cleanSubject,
    };
  }

  return {
    level: "patch",
    category: "other",
    type: null,
    scope: null,
    description: cleanSubject,
  };
}

/**
 * Inspect changed files and added lines to detect structural feature/patch signals
 * even when commits use generic types like `chore` or non-conventional subjects.
 */
export function analyzeDiffSignals({ changedFiles = [], addedLines = "" } = {}) {
  const signals = [];
  let level = "none";

  const promote = (next, reason) => {
    signals.push(reason);
    if (BUMP_RANK[next] > BUMP_RANK[level]) {
      level = next;
    }
  };

  const addedViews = changedFiles.filter(
    (f) => f.status === "A" && /^src\/lib\/views\/.+\.svelte$/i.test(f.path),
  );
  if (addedViews.length > 0) {
    promote("minor", `new UI view(s): ${addedViews.map((f) => path.basename(f.path)).join(", ")}`);
  }

  if (/^\+#\[tauri::command\]/m.test(addedLines)) {
    promote("minor", "new Tauri IPC command(s) added");
  }

  if (/^\+(?:const|pub const)\s+MIGRATION_\d+/m.test(addedLines)) {
    promote("minor", "new database schema migration added");
  }

  const runtimeFiles = changedFiles.filter(
    (f) =>
      /^(src\/|src-tauri\/src\/|src-tauri\/Cargo\.toml$|src-tauri\/tauri\.conf\.json$|package\.json$)/.test(
        f.path,
      ) && !/^scripts\//.test(f.path),
  );
  if (runtimeFiles.length > 0 && level === "none") {
    promote("patch", `${runtimeFiles.length} runtime/build file(s) changed`);
  }

  return { level, signals };
}

/**
 * Combine commit classifications and diff signals into a final smart SemVer bump decision.
 */
export function determineBump({ currentVersion, commits = [], diffSignals = { level: "none", signals: [] }, pre1 = false }) {
  const classified = commits.map((c) => ({
    hash: c.hash,
    subject: c.subject,
    ...classifyCommit(c.subject, c.body),
  }));

  let level = diffSignals.level ?? "none";
  const reasons = [...(diffSignals.signals ?? [])];

  for (const c of classified) {
    if (BUMP_RANK[c.level] > BUMP_RANK[level]) {
      level = c.level;
    }
  }

  const counts = {
    breaking: classified.filter((c) => c.category === "breaking").length,
    feature: classified.filter((c) => c.category === "feature").length,
    patch: classified.filter((c) => c.level === "patch").length,
    other: classified.filter((c) => c.level === "none").length,
  };

  if (counts.breaking > 0) reasons.unshift(`${counts.breaking} breaking commit(s)`);
  if (counts.feature > 0) reasons.unshift(`${counts.feature} feature commit(s)`);
  if (counts.patch > 0) reasons.push(`${counts.patch} fix/perf/security/refactor commit(s)`);

  const { major } = parseSemver(currentVersion);
  let pre1Downgraded = false;
  if (pre1 && major === 0 && level === "major") {
    level = "minor";
    pre1Downgraded = true;
    reasons.push("pre-1.0 mode (--pre1): breaking change mapped to minor");
  }

  const nextVersion = incrementSemver(currentVersion, level);
  return {
    currentVersion,
    nextVersion,
    level,
    pre1Downgraded,
    counts,
    reasons,
    commits: classified,
  };
}

function runGit(args, cwd) {
  return execFileSync("git", args, { cwd, encoding: "utf8" }).trim();
}

function tryGit(args, cwd) {
  try {
    return execFileSync("git", args, {
      cwd,
      encoding: "utf8",
      stdio: ["ignore", "pipe", "ignore"],
    }).trim();
  } catch {
    return "";
  }
}

/**
 * Locate the baseline commit to diff against: the most recent semver tag `vX.Y.Z`
 * or the most recent commit that changed `"version"` in `package.json` (whichever is closer to HEAD).
 */
export function findBaseline(cwd) {
  const latestTag = tryGit(["describe", "--tags", "--abbrev=0", "--match", "v[0-9]*.[0-9]*.[0-9]*"], cwd);
  const tagCommit = latestTag ? tryGit(["rev-list", "-n", "1", latestTag], cwd) : "";
  const versionCommit = tryGit(["log", "-n", "1", "--format=%H", '-G"version"\\s*:', "--", "package.json"], cwd);

  if (tagCommit && versionCommit) {
    const tagDist = Number(tryGit(["rev-list", "--count", `${tagCommit}..HEAD`], cwd) || Number.MAX_SAFE_INTEGER);
    const verDist = Number(tryGit(["rev-list", "--count", `${versionCommit}..HEAD`], cwd) || Number.MAX_SAFE_INTEGER);
    if (tagDist <= verDist) {
      return { ref: latestTag, commit: tagCommit, label: `tag ${latestTag}` };
    }
    return { ref: versionCommit, commit: versionCommit, label: `version commit ${versionCommit.slice(0, 7)}` };
  }
  if (tagCommit) {
    return { ref: latestTag, commit: tagCommit, label: `tag ${latestTag}` };
  }
  if (versionCommit) {
    return { ref: versionCommit, commit: versionCommit, label: `version commit ${versionCommit.slice(0, 7)}` };
  }
  return { ref: "", commit: "", label: "repository root" };
}

function readGitCommitsSince(cwd, baseCommit) {
  const range = baseCommit ? `${baseCommit}..HEAD` : "HEAD";
  const sep = "\x1e";
  const fieldSep = "\x1f";
  const raw = tryGit(["log", range, `--format=%H${fieldSep}%s${fieldSep}%b${sep}`], cwd);
  if (!raw) return [];

  return raw
    .split(sep)
    .map((entry) => entry.trim())
    .filter(Boolean)
    .map((entry) => {
      const [hash = "", subject = "", body = ""] = entry.split(fieldSep);
      return { hash: hash.trim(), subject: subject.trim(), body: body.trim() };
    });
}

function readGitDiffSince(cwd, baseCommit) {
  if (!baseCommit) {
    return { changedFiles: [], addedLines: "" };
  }
  const statusRaw = tryGit(["diff", "--name-status", `${baseCommit}..HEAD`], cwd);
  const changedFiles = statusRaw
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean)
    .map((line) => {
      const parts = line.split(/\t+/);
      return { status: parts[0]?.[0] ?? "M", path: (parts[parts.length - 1] ?? "").replace(/\\/g, "/") };
    });

  const addedLines = tryGit(
    ["diff", "-U0", `${baseCommit}..HEAD`, "--", "src-tauri/src/commands.rs", "src-tauri/src/db/mod.rs"],
    cwd,
  );
  return { changedFiles, addedLines };
}

/**
 * Update all project version files atomically in memory, preserving each file's EOL style.
 */
export function applyVersionToFiles(rootDir, newVersion) {
  parseSemver(newVersion);
  const updated = [];

  const updateFile = (relPath, replacer) => {
    const abs = path.join(rootDir, relPath);
    if (!fs.existsSync(abs)) return;
    const original = fs.readFileSync(abs, "utf8");
    const next = replacer(original);
    if (next !== original) {
      fs.writeFileSync(abs, next, "utf8");
      updated.push(relPath);
    }
  };

  // 1. package.json
  updateFile("package.json", (text) => {
    const replaced = text.replace(/("version"\s*:\s*")([^"]+)(")/, `$1${newVersion}$3`);
    if (replaced === text && !text.includes(`"${newVersion}"`)) {
      throw new Error("Could not locate version field in package.json");
    }
    return replaced;
  });

  // 2. src-tauri/tauri.conf.json
  updateFile("src-tauri/tauri.conf.json", (text) => {
    const replaced = text.replace(/("version"\s*:\s*")([^"]+)(")/, `$1${newVersion}$3`);
    if (replaced === text && !text.includes(`"${newVersion}"`)) {
      throw new Error("Could not locate version field in src-tauri/tauri.conf.json");
    }
    return replaced;
  });

  // 3. src-tauri/Cargo.toml ([package] section version)
  updateFile("src-tauri/Cargo.toml", (text) => {
    const replaced = text.replace(
      /(\[package\][\s\S]*?\r?\nversion\s*=\s*")([^"]+)(")/,
      `$1${newVersion}$3`,
    );
    if (replaced === text && !text.includes(`version = "${newVersion}"`)) {
      throw new Error("Could not locate [package] version in src-tauri/Cargo.toml");
    }
    return replaced;
  });

  // 4. src-tauri/Cargo.lock (neiro package entry)
  updateFile("src-tauri/Cargo.lock", (text) =>
    text.replace(
      /(\[\[package\]\]\r?\nname\s*=\s*"neiro"\r?\nversion\s*=\s*")([^"]+)(")/,
      `$1${newVersion}$3`,
    ),
  );

  return updated;
}

export function formatChangelog(version, commits) {
  const sections = [
    ["Breaking Changes", commits.filter((c) => c.category === "breaking")],
    ["Features", commits.filter((c) => c.category === "feature")],
    ["Security & Reliability", commits.filter((c) => c.category === "security")],
    ["Performance", commits.filter((c) => c.category === "perf")],
    ["Fixes & Improvements", commits.filter((c) => ["fix", "refactor", "revert", "deps", "other"].includes(c.category))],
  ];

  const lines = [`## v${version} (${new Date().toISOString().slice(0, 10)})`];
  for (const [heading, items] of sections) {
    if (items.length === 0) continue;
    lines.push("", `### ${heading}`);
    for (const item of items) {
      const scope = item.scope ? `**${item.scope}:** ` : "";
      lines.push(`- ${scope}${item.description} (${item.hash.slice(0, 7)})`);
    }
  }
  return lines.join("\n");
}

function parseArgs(argv) {
  const opts = {
    dryRun: false,
    bump: null,
    set: null,
    pre1: false,
    commit: false,
    tag: false,
    changelog: false,
    json: false,
    help: false,
  };

  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--dry-run" || arg === "-n") opts.dryRun = true;
    else if (arg === "--pre1" || arg === "--0x") opts.pre1 = true;
    else if (arg === "--commit") opts.commit = true;
    else if (arg === "--tag") opts.tag = true;
    else if (arg === "--changelog") opts.changelog = true;
    else if (arg === "--json") opts.json = true;
    else if (arg === "--help" || arg === "-h") opts.help = true;
    else if (arg === "--bump" && argv[i + 1]) opts.bump = argv[++i];
    else if (arg.startsWith("--bump=")) opts.bump = arg.slice("--bump=".length);
    else if (arg === "--set" && argv[i + 1]) opts.set = argv[++i];
    else if (arg.startsWith("--set=")) opts.set = arg.slice("--set=".length);
    else throw new Error(`Unknown argument: ${arg}`);
  }
  return opts;
}

function printHelp() {
  console.log(`Neiro Smart Version Manager

Usage:
  node scripts/bump-version.mjs [options]

Options:
  --dry-run, -n      Preview analysis and new version without modifying files
  --bump <level>     Override detected level (major | minor | patch)
  --set <X.Y.Z>      Set an explicit version number
  --pre1, --0x       On 0.x.y, map breaking changes to minor instead of major
  --commit           Stage updated version files and commit (chore(release): bump version to vX.Y.Z)
  --tag              Create annotated git tag vX.Y.Z (implies --commit if files changed)
  --changelog        Print categorized markdown release notes for commits since baseline
  --json             Print machine-readable JSON summary
  --help, -h         Show this help
`);
}

function main() {
  const opts = parseArgs(process.argv.slice(2));
  if (opts.help) {
    printHelp();
    return;
  }

  const rootDir = process.cwd();
  const pkg = JSON.parse(fs.readFileSync(path.join(rootDir, "package.json"), "utf8"));
  const currentVersion = pkg.version;
  const baseline = findBaseline(rootDir);
  const commits = readGitCommitsSince(rootDir, baseline.commit);
  const diffSignals = analyzeDiffSignals(readGitDiffSince(rootDir, baseline.commit));

  const analysis = determineBump({
    currentVersion,
    commits,
    diffSignals,
    pre1: opts.pre1,
  });

  if (opts.set) {
    parseSemver(opts.set);
    analysis.nextVersion = opts.set;
    analysis.level = "manual";
    analysis.reasons = [`explicit --set ${opts.set}`];
  } else if (opts.bump) {
    if (!["major", "minor", "patch"].includes(opts.bump)) {
      throw new Error(`Invalid --bump value "${opts.bump}" (expected major, minor, or patch)`);
    }
    analysis.level = opts.bump;
    analysis.nextVersion = incrementSemver(currentVersion, opts.bump);
    analysis.reasons = [`manual --bump ${opts.bump}`];
  }

  const changed = analysis.nextVersion !== currentVersion;
  let updatedFiles = [];

  if (!opts.dryRun && changed) {
    updatedFiles = applyVersionToFiles(rootDir, analysis.nextVersion);
    if ((opts.commit || opts.tag) && updatedFiles.length > 0) {
      execFileSync("git", ["add", ...updatedFiles], { cwd: rootDir, stdio: "inherit" });
      execFileSync(
        "git",
        ["commit", "-m", `chore(release): bump version to v${analysis.nextVersion}`],
        { cwd: rootDir, stdio: "inherit" },
      );
    }
    if (opts.tag) {
      execFileSync(
        "git",
        ["tag", "-a", `v${analysis.nextVersion}`, "-m", `Neiro v${analysis.nextVersion}`],
        { cwd: rootDir, stdio: "inherit" },
      );
    }
  }

  if (opts.json) {
    console.log(
      JSON.stringify(
        {
          baseline: baseline.label,
          dryRun: opts.dryRun,
          changed,
          updatedFiles,
          ...analysis,
        },
        null,
        2,
      ),
    );
    return;
  }

  console.log(`Baseline:        ${baseline.label} (${commits.length} commit(s) analyzed)`);
  console.log(`Current version: ${currentVersion}`);
  console.log(`Detected bump:   ${analysis.level}`);
  console.log(`Next version:    ${analysis.nextVersion}${opts.dryRun ? " (dry-run)" : ""}`);
  if (analysis.reasons.length > 0) {
    console.log(`Reasons:         ${analysis.reasons.join("; ")}`);
  }
  if (!changed) {
    console.log("No version bump required for these changes.");
  } else if (!opts.dryRun) {
    console.log(`Updated files:   ${updatedFiles.join(", ")}`);
  }

  if (opts.changelog && commits.length > 0) {
    console.log("\n" + formatChangelog(analysis.nextVersion, analysis.commits));
  }
}

const isDirectRun = process.argv[1] && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href;
if (isDirectRun) {
  try {
    main();
  } catch (err) {
    console.error(`Error: ${err instanceof Error ? err.message : String(err)}`);
    process.exit(1);
  }
}
