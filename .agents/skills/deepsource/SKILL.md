---
name: deepsource
description: >
  Retrieve code review results from DeepSource — issues, vulnerabilities, report cards,
  and analysis runs. Use when asked about code quality, security findings, dependency
  CVEs, coverage metrics, or analysis status.
---

<!-- Vendored into kasir.mu from https://github.com/DeepSourceCorp/skills
     (skills/deepsource/SKILL.md) at commit 335482179ca35c6059c87fdac0a4076f531e9f9d,
     MIT License, Copyright (c) 2026 DeepSource Corp. The upstream body below is
     kept verbatim; kasir.mu-specific rules live in the final section so an
     upstream re-sync is a diff of everything above that section. Two local
     deviations above that section: the --path example names a real tree
     path (the upstream illustrative example does not exist here and read
     as drift), and the audit footer at the end. -->

# DeepSource CLI

## Authentication

```bash
deepsource auth login
```

## Goals

### Get code review issues

```bash
deepsource issues --output json
```

Narrow by severity, category, or path:
```bash
deepsource issues --severity critical,major --output json
deepsource issues --category security,bug-risk --output json
deepsource issues --path crates/kasirmu-core/src --output json
deepsource issues --path crates/kasirmu-bridge/src/auth --output json
deepsource issues --severity critical --category security --limit 20 --output json
```

Scope to a PR or branch:
```bash
deepsource issues --pr 42 --output json
deepsource issues --default-branch --output json
```

### Get report card

```bash
deepsource report-card --output json
```

Returns grades (A-F) and scores for security, reliability, complexity, hygiene, coverage, and an aggregate.

Scope to a PR or commit:
```bash
deepsource report-card --pr 42 --output json
deepsource report-card --commit abc123 --output json
```

### Get vulnerabilities

```bash
deepsource vulnerabilities --output json
```

Filter by severity:

```bash
deepsource vulnerabilities --severity critical,high --output json
```

Scope to a PR or branch:

```bash
deepsource vulnerabilities --pr 42 --output json
deepsource vulnerabilities --default-branch --output json
```

### Check analysis status

```bash
deepsource repo status --output json
deepsource runs --output json
deepsource runs --commit abc123 --output json
```

`repo status` shows activation and configured analyzers. `runs` shows recent analysis run history.

## Key patterns

- **Auto-detection:** Inside a git repo the CLI auto-detects the repo and current branch. Use `--repo` when outside the repo or targeting a different one. Use scope flags (`--pr`, `--commit`, `--default-branch`) to override the auto-detected branch.
- **Always use `--output json`** for machine-readable output.
- **Repo format:** `--repo provider/owner/name` — providers: `gh`, `gl`, `bb`, `ads`.
- **Scope flags are mutually exclusive:** `--commit`, `--pr`, and `--default-branch` cannot be combined. Omit all three to use auto-detection.

## Documentation

Full CLI docs: https://deepsource.com/docs/developers/cli/installation

Run `deepsource <command> --help` for detailed flag reference.

## kasir.mu addendum (local rules — not upstream)

- **Repository scope:** this checkout is `gh/kardelitaitu/kasirmu`. Inside it the CLI auto-detects repo and branch; pass `--repo gh/kardelitaitu/kasirmu` only when running from elsewhere. For pull-request work prefer `--pr <number>` over branch auto-detection, because the shared checkout branch moves under other lanes.
- **Configuration already exists:** `.deepsource.toml` at the repo root is deliberately tuned (ES-module TypeScript/React, generated bindings and Tauri shims excluded, tests classified as tests, raised complexity thresholds). Read its header before proposing config changes; do not regenerate it from defaults.
- **Quality gates are dashboard-only:** which categories block a run is set in the DeepSource dashboard (Settings, Quality Gates, Issue Reporting), not in `.deepsource.toml`. The intended gate is Security blocking, with other categories reported without blocking. A red DeepSource check with no new inline issues usually means the dashboard gate, not a config error — confirm with `deepsource issues --pr <number> --output json` before changing any file, and report dashboard-only blockers as owner actions instead of code fixes.
- **CLI availability and auth:** the CLI is installed at `~/.local/bin/deepsource` on the maintainer Mac and authenticated; non-login SSH shells do not have `~/.local/bin` on PATH, so export it first. If `deepsource` is not installed or `deepsource auth login` has not been run, say so plainly and stop at that boundary. Authentication is the owner's interactive step; never search `.env` or other files for a DeepSource token to work around it.
- **Fixing findings:** a finding is a claim to verify against the code, not an order. Reproduce or refute it first, fix real issues under the repo TDD skill with scoped tests run before committing, and commit only your own files by pathspec in this shared checkout. Never push or merge without the owner's explicit order.
- **Secrets findings:** never paste a suspected secret value into chat, a commit message, or a suppression comment. Name the file and line, treat the value as compromised until the owner rotates it, and only then remove it from the tree.
- **Report with evidence:** state the scope queried (PR, commit, or default branch), counts by severity and category from the JSON output, which findings are new versus pre-existing, and what remains dashboard-only or unverified.

> last audited 28-12-26 by skill-drift-guard
