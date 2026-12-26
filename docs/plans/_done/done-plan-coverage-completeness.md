# Plan: Coverage completeness, floors and fresh canonical baseline

**Status:** DONE — executed 2026-12-26 and archived under `_done/` after its acceptance
command passed. The five phases lived in the coverage-lane session plan until they
closed; this file is the durable record.
**Owner:** coverage lane (lead session), branch `0.0.44`.
**Created:** 2026-12-26.

## Origin

Copilot assessment (2026-12-26): "Coverage is strongest in UI and foundational Rust
code, but the floors cover only a subset of the workspace. The principal gaps are
single-crate floors for many crates, unfloored critical crates, and fresh instrumented
Rust/UI measurements."

Verdict: the project foundation is strong — `foundation`'s floor is 97.0 and the fresh
canonical measurement is 99.10% lines. The assessment was about coverage-gate
coverage, breadth and freshness, not code quality. At the time: 36 crates floored;
four Critical floors below the 90 target (kasirmu-core 83.5, modules-inventory 76.0,
platform-sync 87.7, kasirmu-cloud 76.3); both Tauri shells (`kasirmu-app`,
`kasirmu-mobile`) excluded from the coverage run; UI floors only aggregate; 350
uncovered generated Specta wrapper functions; `_measured` (2026-09-27) and
`_measured_ui` (2026-10-28) stale.

## Phases and what landed

| Phase | Scope | Landing | Outcome |
|---|---|---|---|
| 0 | Fresh canonical baseline (Rust pair + UI pair + CI artifacts) | `e6d4ed478` (CI upload steps), manifest refresh (this record) | Rust pair on snapshot `847b991d3`: identical denominators 141414 lines; run1 117281/141414 = 82.93% (regions 81.60%), run2 117213/141414 = 82.89% (regions 81.55%); all 38 floors + 43-package membership guard green; UI pair on snapshot `67f5709eb`: 33259/36564 lines = 90.96% / 88.36 statements / 86.88 functions / 80.94 branches, 920 files green, 34 area floors green. Recorded in `_measured_workspace_2026_12_26`; refreshed `_measured` and `_measured_ui`. |
| 1 | Close the workspace subset gap | `c335598c4` | `_exemptions` table with 5 reasoned exemptions (kasirmu-test-support by tier ruling, plus the giftcards/kitchen/promotions/purchasing lifecycle stubs); verifier parses workspace members from root `Cargo.toml` and fails if any package has neither a floor nor an exemption; self-test + 2 shell rungs. |
| 2 | Bring Tauri shells into the gate | `c3d1828b1` | floors `kasirmu-app` 13.2 and `kasirmu-mobile` 41.4; shells removed from the coverage command exclusions in CI, `scripts/check.sh` and `scripts/dev/coverage.sh`; generated Specta shims excluded from denominators; verifier self-test extended. |
| 3 | UI per-area floors + generated IPC contract | `b37df538e`, `fbd072d5a`, `85926a811`, `7dca36a04`, `511cad187` | 34 `ui_area_floors` entries graded by path prefix; aggregate floors raised to 88.9/86.3/84.8/78.9 after fresh pairs; generated IPC contract test invokes every generated wrapper once and pins snake_case names; eleven guard suites repaired against the migrated IPC surface. |
| 4 | Raise the four below-target Critical crates | cloud/core test slices (`5d12a28f5`, `698e10375`, `638d512f4`, `8f26faa7c`, `ce191414c` and the preceding slices), then `59b958af1` | kasirmu-cloud floor 76.3→88.1 (measured 90.13), kasirmu-core 83.5→88.3 (measured 90.34), modules-inventory 76.0→90.5 (measured 92.52), platform-sync 87.7→88.5 (measured 90.51). All four meet the Critical target 90. |

## Phase 0 details — fresh canonical baseline

### Rust workspace pair

- Snapshot: `git archive HEAD` at `847b991d31204002e387e23ee19abfd45e8cf666` into
  `/Volumes/External/kasirmu-p0-snapshot-...`; `ui/dist` and `ui/dist-mobile` copied in
  from the checkout (gitignored build assets required by `tauri::generate_context!`),
  `ui/node_modules` symlinked.
- Command, twice (2026-12-26T12:16:53Z and 12:32:17Z): fresh PG database
  `p0_snap_20261226_{1,2}` on the local `oz-pg-test-15432` container, disposable Redis
  at `127.0.0.1:16379`, isolated `CARGO_TARGET_DIR`, `cargo llvm-cov clean
  --profraw-only`, then `cargo llvm-cov nextest --workspace --all-features
  --ignore-run-fail --json --output-path /tmp/p0-snap-runN.json`.
- Results: run1 117281/141414 lines = 82.93%, regions 159508/195482 = 81.60%; run2
  117213/141414 lines = 82.89%, regions 159412/195482 = 81.55%. Denominators are
  identical across the pair, and per-crate denominators are identical; covered lines
  differ by 68 (kasirmu-core 67, kasirmu-crypto 1) = 0.04 points (per-crate table in
  the manifest). `verify-coverage-floors.py --json` exited 0 on both runs (38 floors;
  38 floored + 5 exempt of 43 packages).
- Tests in each run: 15864 run: 15849 passed, 15 failed, 17 skipped (nextest retries=2;
  the 15 failures are the in-flight app/api/cli/cloud/mobile/sync tests listed in the
  manifest block; `--ignore-run-fail` still writes the report).
- Headline per-crate measurements: foundation 2416/2438 = 99.10% (floor 97.0),
  kasirmu-bridge 23347/24522 = 95.21% (92.6), kasirmu-core 34159/36882 = 92.62%
  (88.3), kasirmu-cloud 10373/11471 = 90.43% (88.1), modules-inventory 198/214 = 92.52%
  (90.5), platform-sync 6077/6713 = 90.53% (88.5), kasirmu-app 1179/7422 = 15.89%
  (13.2), kasirmu-mobile 3569/8245 = 43.29% (41.4). Full 38-crate table:
  `scripts/coverage-floors.json` `_measured_workspace_2026_12_26.per_crate`.

### UI pair

- Snapshot: `git archive HEAD` at `67f5709eb`, `git init`/commit (so
  `build-id.node.ts` computes a real 7-hex SHA; without `.git`, three footer suites
  fail) and `ui/node_modules` symlinked. Ran twice:
  `npm run test:coverage -- --coverage.reportOnFailure` (2026-12-26T12:28:19Z–12:34:40Z).
- Results: run1 lines 33259/36564 = 90.96%, statements 36907/41768 = 88.36%,
  functions 9618/11070 = 86.88%, branches 23829/29440 = 80.94%; run2 33268/36564 =
  90.98%, statements 36917/41768 = 88.39%, functions 9621/11070 = 86.93%, branches
  23847/29440 = 80.99%; identical denominators; 920 test files passed, 14190 passed /
  3 skipped / 1 todo, exit 0 in both.
- `verify-ui-coverage-floors.py --summary` exited 0 on both runs: 4 aggregate floors
  (88.9 / 86.3 / 84.8 / 78.9, ratcheted 2026-12-26 in `85926a811`) + 34 area floors.
  The fresh observation also caught a real area regression: `api` branches read 67.12%
  vs floor 67.8% at `847b991d3` after `603707e30` retired the unscoped sales fallback
  arms; `67f5709eb` added `listSalesScoped` normalization tests covering the remaining
  branches, bringing `api` branches above floor.

### CI artifacts

`e6d4ed478` makes the `coverage-floors` job upload `coverage-probe.json` as artifact
`coverage-probe` (retention 14 days, error if missing) and the UI job upload
`coverage/ui/coverage-summary.json` + `coverage/ui/lcov.info` as artifact
`ui-coverage-report`.

## Acceptance evidence (2026-12-26)

Command (run from repo root, passed):

```bash
python3.12 scripts/verify/verify-coverage-floors.py --self-test
python3.12 scripts/verify/verify-ui-coverage-floors.py --self-test
python3.12 scripts/verify/verify-coverage-floors.py --json /tmp/p0-snap-run1.json
python3.12 scripts/verify/verify-ui-coverage-floors.py --summary /tmp/p0-ui2-summary1.json
```

| Check | Result |
|---|---|
| Rust verifier self-test | PASS: "all cases passed", main() 6 cases, LADDER OK 10 shell rungs (including unfloored member and exempted member) |
| UI verifier self-test | PASS: 15 cases + shell 6 cases, UI-COVERAGE-FLOORS SHELL LADDER OK 9 cases |
| Rust canonical reports (`/tmp/p0-snap-run1.json`, `run2.json`) | PASS: run1 117281/141414 = 82.93%, regions 81.60%; run2 117213/141414 = 82.89%, regions 81.55%; denominators and per-crate totals identical, 68 covered lines of core/crypto nondeterminism; 38 floors OK in both runs; workspace membership OK |
| UI canonical reports (`/tmp/p0-ui2-summary1.json`, `summary2.json`) | PASS: run1 33259/36564 = 90.96 / 88.36 / 86.88 / 80.94; run2 33268/36564 = 90.98 / 88.39 / 86.93 / 80.99; 4 aggregate + 34 area floors OK |
| Manifest freshness | `_measured` date 2026-12-26 (was 2026-09-27); `_measured_ui` date 2026-12-26; new `_measured_workspace_2026_12_26` block with both runs, per-crate table and caveats |
| CI artifacts | `.github/workflows/dev-ci.yml` upload steps for `coverage-probe` and `ui-coverage-report` (`e6d4ed478`) |

## Caveats recorded with the measurement

- The branch moved during measurement. The Rust pair was taken on snapshot `847b991d3`;
  while it ran, `4a41af017` (lan.peer security events), `793946637` (image-push writer
  guard) and other commits landed, and the UI pair was taken at `67f5709eb`. Both
  snapshots are recorded in the manifest; a future canonical pair should pin one SHA
  for both.
- 15 tests failed at the Rust snapshot under nextest retries and `--ignore-run-fail`
  (listed per run in the manifest block). The report still wrote and the floors
  verifier passed; a suite-green rerun at a quiet commit remains owed.
- Rust covered-line counts jitter by 68 units between identical runs (kasirmu-core 67,
  kasirmu-crypto 1; 0.04 points). Denominators are identical and every floor passes in
  both runs; the same nondeterminism class as the UI v8 remap.
- The UI snapshot was `git init`-ed before measuring because `build-id.node.ts` falls
  back to `"unknown"` without `.git`, failing three footer tests. `--coverage.reportOnFailure`
  was passed for safety; both runs exited 0 (green), so it did not change coverage.
- UI covered-unit counts jitter by a few units between identical runs (v8-remapped
  counters); denominators are identical and the 2-point floor margin absorbs it.
- The testing lane ratcheted the UI aggregate floors to 88.9 / 86.3 / 84.8 / 78.9
  (`85926a811`) while the pair ran; both UI verifier runs pass against those floors.
- No earlier `_ratchet_*` or measurement record was deleted; the new block is additive.

## Follow-ups (outside this plan)

- Bridge floor ratchets continue per measurement (`becad4084` took it to 92.6; the
  fresh canonical measurement at `847b991d3` reads 95.21%).
- A single-SHA canonical rerun when the suite is green at a quiet commit.
