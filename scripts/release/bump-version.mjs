#!/usr/bin/env node
/**
 * scripts/release/bump-version.mjs — bump the release version everywhere it is written.
 *
 * Cross-platform port of `scripts/bump-version.ps1`, which needed PowerShell and
 * therefore could not run on the macOS development machine. The replacement set,
 * the failure accounting and the post-bump verification are the same; only the
 * interpreter changed.
 *
 * Usage (from anywhere — paths resolve against the repo root, never the cwd):
 *   node scripts/release/bump-version.mjs 0.0.43
 *   node scripts/release/bump-version.mjs 0.0.43 --dry-run
 *   node scripts/release/bump-version.mjs 0.0.43 --no-lockfiles --no-gate
 *   node scripts/release/bump-version.mjs 0.0.43 --root /tmp/mirror   # test a copy
 *
 * What a real run does, in order:
 *   1. Reads the current version from `Cargo.toml` (the workspace authority).
 *   2. Refuses a backwards or identical bump.
 *   3. Validates EVERY pattern below against the working tree. One missing file
 *      or one non-matching pattern fails the whole bump before anything is
 *      written — a silent skip is how AGENTS.md drifted in 0.0.26 and how the
 *      status-bar label rotted for two releases at 0.0.25.
 *   4. Writes, then sweeps every touched file for the old version.
 *   5. Refreshes `Cargo.lock` and both `package-lock.json` files.
 *   6. Runs the release gate (`scripts/checks/check-release-version.mjs`) as the last word.
 *
 * `--dry-run` performs steps 1–3 and reports what would change, writing nothing.
 * `--root <dir>` points the same logic at a mirror tree, which is how this script
 * is tested without touching a locked release version.
 *
 * `crates/kasirmu-test-support/Cargo.toml` is covered even though the PowerShell
 * original skipped it: the crate is not a workspace member, so its own `version`
 * does not follow `[workspace.package]` and lagged a release behind the last time
 * it was left out. It is optional — a checkout without it still bumps.
 *
 * DROPPED 2026-12-07 with the port — these four patterns matched nothing because
 * the surfaces now render the live version instead of a literal:
 *   ui/src/features/design/TooltipPreview.tsx
 *   ui/src/features/setup/ProvisioningFlow.tsx
 *   ui/src/__tests__/ProvisioningFlow.test.tsx
 *   ui/src/features/staff/components/StaffManagementFooter.tsx
 *   ui/src/__tests__/StaffManagementScreen.test.tsx  (asserts the live stamp now)
 *
 * DROPPED 2026-12-26 — these four patterns matched nothing after the version
 * surfaces moved to live values:
 *   AGENTS.md `(expect: ${cur})` — §7.5 now expects `.githooks`, not a version.
 *   AGENTS.md `version lock: ${cur}` — the line left §7.5 in the economy rewrite.
 *   website/src/i18n/{en,id}.json `"versionValue": "${cur}"` and the literal
 *   `subtitle` — the download page renders the live `{version}` placeholder and
 *   `versionValue` is gone (website/src/__tests__/download-trial-callout.test.ts
 *   asserts both are undefined).
 *
 * @module
 */
// skipcq: JS-0833 -- .mjs is an ES module by extension; the JavaScript analyzer parses it as a script despite module_system = "es-modules" (see .deepsource.toml)
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { spawnSync } from 'node:child_process';

/** U+2014, built from a code point so this source stays pure ASCII. */
const EM_DASH = '\u2014';

const SEMVER = /^\d+\.\d+\.\d+$/;
const SCRIPT_DIR = dirname(fileURLToPath(import.meta.url));
const DEFAULT_ROOT = resolve(SCRIPT_DIR, '..', '..');

const USAGE = `bump-version <MAJOR.MINOR.PATCH> [options]

  --dry-run        validate every pattern and report, write nothing
  --no-lockfiles   skip the Cargo.lock / package-lock.json refresh
  --no-gate        skip scripts/checks/check-release-version.mjs
  --root <dir>     operate on a mirror tree instead of this checkout
  -h, --help       this text`;

/**
 * Print an error and exit non-zero.
 * @param {string} message
 * @returns {never}
 */
function die(message) {
  console.error(`bump-version: ${message}`);
  process.exit(1);
}

/**
 * Parse argv into options. The first bare argument is the target version.
 * @param {string[]} argv
 */
function parseArgs(argv) {
  const opts = {
    target: null,
    dryRun: false,
    lockfiles: true,
    gate: true,
    root: DEFAULT_ROOT,
    help: false,
  };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--dry-run') opts.dryRun = true;
    else if (arg === '--no-lockfiles') opts.lockfiles = false;
    else if (arg === '--no-gate') opts.gate = false;
    else if (arg === '--help' || arg === '-h') opts.help = true;
    else if (arg === '--root') {
      const value = argv[i + 1];
      if (!value || value.startsWith('--')) die('--root needs a directory');
      opts.root = resolve(value);
      i += 1;
    } else if (arg.startsWith('--')) die(`unknown option ${arg}`);
    else if (opts.target) die('pass exactly one target version');
    else opts.target = arg;
  }
  return opts;
}

/**
 * True when `next` is strictly newer than `current` on MAJOR.MINOR.PATCH.
 * @param {string} current
 * @param {string} next
 */
function isNewer(current, next) {
  const c = current.split('.').map(Number);
  const n = next.split('.').map(Number);
  for (let i = 0; i < 3; i += 1) {
    if (n[i] > c[i]) return true;
    if (n[i] < c[i]) return false;
  }
  return false;
}

/**
 * Read a repo-relative file.
 * @param {string} root
 * @param {string} rel
 */
function readFile(root, rel) {
  return readFileSync(join(root, rel), 'utf8');
}

/**
 * The version the workspace declares — `[workspace.package] version` is the
 * first `version = "…"` line in the root manifest.
 * @param {string} root
 */
function currentVersion(root) {
  const toml = readFile(root, 'Cargo.toml');
  const match = /^version\s*=\s*"([^"]+)"/m.exec(toml);
  if (!match) die('could not parse the current version from Cargo.toml');
  return match[1];
}

/**
 * Every (file, find, replace) the bump owns.
 *
 * `find` strings are the smallest unique literals that carry the version, which
 * is why several of them quote a few characters of surrounding syntax: the same
 * version number appears in prose elsewhere and must not be rewritten there.
 *
 * @param {{ cur: string, next: string, root: string }} args
 * @returns {{ file: string, find: string, replace: string }[]}
 */
function buildOps({ cur, next, root }) {
  const ops = [];
  /**
   * @param {string} file
   * @param {string} find
   * @param {string} replace
   */
  const add = (file, find, replace) => ops.push({ file, find, replace });

  // ── AGENTS.md ────────────────────────────────────────────────────────────
  // The root mirror is the only rules mirror left: `.agents/management/AGENTS.md`
  // was deleted on 2026-09-24 by 5ec0ca164, and a pattern pointed at a missing
  // path is a hard failure here, not a no-op.
  add('AGENTS.md', `**Version is locked at \`${cur}\`.`, `**Version is locked at \`${next}\`.`);
  add('AGENTS.md', `| Version | Locked at \`${cur}\`.`, `| Version | Locked at \`${next}\`.`);
  add('AGENTS.md', `on branch \`${cur}\`.`, `on branch \`${next}\`.`);

  // ── Rust / Tauri / UI manifests ──────────────────────────────────────────
  add('Cargo.toml', `version = "${cur}"`, `version = "${next}"`);

  // `kasirmu-test-support` is not a workspace member, so it carries its own
  // `version` and would otherwise stay at the previous release. The line's
  // column alignment is preserved by rebuilding it from the file itself rather
  // than from the workspace's spacing.
  const testSupportFile = 'crates/kasirmu-test-support/Cargo.toml';
  if (existsSync(join(root, testSupportFile))) {
    const own = /^version(\s*)=\s*"([^"]+)"/m.exec(readFile(root, testSupportFile));
    if (own) add(testSupportFile, own[0], `version${own[1]}= "${next}"`);
  }
  add('apps/desktop-tauri/tauri.conf.json', `"version": "${cur}",`, `"version": "${next}",`);
  add('apps/mobile-tauri/tauri.conf.json', `"version": "${cur}",`, `"version": "${next}",`);
  add('ui/package.json', `"version": "${cur}",`, `"version": "${next}",`);
  add('ui/package-lock.json', `"version": "${cur}",`, `"version": "${next}",`);

  // ── Docker cache-priming manifests ───────────────────────────────────────
  add('ops/docker/Dockerfile.server', `version = "${cur}"`, `version = "${next}"`);
  add('ops/docker/Dockerfile.unified', `version = "${cur}"`, `version = "${next}"`);

  // ── Go license server ────────────────────────────────────────────────────
  // Go has no CARGO_PKG_VERSION equivalent, so the health endpoint reads a
  // literal. It was missed for a whole release cycle once; the Go test
  // TestAdminHealthB31 now pins it against Cargo.toml.
  add(
    'apps/license-server/admin_dashboard.go',
    `const adminDashboardVersion = "${cur}"`,
    `const adminDashboardVersion = "${next}"`,
  );

  // ── UI strings that still hold a literal ─────────────────────────────────
  add(
    'ui/src/features/auth/LicenseActivationScreen.tsx',
    `useState<string>('${cur}')`,
    `useState<string>('${next}')`,
  );
  add('ui/src/features/auth/StaffLoginScreen.tsx', `v${cur}`, `v${next}`);
  add(
    'ui/src/features/auth/__tests__/LicenseActivationScreen.test.tsx',
    `Version ${cur}`,
    `Version ${next}`,
  );

  // ── Fluent status-bar label (StatusBar.tsx renders this key) ─────────────
  add('shared-ui/locales/shared.ftl', `statusbar-version = v${cur}`, `statusbar-version = v${next}`);
  add(
    'shared-ui/locales/shared.id.ftl',
    `statusbar-version = v${cur}`,
    `statusbar-version = v${next}`,
  );

  // ── Website ──────────────────────────────────────────────────────────────
  // The marketing package tracks its own version and may lag Cargo (it was
  // 0.0.32 while Cargo was 0.0.33), so the old string comes from its manifest.
  let websiteVersion = cur;
  const websitePkg = join(root, 'website/package.json');
  if (existsSync(websitePkg)) {
    const parsed = /"version"\s*:\s*"([^"]+)"/.exec(readFile(root, 'website/package.json'));
    if (parsed) websiteVersion = parsed[1];
  }
  add(
    'website/package.json',
    `"version": "${websiteVersion}",`,
    `"version": "${next}",`,
  );
  add(
    'website/package-lock.json',
    `"version": "${websiteVersion}",`,
    `"version": "${next}",`,
  );

  // The download page's `{version}` placeholder and `versionValue` key are
  // rendered from the package at build time (asserted absent by
  // website/src/__tests__/download-trial-callout.test.ts) — no i18n literal to bump.

  // ── README ───────────────────────────────────────────────────────────────
  add(
    'README.md',
    `**Current release** | **v${cur}**`,
    `**Current release** | **v${next}**`,
  );
  add(
    'README.md',
    `### Transparent gap disclosure (v${cur} current state)`,
    `### Transparent gap disclosure (v${next} current state)`,
  );

  return ops;
}

/**
 * Run a child process and fail the bump on a non-zero status.
 * @param {string} command
 * @param {string[]} args
 * @param {string} cwd
 */
function run(command, args, cwd) {
  const result = spawnSync(command, args, { cwd, stdio: 'inherit' });
  if (result.error) die(`could not run ${command}: ${result.error.message}`);
  if (result.status !== 0) die(`${command} ${args.join(' ')} exited ${result.status}`);
}

/**
 * Today as YYYY-MM-DD in local time, matching the changelog's existing headings.
 */
function today() {
  const now = new Date();
  const pad = (n) => String(n).padStart(2, '0');
  return `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}`;
}

/**
 * Strip HTML comments. Audit stamps are historical records of earlier version
 * moves, not live version references, and must not fail the stale sweep.
 * @param {string} text
 */
function stripHtmlComments(text) {
  return text.replace(/<!--[\s\S]*?-->/g, '');
}

/**
 * The stale-reference test used per file after writing. Markdown is graded only
 * on its live lock/release claims — release prose legitimately mentions old
 * versions ("missing until 0.0.36").
 * @param {string} rel
 * @param {string} text
 * @param {string} oldVersion
 */
function stillStale(rel, text, oldVersion) {
  const body = stripHtmlComments(text);
  if (!rel.endsWith('.md')) return body.includes(oldVersion);
  const escaped = oldVersion.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const claim = new RegExp(
    [
      `^\\s*\\|\\s*\\*\\*Version Lock\\*\\*\\s*\\|\\s*\\*\\*Version is locked at \`?${escaped}\`?\\.`,
      `\\bLatest release:\\s*\\*\\*v${escaped}\\*\\*`,
      `\\*\\*Current release\\*\\*\\s*\\|\\s*\\*\\*v${escaped}\\*\\*`,
      `- \\*\\*Version is locked at the current release \\(\`?${escaped}\`?\\)`,
    ].join('|'),
    'm',
  );
  return claim.test(body);
}

function main() {
  const opts = parseArgs(process.argv.slice(2));
  if (opts.help) {
    console.log(USAGE);
    return;
  }
  if (!opts.target) die(`missing target version\n\n${USAGE}`);
  if (!SEMVER.test(opts.target)) {
    die(`"${opts.target}" is not MAJOR.MINOR.PATCH (for example 0.0.43)`);
  }
  if (!existsSync(join(opts.root, 'Cargo.toml'))) {
    die(`no Cargo.toml under ${opts.root} — pass --root <checkout>`);
  }

  const cur = currentVersion(opts.root);
  const next = opts.target;
  console.log(`Current version: ${cur}`);
  console.log(`Target version : ${next}`);
  if (cur === next) {
    console.log(`Already at ${next}. Nothing to do.`);
    return;
  }
  if (!isNewer(cur, next)) {
    die(`target ${next} is not newer than ${cur} — refusing to bump backwards`);
  }

  const ops = buildOps({ cur, next, root: opts.root });

  // ── Phase 1: validate everything, write nothing ──────────────────────────
  /** @type {Map<string, string>} */
  const contents = new Map();
  /** @type {string[]} */
  const failures = [];
  /** @type {Set<string>} */
  const touched = new Set();

  for (const op of ops) {
    if (!contents.has(op.file)) {
      try {
        contents.set(op.file, readFile(opts.root, op.file));
      } catch {
        failures.push(`MISSING FILE: ${op.file}`);
        continue;
      }
    }
    const text = contents.get(op.file);
    if (!text.includes(op.find)) {
      failures.push(`NO MATCH in ${op.file} (expected: ${JSON.stringify(op.find)})`);
      continue;
    }
    touched.add(op.file);
  }

  const changelogFile = 'CHANGELOG.md';
  const heading = `## [${next}] ${EM_DASH} ${today()}`;
  try {
    if (!contents.has(changelogFile)) {
      contents.set(changelogFile, readFile(opts.root, changelogFile));
    }
    const changelog = contents.get(changelogFile);
    if (!changelog.includes(`## [${next}]`)) {
      if (!/^## \[/m.test(changelog)) {
        failures.push(`${changelogFile} has no "## [" heading to anchor the new entry`);
      } else {
        touched.add(changelogFile);
      }
    }
  } catch {
    failures.push(`MISSING FILE: ${changelogFile}`);
  }

  if (failures.length > 0) {
    console.error(`\nBUMP FAILED — ${failures.length} problem(s), nothing written:`);
    for (const failure of failures) console.error(`  - ${failure}`);
    process.exit(1);
  }
  console.log(`\nAll ${ops.length} version-string patterns resolved.`);

  if (opts.dryRun) {
    for (const file of [...touched].sort()) console.log(`WOULD UPDATE: ${file}`);
    console.log(`WOULD INSERT: ${changelogFile} (${heading})`);
    console.log('\nDRY RUN COMPLETE — no files were modified.');
    return;
  }

  // ── Phase 2: apply in memory, one write per file ──────────────────────────
  for (const op of ops) {
    const text = contents.get(op.file);
    // Matches the PowerShell `.Replace` semantics: every occurrence.
    contents.set(op.file, text.split(op.find).join(op.replace));
  }

  const changelog = contents.get(changelogFile);
  if (!changelog.includes(`## [${next}]`)) {
    const anchor = /^## \[/m.exec(changelog);
    if (anchor) {
      // LF, not CRLF: `.gitattributes` pins `eol=lf`, and the PowerShell
      // original's CRLF block produced mixed endings in this file.
      const block =
        `${heading}\n\nRelease notes: see docs/records/releases/CHANGELOG-${next}.md ` +
        '(reviewed before tagging).\n\n---\n\n';
      contents.set(
        changelogFile,
        changelog.slice(0, anchor.index) + block + changelog.slice(anchor.index),
      );
    }
  }

  for (const file of [...touched].sort()) {
    writeFileSync(join(opts.root, file), contents.get(file), 'utf8');
    console.log(`Updated: ${file}`);
  }
  if (contents.get(changelogFile).includes(heading)) {
    console.log(`Updated: ${changelogFile} (inserted ${heading})`);
  }

  // ── Phase 3: prove the old version is gone from everything we own ────────
  /** @type {string[]} */
  const stale = [];
  for (const file of touched) {
    if (stillStale(file, readFile(opts.root, file), cur)) stale.push(file);
  }
  if (stale.length > 0) {
    for (const file of stale) console.error(`STALE: ${file} still contains ${cur}`);
    die(`${stale.length} file(s) still carry the old version — the bump is incomplete`);
  }
  console.log(`No stale ${cur} references in ${touched.size} owned file(s).`);

  // ── Phase 4: lockfiles, then the release gate as the final word ──────────
  if (opts.lockfiles) {
    console.log('\nRefreshing lockfiles...');
    // `cargo metadata` resolves and rewrites Cargo.lock without compiling.
    run('cargo', ['metadata', '--format-version', '1'], opts.root);
    const npm = process.platform === 'win32' ? 'npm.cmd' : 'npm';
    for (const dir of ['ui', 'website']) {
      if (existsSync(join(opts.root, dir))) {
        run(npm, ['install', '--package-lock-only', '--no-audit', '--no-fund'], join(opts.root, dir));
      }
    }
  }

  if (opts.gate) {
    console.log(`\nRunning release version gate: node scripts/checks/check-release-version.mjs ${next}`);
    run(process.execPath, [join(opts.root, 'scripts/checks/check-release-version.mjs'), next], opts.root);
  }

  console.log(`\nVersion bumped from ${cur} to ${next}.`);
}

main();
