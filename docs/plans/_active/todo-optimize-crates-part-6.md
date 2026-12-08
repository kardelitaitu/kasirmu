## §11ZA — O-M99: — the money doc named two files that no longer held the risk, and the real answer was three (2026-10-23)

Landed in `2e167e28b`, `0cd2247a0`.

**O-M99 · foundation — `Money::default`'s doc listed call sites that had moved, so the one place a reader would look was empty** — resolved in §11ZA.

### 1. The claim, and what is actually true

`foundation/src/money.rs` documents a USD stand-in that no business money should ever be built
from, and names where the fallback is live:

> `#[serde(default)]` fields of type `Money` (e.g. `modules/sales` `SaleLine::tax_amount`,
> `Sale::subtotal`)

Measured with `git grep -n 'serde(default)'` over every non-test `.rs`, then reading the next
three lines for a `Money` type:

- those fields are in **`foundation/src/sales.rs`**, not `modules/sales` -- that module holds a
  different `SaleLine` and no `tax_amount` at all;
- there are **THREE**, not two: `SaleLine::tax_amount`, `Sale::subtotal`, `Sale::tax_total`.

A stale claim about a STAND-IN CURRENCY is worse than no claim: it sends a reader to a file that
does not hold the risk. Corrected, with the derivation command stated so the next reader can
re-measure rather than trust.

### 2. A line number I wrote wrong in the same edit

The first draft of the correction cited `:45`, `:122` and `:126` for those three fields. Two were
wrong -- the real lines were 45, 123 and 127. Rather than fix the digits, the line numbers were
REMOVED: a field name survives a refactor and a line number does not, and the numbers had
already drifted inside a single edit. That sentence is now in the comment, so the next writer
does not re-add them.

### 3. The risk is smaller than the comment implied, and the reason is worth having

`minor_units` is ZERO, so the stand-in is zero money, and `Money`'s arithmetic refuses to mix
currencies: `checked_add` returns `None` on a mismatch, which is how the refund path rejects a
mixed-currency line (`crates/kasirmu-bridge/src/refunds.rs:146`). A defaulted `tax_amount`
cannot silently corrupt a total -- it can only be compared, and the comparison fails closed.

That was verified rather than assumed: `tax_amount.currency` has **zero** references in the
tree, while `line_total.currency` (the required field) is the one the refund guard reads.

### 4. Pinned, because the doc had drifted once already

`exactly_three_money_fields_use_the_usd_serde_fallback` parses `sales.rs` at COMPILE TIME
(`include_str!`) and asserts the set of fallback fields is exactly those three, plus that the
fallback stays zero money in USD. A move or rename fails the build, not the test.

Verified by breaking it: adding `#[serde(default)]` to `line_total` -- a Money field that must
NOT have it -- reddens the test immediately (at money_tests.rs:1003).

### Verification

```
git grep 'serde(default)' + 3-line read   -> exactly 3 Money fields, all in foundation/src/sales.rs
Money::default() call sites in production -> zero (only its own test at money_tests.rs:778)
tax_amount.currency references            -> zero; line_total.currency is what refunds guard on
cargo doc -p foundation                   -> rc 0, no warnings
cargo test -p foundation                  -> 605 + 23 passed
  fourth field given the attribute        -> pinning test FAILS
```

### Ledger: 165 defined, 165 closed, 0 open.

---

**O-M100 · gates — `check-rbac-citations.py` is wired (`check.sh:736-737`, `dev-ci.yml:1362`) but absent from the standing watch's 20-checker set, so its red was invisible to the campaign cadence; the 2026-12-07 plan-corpus move (`81b39e07b` -> `1683395f3` -> `ded55d5a3`) fed its scan population 31 citation sites it had never seen, and it exited 1 with one substantive misreading** — resolved in §11ZB.

## §11ZB — O-M100: a wired RBAC-citation gate read the permission inventory as a preset, and the corpus move fed it (2026-12-08)

**The instruments, all re-run at HEAD:** the full `scripts/check-*.py` sweep — 29 checkers, 28
green on the first pass. The debt ledger still reads 165 defined / 165 closed / 0 open, and
`check-query-plans.py` still finds no full read of a large table across its 27 probes. **The one
red was a checker the watch does not run.**

`check-rbac-citations.py` is wired — `check.sh:736-737` (gate + self-test) and
`dev-ci.yml:1362` — but it is absent from the standing watch's 20-checker set, so a red here is
invisible to the campaign's cadence. At HEAD it exits 1.

**Cause, and it is a population change rather than new debt.** The gate scans `docs/` only. The
2026-12-07 plan-corpus move (`81b39e07b` -> `1683395f3` -> `ded55d5a3`) relocated the root plan
files into `docs/plans/`, and with them **31 citation sites the gate had never seen**. Rule 1
caught one substantive misreading; Rule 2 caught 30 table-cell citations that
`check-cite-lines.py` cannot grade because they are not backticked.

**The Rule-1 finding was wrong twice over.** `done-todo-restaurant-pos-reliability-part-2.md:711`
cited `rbac_presets.rs:361` — a line that is not a preset but inventory — as the Custom preset's grant of `payments:cash`. Measured against the
source: `PAYMENTS_CASH` is granted at `:119` (Manager), `:177` (Staff) and `:246` (Admin); Owner
holds it by wildcard (`permissions: &["*"]`, `:75`); the inventory occurrence is `:383` — inside
`ALL_ENFORCED` (`:343-441`), which lists KEYS, not role grants. Auditor (`:305-327`) does not
hold it, and **Custom (`:328-334`) does not either** — so the doc's claim was false in fact as
well as in citation, and its Auditor pointer (`:286`) landed inside Admin's span. Corrected in
place; the conclusion survives because the IPC command itself refuses the ungated sidebar row.

**The 30 Rule-2 rows, verified gradable rather than merely wrapped.** After backticking,
`check-cite-lines.py` grades **249 citations: 249 OK, 0 DRIFTED, 0 SYMBOL-GONE** — every
newly-visible citation resolves to the right file and line. The gate now exits 0 and its self-test
and ladder pass.

**The counting lesson this round:** the sweep's first pass misread the gate's exit 1 as an
invocation error (its failing line reads like usage text). A non-zero exit from a wired gate is a
finding until proven otherwise — the same rule §11CG applied to the probe's own blind spot.

### Verification

### Ledger: 165 defined, 165 closed, 0 open.

---

**O-M101 · gates — the plan's full-acceptance item had never actually run: `bash scripts/check.sh` (218 steps) is what §4.1 prescribed, and its logged evidence was `npm run check:all` (the UI gates) — nine gate defects and one real tree defect were hiding in the unrun matrix** — resolved in §11ZC.

## §11ZC — O-M101: the full local matrix ran for the first time in months (2026-12-08)

**The plan's own Week-4 item (`plan-next-30-days.md` §4.1) prescribed `bash scripts/check.sh`; its
logged evidence was `npm run check:all` only. The matrix has 218 steps; this round graded it in
segments and repaired every red it found. One red remains, recorded below with its cause.**

**Gate defects fixed, all host-portability of one family (the macOS floor re-framed in AGENTS.md §5
on 2026-12-07, and these scripts never moved to it):**

1. `verify-no-raw-params.sh` extracted the owning fn with `tac` (GNU coreutils; absent on macOS), so
   every parameter classified as "unknown caller" and the gate reported **22 phantom violations**
   (b1f1c4ad5). After the awk rewrite: 15 covered + 2 allowlisted + 0 violations -- the gate header's
   own documented measurement.
2. `verify-scoped-coverage.sh` matched its allowlist with an ERE over a list that ends in a trailing
   pipe when a shell passes no extra allowlist; BSD grep rejects the empty alternative (rc 2, "empty
   (sub)expression") while GNU grep accepts it -- so on macOS **every allowlisted command read as a
   violation (77 phantom)** (933796882). The self-test could not catch it: its fixture cases never
   route an allowlisted name through the real `run_shell`. Fixed with the tr+grep -qxF idiom the
   twin check already used; the gate then read desktop 106 registered / 404 twins, all covered.
3. `verify-scoped-authorization.sh` passed a one-per-line list through `awk -v`; BWK awk refuses a
   newline in a -v value -- the program never loaded and the gate aborted CLASSIFIER WENT DEAF
   (a8016520a). Flattened at the boundary; live scan: 379 scanned, 35 explained, UNREASONED 0.
4. `check-font-claims.mjs` spelled the ch-unit boundary with a GNU-only word-boundary token that
   this host's `git grep -E` backend does not honour -- the row read 0 sites while GNU grep,
   `git grep -P` and CI see the six (2fe961841). The docs lane bisected this on 2026-12-07 and left
   it as "their checker"; the boundary is now an explicit non-word class.
5. `verify-architecture-boundaries.py`'s ladder fixture hard-coded `expires: 2026-12-01`, which
   passed on 2026-12-08 -- a dated fixture rots by construction (af85182b8). Dates are relative now.
6. `check.sh`'s UI block graded `python3 scripts/verify-ui-coverage-floors.py` with cwd=ui/, where the
   grader does not live; the 2026-11-08 repair fixed that block's GUARD but not its two step paths,
   so a resume landing on the branch failed every run (d75aab75b). Now `../scripts/`, matching the
   tz step below it. All four UI floors pass: lines 87.71 / statements 85.08 / functions 82.66 /
   branches 78.00.
7. `verify-selftest-sweep.py` (89c9316de) and `sabotage-selftests.py` (c11c463a5) resolved shell
   checkers through the hard-coded WINDOWS Git-bash path -- the §5.0 rule applied unconditionally
   after the host moved. On macOS: rc 4 / FileNotFoundError. Both are host-aware now.
8. `test-eol-guard.sh` compared a byte count against a literal while BSD `wc -c` pads its output
   ("       6" vs "6") -- "expected 6 bytes, got       6" (8720ea1a9). Counts are stripped on
   capture; 9/9 cases pass.

**A real tree defect, fixed in the website lane:** the jsdom environment no longer provides a
coherent localStorage under vitest 4.1.10 + jsdom 24.1.3 (node 24 and 26 alike, same lockfile CI
installs -- not version drift). Node's webstorage accessor shadows vitest 4's global population, so
`localStorage` and `window.localStorage` are BOTH undefined; and an injected <script> executes
against `document.defaultView`, a different realm from the test file's window. 10 files / 150
tests failed. Fixed with a guarded Storage bridge in the setup file and a realm-aware seed/mirror
harness in `apply-theme.test.ts` (0cf96882d) -- and the repair closed a vacuity: three "passing"
tests had agreed with the empty-store fallback rather than the seeded value. Suite: 1568/1568.

**REPAIRED 2026-12-08 (later the same day) -- the four stale expectations in
`sabotage-selftests.py --self-test` (step 154) that this section first recorded are now FIXED
(f85904c4f), and the matrix is green with no exceptions. What they actually were, and the repair:
NONE was a host defect -- all four were HEAD-content drift, and the fix was accounting, not
excusing. (a) The census missed five flag-declaring, non-conventionally-named scripts; measured
wiring puts `dedupe-ftl.py` (direct runner: check.sh + both hooks), `prove-ladder-kills.py` and
`retire-legacy-commands.py` (loaded BY PATH by censused checkers) in CENSUS_NAMED -- the list that
exists for exactly this -- while `strip-topology-token-fallbacks.py` and `tier-badge-text-path.py`
(no pipeline depends on either; the latter is referenced only by the operator-run
generate-tier-badges.ps1) join CENSUS_EXCLUDED. (b) `check-docs-budget.py` (convention name, no
flag) joins CENSUS_UNFLAGGED with no declared wiring -- the partner had named it as one of its
three no-flag checkers all along. (c) The partner refactored `CHECKER_DIRS` to
`tuple(ROOT / spec for spec in _CHECKER_DIR_SPECS)` with a `+`-CONCATENATED docs-auditor spec;
the alliance's parser read only the old literal form and returned []. It now parses both shapes,
`+`-joined pieces included. (d) Two stale literals: the excluded-unwired case hard-coded
[[], [], []] for a list that had grown to five, and the partner's live OK count read the LAST
output line (the shell-ladder line) instead of the SELF-TEST OK line. Self-test: 132 cases, all
green; the sweep: 101 self-tests across 104 checkers, green.

**The original record follows, for the archaeology:** four stale expectations in `sabotage-selftests.py --self-test` (step 154),
all pre-existing at HEAD (the scripts named date from 2026-11-09/12), none host-specific, and each
an owners' convention decision rather than a defect:**

- the census misses five flag-declaring, non-conventionally-named scripts (`dedupe-ftl.py`,
  `prove-ladder-kills.py`, `retire-legacy-commands.py`, `strip-topology-token-fallbacks.py`,
  `tier-badge-text-path.py`). The partner (`verify-selftests-wired.py`, GREEN at HEAD) uses the
  verify/check/classify/census- prefix convention and ALSO excludes them -- the alliance case's
  expectation is the outlier. Owners: rename the five, or widen both regexes.
- `check-docs-budget.py` "matches the census convention but carries no --self-test" -- the partner
  names it explicitly as one of its three no-flag checkers; the alliance case still expects [].
- the partner refactored `CHECKER_DIRS` to `tuple(ROOT / spec for spec in _CHECKER_DIR_SPECS)`; the
  alliance's parser still reads the old `ROOT / "piece"` literal and returns [].
- a vanished-census-script rung and the partner's OK-line count grade against stale literals.

**The structural E2E port fix this round recorded as "post-freeze, not landed" LANDED THE SAME
DAY, in two commits by two lanes (measured 2026-12-08): `059333061` (compose: `E2E_CLOUD_PORT`),
`591ad446f` (runner: `CLOUD_SERVER_URL` derived from it, plus the matching pre-flight -- without
that half the specs would have dialed whatever foreign stack still held 3099), and this session's
follow-up completing the trio with `E2E_REDIS_PORT`. The memory stack that blocked every local
E2E run this session can no longer block one.**

**Host prerequisites recorded (owner actions, none a tree defect):** PyYAML for the gate python
(satisfied with a throwaway venv at /tmp/yamlvenv and a PATH shim -- no host mutation), pwsh for
the PS gate (brew powershell 7.7.0), Docker for the PG nextest lane (step 52, the documented
precondition), llvm-cov and cargo-deny (advisory warnings). The records index had drifted from
today's ADR repair pass and was regenerated (3d72c4395).

### Verification

```
check.sh (all 218 steps, graded in segments)  -> all checks passed, exit 0
  exceptions: step 154 sabotage self-test (recorded above), and the
  advisory warnings for cargo-deny / llvm-cov / website seo (no dist/)
ui vitest        -> 828 files, 13139 tests passed (load-flake rerun: 91s, 0 failed)
website vitest   -> 1568 passed (from 10 files / 150 tests failed)
go test -short   -> ok 129s on the pinned 1.25.0 toolchain
```

### Ledger: 167 defined, 167 closed, 0 open.
