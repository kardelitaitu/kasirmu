# `scripts/` — repository tooling index

This directory holds the repository's gate scripts, generators, release helpers, and
developer utilities. Scripts are grouped by **what they are for** into subdirectories;
the repository-root entry points and the files every runner imports stay at the top.

## Start here — the entry points

| Script | What it does |
|---|---|
| `check.sh` | The FULL local gate matrix (`bash scripts/check.sh`). Run from the repo root. |
| `check.ps1` | Windows mirror of the dev gate (`scripts\check.ps1`). |
| `deploy-website.bat` | Windows double-click launcher for `scripts/release/wrangler-deploy.sh` (run from the repo root; it `cd`s there itself). |
| `START_TABLET_HMR.bat` | Windows double-click launcher for `scripts/android/android-dev-hmr.ps1`. |
| `run-pre-push.py` | Parallel local pre-push orchestrator (`.githooks/pre-push` calls this only). |
| `run-e2e.mjs` | Unified E2E test runner (Docker → Vite → Playwright → cleanup). |
| `checks/check-ui.mjs` | Unified UI validation runner (`ui/`'s `npm run check:all`). |
| `gates.json` | Single source of truth for gate IDs, labels, runners and CI jobs. |
| `verify/verify-selftests-wired.py` | Fails when a checker's `--self-test` is invoked by no runner. |
| `tests/census-checker-contracts.py` | Census of checkers' self-test/ladder/root/wired contract. |
| `verify/verify-selftest-sweep.py` | Runs every checker's self-test in one roster. |

## How to run a script

Run from the repo root. Python gates need the interpreter resolved by `python-env.sh`
(`python3.12` on this host); the matrix resolves it once and exports it.

```bash
bash scripts/check.sh                            # all local gates
python3.12 scripts/verify/verify-root-policy.py  # one gate
node scripts/checks/check-ui.mjs                 # UI gates
python3.12 scripts/verify/verify-selftests-wired.py  # self-test wiring
```

Most `verify-*` / `check-*` / `classify-*` / `census-*` scripts accept `--self-test` or
have a sibling self-test. `scripts/gates.json` is the roster the runners and CI agree on;
`python3.12 scripts/verify/verify-ci-docs-drift.py` checks that agreement.

## Layout

| Directory | Holds | Count |
|---|---|---|
| `scripts/` (top level) | Entry points, baselines (`*-baseline.json`, `*-budget.json`), shared config (`gates.json`), and modules the runners import (`python-interpreter.mjs`, `updater-crypto.mjs`, `font-freshness.mjs`, `allowlist-schema.py`) and the two Windows `.bat` launchers | 42 files |
| `scripts/checks/` | Content/consistency gates (`check-*`) | 42 files |
| `scripts/verify/` | Exhaustive gates (`verify-*`), audits, parity and boundary checks | 52 files |
| `scripts/release/` | Release, deploy, signing, branding and license-key helpers | 20 files |
| `scripts/android/` | Android/tablet build, device probe and HMR helpers | 10 files |
| `scripts/db/` | Database backup/restore, Postgres reset, write-transaction checker | 9 files |
| `scripts/dev/` | Local dev environment, diagnostics, generators, scans, fix-ups | 66 files |
| `scripts/tests/` | Tooling regression tests (`test-*`), census and classify scripts | 19 files |
| `scripts/lib/` | Shared library modules (`entry-point.mjs`) | — |
| `scripts/__tests__/` | Node test-runner tests for the scripts | — |
| `scripts/examples/` | Example Lua business-rule scripts | — |
| `scripts/updater-compat-check/` | Small Rust crate that grades updater compatibility | — |

## Conventions

- **Directory means family.** `checks/` holds content gates (`check-*`), `verify/` holds
  exhaustive gates (`verify-*`), `tests/` holds regression tests of the tooling
  (`test-*`), `release/`, `android/`, `db/` and `dev/` hold the operations their names
  say.
- **Prefix still means role.** `check-*` = a content gate, `verify-*` = an exhaustive
  gate, `test-*` = a regression test of the tooling, `generate-*` = writes a derived
  file, `census-*` / `classify-*` = report-only analysis.
- **Baselines live beside their checker.** A `*-baseline.json` / `*-budget.json` is read by
  the checker with the matching name; move them together. The baselines shared by
  several checks live at the `scripts/` top level.
- **Add a gate in three places:** the script, `scripts/gates.json`, and its runner
  (`check.sh` / CI workflow). `verify-ci-docs-drift.py` and `check-gate-runners.py` fail when
  those agree only partially.
- **Self-test first.** A new `check-*` / `verify-*` should carry `--self-test` (or a sibling
  `test-*`), be wired into a runner, and be counted by `census-checker-contracts.py`.
- **Never hardcode the checkout root.** Derive it from `__file__` / `$0` / `import.meta.url`.
- **Root-only files are allowlisted.** `verify-root-policy.py` gates the repo root; this
  directory is not scanned for files.
- **Do not run `git clean -x` from here** — `.env` lives at the repo root and is ignored.

## Tests

Run the tooling tests with `node --test scripts/__tests__/*.test.mjs`; the full matrix is
`bash scripts/check.sh`. The doc gates are:

```bash
python3.12 scripts/verify/verify-root-policy.py
python3.12 scripts/checks/check-docs-budget.py
python3.12 scripts/verify/verify-ci-docs-drift.py
```
