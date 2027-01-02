#!/usr/bin/env bash
# scripts/check.sh — the FULL local matrix, run by hand (bash scripts/check.sh).
# It is NOT what `git push` runs. .githooks/pre-push invokes
# scripts/run-pre-push.py and nothing else, and that script is a SUBSET of this
# one — its Tier 0 static gates plus path-routed cargo check, cargo fmt --check,
# ui typecheck, ui vitest, analytics timezone invariance, website checks and
# lint-i18n — and it never calls check.sh. So a red pre-push is not a failure of
# this matrix, and a green push does not mean these steps ran.
# Nothing here mirrors .github/workflows/ci.yml either: that workflow was
# retired to ci.yml.bak in 23c96330. There are TEN live workflows, not two, and
# this line said "two" for months after the others were reinstated:
#   dev-ci.yml    PRs and pushes to main
#   release.yml   v* tags
#   android.yml   restored by a9dca0610
#   website.yml   marketing site deploy
#   docker-digest-drift.yml  restored 54d877434, advisory issue-opener
#   website-visual-baselines.yml  manual-only Linux visual baseline generator
#   cli-package-dev.yml  manual-only unsigned CLI packaging proof
#   desktop-package-dev.yml manual-only unsigned kasir.mu desktop app test builds + dev-builds prerelease
#   fuzz-nightly.yml     nightly coverage-guided fuzz runs, not a merge gate
#   stats.yml            publishes the lines-of-code badge to the stats-badge branch on push to main
# Count them rather than trust this comment:
#   ls .github/workflows/*.yml
# See docs/operations/ci-pipeline.md, which now says ten throughout.
# NOTE for whoever adds the next workflow: this comment AND the matching line in
# docs/operations/agent-gates.md are both policed by verify-agents-mirrors.py,
# which fails on a live workflow the docs do not count. Restoring the digest-drift
# workflow (54d877434) turned that gate red in exactly two places until both were
# updated -- the same two-file rule this repo records for check.sh and gates.json.
#
# Usage:  bash scripts/check.sh
#         (run from the workspace root)
#
# Requirement: step 52 runs the workspace nextest pass with --all-features to
# mirror dev-ci.yml, which turns the pg-tests feature on — and with pg-tests on,
# an unreachable Postgres FAILS LOUD (crates/kasirmu-api/src/pg_tests.rs, the
# R17 owner ruling: "PG test enabled but the resource is unreachable"), it does
# not skip. So a full green run of this matrix needs Docker+Postgres up on
# localhost:15432. Measured 2026-11-08 with PG down: steps 1-51 PASS, step 52
# FAILs on one pg_* test with 670/671 run tests green before fail-fast, and the
# failure PROPAGATES: step 54 grades target/nextest/default/junit.xml, which now
# holds that failed run, so 54 reads FAIL too. A resume therefore cannot stop at
# 53: CHECK_FROM=55 is the first trust-point past the PG lane (resumed runs print
# the skipped steps as SKIPPED and prove nothing about them). The same
# precondition is documented in scripts/dev/coverage.sh for its rust lane.

set -euo pipefail

SCRIPT_DIR="$(cd -- "$(dirname -- "$0")" && pwd)"

cd "$SCRIPT_DIR/.."
# The repo root, captured once: later blocks cd into ui/ and website/ and a
# guard that assumes it is still here silently degrades instead (measured
# 2026-11-08: the UI coverage-floors guard below never ran its steps).
repo_root_dir=$PWD

# ── MSVC toolset fallback (sourced helper) ───────────────────────────────────
# The derivation lives in scripts/msvc-env.sh (round 122 extraction of the r115
# block) so scripts outside this matrix can source the same environment:
# `source scripts/msvc-env.sh` before any cargo invocation that links.
. "$(dirname -- "$0")/msvc-env.sh"
# The go lane needs the same treatment from the other direction: go derives its
# caches from LOCALAPPDATA/USERPROFILE, which stripped runners also remove
# (measured 2026-11-08, step 103). Inert when the env is healthy.
. "$SCRIPT_DIR/go-env.sh"

# Python for every gate step below. Resolved ONCE here and exported, so the
# steps (and the wrapper scripts they shell out to) all run the same
# interpreter. A bare `python3` is 3.9.6 on the current macOS host and cannot
# run half of these gates -- see the helper's header for the measurement that
# took the matrix down at step 02. Sourced for the whole matrix.
. "$SCRIPT_DIR/python-env.sh"

GREEN='\033[0;32m'
RED='\033[0;31m'
YELLOW='\033[1;33m'
NC='\033[0m'

step_counter=1

step() {
    local name=$1; shift
    local retry_cmd=$1; shift
    local step_str; step_str=$(printf "%02d" "${step_counter}")

    # CHECK_FROM: skip everything before step N without paying for it. The matrix numbers its
    # steps at run time from a live counter -- it printed 244 when this comment claimed 218, so
    # do not trust a constant here; `grep -c '^step "' scripts/check.sh` is the declaration count
    # (246 on 2026-12-22) and conditional branches make the executed count smaller. The early
    # steps take about 20 minutes in total, so re-running from the top to reach a late leg is
    # how a late leg stays unverified for a hundred rounds. The comparison is
    # against this step's OWN number, before the increment, and the counter still advances
    # for skipped steps -- so a step number printed by a resumed run means exactly what it
    # means in a full one, and the log filename is unchanged. Set it only when you know the
    # earlier steps passed: this trusts you, it proves nothing.
    if [ -n "${CHECK_FROM:-}" ] && [ "${step_counter}" -lt "$CHECK_FROM" ]; then
        echo -n "${step_str}. skipping ${name} (CHECK_FROM=${CHECK_FROM})... "
        echo -e "${YELLOW}SKIPPED${NC}"
        step_counter=$((step_counter + 1))
        return 0
    fi
    step_counter=$((step_counter + 1))

    echo -n "${step_str}. checking ${name}... "

    # Keep the output instead of discarding it. This used to be `>/dev/null 2>&1`
    # plus a "re-run it by hand" hint, and that is precisely how the rustdoc step
    # stayed broken: it exited 127 on every single run, because `step` executes
    # "$@" and bash does NOT treat a word produced by parameter expansion as a
    # variable assignment -- so it went looking for a COMMAND named
    # `RUSTDOCFLAGS=-D warnings`, found none, and reported a bare FAIL. The hint
    # told the reader to re-run it and nobody ever did. One file per step, under
    # target/ so it stays out of the tracked tree, read back only on failure.
    local log_dir="${CHECK_LOG_DIR:-target/check-logs}"
    local slug; slug=$(printf '%s' "$name" | tr -c 'a-zA-Z0-9' '-')
    local log="${log_dir}/${step_str}-${slug}.log"
    mkdir -p "$log_dir"

    local start; start=$(date +%s)
    if ! "$@" >"$log" 2>&1; then
        echo -e "${RED}FAIL${NC}"
        echo "  --- last 25 lines of $log ---"
        tail -n 25 "$log" 2>/dev/null | sed 's/^/  /'
        echo "  --- full output above; re-run by hand: $retry_cmd ---"
        exit 1
    else
        local end; end=$(date +%s)
        echo -e "${GREEN}PASS ($((end - start))s)${NC}"
    fi
}

total_start=$(date +%s)

# Root policy gate (P8): the repo root holds only name-resolved tool contracts
# and the owner entry files; this also sweeps empty directories, the one junk
# class no git-based check can see. Local-only by design (see the gate header).
step "root policy" "$PYTHON scripts/verify/verify-root-policy.py" "$PYTHON" scripts/verify/verify-root-policy.py
step "root policy self-test" "$PYTHON scripts/verify/verify-root-policy.py --self-test" "$PYTHON" scripts/verify/verify-root-policy.py --self-test

# Component docs gate (2026-12-08): every workspace member carries a README.md, and a
# dated allowlist entry is only valid while the README is still missing (the burndown
# list). `--strict` is the plan's acceptance arm -- it grades the allowlisted gaps too;
# this run stays green so the gate is green on day one, per round 109's rule.
step "component docs" "$PYTHON scripts/verify/verify-component-docs.py" "$PYTHON" scripts/verify/verify-component-docs.py
step "component docs self-test" "$PYTHON scripts/verify/verify-component-docs.py --self-test" "$PYTHON" scripts/verify/verify-component-docs.py --self-test
# The map is GENERATED, so freshness is a byte comparison against a fresh render -- a
# hand edit must fail here rather than be reviewed as a claim.
step "codebase map freshness" "$PYTHON scripts/verify/verify-component-docs.py --check" "$PYTHON" scripts/verify/verify-component-docs.py --check
# Docs budget (P0 of docs/plans/_active/plan-docs-system-and-budget.md): B1, no tracked
# markdown over 2,000 lines without a dated allowlist entry (AGENTS.md E4), and B3, a
# closed record older than 90 days must live under records/superseded/. docs/README.md
# has called this "enforced" since 2026-12-07; the checker existed but no runner called
# it. Wired 2026-12-08 so the claim is true.
step "docs budget" "$PYTHON scripts/checks/check-docs-budget.py" "$PYTHON" scripts/checks/check-docs-budget.py
step "docs budget self-test" "$PYTHON scripts/checks/check-docs-budget.py --self-test" "$PYTHON" scripts/checks/check-docs-budget.py --self-test

# Mojibake gate (2026-12-10): the repo-wide arm of HAL-MOJIBAKE-01. Two per-crate Rust
# detectors exist (crates/kasirmu-hal, platform/core); neither reads the other ~1,400
# sources, so a double-encoded character in a .ts/.md/.sql/.ftl file had no detector at
# all. Rule: a run of 2+ characters, each what CP1252 renders for a byte >= 0x80, whose
# CP1252 bytes decode as VALID UTF-8 -- the shape of text encoded as UTF-8 twice. A
# single mangled character is deliberately not a finding (a lone a-circumflex is
# ordinary Portuguese); same floor as both Rust detectors. A line that must quote the
# defect literally carries an in-line suppression comment whose text is `mojibake-ok:
# <reason>` -- it counts only after a comment introducer, so prose that names the marker
# is not read as a stale marker, and a marker with nothing to suppress is itself a
# finding.
# MEASURED 2026-12-10 over `git ls-files --cached --others --exclude-standard`: 5,476
# text files, 180 binary (NUL in the first 8 KB) skipped, exactly one deliberate
# non-UTF-8 file (ui/logo-kasirmu-illustrator.ai, an OPAQUE entry carrying its reason;
# an OPAQUE entry whose file now decodes as UTF-8 is itself a finding), 0 findings.
# PROVEN by the in-file --self-test: 9 predicate cases plus a fixture ladder driven
# through main() where a mangled run exits 1 naming the decoded characters, a marker
# suppresses its line, --strict counts suppressions as findings, a stale marker fails,
# and an empty or under-floor corpus REFUSES (exit 2) instead of reporting a clean scan.
# Gate: scripts/gates.json -> "mojibake-scan".
step "mojibake scan" "$PYTHON scripts/checks/check-mojibake.py" "$PYTHON" scripts/checks/check-mojibake.py
step "mojibake scan self-test" "$PYTHON scripts/checks/check-mojibake.py --self-test" "$PYTHON" scripts/checks/check-mojibake.py --self-test

# ── Rust (mirrors CI `cargo-check` + `cargo-nextest` jobs) ──────────────────────────────────────────
step "cargo fmt" "cargo fmt --all -- --check" cargo fmt --all -- --check

# Workspace-wide clippy (single compilation pass instead of N per-package invocations).
# Uses default features only — the `slow-tests` feature gates integration tests
# that don't need linting, and clippy doesn't benefit from compiling them.
step "clippy workspace" "cargo clippy --workspace --all-targets -- -D warnings" cargo clippy --workspace --all-targets -- -D warnings
step "clippy allow budget self-test" "$PYTHON scripts/verify/check-clippy-allow-budget.py --self-test" "$PYTHON" scripts/verify/check-clippy-allow-budget.py --self-test

# Rustdoc, mirroring the CI `rust-doc` job added with P2-4. `cargo doc` had NO
# runner anywhere -- not here, not in CI, not in release.sh -- so a broken
# intra-doc link was never a failure in any context. Measured 2026-09-28 the
# undeclared check was hiding 295 errors across 20 crates, six of which were
# docs describing APIs that do not exist. `--no-deps` keeps a dependency's own
# doc warnings from failing this step for a crate we do not own.
# Gate: scripts/gates.json -> "rust-doc".
# Notes that matter for this step specifically:
#  * The environment variable goes through `env`, not through a bare `VAR=value` word.
#    MEASURED 2026-09-29: `step ... RUSTDOCFLAGS='-D warnings' cargo doc ...` exits 127,
#    because `step` runs "$@" and bash does NOT treat a word produced by parameter
#    expansion as a variable assignment -- it looks for a COMMAND named
#    "RUSTDOCFLAGS=-D warnings" and finds none. The step could never pass, while the
#    comment below claimed its inline variable was load-bearing. `env` keeps both
#    properties: rustdoc really denies warnings, and nothing leaks into later steps.
#  * `RUSTDOCFLAGS` is set INLINE here, not exported, for the same reason the
#    clippy step passes `-- -D warnings` inline: an exported variable would leak
#    into every later step in this script.
#  * Passing it at all is load-bearing. Without it `cargo doc` reports warnings
#    and still exits 0, so the step would be decoration -- it would look like it
#    checked something and could never fail.
step "rustdoc (deny warnings)" "RUSTDOCFLAGS='-D warnings' cargo doc --workspace --no-deps" env RUSTDOCFLAGS='-D warnings' cargo doc --workspace --no-deps

# ── ADR #7 Phase 4: no raw store_id/user_id in command signatures ───────
step "no-raw-params (ADR #7 Phase 4)" "bash scripts/verify/verify-no-raw-params.sh" bash scripts/verify/verify-no-raw-params.sh
# The gate greps two exact literals ('store_id: String' / 'user_id: String') inside one
# directory, so a rename or a type change empties its corpus and it prints PASS forever.
# Added 2026-10-23 after the detector was measured alive (a planted unscoped parameter
# gave VIOLATION + FAIL: 1) -- alive but UNPINNED, which is the state that rots.
step "no-raw-params falsification" "bash scripts/tests/test-no-raw-params.sh" bash scripts/tests/test-no-raw-params.sh
# The classifier as UNIT cases, plus the zero floor. test-no-raw-params.sh above proves
# the detector fires on a planted parameter, which the cases here cannot and do not
# replace; what it cannot see is an over-matching twin lookup (a DIFFERENT fn's twin
# covering this one) and a scan that read nothing. Writing these found that gap: before
# the floor, neutering the grep made the gate print PASS over ZERO classified parameters.
step "no-raw-params self-test" "bash scripts/verify/verify-no-raw-params.sh --self-test" bash scripts/verify/verify-no-raw-params.sh --self-test

# ── H-1/H-2: every registered command has a _scoped variant or allowlist entry ──
step "scoped coverage (H-1)" "bash scripts/verify/verify-scoped-coverage.sh" bash scripts/verify/verify-scoped-coverage.sh
# The classifier's silent failures: an allowlist regex that matches by SUBSTRING where
# the rule is a whole name (a new command containing an allowlisted one reads as
# The gate had TWO silent failures and the twin one was not covered by any floor: with a
# dead `_scoped` scan every command falls to the allowlist and it printed PASS with twin
# coverage 0, while the registered floor reads only the other half of the subject. A twin
# floor now refuses that, and both derivations carry `|| true` because under
# `set -euo pipefail` a grep matching nothing made the whole script die at the assignment
# with EMPTY stdout and stderr. Measured 2026-10-23: the dead-scan mutant now prints
# "derived ZERO _scoped twin(s)" and exits 1 instead of vanishing.
step "scoped coverage self-test" "bash scripts/verify/verify-scoped-coverage.sh --self-test" bash scripts/verify/verify-scoped-coverage.sh --self-test

# ── H-1b: a _scoped variant must actually AUTHORIZE, not merely exist ────
# The check above stops at "a twin exists"; this one opens the twin. A _scoped
# fn reaching the store or HAL must call a permission helper, be named in a
# reasoned list, or carry an `// ungated-ok:` marker in its body.
step "scoped authorization (H-1b)" "bash scripts/verify/verify-scoped-authorization.sh --strict" bash scripts/verify/verify-scoped-authorization.sh --strict
# The classifier is one awk function whose four branches each decide SILENTLY: a body
# matching PERM is skipped, a body not matching STORE is skipped, a listed name is
# counted as explained. Disable any branch and the summary still prints and the gate
# still exits 0 when the backlog is clear -- it grades nothing, quietly. Writing the
# cases found a real defect: the program had TWO END blocks both calling classify(), so
# awk ran both and the LAST function in the subject was counted twice (a single leaky fn
# reported "UNREASONED: 2"). The floor at the bottom cannot see that.
step "scoped authorization self-test" "bash scripts/verify/verify-scoped-authorization.sh --self-test" bash scripts/verify/verify-scoped-authorization.sh --self-test

# ── IPC registration parity (F-008/F-050) ────────────────────────────────
# Fails when the UI invokes a command string absent from a shell's
# generate_handler![] unless allowlisted; stale allowlist entries fail
# so the list shrinks to zero as F-006 removes the dead surface.
step "ipc parity" "$PYTHON scripts/verify/verify-ipc-parity.py" "$PYTHON" scripts/verify/verify-ipc-parity.py

# ── Shell registration divergence ────────────────────────────────────────
# The direction parity structurally cannot see: a command registered in ONE
# shell and forgotten in the other. Parity grades gaps that reach the UI, so a
# brand-new command nothing calls yet is invisible to it. Every one-sided name
# must be listed in scripts/shell-divergence.json with a reason; an entry whose
# command both shells now register fails as stale.
step "shell registration" "$PYTHON scripts/verify/verify-shell-registration.py" "$PYTHON" scripts/verify/verify-shell-registration.py
step "shell registration self-test" "$PYTHON scripts/verify/verify-shell-registration.py --self-test" "$PYTHON" scripts/verify/verify-shell-registration.py --self-test

# Specta pilot bindings: committed generated TS must route through
# loggedInvoke, never raw Tauri invoke; regen byte-diff runs in CI
# cargo-check (needs Rust). Gate: scripts/gates.json -> "ipc-bindings".
step "ipc bindings" "$PYTHON scripts/verify/verify-ipc-bindings.py" "$PYTHON" scripts/verify/verify-ipc-bindings.py
step "ipc bindings self-test" "$PYTHON scripts/verify/verify-ipc-bindings.py --self-test" "$PYTHON" scripts/verify/verify-ipc-bindings.py --self-test

# Generated shell shims must byte-match the manifest. Gate: gates.json -> "shell-shims".
step "shell shims" "$PYTHON scripts/verify/verify-shell-shims.py" "$PYTHON" scripts/verify/verify-shell-shims.py
step "shell shims self-test" "$PYTHON scripts/verify/verify-shell-shims.py --self-test" "$PYTHON" scripts/verify/verify-shell-shims.py --self-test

# Classifies the scoped-reads finding list by whether the flagged module runs at all.
#
# --strict since 2026-10-25 (round 156): the tree reached DEAD=0 when round 155 mounted
# the email-reports screen, so the ratchet is armed. A finding whose module nothing in the
# shipped bundle reaches now FAILS this step instead of being printed and ignored.
# Proven before arming: planting an unmounted component that invokes a desktop-only
# command made --strict exit 1, and deleting it returned 0.
step "finding reachability" "$PYTHON scripts/tests/classify-finding-reachability.py --strict" "$PYTHON" scripts/tests/classify-finding-reachability.py --strict
step "finding reachability self-test" "$PYTHON scripts/tests/classify-finding-reachability.py --self-test" "$PYTHON" scripts/tests/classify-finding-reachability.py --self-test

# Counts component modules no production code reaches. Its sibling above only classifies
# modules behind an UNRESOLVED finding, so a module whose finding was guarded (or which
# never produced one) is invisible to it -- measured in round 156. Report only for now:
# --strict is the switch once the current list is dispositioned.
step "orphan module census" "$PYTHON scripts/tests/census-orphan-modules.py" "$PYTHON" scripts/tests/census-orphan-modules.py
step "orphan module census self-test" "$PYTHON scripts/tests/census-orphan-modules.py --self-test" "$PYTHON" scripts/tests/census-orphan-modules.py --self-test

# ── IPC session-token payload parity (round AE) ──────────────────────────
# Fails when the UI invokes a command whose Rust signature requires a
# session_token, or declares a currency argument, without the payload carrying
# it. Two classes: the round-AC edc token class, and (added round 249) the
# currency class -- a dropped currency deserializes fine and then applies a
# number quoted in one denomination to a balance stored in another.
# Union semantics across desktop + tablet shells.
step "ipc invoke payload parity" "$PYTHON scripts/verify/verify-invoke-parity.py" "$PYTHON" scripts/verify/verify-invoke-parity.py
step "ipc invoke payload parity self-test" "$PYTHON scripts/verify/verify-invoke-parity.py --self-test" "$PYTHON" scripts/verify/verify-invoke-parity.py --self-test

# ipc-parity-allowlist.json records "UI command strings not yet registered in this shell", which
# covers two very different things: an ambient call sitting in an ADR #7 else-branch (dead surface,
# harmless) and an ambient call made unconditionally (a runtime `command not found` on that shell).
# The list cannot tell them apart, and one entry that looked like the first was the second --
# get_cart_deduction_location, which made every desktop sale with a stock-target item throw. This
# reads the allowlist, finds each command's wrapper and its production call sites, and fails on any
# call not sitting behind a token test.
# Label order fixed 2026-10-24. These two steps had the convention INVERTED versus the
# other 46 pairs: the --self-test step came first and carried the label of the gate
# ("scoped ambient reads"), while the bare gate came second under a different name
# ("unguarded ambient ipc calls"). Both descriptions were accurate about their CHECK
# and wrong about their STEP, which is the shape a future edit drops the wrong half of.
# The other two self-test-first pairs (state-closure, reentry-guards) are deliberate and
# say so in their labels; these two did not.
step "unguarded ambient ipc calls" "$PYTHON scripts/verify/verify-scoped-reads.py --shell desktop,tablet" "$PYTHON" scripts/verify/verify-scoped-reads.py --shell desktop,tablet
step "unguarded ambient ipc calls self-test" "$PYTHON scripts/verify/verify-scoped-reads.py --self-test" "$PYTHON" scripts/verify/verify-scoped-reads.py --self-test
# P3-3. P2-6 put `#![deny(unsafe_code)]` at 38 of 43 crate roots, so the crates
# that carry NO unsafe cannot grow any. The five that legitimately keep it
# (kasirmu-logging syslog/eventlog FFI, kasirmu-security CredWriteW,
# kasirmu-hal JNI/Bluetooth, kasirmu-lua Send/Sync impls, the Tauri shells'
# link_section) cannot be protected by a deny, and nothing checked their SAFETY
# comments -- measured 2026-09-27: no script and no gates.json entry mentioned
# SAFETY at all. This makes the justification mechanical instead of a
# reviewer's-eye exercise. Gate: scripts/gates.json -> "unsafe-safety".
step "unsafe safety comments" "$PYTHON scripts/verify/verify-unsafe-safety.py --self-test" "$PYTHON" scripts/verify/verify-unsafe-safety.py --self-test
# The debt journal (docs/plans/_done/done-todo-optimize-crates.md) is the closed debt ledger (167/167, archived 2026-12-25),
# and five entries were caught ranked as open work after they were already fixed -- O-H23,
# O-H24 and O-H26 by other lanes on 2026-09-27, O-H03/O-H04/O-H08 which said "Fixed:" in their
# own text, and O-H22 whose commit touched the journal without adding a section. A SIXTH
# failure was found while writing this gate: 49a304b97 deleted §11Z's body outright, so the
# file recorded O-H16 as open while its code had shipped. Manual discipline has missed six;
# this makes the cross-check mechanical. Reads git log against the journal, so it is cheap.
# Gate: scripts/gates.json -> "debt-ledger".
step "debt ledger" "$PYTHON scripts/checks/check-debt-ledger.py" "$PYTHON" scripts/checks/check-debt-ledger.py
# Its four predicates have each been wrong once -- the status-report veto, the
# case-sensitive close marker, the second section-heading shape, and the id requirement.
# Each of those is a rule over a string, and a rule can be tidied back into the form that
# produced the false positive while the gate goes on printing OK. The self-test pins all
# four; reverting any one of them reddens the case that names it.
step "debt ledger self-test" "$PYTHON scripts/checks/check-debt-ledger.py --self-test" "$PYTHON" scripts/checks/check-debt-ledger.py --self-test
step "unsafe safety comments (tree)" "$PYTHON scripts/verify/verify-unsafe-safety.py" "$PYTHON" scripts/verify/verify-unsafe-safety.py
# Round 201 of the restaurant-POS work found `setLines(updatedLines)` replacing state from a
# pre-await render closure, so a line added mid-send was dropped with no message. The checker
# was written for it and then never wired to ANY runner -- no check.sh step, no gates.json
# entry, no CI step -- until 2026-10-14, when `verify-selftests-wired` flagged it as
# "--self-test but no runner passes the flag". A guard nothing runs is not a guard.
#
# REPORT MODE ON PURPOSE: the script exits 0 on candidates, and that is its author's stated
# design, not an oversight -- "a candidate is not a defect ... the point is a short list a
# human reads, not a gate that blocks a lane on a heuristic". Its matcher cannot see where a
# variable came from, so --strict here would fail good code. What this step buys is that the
# list is PRINTED on every full-matrix run, and the count is visible where nobody was looking
# before. Pair it with `--self-test` so a broken matcher cannot report a clean zero.
step "state closure after await (self-test)" "$PYTHON scripts/checks/check-state-closure-after-await.py --self-test" "$PYTHON" scripts/checks/check-state-closure-after-await.py --self-test
step "state closure after await (report)" "$PYTHON scripts/checks/check-state-closure-after-await.py" "$PYTHON" scripts/checks/check-state-closure-after-await.py
# Re-entry guards: list write handlers whose only guard is a state flag. Report mode
# with self-test, matching state-closure-after-await above.
step "reentry guards (self-test)" "$PYTHON scripts/checks/check-reentry-guards.py --self-test" "$PYTHON" scripts/checks/check-reentry-guards.py --self-test
step "reentry guards (report)" "$PYTHON scripts/checks/check-reentry-guards.py" "$PYTHON" scripts/checks/check-reentry-guards.py
# Ratchet on react-hooks/exhaustive-deps. `npm run lint` is `eslint .` with no --max-warnings 0, so
# it exits 0 while reporting 58 warnings -- and that rule is the ONLY automated check for a stale
# closure. Item 69 found five callbacks listing `userId`, which no component body ever read, while
# two of those same arrays omitted `promotionIds`, which is sent in the checkout payload. Neither was
# gated. This freezes the count at 7 (down from 12): it may go down, never up.
step "exhaustive-deps ratchet" "$PYTHON scripts/verify/verify-exhaustive-deps.py" "$PYTHON" scripts/verify/verify-exhaustive-deps.py
# measure()'s own cases, beside the ratchet they prove. Pure string parsing, so this
# step needs no node_modules and runs even where the step above cannot.
step "exhaustive-deps ratchet self-test" "$PYTHON scripts/verify/verify-exhaustive-deps.py --self-test" "$PYTHON" scripts/verify/verify-exhaustive-deps.py --self-test

# ── Architecture boundary checker (P1 pilot) ────────────────────────────
# Existing transitional debt is reported but only new, expired, or stale
# baseline entries fail. This is static-only and has no runtime impact.
step "architecture boundaries" "$PYTHON scripts/verify/verify-architecture-boundaries.py --strict" "$PYTHON" scripts/verify/verify-architecture-boundaries.py --strict
# The census floor's own cases, beside the gate they prove -- the same pairing the
# exhaustive-deps ratchet uses above. Added with the floor (1d6a952e5): a checker that
# can walk nothing and report clean is the failure this step exists to prevent, and
# nothing was pinning the floor itself until verify-selftests-wired.py named it uncalled.
step "architecture boundaries self-test" "$PYTHON scripts/verify/verify-architecture-boundaries.py --self-test" "$PYTHON" scripts/verify/verify-architecture-boundaries.py --self-test
step "server origins" "node scripts/checks/check-server-origins.mjs" node scripts/checks/check-server-origins.mjs
# The gate's answer is a conjunction of ~12 check() calls. Nothing proved any of them
# could return false, so an admits() that answered true unconditionally would have made
# the whole gate vacuous while it still printed its ok line. The cases run BEFORE any
# file is read, so they need no checkout.
step "server origins self-test" "node scripts/checks/check-server-origins.mjs --self-test" node scripts/checks/check-server-origins.mjs --self-test
# `python3`, never bare `python`: this step read `python ...`, and the current macOS
# host has no `python` at all (measured 2026-12-08, step 41 failed with
# "python: command not found"). Every other python step in this file already names
# `python3`; this was the only one that did not. See AGENTS.md section 5.
step "env docs" "$PYTHON .agents/skills/docs-auditor/scripts/check-env-docs.py" "$PYTHON" .agents/skills/docs-auditor/scripts/check-env-docs.py
step "auditor self-tests" "sh scripts/checks/check-auditor-selftests.sh" sh scripts/checks/check-auditor-selftests.sh
# Every workspace member must be represented in BOTH Dockerfiles' cache stages.
# Orphaned until 2026-09-26 (review 12.2): it existed, worked, and passed, while two
# source files and a plan claimed it ran "in CI" -- and the unified image was in fact
# unbuildable from 2026-09-13 to 2026-09-18 with nothing to catch it.
step "dockerfile workspace" "$PYTHON scripts/verify/verify-dockerfile-workspace.py" "$PYTHON" scripts/verify/verify-dockerfile-workspace.py
step "dockerfile workspace self-test" "$PYTHON scripts/verify/verify-dockerfile-workspace.py --self-test" "$PYTHON" scripts/verify/verify-dockerfile-workspace.py --self-test
# The digest pin gate had NO live runner at all: its only caller was
# .github/workflows/attic/docker-digest-drift.yml.bak, a RETIRED workflow GitHub never
# executes. So a pin could rot for months with nothing alerting. Only the SELF-TEST is
# wired below -- it needs no daemon and no network, so it can run on every matrix pass.
# The SCAN itself is deliberately NOT wired: it re-resolves 11 pins against live
# registries with up to 5 retries each, which is not something a local matrix should do
# on every run, and making it a blocking gate is an owner decision this commit does not take.
# Writing the cases found the worst defect in this file: with the pin pattern dead the
# gate printed "All pinned image digests are current." over ZERO pins and exited 0. A
# floor now refuses that, and the self-test grades the pattern itself.
step "docker digests self-test" "bash scripts/verify/verify-docker-digests.sh --self-test" bash scripts/verify/verify-docker-digests.sh --self-test
# verify-docker-all.sh orchestrates four Docker stages and has NO step of its own: every
# stage needs a live daemon. Only its SELF-TEST is wired, because the log-rotation
# decision inside it is pure text analysis and can be graded without one. Writing the
# cases found two real defects in that decision, neither about Docker: `grep -c` counted
# a COMMENT mentioning max-size as a configured service, and a zero service count made
# `0 -eq 0` true so an empty render reported full coverage.
step "docker all self-test" "bash scripts/verify/verify-docker-all.sh --self-test" bash scripts/verify/verify-docker-all.sh --self-test
# verify-docker-persistence.sh had NO proof form and NO runner until 2026-10-24: no
# --self-test, no companion test, no measured mutation, no note explaining the absence --
# and the only path that reaches it is verify-docker-all.sh's STAGE 1, which --self-test
# exits before. Measured: no live workflow names it, and check.sh had zero hits. So
# "Persistence verified" had never been produced by CI at all, while a dated audit
# (docs/records/audits/2026-08/2026-08-31-glm-5.3f-crates-audit-part-2.md:184) claimed it "runs the
# volume contract in CI". The full run needs a daemon and two image builds; the self-test
# grades the three verdicts every run depends on (the survived() substring test, the
# collection-completeness verdict, and fail() actually exiting) plus the structural fact
# that the block sits above the first docker call.
step "docker persistence self-test" "bash scripts/verify/verify-docker-persistence.sh --self-test" bash scripts/verify/verify-docker-persistence.sh --self-test
# verify-deploy.mjs probes the LIVE deployment (dashboard/admin/... origins) and has no
# runner anywhere, so it was a manual script. Only its SELF-TEST is wired: the cases need
# no network, while the probe itself reaches four public origins and must not run on every
# matrix pass. Writing the cases found the vacuous-pass shape in its config reader -- a
# nested dotted routes key (the [observability.logs] shape) read as an empty array -- and
# it now refuses a config that probes zero origins.
step "verify deploy self-test" "node website/scripts/verify-deploy.mjs --self-test" node website/scripts/verify-deploy.mjs --self-test
step "unified routes" "node scripts/checks/check-unified-routes.mjs" node scripts/checks/check-unified-routes.mjs
# The Caddyfile parser's failure branch had NO automated exercise: the only way to reach
# it was to hand-craft a corrupted copy and point argv[2] at it, which nobody re-runs.
# Writing the cases found a real defect on their first run -- a QUOTED "}" was read as a
# block close, so `respond "}" 200` failed a Caddyfile caddy accepts (HEAD reported
# "line 3: unmatched '}'"). Fixed by three guards; see the note beside the cases for why
# reverting only ONE of them keeps this self-test green and that is correct, not a weak case.
step "unified routes self-test" "node scripts/checks/check-unified-routes.mjs --self-test" node scripts/checks/check-unified-routes.mjs --self-test
# All three capability files granted "opener:allow-open-url" as a bare string. That
# permission is documented as enabling open_url "without any pre-configured scope",
# and the plugin's check allows a URL only when the scope list holds a matching entry
# (tauri-plugin-opener-2.5.4 src/commands.rs:36-40 and src/scope.rs:117-124), so the comment-citation: allow: vendored plugin source, not this tree
# grant both withholds the destination list the product needs and would widen to
# whatever a later scope entry names. The gate keeps every destination the call sites
# open named in the capability file, so the grant can neither drift nor go bare again.
step "opener scope" "node scripts/checks/check-opener-scope.mjs" node scripts/checks/check-opener-scope.mjs
step "opener scope self-test" "node scripts/checks/check-opener-scope.mjs --self-test" node scripts/checks/check-opener-scope.mjs --self-test

# ── Money formatting gate (IDR/JPY/KWD exp-2 regression guard) ───────────
# Fails when production .rs code hardcodes `/ 100` division or `{}.{:02}`
# format strings instead of foundation::format_minor(). Pure python — no
# toolchain deps, so it stays fast.
step "no-hardcoded-money-format" "$PYTHON scripts/verify/verify-no-hardcoded-money-format.py" "$PYTHON" scripts/verify/verify-no-hardcoded-money-format.py
step "no-hardcoded-money-format self-test" "$PYTHON scripts/verify/verify-no-hardcoded-money-format.py --self-test" "$PYTHON" scripts/verify/verify-no-hardcoded-money-format.py --self-test

# ── Test shadow-copy gate ──────────────────────────────────────────────
# A test file that redeclares a production function and asserts against its
# own copy cannot fail, no matter what the real code does. Five such suites
# were found in one sweep; one of them (KdsAutoAcceptLogic) had copied the
# in-flight guard onto the wrong field and annotated it "simplified", so its
# test named "rejects when order is in-flight" validated a rule the app does
# not implement. Pure python, no toolchain deps.
step "test shadow copies" "$PYTHON scripts/verify/verify-test-shadow-copies.py" "$PYTHON" scripts/verify/verify-test-shadow-copies.py
step "test shadow copies self-test" "$PYTHON scripts/verify/verify-test-shadow-copies.py --self-test" "$PYTHON" scripts/verify/verify-test-shadow-copies.py --self-test

# Workspace-wide test via cargo-nextest — runs each test in its own process
# for 4.5× faster re-runs after compilation. Also run doctests separately
# because nextest does not execute them. Falls back to cargo test if nextest
# is not installed.
#
# TMP/TEMP fallback: `kasirmu-bridge`'s test harness calls `unique_store_dir()`
# (`crates/kasirmu-bridge/src/testing.rs:62-73`), which is `std::env::temp_dir()`
# — i.e. whatever TMP/TEMP say — and seeds a real SQLite store there. Under a
# restricted sandbox the spawned test BINARY is denied writes to the system temp
# dir even when the calling shell can write to it, and every bridge test fails
# with `creating data dir ...: Access is denied. (os error 5)` at platform/core/src/database/manager.rs:158.
# Measured 2026-10-19: 1516/1516 bridge tests pass when TMP points inside the
# tree, and 0/1516 when it points at %TEMP% under that confinement. So default
# TMP into the (gitignored) build dir when it is not already set to something
# writable. This is a default, not an override: an explicit TMP always wins.
# Two conditions, because one was not enough. `test -w` is evaluated by THIS shell,
# and under Git Bash on Windows it answers yes for TMP=/tmp -- but the spawned test
# binary resolves /tmp to C:\\Users\\<user>\\AppData\\Local\\Temp and is then denied
# there. Measured 2026-10-19: with TMP=/tmp this guard did NOT fire, and step 31 died
# with 93 `Access is denied (os error 5)` failures at platform/core/src/database/manager.rs:158 while the shell
# could write the same bytes. So also treat any temp dir OUTSIDE the checkout as
# untrusted: a path inside the tree is the only place both the shell and the child
# are known to be able to write.
tmp_is_inside_tree() { case "${1:-}" in "$PWD"/*) return 0 ;; *) return 1 ;; esac; }
if [ -z "${TMP:-}" ] || [ ! -w "${TMP:-/nonexistent}" ] || ! tmp_is_inside_tree "${TMP:-}"; then
    mkdir -p target/.tmp-check
    export TMP="$PWD/target/.tmp-check"
    export TEMP="$TMP"
fi
cpu_count=$(nproc --all 2>/dev/null || sysctl -n hw.ncpu 2>/dev/null || echo 4)
if command -v cargo-nextest &>/dev/null || cargo nextest --version &>/dev/null 2>&1; then
    step "test workspace (nextest)" "cargo nextest run --workspace --all-features --exclude kasirmu-app --exclude kasirmu-mobile" cargo nextest run --workspace --all-features --exclude kasirmu-app --exclude kasirmu-mobile
    step "test doctests" "cargo test --doc --workspace" cargo test --doc --workspace
    # Grade the run's JUnit report, not its summary line. A retry-rescued flake is
    # invisible to every other reader: nextest turns a genuine failure into
    # `... passed (1 flaky)` with exit 0, and the report's OWN `failures=` attributes
    # count that as a pass -- `<flakyFailure>` is the only place it survives. Measured
    # 2026-09-16 on this repo's real suite: 1084 tests, `failures=0`, exit 0, over a
    # revenue-netting assertion that had in fact failed and been bought back.
    #
    # Deliberately in this branch only: the `cargo test` fallback below emits no JUnit
    # report at all, and a missing report must not be able to read as a clean one.
    #
    # The path is the DEFAULT profile's artifact directory. This command passes no
    # `--profile`, so `path = "junit.xml"` in .config/nextest.toml resolves to
    # target/nextest/default/junit.xml -- nextest resolves it relative to the profile's
    # own dir, not the workspace root, which is why the old config value wrote a
    # doubled path nobody read.
    step "test workspace flake receipt (junit)" "$PYTHON scripts/verify/verify-pg-tests-ran.py --nextest-junit target/nextest/default/junit.xml" "$PYTHON" scripts/verify/verify-pg-tests-ran.py --nextest-junit target/nextest/default/junit.xml
    # P0-2. The receipt above is only as trustworthy as the checker producing it:
    # a regression inside verify-pg-tests-ran.py grades every future flake wrongly
    # while still printing an authoritative-looking verdict. This self-test runs
    # the checker's own census and grading rules against planted fixtures, so it
    # is the one thing that can catch the checker going stale. Gate:
    # scripts/gates.json -> "pg-receipt-selftest".
    step "pg receipt self-test" "$PYTHON scripts/verify/verify-pg-tests-ran.py --self-test" "$PYTHON" scripts/verify/verify-pg-tests-ran.py --self-test
    # The two application shells are excluded from the workspace run above, because their
    # unit tests LINK the Tauri runtime (the desktop test binary embeds the Common-Controls v6
    # manifest via .drectve for exactly this reason). Excluded there, they were run by nothing:
    # measured 2026-09-29, neither this script nor any .github/workflows file named kasirmu-app
    # or kasirmu-mobile, so 863 tests -- 173 desktop, 690 tablet -- had no automation at all.
    # `--lib` is load-bearing: without it cargo rebuilds the shell BINARY too, and a dev instance
    # holding target/debug/kasirmu-app.exe makes the step die on `failed to remove file` (measured
    # 2026-09-29) -- a gate that demands you stop the app first is a gate nobody runs. The unit
    # tests live in the lib target on both shells, so `--lib` covers them and nothing else is lost.
    #
    # NOT covered here, measured 2026-09-29: the desktop's six integration targets (tests/
    # gate_audit, wiring_audit, capability_parity, kernel_lifecycle, window_visibility,
    # window_state_multi_monitor). They link the shell BINARY, so building them needs
    # target/debug/kasirmu-app.exe replaced, which fails with `Access is denied` whenever a dev
    # instance is running -- as it normally is on this machine. A gate that fails because the app
    # is open is a gate people bypass, so they stay out of this step. CI builds from scratch, so CI
    # is where they belong; nothing gates them today.
    # Run them explicitly, AFTER the receipt above so this run cannot overwrite the JUnit report
    # that step grades (nextest writes target/nextest/default/junit.xml on every invocation).
    step "test application shells (nextest)" "cargo nextest run -p kasirmu-app -p kasirmu-mobile --lib --all-features" cargo nextest run -p kasirmu-app -p kasirmu-mobile --lib --all-features
else
    echo -e "${YELLOW}⚠ nextest not found — falling back to cargo test (slower)${NC}"
    step "test workspace" "cargo test --workspace --all-features -- --test-threads $cpu_count" cargo test --workspace --all-features -- --test-threads "$cpu_count"
    # The same two shells in the fallback branch; see the note in the nextest branch above.
    step "test application shells" "cargo test -p kasirmu-app -p kasirmu-mobile --lib --all-features -- --test-threads $cpu_count" cargo test -p kasirmu-app -p kasirmu-mobile --lib --all-features -- --test-threads $cpu_count
fi

# ── Fuzz targets (P0-3) ──────────────────────────────────────────────────
#
# The seven fuzz targets are compiled by nothing at runtime on this platform:
# libFuzzer + AddressSanitizer has no MSVC runtime in the nightly toolchain, so
# `cargo fuzz build` cannot link here. What CAN run anywhere is the typecheck,
# and that is the half which catches the failure mode that actually occurred --
# four path dependencies pointing at a non-existent `tools/foundation`, which
# killed `cargo fuzz build` at MANIFEST LOAD and left every target unreachable
# with no compile error to notice. `--all-features` is load-bearing: three of
# the seven (cart_deser, kasirpkg_parse, manifest_parse) sit behind
# kasirmu-core-fuzz / kasirmu-plugin-fuzz. Gate: scripts/gates.json ->
# "fuzz-typecheck".
if command -v cargo >/dev/null 2>&1; then
    step "fuzz typecheck" "cargo +nightly check --bins --all-features (in tools/fuzz)" bash -c 'cd tools/fuzz && cargo check --bins --all-features'
else
    echo -e "${YELLOW}⚠ cargo not found — skipping fuzz typecheck${NC}"
fi

# ── Coverage floors (P1-2) ───────────────────────────────────────────────
#
# Ratchet, not target: each floor sits 2 points below the value measured
# 2026-09-27 (foundation 99.4, core 83.8, inventory 78.4, sync 68.7), so the
# gate freezes the level reached without demanding unfunded work.
#
# Two-stage on purpose. `cargo llvm-cov` is expensive and ABORTS on any
# failing test, so it is guarded by a capability check and its failure is
# reported as "could not measure" rather than "coverage regressed" — those
# are different problems and conflating them would send a reader hunting for
# missing tests when the suite is simply red. The GRADING step is the cheap,
# offline, unit-tested part.
#
# Gate: scripts/gates.json -> "coverage-floors".
if command -v cargo-llvm-cov >/dev/null 2>&1 && command -v llvm-cov >/dev/null 2>&1; then
    # `cargo llvm-cov nextest`, not plain `cargo llvm-cov`. The plain form drives `cargo
    # test`, which cannot see the nextest test group (.config/nextest.toml) that serializes
    # the shared-Postgres tests, and has no per-test timeout at all. The first half is
    # measured: the plain form died on
    # `sync_store::tests::pg_integration_conflict_detection_end_to_end` (apps/cloud-server/
    # src/sync_store_tests.rs:1734), one of the very tests that group serializes, and the
    # floors then went ungraded behind a warning. The second half is a property, not an
    # observation: `cargo test` has no timeout, so a wedged test COULD hold this step (and
    # therefore the whole gate) forever. The nextest subcommand keeps the group, the 120s
    # slow-timeout and per-test process isolation, and measured 773s for the full workspace
    # against the plain form's single-invocation failure. One invocation, not the two-pass
    # split this step briefly carried.
    #
    # CORRECTION 2026-09-29: an earlier version of this comment claimed the plain form
    # HUNG, on a bridge test binary that "burned 14,873 CPU-seconds in 15 minutes". That
    # was wrong and the measurement says so: a serial bridge run completed 904 of its 1422
    # tests in a 900s timeout (~1s each, slow not stuck), and ~15,000 CPU-seconds across
    # 16 threads over 15 minutes is ordinary for a suite that needs 960s under nextest. I
    # killed a run that was still working. The reason to use nextest stands on the measured
    # race, not on a hang that never happened.
    # THREE-WAY, same shape as the ui floors guard below (measured 2026-11-08: this
# multi-minute llvm-cov condition ran and its verdict was discarded on every
# CHECK_FROM resume that only wanted to print SKIPPED here). A resume past BOTH
# floors steps announces the skips and pays nothing; the real measurement runs
# only when the grading step itself will run; the else branch is the honest
# "could not complete" (today: PG down aborts the workspace suite, per R17).
if [ -n "${CHECK_FROM:-}" ] && [ "${CHECK_FROM}" -gt "$((step_counter + 1))" ]; then
        step "coverage floors" "scripts/coverage-floors.json (ratchet)" true
        step "coverage floors self-test" "$PYTHON scripts/verify/verify-coverage-floors.py --self-test" true
    elif cargo llvm-cov nextest \
        --workspace --all-features \
        --json --output-path coverage-probe.json >/dev/null 2>&1; then
        step "coverage floors" "scripts/coverage-floors.json (ratchet)" "$PYTHON" scripts/verify/verify-coverage-floors.py
        step "coverage floors self-test" "$PYTHON scripts/verify/verify-coverage-floors.py --self-test" "$PYTHON" scripts/verify/verify-coverage-floors.py --self-test
    else
        echo -e "${YELLOW}⚠ cargo llvm-cov could not complete (a failing test aborts it) — floors NOT checked${NC}"
    fi
    # The probe is a byproduct, not an artifact: leaving it behind makes the root-policy
    # gate red on a file this script wrote itself (measured 2026-09-28).
    rm -f coverage-probe.json
else
    echo -e "${YELLOW}⚠ cargo-llvm-cov or llvm-cov not installed — coverage floors NOT checked${NC}"
fi

# ── Migration (mirrors CI job `migration`, added 2026-12-23) ──────────────
# This block used to warn that no CI job ran this path and to list dev-ci.yml's
# job names; both are historical as of 2026-12-23 (development-goal round 107).
# dev-ci.yml#migration now runs the migrate-up command against a scratch database
# under $RUNNER_TEMP and asserts the second pass prints "migrations up to date", so
# the SQLite migrate-up path is no longer enforced only on a developer machine.
# The neighbouring schema gates (pg-schema-drift, migration-column-types) stay in
# static-gates and grade SCHEMA shape, not the migrate-up path.
# Recorded in scripts/gates.json -> "migration".
# dev-ci.yml's twenty jobs are changes, website, rust-fmt, cargo-check, migration,
# cargo-clippy, rust-doc, fuzz-typecheck, coverage-floors, cargo-nextest,
# rls-cutover-acceptance, release-bridge-test (push-only), ui-test, i18n,
# ci-docs-drift, static-gates, go-gate, ipc-parity, release-readiness,
# northflank-deploy.
step "migration smoke test" "cargo run -p kasirmu-cli -- migrate" cargo run -p kasirmu-cli -- migrate
# Idempotency needs TWO runs and an assertion on the second. The command is the same one the
# step above runs, so running it once more proves nothing on its own. Measured 2026-12-24: the
# first run prints "applied N migration(s)" and the second prints "migrations up to date" (the
# first run used to claim it was already up to date -- CLI-MIGRATE-UP-TO-DATE-LIE-01). What was
# missing was the check that the SECOND run succeeds:
# run_migrate (crates/kasirmu-cli/src/commands/db.rs:17) calls migrations::run once and has
# no flag, so a non-idempotent migration set would fail only on the second pass, and this
# step used to be the first pass repeated. It now runs twice and fails if the second errors.
step "migration idempotency" "run migrate twice, assert the second pass succeeds" bash -c 'set -e; cargo run -q -p kasirmu-cli -- migrate >/dev/null 2>&1; out=$(cargo run -q -p kasirmu-cli -- migrate 2>&1); echo "$out" | tail -2; echo "$out" | grep -q "migrations up to date"'
rm -f var/kasir.db var/kasir.db-wal var/kasir.db-shm

# ── Skill drift guard (blocking in CI too: dev-ci.yml#static-gates) -------
if command -v bash &>/dev/null; then
    step "skill-drift-guard" "bash .agents/skills/skill-drift-guard/scripts/detect.sh --report" bash .agents/skills/skill-drift-guard/scripts/detect.sh --report
    # The bats tests behind that guard. Skipped with a warning, not failed,
    # when bats is absent -- the same bargain every other optional dependency
    # here makes. They cost ~3 minutes, so check.sh runs them and CI does too.
    if command -v bats &>/dev/null; then
        step "skill-drift-guard-tests" "bash .agents/skills/skill-drift-guard/scripts/run-tests.sh" bash .agents/skills/skill-drift-guard/scripts/run-tests.sh
    else
        echo -e "${YELLOW}⚠ skill-drift-guard-tests skipped (bats not found)${NC}"
    fi
else
    echo -e "${YELLOW}⚠ skill-drift-guard skipped (bash not found)${NC}"
fi

# ── Font-claims gate ─────────────────────────────────────────────────────
# check-font-claims.mjs executes the font lane's published claims instead of
# trusting their prose: it re-runs each claim's command and compares against
# the expectation stated HERE. It had NO caller at all until now -- the only
# job that ever ran it was retired to .github/workflows/attic/ci.yml.bak --
# which is the failure its own header names: "A documented check nobody
# executes becomes a description of a past run." 17 s locally. Node is a hard
# requirement of this repo, so unlike the bats step above there is no skip
# branch: a missing node is a broken checkout, not an optional dependency.
step "font-claims" "node scripts/checks/check-font-claims.mjs" node scripts/checks/check-font-claims.mjs
# The rows themselves have no proof they can fail: each is an assertion about live code,
# and an assertion written as always-true reads exactly like one that passes. Writing the
# cases found that the first draft of the "did not run" case could not see the `ran` guard
# at all (it chose a status that failed for a different reason), which is why the case that
# isolates the guard is written with an ALLOWED status. The floor is pinned too: an emptied
# results list printed "0 of 0 covered rows agreed" and exited 0 before it existed.
step "font-claims self-test" "node scripts/checks/check-font-claims.mjs --self-test" node scripts/checks/check-font-claims.mjs --self-test

# ── Font-bundle detector self-test ───────────────────────────────────────
# check-font-bundle.mjs has no step of its own -- check-font-claims.mjs runs it
# and grades its output -- so its DETECTOR had no liveness proof either. What it
# does is a set comparison: the font files a sheet NAMES vs the files the build
# SHIPS. That is exactly the shape that goes silent. An empty assets directory, a
# stylesheet that stops declaring faces, or a disk set narrowed to the woff2
# subset all make the comparison agree over NOTHING, and the report prints
# "0 absent, 0 orphans" -- which no reader can tell from a healthy bundle.
# --self-test runs 33 cases, one per rule and in both directions, including the
# empty-input class that must exit 2 rather than print zeros. It reads no dist/,
# so it passes on a machine that has never built the UI and cannot pass by
# accident on a real build.
# Gate: scripts/gates.json -> "font-claims".
step "font bundle self-test" "node scripts/checks/check-font-bundle.mjs --self-test" node scripts/checks/check-font-bundle.mjs --self-test

# ── Bundle-budget self-test ──────────────────────────────────────────────
# check-bundle.mjs answers a COMPARISON: measured gzip bytes vs a ceiling. A
# comparison that silently stops happening -- a predicate stuck on true, a
# measurement that degrades to 0 because a chunk vanished, a report loop that
# iterates nothing -- prints the same "All bundle budgets satisfied" a real
# pass prints. Nothing outside can tell the two apart, and no bare run of the
# gate can tell them apart from the inside. --self-test pins the three rules
# the verdict is made of: over-budget fails and exactly-at-budget passes
# (<=), an empty measurement set is REFUSED rather than read as 0 KB under
# budget, and an expected chunk that is gone is refused rather than priced at
# zero. It builds nothing, reads no dist/, and touches no files.
# Gate: scripts/gates.json -> "bundle-budget" (same record as bundle:check).
step "bundle budget self-test" "node scripts/checks/check-bundle.mjs --self-test" node scripts/checks/check-bundle.mjs --self-test

# ── Panic-inventory gate (RUST-07 / ADR #33) — fail-closed ────────────────
# Audits production unwrap()/expect() calls (excludes tests, benches, and
# cfg(test)-gated helpers). Panics are only acceptable for documented
# invariant-setup (// SAFETY: / // INVARIANT: on the same or preceding
# line); the recoverable set must stay at zero. Fails when any finding
# lacks a verifiable comment.
# Review the full inventory with: "$PYTHON" scripts/dev/scan-unwrap-panic.py
if [ -n "${PYTHON:-}" ]; then
    echo -n "panic-inventory scan... "
    # Capture combined output: on success the scanner prints one summary line;
    # on failure it prints the FAIL header + findings + fix hint, which we
    # replay below so the failure is self-explanatory.
    if panic_out=$("$PYTHON" scripts/dev/scan-unwrap-panic.py --fail-on-recoverable 2>&1); then
        echo -e "${GREEN}PASS (${panic_out})${NC}"
    else
        echo -e "${RED}FAIL (recoverable unwrap/expect calls found — add // SAFETY: / // INVARIANT: or convert to Result)${NC}"
        echo "$panic_out"
        exit 1
    fi
else
    echo -e "${YELLOW}⚠ panic-inventory skipped (no python on PATH)${NC}"
fi
step "panic inventory self-test" "$PYTHON scripts/dev/scan-unwrap-panic.py --self-test" "$PYTHON" scripts/dev/scan-unwrap-panic.py --self-test

# ── Debt-marker gate — every TODO id must resolve to a plan definition ──
# A marker whose work shipped is a dead pointer; a marker whose id resolves
# nowhere is a citation to a document nobody can open. Both are invisible to
# the compiler, the tests, and the docs-dead-refs checker (it grades
# packages and paths, not debt ids). Shipped required with 0 findings, so the
# step has a green baseline from day one.
step "debt markers" "$PYTHON scripts/verify/verify-debt-markers.py" "$PYTHON" scripts/verify/verify-debt-markers.py
step "debt markers self-test" "$PYTHON scripts/verify/verify-debt-markers.py --self-test" "$PYTHON" scripts/verify/verify-debt-markers.py --self-test


# ── Query-plan regression — no probed production query scans a LARGE table ──
# The last real performance defect in this project -- every revenue report reading
# the whole `refunds` table -- was found BY HAND with EXPLAIN QUERY PLAN. This is
# that pass made repeatable: crates/kasirmu-core/tests/integration/query_plan_probe.rs
# seeds 400 rows into every LARGE table, ANALYZEs, EXPLAINs 27 curated production
# queries and asserts none reads a large table in full. A missing index or a
# dropped predicate is invisible to every other gate here -- it compiles, lints,
# passes its suite, and gets slower with every row of transaction volume.
# `--check` re-runs the probe's own falsification FIRST (`forcing_a_scan_fails_the_probe`
# strips the daily-revenue predicates and requires the SAME detector to fire), so a
# detector gone deaf exits 2 instead of reporting a clean tree.
# Exits 0 clean, 1 a query scans a large table, 2 the probe could not run -- so a
# probe that failed to compile never reads as one that found nothing.
# Cost: a cargo TEST (compile + two runs), ~20-50 s warm. That is why it is here and
# in dev-ci.yml#static-gates, and NOT in pre-commit, which must stay fast.
# Gate: scripts/gates.json -> "query-plan-gate".
step "query plan gate" "$PYTHON scripts/checks/check-query-plans.py --check" "$PYTHON" scripts/checks/check-query-plans.py --check
# The report formatters between probe output and the console are Python, and they are
# where this gate's three measured defects lived (ANSI noise, phantom blocks from cargo's
# own "Compiling ..." lines, a plan body running past the harness footer). Pure: no build.
step "query plan formatter self-test" "$PYTHON scripts/checks/check-query-plans.py --self-test" "$PYTHON" scripts/checks/check-query-plans.py --self-test

# ── Scratch-directory leaks — an unguarded fixture dir is never deleted ──────
# `kasirmu_test_support::scratch_dir` returns a bare PathBuf whose drop deletes
# nothing, so a caller that walks away leaks a directory per run forever —
# `target/` has no OS temp cleaner. Measured 2026-10-23: 1,455 directories in
# `target/test-scratch/`. No test could see it, because the only cleanup test
# proved `ScratchDir` works and nothing proved `scratch_dir` does not.
# The gate grades a per-file budget and grades its own detector first, so a
# broken regex exits 2 instead of reporting a clean tree.
# Gate: scripts/gates.json -> "scratch-leak-gate".
step "scratch leak gate" "$PYTHON scripts/checks/check-scratch-leaks.py" "$PYTHON" scripts/checks/check-scratch-leaks.py
# The detector probe used to live INSIDE the default path, so it could not be run on its
# own and nothing outside it exercised the census floor. Added 2026-10-23: 4 cases, the
# last two reading the real tree, and one driving main() itself -- without that last one,
# deleting main()'s "if FILES_READ == 0" arm left the suite green.
step "scratch leak gate self-test" "$PYTHON scripts/checks/check-scratch-leaks.py --self-test" "$PYTHON" scripts/checks/check-scratch-leaks.py --self-test
# Hardcoded-copy gate, added 2026-10-25 after rounds 206-212 localized every
# user-visible string in ui/src (143 -> 0 real copy). scripts/dev/scan-fluent-hardcoded.py
# MEASURED that population but was wired into nothing, so the next screen could add
# English and stay green. Same shape as the scratch-leak gate above: a per-file
# budget, a census floor, and a detector graded over synthetic source first.
# Proven to fire: a synthetic "<p>This is untranslated copy</p>" planted in a clean
# file exits 1 naming that file at 1 string against budget 0.
# Gate: scripts/gates.json -> "hardcoded-copy-gate".
step "hardcoded copy gate" "$PYTHON scripts/checks/check-hardcoded-copy.py" "$PYTHON" scripts/checks/check-hardcoded-copy.py
step "hardcoded copy gate self-test" "$PYTHON scripts/checks/check-hardcoded-copy.py --self-test" "$PYTHON" scripts/checks/check-hardcoded-copy.py --self-test
# Permission-inventory citation gate, added 2026-10-25 after the SAME misreading was
# found in four places: docs cited a line in ALL_ENFORCED (the constant inventory)
# as if it were a role preset. Both lists are one-per-line in rbac_presets.rs, so a
# line number cannot tell them apart, and the error inverts the fact -- inventory
# says a key EXISTS, a preset says a ROLE GRANTS it. The span is COMPUTED from the
# file each run; a hardcoded boundary would rot the way the citations did.
# Gate: scripts/gates.json -> "rbac-citation-gate".
step "rbac citation gate" "$PYTHON scripts/checks/check-rbac-citations.py" "$PYTHON" scripts/checks/check-rbac-citations.py
step "rbac citation gate self-test" "$PYTHON scripts/checks/check-rbac-citations.py --self-test" "$PYTHON" scripts/checks/check-rbac-citations.py --self-test
# Vitest l10n stub maps, added 2026-11-06. Production copy keeps moving into
# Fluent, and a test that answers getString from a HAND-MAINTAINED map is not
# updated by that move -- it returns the RAW KEY. The failure is silent: the case
# that never asserts the string passes while the UI is unlabelled (an aria-label
# becomes lsp-nav-aria). THREE files hit it in one session, each found by breaking
# something else and reading the failure. Ratcheted against
# scripts/l10n-map-baseline.json, which is a CENSUS, not a defect count: a
# map is legitimately partial when the suite never reads the strings it omits.
# The gate refuses a NEW hole and refuses to stay silent when a known one is
# fixed, so the file can only shrink. Proven both ways by mutation.
# Gate: scripts/gates.json -> "l10n-test-maps".
step "l10n test maps" "$PYTHON scripts/checks/check-l10n-test-maps.py" "$PYTHON" scripts/checks/check-l10n-test-maps.py
step "l10n test maps self-test" "$PYTHON scripts/checks/check-l10n-test-maps.py --self-test" "$PYTHON" scripts/checks/check-l10n-test-maps.py --self-test

# Tests asserting on a translation KEY where the user sees copy, added 2026-11-07.
# A vitest file that matches getByText('some-key') passes only because its l10n
# stub falls back to the id, so the assertion describes the DEFECT. Found by hand
# three times: a warehouse test matched a raw key under a comment that said so,
# up to 37 in TopologyScreen.test.tsx. Ratcheted against
# scripts/raw-key-assertions-baseline.json; the file may only shrink.
# Gate: scripts/gates.json -> "raw-key-assertions".
step "raw key assertions" "$PYTHON scripts/checks/check-raw-key-assertions.py" "$PYTHON" scripts/checks/check-raw-key-assertions.py
step "raw key assertions self-test" "$PYTHON scripts/checks/check-raw-key-assertions.py --self-test" "$PYTHON" scripts/checks/check-raw-key-assertions.py --self-test
# A pipeline exits with its LAST command's status, so `if s=$(... | tail -1)` is always
# true and the branch meant for "nothing matched" is unreachable. This repo shipped that
# shape for weeks in the cargo-deny block below and nobody saw it, because BOTH branches
# printed PASS. Added 2026-10-23 after the fix; the checker was then mutated with the
# original line and reddened, which is the only reason to trust it.
step "pipeline verdicts" "$PYTHON scripts/checks/check-pipeline-verdicts.py" "$PYTHON" scripts/checks/check-pipeline-verdicts.py
step "pipeline verdicts self-test" "$PYTHON scripts/checks/check-pipeline-verdicts.py --self-test" "$PYTHON" scripts/checks/check-pipeline-verdicts.py --self-test

# ── Row-mapper alignment — a positional read vs the SELECT feeding it ──────
# `name: row.get(3)?` couples a mapper to its SQL by POSITION, and nothing in Rust
# checks that coupling: reorder the projection and the fields silently take each
# other's values, every one present, correctly typed, and wrong. That is not
# hypothetical -- run_list_credit_sales reads index 1, `p.gateway_reference`, into
# `customer_name`, which the retail credit list renders in a Customer column, and
# survived because its own pin builds the DTO from literals and never runs the
# query. The checker pairs each mapper block with the statement that feeds it and
# compares the Nth column against the field name.
# One acknowledged mismatch is REPORTED each run and does not fail it: the source
# column above is a product ruling, not a repair, and the record lives in
# docs/records/journal/JOURNAL.md (2026-10-04, a3c871787). The suppression is keyed by
# (file, field), so any OTHER mapper with the same defect still fails.
# Exits 2 on a refused --roots list, so a starved corpus never reads as clean.
step "mapper alignment" "$PYTHON scripts/checks/check-mapper-alignment.py" "$PYTHON" scripts/checks/check-mapper-alignment.py
# The extractor's own cases, beside the gate they prove. Added 2026-10-05: the flag
# existed since f2da67900 but NO runner passed it, so these cases had only ever been
# run by hand. verify-selftests-wired.py found that; this is the fix it prescribes.
step "mapper alignment self-test" "$PYTHON scripts/checks/check-mapper-alignment.py --self-test" "$PYTHON" scripts/checks/check-mapper-alignment.py --self-test

# Merged source lines: a generator that joins a patch with no trailing element fuses
# its last line into the following code (`const a = useRef(0);  useEffect(() => {`).
# Syntactically valid, so eslint, tsc, the suites and all seven pre-commit steps pass.
# Seen at least three times, once surviving in HEAD through later verification cycles
# (3e352058b); each was found by reading, never by a check. Scanned 1339 files and
# exited 0 on the commit that added it, so it starts green.
step "merged lines" "$PYTHON scripts/checks/check-merged-lines.py" "$PYTHON" scripts/checks/check-merged-lines.py
# Same gap as mapper alignment above: the 7 cases added in 1a432b328 declared a flag
# no runner used, so they were verified by hand once and never again.
step "merged lines self-test" "$PYTHON scripts/checks/check-merged-lines.py --self-test" "$PYTHON" scripts/checks/check-merged-lines.py --self-test

# COR-7 replay fork: the tablet shell once re-implemented the per-attempt
# idempotency rules, and nothing checked the two copies. They drifted into a
# security defect -- the fork had no colon rejection for the attempt id, which
# keeps a crafted id from forging another re-key LOOKUP key (1596631d2). The
# fork is deleted; tablet POS shims delegate both checkout doors to the bridge.
# This pins that state: bridge control defined, both doors delegating, and no
# tablet-local attempt-id control regrowing. Exits 2 on a refused --root, so a
# starved corpus never reads as clean.
step "replay fork" "$PYTHON scripts/checks/check-replay-fork.py" "$PYTHON" scripts/checks/check-replay-fork.py
# Self-test for the gate above, following the sibling checkers' convention. It proves
# the check keys on definition/call sites rather than bare names, which is what
# stops a rename of a control or delegation from passing as presence -- the exact
# false pass the first mutation attempt hit. Touches no files.
step "replay fork self-test" "$PYTHON scripts/tests/test-replay-fork.py" "$PYTHON" scripts/tests/test-replay-fork.py

# scripts/gates.json is the single source of truth for gate names and status
# (AUDIT-27 CI-08), and it records which step in this script and which step in
# dev-ci.yml runs each gate. Nothing compared those claims, so they rot: the
# coverage-floors entry declared a CI step named "Generate coverage report" that
# has never existed (dev-ci.yml has carried "Coverage report" since e44fed2b2),
# which would have told an auditor the gate has no CI runner when it does.
#
# Decorated step names are matched by prefix (check.sh spells some steps "clippy
# workspace", "no-raw-params (ADR #7 Phase 4)"), a hyphen is NOT a decorator
# (skill-drift-guard is a different step from skill-drift), and a runner that
# runs inline rather than through step() is reported as a NOTE rather than a
# failure -- several advisory legs do that, and panic-inventory carries a
# _runner_note saying so. Exits 2 on a refused --root.
step "gate roster" "$PYTHON scripts/checks/check-gate-runners.py" "$PYTHON" scripts/checks/check-gate-runners.py
# Its own cases, beside it. This checker decides whether every OTHER declared runner
# resolves, so a pattern that stopped matching would silently bless the roster --
# the same self-referential failure the parity and attribute gates document.
step "gate roster self-test" "$PYTHON scripts/checks/check-gate-runners.py --self-test" "$PYTHON" scripts/checks/check-gate-runners.py --self-test

# The OTHER direction from the step above. check-gate-runners.py proves every label the
# roster DECLARES resolves to a step; nothing proved every step is DECLARED. A step
# with no row is invisible to verify-ci-docs-drift.py, which iterates the gates
# PRESENT in the manifest, so it can never be reported as required-but-unenforced.
# Rounds 148-149 found seven such steps, including a whole suite (`script tests`) that
# had been red for an unknown period because nothing ran it. This gate requires an
# EXACT claim, not a prefix: the "migration" row once resolved by prefix while
# "migration idempotency" was claimed by nothing.
# Gate: scripts/gates.json -> "gate-completeness".
step "gate completeness" "$PYTHON scripts/verify/verify-gate-completeness.py" "$PYTHON" scripts/verify/verify-gate-completeness.py
step "gate completeness self-test" "$PYTHON scripts/verify/verify-gate-completeness.py --self-test" "$PYTHON" scripts/verify/verify-gate-completeness.py --self-test
step "hook gates" "$PYTHON scripts/verify/verify-hook-gates.py" "$PYTHON" scripts/verify/verify-hook-gates.py
step "hook gates self-test" "$PYTHON scripts/verify/verify-hook-gates.py --self-test" "$PYTHON" scripts/verify/verify-hook-gates.py --self-test

# ── Namespace governance — soft rules for module seams (Round 4) ────────
# ADR-62 named the seams; docs/architecture/module-namespace-governance.md names
# the RULES and freezes today's debt as data. Deliberately SOFT: all modules share
# one SQLite connection, so a namespace violation is not yet mechanically
# expressible, and a strict gate now would fail on legitimate existing edges. This reports Rule 1 (cross-vertical
# raw SQL) and Rule 2 (unclassified handler) and fails on a NEW finding; the one
# remaining cross-vertical edge is baselined and carries a grant marker in
# scripts/namespace-governance-baseline.json. Phase 4 P4.5 flipped this step to
# --strict, so an undeclared dependency (Rule 3) now blocks too -- the population
# is clean (0 undeclared edges at flip time), so strict means "stay clean", not
# "fail on the existing tree". A gate whose parsers silently break checks
# nothing, so the self-test runs beside it (verify-selftests-wired.py).
step "namespace governance" "$PYTHON scripts/verify/verify-namespace-governance.py --strict" "$PYTHON" scripts/verify/verify-namespace-governance.py --strict
step "namespace governance self-test" "$PYTHON scripts/verify/verify-namespace-governance.py --self-test" "$PYTHON" scripts/verify/verify-namespace-governance.py --self-test

# ── Ownership map parity — one source, three consumers (Phase 2) ───────────
# The table->module map had two hand-maintained copies (governance doc §3 prose
# and TABLE_OWNERS in verify-namespace-governance.py). Phase 2 needs a Rust copy
# so the runtime NamespacedStore check reads the same map; a third hand-edited
# list is what drifts. modules/ownership.json is now the ONE source:
#   • scripts/dev/generate-ownership-map.mjs -> crates/kasirmu-core/src/db/ownership.rs
#   • verify-namespace-governance.py TABLE_OWNERS (--check-ownership)
# --check on the generator (and --check-ownership on the checker) fail on drift.
step "ownership map generate check" "node scripts/dev/generate-ownership-map.mjs --check" node scripts/dev/generate-ownership-map.mjs --check
step "ownership map parity" "$PYTHON scripts/verify/verify-namespace-governance.py --check-ownership" "$PYTHON" scripts/verify/verify-namespace-governance.py --check-ownership

# ── Capability parity — manifests declare exactly what they may touch (Phase 4)
# A module manifest's `capabilities` set is now mechanical: `read:<id>` and
# `write:<id>` for its own namespace when it owns tables (modules/ownership.json),
# plus `read:<dep>` for every entry in its `dependencies`. Before this gate the
# field was free text, so an undeclared cross-namespace grant was indistinguishable
# from a declared one. verify-namespace-governance.py --check-capabilities derives
# the expected set and fails on any drift; --emit-capabilities rewrites the
# manifests. This is the manifest half of the strict enforcement Phase 4 targets
# (the runtime NamespacedStore check is the other half).
step "capability parity" "$PYTHON scripts/verify/verify-namespace-governance.py --check-capabilities" "$PYTHON" scripts/verify/verify-namespace-governance.py --check-capabilities

# ── Core size ratchet — the extraction has a number (Phase 3) ──────────────
# The plan's boundary rule is that crates/kasirmu-core must not grow as modules
# move out. Without a measured ceiling that rule is reversible by accident: new
# logic lands back in core and nothing notices. This counts NON-BLANK production
# lines under crates/kasirmu-core/src, minus whole test files and inline
# #[cfg(test)] mod blocks, and fails when the count rises above
# scripts/core-size-baseline.json. LOWERING the ceiling is a deliberate edit,
# exactly how a retired namespace edge leaves namespace-governance-baseline.json.
# Mutation-proven (adding three lines to audit.rs fails with +3). The self-test
# runs beside it (verify-selftests-wired.py).
#
# Gate: scripts/gates.json -> "core-size". The row was missing until 2026-10-05: this
# step had run for months with no manifest entry, and verify-ci-docs-drift.py only
# iterates gates present in the manifest, so it could never be reported as
# required-but-unenforced. Add the row when you add a step, not after.
step "core size ratchet" "$PYTHON scripts/verify/verify-core-size.py" "$PYTHON" scripts/verify/verify-core-size.py
step "core size ratchet self-test" "$PYTHON scripts/verify/verify-core-size.py --self-test" "$PYTHON" scripts/verify/verify-core-size.py --self-test

# Shell/bridge size ratchet (policy E): bridge + desktop/mobile command
# ceilings in scripts/shell-size-baseline.json; shell raises only paired
# with bridge extraction. Gate: scripts/gates.json -> "shell-size-ratchet".
step "shell size ratchet" "$PYTHON scripts/verify/verify-shell-size.py" "$PYTHON" scripts/verify/verify-shell-size.py
step "shell size ratchet self-test" "$PYTHON scripts/verify/verify-shell-size.py --self-test" "$PYTHON" scripts/verify/verify-shell-size.py --self-test
# Sync serde-default budget: per-file ceilings on serde `default` (direct `#[serde(...)]` incl. nested-parenthesis arguments, and `#[cfg_attr(..., serde(default))]`) in
# non-test platform/sync/src -- the silent-success class. Increase fails.
# Gate: scripts/gates.json -> "sync-serde-default-budget".
step "sync serde-default budget" "$PYTHON scripts/verify/verify-sync-serde-default-budget.py" "$PYTHON" scripts/verify/verify-sync-serde-default-budget.py
step "sync serde-default budget self-test" "$PYTHON scripts/verify/verify-sync-serde-default-budget.py --self-test" "$PYTHON" scripts/verify/verify-sync-serde-default-budget.py --self-test

# ── Supply chain: cargo-deny (deny.toml) — ADVISORY, never fails the run ──
# This is the runner that deny.toml's own header used to say did not exist.
# Three deliberate absences, each load-bearing:
#   • It is NOT a step() call. step() ends in `exit 1` and this script runs
#     under `set -euo pipefail` (:16), so wrapping an advisory check there
#     would convert one advisory finding into a hard abort of the whole matrix.
#   • It is NOT in CI. No live workflow invokes cargo-deny, and
#     .githooks/pre-push runs scripts/run-pre-push.py, which never calls
#     check.sh — so a green PR is no evidence this leg ran, and this leg
#     running is no evidence that anything was enforced.
#   • It is NOT npm dependency auditing. The UI and website legs below run
#     `npm ci --no-audit`, a deliberate suppression, so this leg is Rust-only
#     and must never be described more widely than that.
# Branching is on rc==0 vs rc!=0 ONLY. No numeric exit code appears anywhere
# in this block: cargo-deny's and cargo-audit's numeric failure semantics are
# not knowable from this checkout, so a code-tested branch would be a guess.
# What the leg does distinguish — an unreachable advisory DB vs a real finding
# — it distinguishes by grepping the captured log, the same shape as the npm
# EPERM/esbuild classifier above. This is the only leg in the matrix that
# touches the network, so an outage must read as neither a pass nor a finding.
# The `command -v` probe is for the NEXT clone, not this box: cargo-deny IS
# installed on the machine that wrote this leg, so the skip branch below has
# never fired here and exists only so that a checkout without the binary skips
# loudly instead of dying under `set -u`.
if command -v cargo-deny &>/dev/null; then
    echo -n "supply chain advisories (advisory)... "
    if deny_out=$(cargo deny check 2>&1); then
        # Success: print the tool's own summary line (panic-inventory style) so
        # the PASS says what was checked, not merely that it passed.
        # grep the summary OUT, then test the RESULT, not the pipeline. As written the
        # exit code came from `tail`, which is 0 whether or not grep matched, so the
        # else below was unreachable and a tool whose output had changed shape printed
        # "PASS ()" with an empty bracket. Measured 2026-10-23: with input that matches
        # nothing, this if still took the true branch.
        deny_summary=$(printf '%s\n' "$deny_out" \
            | grep -E '(advisories|bans|licenses|sources) ok' | tail -1 || true)
        if [ -n "$deny_summary" ]; then
            echo -e "${GREEN}PASS${NC} (${deny_summary})"
        else
            echo -e "${GREEN}PASS${NC} (cargo-deny reported no failures -- or printed a summary this repo does not recognise)"
        fi
    elif printf '%s\n' "$deny_out" | grep -qiE 'failed to (fetch|clone|download)|could not (connect|resolve)|network|offline|Updating advisory database'; then
        # Network-class failure: the advisories were never evaluated. Yellow,
        # and worded so the line cannot be misread as a pass.
        echo -e "${YELLOW}⚠ SKIP (advisory database unreachable — supply chain NOT checked; this is not a pass)${NC}"
    else
        # A real finding. Advisory by design, on this repo's own reasoning from
        # the a11y leg below: a gate that arrives yellow gets disabled within a
        # day, so this reports and does not abort.
        echo -e "${YELLOW}WARN (cargo-deny findings — non-blocking, and NOT checked in any CI workflow)${NC}"
        printf '%s\n' "$deny_out" | tail -20
    fi
else
    echo -e "${YELLOW}⚠ supply chain advisories skipped (cargo-deny not installed — cargo install cargo-deny)${NC}"
fi

# ── Go: license-server (mirrors the Go steps in CI `static-gates` — auto-detected) ────────────
# The license-server is a Go service (auth, licensing, webhooks, revenue).
# CI gates on gofmt + go vet + `go test -short` + coverage floors graded
# from that run's coverprofile (per-file >=95%, total >=96% --
# scripts/go-coverage-floors.json); the local gate mirrors that so a push
# can't pass locally then fail CI. Only the -short suite runs here.
if command -v go &>/dev/null && [ -f apps/license-server/go.mod ]; then
    # Build on the toolchain go.mod DECLARES, the way CI does (setup-go's
    # go-version-file reads the same line). GOTOOLCHAIN=auto silently runs a
    # NEWER host Go otherwise, and on go1.27.4 the license-server tests die
    # with "fatal error: stack overflow": PocketBase v0.39.6's
    # Collection.UnmarshalJSON calls json.Unmarshal, whose v2-backed method
    # dispatch re-enters UnmarshalJSON forever. Measured 2026-12-08: stack
    # overflow on go1.27.4, "ok ... 129.028s" on go1.25.0. A missing local
    # toolchain fails loud (download) -- the silent wrong-version run is the
    # defect this line exists for. The go directive may name only
    # major.minor (go.mod currently says "go 1.27"), but GOTOOLCHAIN takes
    # a full release name -- "go1.27" is not one and the go command refuses
    # it -- so a bare major.minor gains its .0 patch. A toolchain line in
    # go.mod already names a full release and wins over the go directive.
    # Pinned by scripts/__tests__/check-gotoolchain.test.mjs.
    GO_PINNED="$(awk '/^toolchain go[0-9]/ {print $2; found=1; exit} /^go [0-9]/ && !v {v=$2} END {if (!found) {if (v ~ /^[0-9]+\.[0-9]+$/) v=v".0"; print "go" v}}' apps/license-server/go.mod)"
    export GOTOOLCHAIN="$GO_PINNED"
    step "go fmt" "gofmt -l apps/license-server" gofmt -l apps/license-server
    step "go vet" "go -C apps/license-server vet ./..." go -C apps/license-server vet ./...
    step "go coverage floors self-test" "$PYTHON scripts/verify/verify-go-coverage-floors.py --self-test" "$PYTHON" scripts/verify/verify-go-coverage-floors.py --self-test
    GO_COVER_PROFILE="$(mktemp "${TMPDIR:-/tmp}/go-coverage.XXXXXX.out")"
    # -timeout 20m mirrors CI: the suite outgrew go test's 10m default
    # (run 52924895387 panicked at the bound, 97.9% coverage, no hang).
    step "go test (short)" "go -C apps/license-server test -short -timeout 20m -coverprofile=<tmp> ./..." go -C apps/license-server test -short -timeout 20m -coverprofile="$GO_COVER_PROFILE" ./...
    step "go coverage floors" "$PYTHON scripts/verify/verify-go-coverage-floors.py --profile <tmp>" "$PYTHON" scripts/verify/verify-go-coverage-floors.py --profile "$GO_COVER_PROFILE"
    rm -f "$GO_COVER_PROFILE"
else
    echo -e "${YELLOW}⚠ Go license-server checks skipped (go not found or apps/license-server missing)${NC}"
fi

# ── UI (mirrors CI `ui-test` job — auto-detected) ──────────────────────────────
# Windows can retain esbuild.exe briefly after a Vite/test process exits,
# causing npm ci's node_modules cleanup to fail with EPERM. Retry once after
# terminating only the known native helper; dependency-resolution failures
# still fail on the retry and remain visible to the caller.
npm_ci_with_windows_retry() {
    local npm_log; npm_log=$(mktemp)
    local first_status

    if npm ci --no-audit --no-fund --ignore-scripts >"$npm_log" 2>&1; then
        cat "$npm_log"
        rm -f "$npm_log"
        return 0
    else
        first_status=$?
    fi

    # Preserve ordinary npm failures verbatim. Only retry the known Windows
    # native-binary lock signatures; dependency and lockfile errors must fail
    # immediately instead of killing an unrelated process.
    if ! grep -q 'EPERM' "$npm_log" || \
       ! grep -qiE 'esbuild\.exe|rollup[^[:space:]]*\.node' "$npm_log"; then
        cat "$npm_log" >&2
        rm -f "$npm_log"
        return "$first_status"
    fi

    # esbuild is a standalone native helper and can be safely terminated.
    # Rollup's native module is loaded by Node itself, so never terminate all
    # node.exe processes; just allow its transient file handle to clear.
    if grep -qi 'esbuild\.exe' "$npm_log" && command -v taskkill.exe &>/dev/null; then
        MSYS_NO_PATHCONV=1 taskkill.exe /F /IM esbuild.exe >/dev/null 2>&1 || true
    fi
    sleep 2
    rm -f "$npm_log"
    npm ci --no-audit --no-fund --ignore-scripts
}

if command -v npm &>/dev/null && [ -f ui/package-lock.json ]; then
    cd ui
    step "npm ci" "cd ui; npm ci --no-audit --no-fund --ignore-scripts" npm_ci_with_windows_retry
    step "ui lint" "cd ui; npm run lint" npm run lint
    step "ui typecheck" "cd ui; npm run typecheck" npm run typecheck
    step "ui test" "cd ui; npm run test" npm run test
# ── UI coverage floors ───────────────────────────────────────────────────
#
# Same two-stage shape as the Rust floors above, for the same reason:
# `vitest run --coverage` is expensive and needs the whole suite green, so a
# failed run is reported as "could not measure" rather than "coverage
# regressed". The GRADING step is cheap, offline and unit-tested.
#
# Why this exists at all: vite.config.ts has been writing
# coverage/ui/coverage-summary.json for months and NOTHING read it -- a grep for
# a consumer returned only the two scripts that generate it. The target numbers
# in docs/records/benchmarks/coverage-report-2026-07-20.md (Lines >= 50%,
# Branches >= 40%) were never enforced and the code now clears them by 35
# points. Replaced by a ratchet 2 points below the 2026-10-28 measurement.
#
# Gate: scripts/gates.json -> "ui-coverage-floors".
# THREE-WAY, and the three ways are not cosmetic. Measured 2026-11-08: this
# block sits after the raw `cd ui` above, so the old guard's `( cd ui ... )`
# ran from ui/ itself, looked for ui/ui, and failed EVERY run -- the two floors
# steps below had never executed in any local matrix run, full or resumed, and
# the else-branch warning blamed "a failing test" for what was a wrong
# directory. The condition is also a multi-minute vitest run, so a CHECK_FROM
# resume must not pay for it just to skip both steps: the first branch
# announces the skips exactly as step() would and advances the counter, the
# second runs the real measurement only when the grading step itself will run,
# and the third is now a truthful "could not complete".
# -gt step_counter+1, not -gt step_counter: a resume landing exactly ON the
# self-test must fall through to the real branch and run it, not over-skip it.
if [ -n "${CHECK_FROM:-}" ] && [ "${CHECK_FROM}" -gt "$((step_counter + 1))" ]; then
    step "ui coverage floors" "scripts/coverage-floors.json ui_floors (ratchet)" true
    step "ui coverage floors self-test" "$PYTHON scripts/verify/verify-ui-coverage-floors.py --self-test" true
elif ( cd "$repo_root_dir/ui" && npm run test:coverage >/dev/null 2>&1 ); then
    # ../scripts/, not scripts/: this block runs with cwd=ui/ (the raw cd above),
    # and the grader lives at the repo root. Measured 2026-12-08: both floors steps
    # died here with "can't open file '.../ui/scripts/verify/verify-ui-coverage-floors.py'"  # comment-script-names: allow - a quoted error from the past, not a name in this tree
    # The step paths below spell it ../scripts/ (cwd is ui/), and the comment-script-names
    # gate reads that quote as a tree name, so the quote carries its own exemption rather
    # than the gate carrying a per-repo exception list. # -- the 2026-11-08 repair fixed
    # this block's GUARD but not its two step paths,
    # so a resume landing on this branch failed every run. The tz step below already
    # spells it ../scripts/; these now match it. The grader anchors on its own
    # __file__, so the invocation directory is irrelevant to its logic.
    step "ui coverage floors" "scripts/coverage-floors.json ui_floors (ratchet)" "$PYTHON" ../scripts/verify/verify-ui-coverage-floors.py
    step "ui coverage floors self-test" "$PYTHON ../scripts/verify/verify-ui-coverage-floors.py --self-test" "$PYTHON" ../scripts/verify/verify-ui-coverage-floors.py --self-test
else
    echo -e "${YELLOW}⚠ vitest --coverage could not complete (a failing test aborts it) — UI floors NOT checked${NC}"
fi
    # R36-01: the suite above runs in this machine's zone, so a host-local date
    # anchor can pass here and fail on a UTC CI runner. Re-runs the analytics
    # anchor test under four zones and requires identical results.
    step "analytics tz invariance" "$PYTHON scripts/checks/check-tz-invariance.py" "$PYTHON" ../scripts/checks/check-tz-invariance.py
    # AUDIT-27 CI-06 / C24: the a11y suite itself is NOT advisory in CI -- it
    # cannot be, because `ui-test` runs `cd ui && npm test` (dev-ci.yml), which is
    # plain `vitest run` with `exclude: ['e2e/**', 'node_modules/**']`, so every
    # file under src/__tests__/a11y/ executes there and any axe violation fails
    # the job. Verified by injecting an unnamed <button> and watching the suite
    # exit 1.
    #
    # What IS advisory is this *second* run: it exists to give a fast, verbose
    # local report before the full suite, and it stays non-fatal so a developer
    # gets the axe detail without losing the rest of the gate. (The earlier text
    # here claimed a11y was checked nowhere but here, citing that no workflow
    # contains the string "a11y" -- true, but it was looking for a dedicated job
    # rather than the suite's actual execution path.)
    #
    # The real C24 gap is coverage, not enforcement: each screen's suite asserts
    # ONE rendered state, so conditional subtrees (e.g. the PIN pad, reached only
    # after the username step) are never scanned. A mouse-only <tr> survived here
    # for exactly that reason; its keyboard path is now pinned in
    # ui/src/__tests__/TransactionLogScreen.test.tsx. Recorded in
    # scripts/gates.json -> "a11y-advisory".
    echo -n "ui a11y (advisory local re-run)... "
    if npm run test:a11y >/dev/null 2>&1; then
        echo -e "${GREEN}PASS${NC}"
    else
        echo -e "${YELLOW}WARN (a11y regressions — this run is advisory, but ui-test fails CI on the same suite)${NC}"
    fi
    # i18n lint: runs AFTER ui test (which proves vitest works) but
    # BEFORE ui build (which is ~30s). Fail-fast on a ~1s lint check
    # so contributors don't pay the full build cost for a translation
    # gap. Detects translation gaps and Fluent key duplicates in
    # `shared-ui/locales/*.id.ftl` before they reach CI.
    cd ..
    step "i18n lint" "bash scripts/dev/lint-i18n.sh" bash scripts/dev/lint-i18n.sh
    # The gate decides two of its three categories by grepping vitest output for exact
    # strings. vitest exits 0 when it only WARNS, so a changed spelling leaves the grep
    # empty and the gate prints "no issues detected". Added 2026-10-23: this plants both
    # warnings and asserts the gate's OWN (extracted) patterns still match them, plus a
    # clean-run control so a too-broad pattern cannot pass.
    step "i18n lint falsification" "bash scripts/tests/test-lint-i18n.sh" bash scripts/tests/test-lint-i18n.sh
    # AUDIT-27 CI-06: FTL dedupe — detect duplicate Fluent keys so local
    # validation matches check-ui.mjs and the pre-commit gate.
    # --dry-run is REQUIRED, not optional. Without it this script runs in APPLY mode
    # (`write = not args.dry_run`, dedupe-ftl.py:159) and REWRITES the .ftl files, then
    # exits 0 no matter how many it changed (:181) -- so a validation step was both
    # mutating the tree and unable to fail. With --dry-run it reports and exits 1 whenever
    # there is real work, which is what a gate needs.
    step "ftl dedupe (dry run)" "$PYTHON scripts/dev/dedupe-ftl.py --dry-run" "$PYTHON" scripts/dev/dedupe-ftl.py --dry-run
    # Orphan gate: its own liveness cases must pass, and the whole-tree candidate count
    # should be visible locally too, not just in CI. The blocking form of this check is
    # staged-scoped in the pre-commit hook; here it runs the self-test and census.
    step "ftl orphans" "$PYTHON scripts/verify/verify-ftl-orphans.py --self-test" \
        "$PYTHON" scripts/verify/verify-ftl-orphans.py --self-test
    step "feature registry parity" "$PYTHON scripts/verify/verify-feature-registry.py" "$PYTHON" scripts/verify/verify-feature-registry.py
step "feature registry parity self-test" "$PYTHON scripts/verify/verify-feature-registry.py --self-test" "$PYTHON" scripts/verify/verify-feature-registry.py --self-test
    # Topology contract parity — the vendored kasirmu-core copy and the UI copy
    # must stay byte-identical (both sides of the IPC boundary read it).
    step "topology contract parity" "$PYTHON scripts/verify/verify-topology-parity.py" "$PYTHON" scripts/verify/verify-topology-parity.py
    # Phase 2's kind-derivation cases, beside the gate they prove. Pure dicts in,
    # list out; the corpus and both contract copies are never read.
    step "topology contract parity self-test" "$PYTHON scripts/verify/verify-topology-parity.py --self-test" "$PYTHON" scripts/verify/verify-topology-parity.py --self-test
    # npm run build skipped — typecheck + vitest already cover correctness;
    # the production vite bundle is validated by CI independently.
    # AUDIT-27 CI-07: E2E is NOT run here (Docker backend not provisioned).
    # Run `cd ui && npm run check:all` (uses npm run e2e with full
    # Docker+Vite provisioning) or `npm run e2e` directly for managed E2E.
else
    echo -e "${YELLOW}⚠ UI checks skipped (npm not found or ui/package-lock.json missing)${NC}"
fi

# ── Website (mirrors CI `dev-ci.yml#website` — auto-detected) ─────────
# Review follow-up (H2): the admin/dashboard SPA helpers (admin-utils.js)
# and the worker auth gate have vitest suites that previously ran nowhere
# but a manual `npm test`. Gate: scripts/gates.json → "website-tests".
if command -v npm &>/dev/null && [ -f website/package-lock.json ]; then
    cd website
    if [ ! -d node_modules ]; then
        step "website npm ci" "cd website; npm ci --no-audit --no-fund" npm ci --no-audit --no-fund
    fi
    step "website test" "cd website; npm test" npm test
    # The SEO auditor reads dist/, which is BUILD OUTPUT and gitignored. Its self-test
    # also walks the real tree, so on a clean checkout with no build it dies with ENOENT
    # on dist/ -- measured 2026-10-23 by pointing DIST at a missing directory: exit 1,
    # stack trace, no cases run. Guarding on the directory rather than dropping the step:
    # a self-test that cannot run is not a pass, and it is not a failure either.
    if [ -d dist ]; then
        step "website seo self-test" "cd website; npm run check:seo:self-test --silent" npm run check:seo:self-test --silent
    else
        echo -e "${YELLOW}⚠ website seo self-test skipped (no dist/ — build the site first)${NC}"
    fi
    cd ..
else
    echo -e "${YELLOW}⚠ Website checks skipped (npm not found or website/package-lock.json missing)${NC}"
fi

# Asset hygiene is stdlib-only, so it runs even when npm is unavailable above.
# Gate: scripts/gates.json → "website-assets".
step "website assets" "$PYTHON scripts/verify/verify-website-assets.py" "$PYTHON" scripts/verify/verify-website-assets.py
# The census refused a wired gate with no self-test (round 85): the flag is on
# the checker now, so the pipeline must invoke it like every other self-test.
step "website assets self-test" "$PYTHON scripts/verify/verify-website-assets.py --self-test" "$PYTHON" scripts/verify/verify-website-assets.py --self-test
# The link checker's SELF-TEST, which nothing ran. CI invokes `npm run check:links` =
# `node website/scripts/check-links.mjs` (run from website/, spelled from the repo
# root here) WITHOUT --self-test, so the gate ran and its 19 liveness
# cases never did -- a checker that cannot be shown to fail is worthless, which is the
# exact sentence in its own header. Found 2026-10-23 by widening verify-selftests-wired.py
# to the website checker directory. Needs no build: the cases are source-shape assertions.
step "website link checker self-test" "node website/scripts/check-links.mjs --self-test" node website/scripts/check-links.mjs --self-test
# The three website helpers split out on 2026-12-24 landed in website/scripts with the
# `check-` prefix, which is the census convention, so the pre-flag enumeration saw them
# carry no --self-test and reddened its self-test (step 177). They now declare real
# ones: budgets and sizes grade their pure verdicts, and check-seo-parse grades the
# parser the SEO gate depends on. The SEO suite itself is a module, not a checker, and
# was renamed to seo-self-test.mjs so the convention no longer reads it as one.
step "website budget checker self-test" "node website/scripts/check-budgets.mjs --self-test" node website/scripts/check-budgets.mjs --self-test
step "website size checker self-test" "node website/scripts/check-file-sizes.mjs --self-test" node website/scripts/check-file-sizes.mjs --self-test
step "website seo parser self-test" "node website/scripts/check-seo-parse.mjs --self-test" node website/scripts/check-seo-parse.mjs --self-test

# ── Plugin guide / API parity (PLG-10 tail; Rust-side, always runs) ─────
step "plugin-guide parity" "$PYTHON scripts/verify/verify-plugin-guide-parity.py" "$PYTHON" scripts/verify/verify-plugin-guide-parity.py

# Two checkers that had NO check.sh step at all, added 2026-09-29 together with
# verify-selftests-wired.py, which is what found them: both declared a --self-test
# that no runner invoked. The meta-gate goes first -- it is what keeps the next
# one from being the same finding again.
# check-chokepoints.py declares a --self-test that no runner invoked. Found by
# widening verify-selftests-wired.py from verify-* to check-* as well: the gate had been
# scoped to half the convention and so could not see this one. Local matrix only -- the
# checker is not a gate on the merge path, and adding one is a policy decision.
# A shell file that does not parse does not RUN, so every step inside it is
# skipped and nothing reports that. The cheapest gate in the tree, and the one that
# guards the most: sh -n parses without executing. Added 2026-09-29; it reported a
# real parse error in scripts/dev/profile.sh on its first run, which is the whole point.
# The shell gate's sibling, and the higher-stakes one: a workflow that is not valid
# YAML RUNS NOTHING. GitHub reports it errored and executes none of its jobs, so the
# failure presents as a green PR that stopped checking -- not a red one. Only release.yml
# had a syntax check before this; dev-ci.yml, android.yml and website.yml had none.
step "workflow syntax" "$PYTHON scripts/verify/verify-workflow-syntax.py" "$PYTHON" scripts/verify/verify-workflow-syntax.py
step "workflow syntax self-test" "$PYTHON scripts/verify/verify-workflow-syntax.py --self-test" "$PYTHON" scripts/verify/verify-workflow-syntax.py --self-test

step "shell syntax" "$PYTHON scripts/verify/verify-shell-syntax.py" "$PYTHON" scripts/verify/verify-shell-syntax.py
step "shell syntax self-test" "$PYTHON scripts/verify/verify-shell-syntax.py --self-test" "$PYTHON" scripts/verify/verify-shell-syntax.py --self-test

# PowerShell has no shebang, so is_shell() cannot see it and this needs its own
# parser. The two gates disagree about nothing: both are the cheapest gate in the
# tree and both protect files that silently stop working when they do not parse.
# It refuses with exit 2 on a machine with no PowerShell rather than reporting a
# clean run it did not earn.
step "powershell syntax" "$PYTHON scripts/verify/verify-ps-syntax.py" "$PYTHON" scripts/verify/verify-ps-syntax.py
step "powershell syntax self-test" "$PYTHON scripts/verify/verify-ps-syntax.py --self-test" "$PYTHON" scripts/verify/verify-ps-syntax.py --self-test

step "chokepoints" "$PYTHON scripts/checks/check-chokepoints.py" "$PYTHON" scripts/checks/check-chokepoints.py
step "chokepoints self-test" "$PYTHON scripts/checks/check-chokepoints.py --self-test" "$PYTHON" scripts/checks/check-chokepoints.py --self-test

step "flaky quarantine" "$PYTHON scripts/verify/verify-flaky-quarantine.py" "$PYTHON" scripts/verify/verify-flaky-quarantine.py
step "flaky quarantine self-test" "$PYTHON scripts/verify/verify-flaky-quarantine.py --self-test" "$PYTHON" scripts/verify/verify-flaky-quarantine.py --self-test

# This gate ran in ci.yml and nightly.yml, both retired to .bak, and in no live runner
# since. It is wired HERE only -- a local-matrix step makes it runnable without claiming
# it is enforced on a merge, which is a policy decision and not this commit's to make.
# The self-test is beside it per the convention, and it is the piece that was missing:
# --self-test used to be REFUSED here, so the strict-argument rule that already had one
# documented silent fall-through had no way to be tested at all.
# Four NODE checkers declared a --self-test that no runner invoked. Widening
# verify-selftests-wired.py from verify-*.py/check-*.py to also match check-*/verify-*.mjs
# found them at once. The extension needs no judgement about which .mjs files are
# "checkers": the gate only asks whether a declared --self-test has a caller, and an
# uncalled self-test is uncalled whether or not its file is a gate. All four pass.
step "testid self-test" "node scripts/checks/check-testid.mjs --self-test" node scripts/checks/check-testid.mjs --self-test
step "release version self-test" "node scripts/checks/check-release-version.mjs --self-test" node scripts/checks/check-release-version.mjs --self-test
step "updater compat self-test" "node scripts/checks/check-updater-compat.mjs --self-test" node scripts/checks/check-updater-compat.mjs --self-test
step "updater signature self-test" "node scripts/verify/verify-updater-signature.mjs --self-test" node scripts/verify/verify-updater-signature.mjs --self-test
# RELEASE-04, the script release.yml needs to build the signing key at all. It was
# invoked by TWO release.yml steps ("Build Tauri updater signing key from the seed",
# "Self-test updater toolchain") and recorded NOWHERE local, which check-gate-runners
# reports as an unrecorded CI invocation: a checker CI runs that no gates.json row
# names and check.sh never runs is invisible to every gate-iterating checker. Its
# two neighbours in that release.yml self-test step (generate-latest-json.mjs,
# verify-updater-signature.mjs) were both already reachable; this one was the gap.
# The self-test needs no secret -- it builds a box, decrypts it back and checks the
# seed parsers, all on the committed pubkey -- so it runs locally on every matrix.
step "updater key from seed self-test" "$PYTHON scripts/release/updater-key-from-seed.py --self-test" "$PYTHON" scripts/release/updater-key-from-seed.py --self-test

# ── Entry-point guard ────────────────────────────────────────────────────────
# 7c485f41c folded six hand-maintained copies of the "run only when invoked
# directly" compare into scripts/lib/entry-point.mjs, which realpaths BOTH sides.
# The compare is security-relevant: a RAW-STRING spelling answers false for a
# symlinked invocation, so the script exits 0 having run NOTHING
# (TOOLING-SYMLINKGUARD-01). Nothing stopped a seventh copy from being written
# from memory, and memory still holds the raw version that answered CLEAN without
# running -- so this gate reads every .mjs file and fails on one. It masks
# comments, strings and template text first (prose about the idiom, and its own
# fixtures, must not trip it), then fails when a line's equality operator joins an
# argv-derived operand to a module-derived one, in either order, directly or
# through a const assignment. The bare step is the gate; the self-test step is
# its liveness proof -- 17 cases including BOTH historical spellings, the
# const-split spelling, the pragma, and the `arg === '--check'` shape that must
# NOT fire beside an unrelated fileURLToPath(import.meta.url).
# Status is ADVISORY for the C25 reason data-testid-compliance is: no workflow
# runs it, so a required label would claim an enforcement nothing performs.
# Wiring it into dev-ci.yml is a separate decision, not this step's to make.
# Gate: scripts/gates.json -> "entry-point-guard".
step "entry-point guard" "node scripts/checks/check-entry-point-guard.mjs" node scripts/checks/check-entry-point-guard.mjs
step "entry-point guard self-test" "node scripts/checks/check-entry-point-guard.mjs --self-test" node scripts/checks/check-entry-point-guard.mjs --self-test

# A source comment that names a line in another file is a claim about that file, and
# nothing graded it outside the UI: featureCommentPaths.test.ts roots its walk in
# ui/src/features|api|hooks|components|utils|app, so every crates/, apps/, platform/,
# modules/, foundation/, scripts/ and website/ comment carried an ungraded coordinate.
# ~70 of them were repaired by hand across rounds 23-31; the drift was never a
# one-off, and the only reason it stopped being written is that nobody was looking.
# This gate reads HEAD (git ls-tree + cat-file --batch, never the working tree - a
# dirty file is not graded yet, and a working-tree gate echoes another lane's tree
# forever) and grades the one class a line number can carry: a citation whose start
# line is past the end of its target, or a range that overruns it. The scope is
# COMPLEMENTARY - every prefix that gate roots its walk in is excluded here, so two
# gates never grade the same line. Historical records keep their exemptions by verb,
# by AS OF <sha> stamp and by pragma; a citation whose target does not resolve is
# prose, not a finding. It found two real ones on its first bare run, both in this
# same file: scripts/check.sh:405 pointed at a pre-split audit stub, and
# verify-debt-markers.py:165 pointed at the journal INDEX rather than the part-1
# entry that quotes the marker. The bare step is the gate; the self-test step is its
# liveness proof - 9 cases against a throwaway git repo, including the round-trip
# that proves an UNCOMMITTED target edit is invisible (the whole reason it reads HEAD).
# Status is ADVISORY for the C25 reason data-testid-compliance is: no workflow runs
# it yet, so a required label would claim an enforcement nothing performs. Wiring it
# into dev-ci.yml is a separate decision, not this step's to make.
# Gate: scripts/gates.json -> "citation-drift".
step "citation drift" "node scripts/checks/check-citation-drift.mjs" node scripts/checks/check-citation-drift.mjs
step "citation drift self-test" "node scripts/checks/check-citation-drift.mjs --self-test" node scripts/checks/check-citation-drift.mjs --self-test

# TOOLING-COMMENTCITATIONS: the blank-target class the two citation gates could not see
# between them. check-citation-drift.mjs grades only past-EOF and range-overrun;
# featureCommentPaths.test.ts grades blank and punct but walks only the eight UI feature
# roots. So a `path:line` in a comment under crates/, apps/, platform/, modules/,
# foundation/, scripts/, website/ or ui/e2e that drifted onto a blank or punctuation-only
# line was graded by NOTHING. This gate grades that class for LEADING comment lines over
# the whole repo, reads HEAD like its sibling (git ls-tree plus one cat-file --batch round
# trip, so a dirty file is not graded yet), and excludes the same eight UI prefixes so two
# gates never grade one line. Exemptions are the round-37 vocabulary: a HIST verb on the
# cite line or the line above, an AS OF <sha> stamp within two lines or anywhere in the
# comment block above the citation, and the pragma 'comment-citation: allow' -
# a claim about the past is not drift. First bare run over HEAD read 1342 citations and 14
# findings, every one of them the hand-repaired drift that 53def216a landed minutes
# earlier; the gate went green on that commit, which is the proof it grades the same
# population the census did. Cost: under a second, no service, no network.
# Status is ADVISORY for the C25 reason data-testid-compliance is: no workflow runs it yet,
# so a required label would claim an enforcement nothing performs. Wiring it into
# dev-ci.yml#static-gates is a separate decision, not this step to make.
# Gate: scripts/gates.json -> "comment-citations".
step "comment citations" "node scripts/checks/check-comment-citations.mjs" node scripts/checks/check-comment-citations.mjs
step "comment citations self-test" "node scripts/checks/check-comment-citations.mjs --self-test" node scripts/checks/check-comment-citations.mjs --self-test
# TOOLING-COMMENTSCRIPTNAME-01: a comment that names a script path is read as a FACT by
# every checker that walks raw text with a path-shaped regex, and three rounds in one
# session paid that bill -- each found by a DIFFERENT gate. Round 43:
# verify-release-workflow.py extracts referenced paths from the RAW workflow text, so a pin
# comment naming a gate script produced 'referenced path missing: <that name>'
# and reddened a CI-required gate. Round 44: verify-runner-claims.py CLAIM_RES treats
# any script-looking name within 40 chars of the phrase 'in CI' as a CI-enforcement claim,
# so the SAME comment example read as a claim that the named gate runs in CI -- red since the
# commit that added it, and invisible because round 43 ran the sibling
# verify-runner-commands.py and not that one. Both were one defect: a name a human typed
# into a comment, unmetered. This gate grades the fact underneath both -- a comment-named
# scripts/*.py|mjs|sh that exists NOWHERE in the tree.
#
# POPULATION IS THE RUNNER FAMILY ONLY, and that is a measured decision, not a guess:
# .github/workflows/*.yml (live workflows), .githooks/* (every hook is a runner git
# invokes) and scripts/*.sh (the matrix and its helpers). A whole-repo probe over 3,958
# text files measured 11 rows, and the runner-family slice is the one whose rows are all
# defects: a checker's own body comments are full of synthetic fixture paths (the same
# probe measured 7 rows under scripts/, of which two are a temp-dir fixture named
# bad.sh inside one checker's self-test narrative). The number is recorded so
# a later round can widen the population with it in hand rather than on a hunch.
#
# RUN POSITIONS ARE NOT THIS GATE'S POPULATION: verify-runner-commands.py grades those and
# resolves them correctly, so the two gates never grade one shape. A '$VAR' expansion is
# skipped (it names a copy of the tree in a temp directory, not a path in this one), and so
# is an absolute path. The HIST vocabulary is inherited from verify-runner-claims.py --
# every entry describes a past state by construction -- and the pragma is
# 'comment-script-names: allow'. Reads the disk, not HEAD: the question is whether a reader
# can resolve the name, and a lane mid-edit does not delete files.
#
# FIRST BARE RUN: 62 files, 2 findings, both real, both repaired in this change. check.sh
# named the link checker by a bare scripts/ spelling in a comment while the checker lives at
# website/scripts/check-links.mjs and the step two lines below spells it that way, so the
# comment now matches the command. check.sh also quotes a measured past failure naming
# a path under ui/ that exists nowhere -- because the
# grader lives at the repo root and the steps spell it ../scripts/; that quote carries the
# pragma, because it is evidence about a failure that has since been fixed, not a name to
# resolve. A third of the same shape sat OUTSIDE this gate's walk and was repaired anyway:
# the skill-drift-guard run-tests.sh usage lines named
# run-tests.sh by a bare scripts/ spelling for a file three directories down. Cost under 0.1s,
# no service, no network; self-test is 11 directions, including the two that make a false
# positive fail (a dotfile path must resolve, and a $TMP transcript must not be a finding).
# Status is ADVISORY for the C25 reason data-testid-compliance is: no workflow runs it yet,
# so a required label would claim an enforcement nothing performs. Wiring it into
# dev-ci.yml#static-gates is a separate decision, not this step's to make.
# Gate: scripts/gates.json -> "comment-script-names".
step "comment script names" "node scripts/checks/check-comment-script-names.mjs" node scripts/checks/check-comment-script-names.mjs
# SET-WRITE-TX-01: the transaction MUST had no gate at all. AGENTS.md section 3 lists
# the rusqlite-transaction MUST beside the Money rule as agent-enforced, and
# agent-enforced means a reader decides - so the settings upsert ran one INSERT in
# autocommit for as long as the file existed, and the census that found it measured
# 1,603 SQL call sites in 201 production .rs files, the overwhelming majority of them
# legitimately inside a CALLER-owned transaction. Grading a CHANGE is therefore noise,
# and grading a DOOR is the whole point: a SQL write with no transaction evidence in
# scope. The evidence is the shape of the defect itself - the upsert was ONE statement,
# atomic in autocommit too, and the rule still demanded the transaction, because a lone
# write is a door that stays shut only by habit. Buckets: own-tx (the enclosing fn opens
# unchecked_transaction / immediate_transaction / with_transaction / transaction /
# savepoint BEFORE the write, so a tx AFTER the write is still a door), tx-handle,
# tx-param, conn-param (&Connection, caller-owned, COUNTED and NEVER graded, because a
# rusqlite Transaction derefs to Connection and a &Connection param can therefore be a
# caller transaction in disguise), door. Reads HEAD, not the working tree, because a lane
# mid-edit through crates/kasirmu-core/src/db would read as a door that does not exist.
# The 113 open doors are baselined in scripts/db/write-transactions-baseline.json and a door
# outside the baseline, or a stale baseline entry, exits 1. Cost is one git batch read, no
# toolchain, no lint.
#
# 99 of those doors are single-statement (atomic in autocommit anyway) and 14 are
# multi-write, which is where the atomicity question actually lives. This comment used to
# say "the 4 multi doors are caller-held by design" -- measured 2026-12-14, the census
# reports 14 multi doors and `--callers` finds 10 call sites of a multi-write fn with no
# transaction open before the call, so "caller-held by design" was a claim about a
# population that had already grown under it.
#
# The two verdict modes are wired in below as --report-only steps, and that flag is what
# makes the wiring honest. Both modes grade a TRIAGE claim over the repo-wide production
# population: `--callers` names multi-write fns whose call sites open no transaction, and
# `--chains` names roots that reach no transaction anywhere. Neither is a defect verdict
# on its own -- the census header says as much at check-write-transactions.py:130-132
# ("The shape is therefore a TRIAGE POINTER, not a verdict"), and a matrix that failed on
# them would make 10 correct caller-held helpers and 13 unresolved chain roots into
# 23 reasons to bypass the run. So they PRINT their lists on every full run and a human
# reads them; the door verdict above is still the only thing whose exit code blocks.
# Before 2026-12-14 --report-only was unusable for this: an `if not judging: return 0`
# sat above the print block, so it emitted the two summary lines and none of the
# evidence -- a count with no list. Fixed in the same commit that wires these steps.
# Gate: scripts/gates.json -> "write-transactions".
step "write transactions" "$PYTHON scripts/db/check-write-transactions.py" "$PYTHON" scripts/db/check-write-transactions.py
step "write transactions self-test" "$PYTHON scripts/db/check-write-transactions.py --self-test" "$PYTHON" scripts/db/check-write-transactions.py --self-test
step "write transactions callers (advisory)" "$PYTHON scripts/db/check-write-transactions.py --callers --report-only" "$PYTHON" scripts/db/check-write-transactions.py --callers --report-only
step "write transactions chains (advisory)" "$PYTHON scripts/db/check-write-transactions.py --chains --report-only" "$PYTHON" scripts/db/check-write-transactions.py --chains --report-only

step "comment script names self-test" "node scripts/checks/check-comment-script-names.mjs --self-test" node scripts/checks/check-comment-script-names.mjs --self-test
# TOOLING-CIPYTHONPIN-01: the interpreter itself was the one unenforced floor. AGENTS.md
# section 5 pins the gate scripts at >= 3.12 and three local runners already resolve it
# - scripts/python-env.sh for the check.sh matrix, .githooks/pre-commit for the hook,
# scripts/python-interpreter.mjs for the Node tests - but .github/workflows/*.yml
# carried NO setup-python step, so every interpreter step in the workflow resolved to
# whatever the runner image shipped and the suite could die at IMPORT (measured 2026-12-11:
# scripts/verify/verify-ci-docs-drift.py:205 `TypeError: unsupported operand type(s) for |:
# 'types.GenericAlias' and 'NoneType'` under the host python3.9.6; green under 3.12).
# This gate fails when a live workflow run: step invokes an interpreter without a version
# pin, so the pin cannot be dropped again. A $PYTHON reference is NOT a pin for it:
# nothing on the runner resolves it, which was the whole hole. Two-pass by design (collect
# the pinned jobs first, then flag) so a pin appearing later in a job counts for its
# earlier steps. Line-oriented, not a YAML parse, so the gate runs on a file mid-edit and
# leaves the parse verdict to verify-workflow-syntax.py. Self-test = 8 directions
# including the mixed job that has both spellings and must flag only the unpinned one,
# and the unreadable root that must return exit 2 rather than report clean.
# Status is REQUIRED: the two dev-ci.yml#static-gates steps above are the enforcement,
# the same arc entry-point-guard took in round 18 and citation-drift in round 35 - the
# CI steps first, then the status, so a required label always names a real one.
# Gate: scripts/gates.json -> "ci-python-pin".
step "ci python pin" "node scripts/checks/check-ci-python-pin.mjs" node scripts/checks/check-ci-python-pin.mjs
step "ci python pin self-test" "node scripts/checks/check-ci-python-pin.mjs --self-test" node scripts/checks/check-ci-python-pin.mjs --self-test


# verify-quota-coverage.sh declares a --self-test that no runner invoked. Found by
# extending verify-selftests-wired.py to .sh -- the same extension-shaped hole .mjs was
# two rounds earlier. NOTE WHAT THIS IS NOT: verify-quota-coverage.sh itself is one of
# the five unwired checkers in open finding GI-4, and it is still unwired. Running its
# self-test proves the checker works; it does not make the checker a gate, and it does
# not close GI-4. Wiring the checker is an owner's decision this commit does not make.
# The self-test is wired; the CHECKER IS DELIBERATELY NOT, and this line is here so a
# reader who greps check.sh for "quota" does not conclude the gate runs. Run by hand,
# verify-quota-coverage.sh exits 1 by design: it reports the seed_primary_store INSERT
# site, whose own comment says gating it "makes a fresh install unbootable, so this door
# is deliberately ungated for good rather than pending a gate". Its non-zero exit is a
# REPORT, not a verdict, so a blocking step here would fail every run on a decision that
# was taken on purpose. Same shape as the docker-digests gate. Provenance and the full
# reasoning: docs/records/findings/audit-open-findings.md, finding GI-4.
step "quota coverage self-test" "bash scripts/verify/verify-quota-coverage.sh --self-test" bash scripts/verify/verify-quota-coverage.sh --self-test

# The rust-cov preflight itself is operator-run -- no step here runs its cargo
# suites -- but its service-URL parse decides which endpoint "proves" a
# service lane reachable, and a mis-parse probes the wrong endpoint and
# reports a dark lane green (measured 2026-12-29: a query value containing
# @host:port won over the authority). Only the parse/refusal self-test is
# wired; normal mode stays a manual pre-flight before a coverage pair.
step "rust cov preflight self-test" "bash scripts/verify/verify-rust-cov-preflight.sh --self-test" bash scripts/verify/verify-rust-cov-preflight.sh --self-test

# The two SQLite maintenance scripts carry a --self-test each, because the defect
# they guard is invisible on the documented (relative-path) invocation: a
# sqlite3 .backup destination embedded in a dot-command is NOT path-translated by
# MSYS, so an absolute path failed with "cannot open /c/..." and the RESTORE aborted
# at its own pre-restore safety step. Each self-test asserts the relative AND the
# absolute form, so a translator that breaks the common case fails too.
step "db backup script self-test" "bash scripts/db/backup-db.sh --self-test" bash scripts/db/backup-db.sh --self-test
step "db restore script self-test" "bash scripts/db/restore-db.sh --self-test" bash scripts/db/restore-db.sh --self-test

step "runner claims" "$PYTHON scripts/verify/verify-runner-claims.py" "$PYTHON" scripts/verify/verify-runner-claims.py
step "runner claims self-test" "$PYTHON scripts/verify/verify-runner-claims.py --self-test" "$PYTHON" scripts/verify/verify-runner-claims.py --self-test
# Runs EVERY checker's self-test in one roster. Added 2026-09-29 because until now the
# only way to run the population was a person typing a command -- which is how the
# first sweep of all 37 checkers reported three "failures" that were argparse rejecting
# a flag those three do not implement. This one skips anything that declares no
# --self-test, and reports a rejected flag separately from a failed case, so the two
# cannot be confused.
# Wired 2026-09-29, which is the point of the round-80 deletion. An unwired checker
# reads as coverage to the reader who greps, and this one had been finding a real gap
# since before it had a runner. Green as of that commit (0 bounded families with gaps),
# so it can be a step rather than a note.
step "fluent dynamic families" "$PYTHON scripts/verify/verify-fluent-dynamic-families.py" "$PYTHON" scripts/verify/verify-fluent-dynamic-families.py
# The filter above is a comparison, so its quiet failure is a CLEAN one: a bundle reader
# that stopped seeing keys, or a family list that emptied, still prints a verdict and
# still prints OK over nothing. Writing the cases found exactly that -- zero .ftl files
# used to exit 0 -- and a key regex that filed phantom "-term" attribute ids. The cases
# pin both directions (missing from EN, missing from ID), the UNBOUNDED exemption, and
# the found-nothing refusal.
step "fluent dynamic families self-test" "$PYTHON scripts/verify/verify-fluent-dynamic-families.py --self-test" "$PYTHON" scripts/verify/verify-fluent-dynamic-families.py --self-test

# Two UI-side sweeps that had NO check.sh step and NO self-test, so a regression in
# either detector was invisible: the sweep kept printing "0 candidate(s)" over a scan
# that had stopped seeing anything. Both now carry a --self-test that pins the shapes
# their OWN history got wrong -- for dead-controls, the three recorded defects are the
# line-window tag read, the bare "submit" substring and the tag inside a multi-line
# comment; for orphan-prototype-files, the `hits <= 1` baseline that reported a loaded
# stylesheet as an orphan. Both self-tests were mutated: reverting each historical bug
# reddens the case that pins it, and the restore is green.
# The SWEEPS themselves stay local-matrix only. Neither is on the merge path, and
# making one a blocking gate is a policy decision this commit does not take.
step "dead controls" "$PYTHON scripts/checks/check-dead-controls.py" "$PYTHON" scripts/checks/check-dead-controls.py
step "dead controls self-test" "$PYTHON scripts/checks/check-dead-controls.py --self-test" "$PYTHON" scripts/checks/check-dead-controls.py --self-test
step "orphan prototype files" "$PYTHON scripts/checks/check-orphan-prototype-files.py" "$PYTHON" scripts/checks/check-orphan-prototype-files.py
step "orphan prototype files self-test" "$PYTHON scripts/checks/check-orphan-prototype-files.py --self-test" "$PYTHON" scripts/checks/check-orphan-prototype-files.py --self-test

# The settled-read verdict union had FOUR hand-copied declarations before this
# gate existed, and none of them was visible to any other check: each was
# type-correct, each passed the whole suite, and two of them documented the
# contract by citing a COPY of it at a line range that had already moved. A
# contract worth copying needs a gate saying it is copied once -- otherwise the
# fifth copy is as acceptable as the first four were. Shape-based, not
# name-based: naming the four would have made it silent the day after.
step "settled-read copies" "$PYTHON scripts/verify/verify-settled-read-copies.py" "$PYTHON" scripts/verify/verify-settled-read-copies.py
step "settled-read copies self-test" "$PYTHON scripts/verify/verify-settled-read-copies.py --self-test" "$PYTHON" scripts/verify/verify-settled-read-copies.py --self-test

step "selftest sweep" "$PYTHON scripts/verify/verify-selftest-sweep.py" "$PYTHON" scripts/verify/verify-selftest-sweep.py
step "selftest sweep self-test" "$PYTHON scripts/verify/verify-selftest-sweep.py --self-test" "$PYTHON" scripts/verify/verify-selftest-sweep.py --self-test
# The MUTATOR itself, not the sweep. verify-selftest-sweep.py runs every checker's
# --self-test in the tree; this runs the harness that decides whether those self-tests
# can fail, and its own worst failure mode is silent: a mutation that leaves a syntax
# error makes every checker "fail", scoring as KILLED while proving nothing. The cases
# grade that the mutants PARSE, that braces inside strings do not close a function
# early, and that self_test is never its own candidate.
# The pipeline runs the graded CASES only. The SURVEY (108 staged mutation
# runs, 12-17 minutes) stays a manual decision tool: its round-70 exit
# contract (every unmeasured verdict fails) is the wrong shape for a
# per-commit gate, where one checker under development in another lane would
# redden every unrelated commit. The harness's checksh_invokes_self_test()
# holds THIS line to itself -- drop or reword it and the self-test reddens.
step "sabotage mutator self-test" "$PYTHON scripts/sabotage-selftests.py --self-test" "$PYTHON" scripts/sabotage-selftests.py --self-test
# The sabotage census's round-90 mirror: a census-shaped script a workflow
# invokes must also be runner-visible, or this harness's wiring scan cannot
# see it. check-audit-allowlist.py ran only in dev-ci's dependency-audit job
# and stats.py only in stats.yml (measured 2026-12-28, both reddening the
# census self-test); their self-tests are cheap and fixture-only, so they
# run here beside the census that grades their wiring.
# Gate: scripts/gates.json -> "audit" (allowlist self-test label).
step "audit allowlist self-test" "$PYTHON scripts/security/check-audit-allowlist.py --self-test" "$PYTHON" scripts/security/check-audit-allowlist.py --self-test
step "stats generator self-test" "$PYTHON scripts/dev/stats.py --self-test" "$PYTHON" scripts/dev/stats.py --self-test

step "runner commands" "$PYTHON scripts/verify/verify-runner-commands.py" "$PYTHON" scripts/verify/verify-runner-commands.py
step "runner commands self-test" "$PYTHON scripts/verify/verify-runner-commands.py --self-test" "$PYTHON" scripts/verify/verify-runner-commands.py --self-test
# The round log is the audit's own durable record; its shape is policed like any
# other gate. Wired 2026-11-08; entries append per round, so consecutiveness and
# the honest-limits marker are checked on every run.
step "register hygiene" "$PYTHON scripts/checks/check-register-hygiene.py" "$PYTHON" scripts/checks/check-register-hygiene.py
step "register hygiene self-test" "$PYTHON scripts/checks/check-register-hygiene.py --self-test" "$PYTHON" scripts/checks/check-register-hygiene.py --self-test
# Wave 5: derived Debug on secret-named fields prints credentials into
# any future {:?} log; 19 structs fixed in 068d9674f, 22 more at wiring.
step "secret debug" "$PYTHON scripts/checks/check-secret-debug.py" "$PYTHON" scripts/checks/check-secret-debug.py
step "secret debug self-test" "$PYTHON scripts/checks/check-secret-debug.py --self-test" "$PYTHON" scripts/checks/check-secret-debug.py --self-test
# Identity ingress census: 64 fn definitions at gate creation (baseline since shrunk to 32); originally implemented trim-blank/
# padded/control identity logic outside foundation::identity, each with
# its own strictness. Shape-based census; baseline is shrink-only, so
# migrating a helper to the seam must delete its baseline entry.
step "identity helpers" "$PYTHON scripts/verify/verify-identity-helpers.py" "$PYTHON" scripts/verify/verify-identity-helpers.py
step "identity helpers self-test" "$PYTHON scripts/verify/verify-identity-helpers.py --self-test" "$PYTHON" scripts/verify/verify-identity-helpers.py --self-test
# Redirect census: a credential/body-bearing outbound client that
# follows redirects (or honours an env proxy) can be re-aimed by a
# 3xx at another origin. Census across Rust reqwest builders, the
# Go outboundClient/healthcheck pins and worker fetch; the updater
# custom-policy exception is baselined shrink-only.
step "redirect policy" "$PYTHON scripts/verify/verify-redirect-policy.py" "$PYTHON" scripts/verify/verify-redirect-policy.py
step "redirect policy self-test" "$PYTHON scripts/verify/verify-redirect-policy.py --self-test" "$PYTHON" scripts/verify/verify-redirect-policy.py --self-test
# Holder-liveness census: a trashed-but-active holder keeps a
# resolving session (windowed revalidation, core gate is_active
# only). Doors are classified seam / bypass / session-only; the
# baseline is shrink-only, so migrating a door to
# require_permission_live must lower its entry in the same change.
step "holder liveness" "$PYTHON scripts/verify/verify-holder-liveness.py" "$PYTHON" scripts/verify/verify-holder-liveness.py
step "holder liveness self-test" "$PYTHON scripts/verify/verify-holder-liveness.py --self-test" "$PYTHON" scripts/verify/verify-holder-liveness.py --self-test
# Boolean-reads census (Boolean B): stored booleans outside {0,1}
# projected as active via != 0 / rusqlite bool while = 1 gates treat
# the row as inactive. Column census over the final migrated schema
# (PG twin parity) plus projection read sites; baseline shrink-only.
step "boolean reads" "$PYTHON scripts/verify/verify-boolean-reads.py" "$PYTHON" scripts/verify/verify-boolean-reads.py
step "boolean reads self-test" "$PYTHON scripts/verify/verify-boolean-reads.py --self-test" "$PYTHON" scripts/verify/verify-boolean-reads.py --self-test
# Time-verdicts census: expiry/window/freshness boundary spellings
# (inclusive picker vs exclusive memo/session) belong in
# foundation::time_verdict with the boundary named; hand-rolled
# comparisons are baselined shrink-only.
step "time verdicts" "$PYTHON scripts/verify/verify-time-verdicts.py" "$PYTHON" scripts/verify/verify-time-verdicts.py
step "time verdicts self-test" "$PYTHON scripts/verify/verify-time-verdicts.py --self-test" "$PYTHON" scripts/verify/verify-time-verdicts.py --self-test

step "self-tests wired" "$PYTHON scripts/verify/verify-selftests-wired.py" "$PYTHON" scripts/verify/verify-selftests-wired.py
step "self-tests wired self-test" "$PYTHON scripts/verify/verify-selftests-wired.py --self-test" "$PYTHON" scripts/verify/verify-selftests-wired.py --self-test
# The arc's backlog, made derivable (round 232). Round 228 opened a second arc over
# "nine un-contracted checkers" and recorded no list; r230 proved it unrecoverable and
# had to guess its own target. This census exits 0 always -- it is a report, not a
# verdict -- so it is classified rather than owed a gates.json row and a CI job.
step "checker contract census" "$PYTHON scripts/tests/census-checker-contracts.py" "$PYTHON" scripts/tests/census-checker-contracts.py
step "checker contract census self-test" "$PYTHON scripts/tests/census-checker-contracts.py --self-test" "$PYTHON" scripts/tests/census-checker-contracts.py --self-test
step "deployment verification" "$PYTHON scripts/verify/verify-deployment.py" "$PYTHON" scripts/verify/verify-deployment.py
step "deployment verification self-test" "$PYTHON scripts/verify/verify-deployment.py --self-test" "$PYTHON" scripts/verify/verify-deployment.py --self-test
# The four parsers' own cases, beside the gate they prove. Pure regexes plus a
# read-only floor; nothing installed, nothing written.
step "plugin-guide parity self-test" "$PYTHON scripts/verify/verify-plugin-guide-parity.py --self-test" "$PYTHON" scripts/verify/verify-plugin-guide-parity.py --self-test

# ── Windows config drift (AUDIT-28) — NSIS installMode + asInvoker ─────
# Static gate that runs on every local pre-CI run: tauri.conf.json must
# keep NSIS installMode at currentUser (perMachine reintroduces the UAC
# prompt) and every source app.manifest must carry asInvoker. The PE scan
# of actually-built Windows exes is enforced in release.yml's Windows job.
step "windows config drift" "$PYTHON scripts/verify/verify-windows-config.py" "$PYTHON" scripts/verify/verify-windows-config.py
step "windows config drift self-test" "$PYTHON scripts/verify/verify-windows-config.py --self-test" "$PYTHON" scripts/verify/verify-windows-config.py --self-test
step "tz invariance self-test" "$PYTHON scripts/checks/check-tz-invariance.py --self-test" "$PYTHON" scripts/checks/check-tz-invariance.py --self-test

# ── Release toolchain (AUDIT-28 RELEASE-04/05/06) — node self-tests ────
# Validates the release scripts on every local gate run, not only in CI:
# the tag↔version gate, the updater-manifest generator, and the signature
# verifier each carry a --self-test (mirroring release.yml's
# release-validate + release-publish self-test steps).
#
# TWO OF THESE THREE WERE REMOVED 2026-10-24 AS DUPLICATES. "release version gate" and
# "updater signature verifier" ran the IDENTICAL command as the unguarded pair above
# (check-release-version.mjs --self-test and verify-updater-signature.mjs --self-test),
# from a different wiring round. The pair above is unguarded by node; this block sits
# inside `command -v node`, so the copy HERE is the weaker one -- deleting it keeps a
# caller on a node-less box and halves the runtime. The generator stays because nothing
# else invokes its self-test.
if command -v node &>/dev/null; then
    step "updater manifest generator" "node scripts/release/generate-latest-json.mjs --self-test" node scripts/release/generate-latest-json.mjs --self-test
    # The Android side is a SEPARATE manifest with a separate contract: no
    # minisign signature, ABI keys instead of os-arch triples, and a digest the
    # client recomputes after the download. Its self-test reads the Rust struct
    # that parses it, so the two cannot drift apart silently -- which is what
    # happened to this file: it was specified in a plan and produced by nothing.
    step "android updater manifest generator" "node scripts/android/generate-android-manifest.mjs --self-test" node scripts/android/generate-android-manifest.mjs --self-test
else
    echo -e "${YELLOW}⚠ release toolchain checks skipped (node not found)${NC}"
fi

# ── Unified image healthcheck script test ────────────────────────────
# The Docker HEALTHCHECK in the unified image fails the container when the
# SMTP sender-identity probe stays broken for N consecutive runs; this
# exercises that counter logic against a fake-wget harness (see
# apps/unified/test-healthcheck.sh).
step "healthcheck script test" "sh apps/unified/test-healthcheck.sh" sh apps/unified/test-healthcheck.sh

# ── CI docs drift (AUDIT-27 CI-08) — docs/operations/ci-pipeline.md must stay in
# sync with the workflows and the local runner gate vocabulary. The gate
# names + status derive from scripts/gates.json (the single source of
# truth shared with ci.yml, nightly.yml, and check:all). Mirrors the
# `ci-docs-drift` CI job; a named-but-missing job, a drifted
# check.sh/check:all gate, or a status that contradicts a workflow
# fails the gate.
# The router decides whether every other job runs, so it gets a regression test:
# scripts/tests/test-ci-routing.sh extracts the Route shell body from dev-ci.yml and
# runs it against 15 synthetic diffs. c5ec6381 shipped the router with no
# committed test while the release notes claimed one existed.
# Gate: scripts/gates.json -> "ci-routing-test".
step "ci routing test" "bash scripts/tests/test-ci-routing.sh" bash scripts/tests/test-ci-routing.sh

step "ci docs drift" "$PYTHON scripts/verify/verify-ci-docs-drift.py" "$PYTHON" scripts/verify/verify-ci-docs-drift.py
# This is the gate that polices every other gate's CI claim, and until 0.0.37 it
# was the only one of the family with no self-test -- six siblings carry one and
# this did not. It now mutates four of its own classifiers and requires each to be
# noticed, plus a control that must still pass, so "the drift gate is green" cannot
# mean "the drift gate stopped looking".
step "ci docs drift self-test" "$PYTHON scripts/verify/verify-ci-docs-drift.py --self-test" "$PYTHON" scripts/verify/verify-ci-docs-drift.py --self-test
# C62 FLIP: this gate was registered advisory with continue-on-error and NO
# check.sh runner, for a stated reason -- its findings sat in
# docs/plans/_active/manager-codebase-review-checklist.md while a peer session was actively
# writing that file, so racing it would have broken every local pre-push.
# The note named the flip condition explicitly ("when check-dead-refs reports
# 0, drop continue-on-error and advisory_at, set status required, and add
# runners.check.sh") and it is now met: the register was repointed
# (c6ebcc165) and the four remaining quoted/illustrative paths were given the
# NEGATIVE_MARKERS wording the checker documents for deliberate absence.
# Measured before flipping: 9 unresolved -> 0.
# Gate: scripts/gates.json -> "dead-refs".
step "docs dead refs" "$PYTHON .agents/skills/docs-auditor/scripts/check-dead-refs.py" "$PYTHON" .agents/skills/docs-auditor/scripts/check-dead-refs.py
# Open plan rows cite repo paths as receipts; a renamed/deleted path expires
# the row's premise. Default corpus docs/plans/_active/*.md; historical or
# to-be-created citations carry a counted plan-citation: ok pragma.
# Gate: scripts/gates.json -> "plan-citations".
step "plan citations" "$PYTHON scripts/verify/verify-plan-citations.py" "$PYTHON" scripts/verify/verify-plan-citations.py
step "plan citations self-test" "$PYTHON scripts/verify/verify-plan-citations.py --self-test" "$PYTHON" scripts/verify/verify-plan-citations.py --self-test
# Root README test-count floors vs the tree, plus version/pricing parity
# between README.md and README-bahasa.md.
# Gate: scripts/gates.json -> "readme-parity".
step "readme parity" "$PYTHON scripts/verify/verify-readme-parity.py" "$PYTHON" scripts/verify/verify-readme-parity.py
step "readme parity self-test" "$PYTHON scripts/verify/verify-readme-parity.py --self-test" "$PYTHON" scripts/verify/verify-readme-parity.py --self-test
# The same class of claim, in RUST. check-dead-refs.py scans markdown and nothing else,
# so a doc comment naming a file path was unchecked: measured 2026-10-23, 72 such
# references in this tree pointed at nothing. 43 test modules claimed they were relocated
# from `apps/desktop-tauri/...`, a path that never existed -- the files left
# apps/desktop-client/ and the directory was renamed LATER. The rest named documents that
# had moved in earlier restructures.
step "rust doc paths" "$PYTHON scripts/checks/check-rust-doc-paths.py" "$PYTHON" scripts/checks/check-rust-doc-paths.py
step "rust doc paths self-test" "$PYTHON scripts/checks/check-rust-doc-paths.py --self-test" "$PYTHON" scripts/checks/check-rust-doc-paths.py --self-test
step "page headings" "$PYTHON scripts/checks/check-page-headings.py" "$PYTHON" scripts/checks/check-page-headings.py
step "page headings self-test" "$PYTHON scripts/checks/check-page-headings.py --self-test" "$PYTHON" scripts/checks/check-page-headings.py --self-test
step "fixture ftl keys" "$PYTHON scripts/checks/check-fixture-ftl-keys.py" "$PYTHON" scripts/checks/check-fixture-ftl-keys.py
step "fixture ftl keys self-test" "$PYTHON scripts/checks/check-fixture-ftl-keys.py --self-test" "$PYTHON" scripts/checks/check-fixture-ftl-keys.py --self-test
step "status fallbacks" "$PYTHON scripts/verify/verify-status-fallbacks.py" "$PYTHON" scripts/verify/verify-status-fallbacks.py
step "status fallbacks self-test" "$PYTHON scripts/verify/verify-status-fallbacks.py --self-test" "$PYTHON" scripts/verify/verify-status-fallbacks.py --self-test

# The API reference page is the IPC contract read first by every agent and integrator, and
# nothing enforced it: it had drifted 169 ways from the registries (101 names that exist
# nowhere, 55 registered commands with no row, 10 wrong availability markers, 3 defined but
# in no handler). Page repaired and gate added together 2026-09-29, so this leg has a green
# baseline -- a gate introduced against a red page gets muted, which is how this checker sat
# unwired from 08-09-26 to 09-29. The checker exits 2, not 0, on an unparseable input, so a
# broken checker cannot read as a clean page. Gate: scripts/gates.json -> "api-surface".
step "api surface" "$PYTHON .agents/skills/docs-auditor/scripts/check-api-surface.py" "$PYTHON" .agents/skills/docs-auditor/scripts/check-api-surface.py
step "api drift table" "$PYTHON scripts/checks/check-api-drift-table.py" "$PYTHON" scripts/checks/check-api-drift-table.py
step "api drift table self-test" "$PYTHON scripts/checks/check-api-drift-table.py --self-test" "$PYTHON" scripts/checks/check-api-drift-table.py --self-test
# docs/records/README.md calls itself the single entry point, and its freshness
# gate was "unbuilt by decision" (docs/README.md) — a decision the 2026-09-23
# documentation audit reversed once the generator defect behind seven dead
# snapshots/ rows was fixed and the 148-vs-158-line drift repaired: a gate
# deferred to avoid crying wolf had let the wolf in.
# Gate: scripts/gates.json -> "records-index".
step "records index freshness" "node scripts/dev/generate-records-index.mjs --check" node scripts/dev/generate-records-index.mjs --check
# Same shape, same reason, for the generated docs index: docs/index.json is
# written by scripts/dev/generate-docs-index.mjs, gated in ci-docs-drift and in
# .githooks/pre-commit, and had no row in scripts/gates.json -- so no gate-roster
# checker could see it. The pre-commit step grades the COMMIT (staged docs tree,
# not the working one) because this shared checkout almost always carries another
# lane's uncommitted doc; this step grades the working tree, so run it on a clean
# one or expect a sibling lane's edit to be the red.
# Gate: scripts/gates.json -> "docs-index".
step "docs index freshness" "node scripts/dev/generate-docs-index.mjs --check" node scripts/dev/generate-docs-index.mjs --check
# Same shape again, for the gate matrix mirror: the Pre-Merge Validation Gates
# table in docs/operations/ci-pipeline.md is generated from scripts/gates.json
# by scripts/dev/generate-ci-gate-matrix.py, and --check fails when the two
# disagree. The self-test plants drift on both sides (doc cell, manifest row)
# and requires the guard to go red, because a --check that only ever agrees
# with its own generator proves nothing. Grades the working tree, so a sibling
# lane's uncommitted gates.json edit is the red -- regenerate after it lands.
# Gate: scripts/gates.json -> "ci-gate-matrix".
step "ci gate matrix freshness" "$PYTHON scripts/dev/generate-ci-gate-matrix.py --check" "$PYTHON" scripts/dev/generate-ci-gate-matrix.py --check
step "ci gate matrix self-test" "$PYTHON scripts/dev/generate-ci-gate-matrix.py --self-test" "$PYTHON" scripts/dev/generate-ci-gate-matrix.py --self-test
# The generator above RUNS, so it cannot say anything about whether its cell
# sanitizer still bites: --check is happy with whatever the generator writes. That
# guard is scripts/tests/test-records-index-escaping.sh, and it ran in no runner at all --
# not check.sh, not any workflow -- so an escaping regression would have shipped a
# generator that still regenerated its own output faithfully. It drives the LIVE
# generator through KASIRMU_RECORDS_ROOT and then a frozen deliberately-unfixed one
# that MUST fail the same exploit assertion, so a green run proves the guard bites
# rather than merely that the fixture is well formed. Measured 2.3s.
# Gate: scripts/gates.json -> "records-index-escaping".
step "records index escaping" "bash scripts/tests/test-records-index-escaping.sh" bash scripts/tests/test-records-index-escaping.sh
# The hand table in docs/decisions/README.md has reconciled its status column
# against ADR frontmatter by hand three times (2026-08-09 x26 empty cells,
# 2026-09-23 x3 trailing ones), and that file's Conventions order the column
# re-derived "with a script, never by hand". This is the script: each row's
# status WORD against its linked ADR's frontmatter, frontmatter over header
# line, matched by file path so the documented duplicate #43 checks both
# files, cross-reference table excluded (prose cells). Audit open item 2,
# green from day one (54/54). Gate: scripts/gates.json -> "adr-status".
step "adr status drift" "$PYTHON .agents/skills/docs-auditor/scripts/check-adr-status.py" "$PYTHON" .agents/skills/docs-auditor/scripts/check-adr-status.py
# website/src/content docs link each other with Astro ROUTES (../cloud-sync/,
# ../../pricing/, /en/docs/...), not filesystem paths: a file scanner flagged ~90
# of them in the 2026-09-23 audit while every one resolved, and could not see a
# ghost slug either way (audit open item 4). This builds the route table the site
# actually serves -- astro.config i18n locales x src/pages ([locale] expanded,
# directory-format URLs) x content routes enumerated the way [...slug].astro emits
# them x public/ files and _redirects sources -- and resolves each markdown link
# against it. Green from day one (38 content docs). Gate: scripts/gates.json -> "site-links".
step "site links" "$PYTHON .agents/skills/docs-auditor/scripts/check-site-links.py" "$PYTHON" .agents/skills/docs-auditor/scripts/check-site-links.py
# Two docs-auditor checkers that existed but nothing invoked — the same failure
# mode the script-tests leg above records, where a suite sits red for an unknown
# period precisely because no runner reaches it. Both were green before being
# wired (measured 2026-10-02), so this locks in current state and makes future
# drift fail a gate instead of waiting to be noticed. check-orphans.py has been
# run manually every round of the docs restructure; that is not enforcement.
# The other two were repaired and wired the same day, in the order this note
# set out: fix the detector first, then wire it. check-nav-paths.py learned that
# a blockquote opening with a date is a change stamp rather than a nav
# instruction; check-ci-claims.py learned that docs/records/superseded/ and
# docs/records/audits/ are dated records, mirroring verify-doc-uniqueness.py's
# ARCHIVE_PREFIXES. Both reported only false positives before that, so wiring
# them without the repair would have turned the gate red for documented reasons.
step "docs orphans" "$PYTHON .agents/skills/docs-auditor/scripts/check-orphans.py" "$PYTHON" .agents/skills/docs-auditor/scripts/check-orphans.py
step "audit stamps" "$PYTHON .agents/skills/docs-auditor/scripts/check-audit-stamps.py" "$PYTHON" .agents/skills/docs-auditor/scripts/check-audit-stamps.py
step "nav paths" "$PYTHON .agents/skills/docs-auditor/scripts/check-nav-paths.py" "$PYTHON" .agents/skills/docs-auditor/scripts/check-nav-paths.py
step "ci claims" "$PYTHON .agents/skills/docs-auditor/scripts/check-ci-claims.py" "$PYTHON" .agents/skills/docs-auditor/scripts/check-ci-claims.py
# Every other docs checker resolves a PATH. None grades a LINE NUMBER, so a
# citation could point at the right file and the wrong hundred lines forever
# while all of them stayed green -- measured 2026-10-19: 23 of 150 sampled live
# citations were on the wrong line, the worst 333 lines out. check-cite-lines.py
# closes that: it anchors on a backticked symbol and asks whether that symbol is
# near the cited line. Green from day one after that pass repaired 40+ citations
# in runbook.md, admin-guide.md and the architecture docs. It reports what it
# CANNOT grade (citations naming no symbol) rather than counting them as passes.
# Gate: scripts/gates.json -> "cite-lines".
step "cite lines" "$PYTHON .agents/skills/docs-auditor/scripts/check-cite-lines.py" "$PYTHON" .agents/skills/docs-auditor/scripts/check-cite-lines.py
# website/src/content/docs/{en,id} are the same pages in two locales, and a page
# added to one without the other is a hole in the site a reader falls into. The
# authoring guide (website/src/content/docs/en/docs-authoring.md, Locale parity) told
# contributors to run this checker and NOTHING invoked it -- not the hook, not CI, not
# this script. That is the "documented check nobody executes" class this file already
# records twice; wired here with a negative control run before the wiring (a probe page
# added to en/ and no id/ twin made it exit 1, then passed again once removed, so the
# green below is earned rather than vacuous). It runs from the repo root because it
# resolves paths from __file__. Gate: scripts/gates.json -> "doc-parity".
step "doc parity" "$PYTHON website/scripts/check-doc-parity.py" "$PYTHON" website/scripts/check-doc-parity.py
# The gate's whole answer is a SET DIFFERENCE, and empty sets subtract to empty: a docs
# root that was renamed printed "OK: 0 page pairs in parity" and exited 0. Measured
# 2026-10-23 by pointing DOCS at a non-existent directory. The floor refuses a census too
# small to describe the site; these are its cases.
step "doc parity self-test" "$PYTHON website/scripts/check-doc-parity.py --self-test" "$PYTHON" website/scripts/check-doc-parity.py --self-test
# `status: "required"` in gates.json is a claim that a change must pass this gate.
# That is only true if something can reach it. Measured 2026-10-19 and this is what
# the sweep found: six checkers were required with only a check.sh step (i.e.
# required of a developer who remembers to run check.sh), rust-clippy named a step
# that does not exist, and its own note had said for twelve days that a live CI job
# existed while the gate carried no ci block. This checker asks the one question no
# other consistency checker asks -- can this gate be RUN? -- and was proven against
# five planted defect shapes before wiring (bad step name, no runner, ci block
# naming a ghost job, ci block naming a ghost workflow, runner with no script).
# Gates.json: gate-runners.
step "gate runners" "$PYTHON .agents/skills/docs-auditor/scripts/check-gate-runners.py" "$PYTHON" .agents/skills/docs-auditor/scripts/check-gate-runners.py
# scripts/__tests__/*.test.mjs is a whole suite that ui/package.json exposes as
# `npm run test:scripts` and that NOTHING invoked -- not the hook, not CI, not check.sh.
# It had been red for an unknown period for exactly that reason: verify-ci-docs-drift.test.mjs
# built a fixture writing docs/ci-pipeline.md after the doc moved to docs/operations/, and
# asserted on a `## Job Matrix (ci.yml)` heading whose suffix had been dropped, so its
# mutation became a no-op. pipefail.test.mjs read the retired ci.yml and nightly.yml (ENOENT)
# and used bare `bash`, which on Windows is WSL and hangs instead of failing.
# Both are fixed, so the whole glob is wired -- not one file at a time. A suite that has to be
# cherry-picked into a gate is a suite whose failures are being negotiated file by file, and
# the only reason either of these stayed red was that nothing ran them.
step "script tests" "node --test scripts/__tests__/*.test.mjs" node --test scripts/__tests__/*.test.mjs
# The drift gate checks that a runner label matches SOME step, using any-of -- so a
# gate declaring three labels was satisfied by one, and deleting the other two left
# gates.json asserting guards that no longer existed while the checker printed
# "0 drift item(s)". The rule is now per-needle; this proves it stays that way, and
# proves the fixture is live (ROOT comes from __file__, so a fixture that forgot to
# copy the checker itself would silently test the real repo and agree with itself).
# Gate: scripts/gates.json -> "runner-labels".
step "runner labels" "$PYTHON scripts/tests/test-runner-labels.py" "$PYTHON" scripts/tests/test-runner-labels.py

# Gate: scripts/gates.json -> "bundle-parity".
step "bundle parity" "$PYTHON scripts/verify/verify-bundle-parity.py --scan-dirs features,components,app,theme,registries,contexts,hooks" "$PYTHON" scripts/verify/verify-bundle-parity.py --include-getstring --include-nav-keys --include-key-fields --include-dynamic-literals --include-id-maps --check-domain-pairs --scan-dirs features,components,app,theme,registries,contexts,hooks
# The extractor's own cases, beside the gate they prove — the same shape as the
# "ci docs drift self-test" step above. Added 2026-09-29 with the --self-test flag:
# before it, this checker had no test of any kind, and its whole job is regex
# extraction, so a pattern that stopped matching would report "0 missing key(s)"
# and pass on a tree it was no longer reading.
step "bundle parity self-test" "$PYTHON scripts/verify/verify-bundle-parity.py --self-test" "$PYTHON" scripts/verify/verify-bundle-parity.py --self-test

# Gate: scripts/gates.json -> "ftl-attrs". The class the parity checker declares
# OUT OF SCOPE: attrs={{...}} requests an ATTRIBUTE, and a message defining no
# .placeholder makes @fluent/react fall back to the between-tag children -- a
# hardcoded English literal. Three messages shipped that way (d9cc0098f).
step "ftl attribute requests" "$PYTHON scripts/checks/check-ftl-attrs.py" "$PYTHON" scripts/checks/check-ftl-attrs.py
# The extractor's own cases, beside the gate they prove. This checker is all regex
# extraction, so a pattern that stopped matching would report a clean tree.
step "ftl attribute requests self-test" "$PYTHON scripts/checks/check-ftl-attrs.py --self-test" "$PYTHON" scripts/checks/check-ftl-attrs.py --self-test

# ── Migration correctness (steps 6 and 7 of the pre-commit hook) ───────────
# Both lived in ci.yml, retired to .bak by 23c96330, and were never restored in
# dev-ci.yml -- and, as this file proves, they were never in check.sh either. So
# the ONLY guard was the opt-in pre-commit hook, and core.hooksPath is set by
# scripts/dev/setup-dev.ps1 without being versioned: a fresh clone that skips setup
# could hand-edit 20260813_init.pg.sql (a generated file) or add a float column for
# an exact-decimal amount, and merge it clean. AGENTS.md documented the CI half of
# that hole in three places and nobody closed it. Both are pure text comparison --
# no Docker, no psycopg, no sqlite handle -- and cost ~1.1s together, so there was
# never a build-time reason to leave them out.
# Gate: scripts/gates.json -> "pg-schema-drift", "migration-column-types".
step "pg schema drift" "$PYTHON scripts/db/generate-pg-migration.py --check" "$PYTHON" scripts/db/generate-pg-migration.py --check
step "pg schema drift self-test" "$PYTHON scripts/db/generate-pg-migration.py --self-test" "$PYTHON" scripts/db/generate-pg-migration.py --self-test
step "migration column types" "$PYTHON scripts/verify/verify-migration-column-types.py" "$PYTHON" scripts/verify/verify-migration-column-types.py
step "migration column types self-test" "$PYTHON scripts/verify/verify-migration-column-types.py --self-test" "$PYTHON" scripts/verify/verify-migration-column-types.py --self-test

# ── Document uniqueness (R36-14) ────────────────────────────────────────────
# f3d9cca6 moved the repo-root subscription-tiers.md into docs/records/ without
# noticing docs/guides/ already had a copy from 28147fe4 -- leaving two tracked
# files, both stamped "single source of truth" for pricing, whose entitlement
# tables disagree. Nothing detected it, because no gate compared documents to
# each other. This one does, and it is scoped to docs/ with conventional names
# (README/SKILL/AGENTS) excluded, so it does not cry wolf on normal structure.
# Carries a pair-specific baseline for the one known finding, so a NEW duplicate
# still fails. --self-test proves the detector fires and stays quiet correctly.
# Gate: scripts/gates.json -> "doc-uniqueness".
step "doc uniqueness" "$PYTHON scripts/verify/verify-doc-uniqueness.py" "$PYTHON" scripts/verify/verify-doc-uniqueness.py
step "doc uniqueness self-test" "$PYTHON scripts/verify/verify-doc-uniqueness.py --self-test" "$PYTHON" scripts/verify/verify-doc-uniqueness.py --self-test

# ── Pre-commit EOL net (R36-15) ────────────────────────────────────────────
# The hook's line-ending step filtered on `git check-attr text` alone, which is
# wrong twice over: it ignored `*.bat text eol=crlf` and stripped CRLF from the
# working tree (phantom-dirty `git status`), and `text=auto` reports "auto" for
# binaries, so a staged PNG had its signature's 0D 0A deleted and the mangled
# blob re-staged. Both are silent data corruption behind a green hook. The test
# extracts the live guard from .githooks/pre-commit rather than copying it, so it
# cannot drift from the thing it polices.
# Gate: scripts/gates.json -> "eol-guard".
step "eol guard" "bash scripts/tests/test-eol-guard.sh" bash scripts/tests/test-eol-guard.sh

# The UI typecheck gate in .githooks/pre-commit only fires when a commit stages
# ui/src TypeScript, so on a Rust-only or docs-only release branch it can go many commits
# without ever being exercised -- and a gate that never runs is indistinguishable from one
# that was deleted. This proves it still fires: it extracts the live step from the hook and
# drives it against a throwaway git repo with a stubbed npm.
# Gate: scripts/gates.json -> "typecheck-gate".
step "typecheck gate" "bash scripts/tests/test-typecheck-gate.sh" bash scripts/tests/test-typecheck-gate.sh

# .githooks/post-commit carries a SECOND typecheck tripwire, and this one was never wired to
# any runner. It defends the failure modes the pre-commit gate cannot see: a pathspec that
# matches nothing, a block placed BELOW one of the hook's four early `exit 0` paths, and a
# verdict written even though npm never ran. The test extracts the live block between the
# '# tripwire-start' and '# tripwire-end' markers rather than reimplementing the trigger, so a
# test carrying its own copy would pass forever while the real tripwire silently never runs.
# Gate: scripts/gates.json -> "typecheck-tripwire".
step "typecheck tripwire" "bash scripts/tests/test-typecheck-tripwire.sh" bash scripts/tests/test-typecheck-tripwire.sh


# scripts/dev/wtree-guard.sh is the drift guard named in every round's verification line --
# it compares the working-tree blob against a stamp taken before the tests ran -- and its
# self-test is what makes that verdict worth reading. Two defects it now pins, both of
# which produced a confident wrong answer: cmd_check answered "wtree-guard: nothing
# claimed" with exit 0 while the sibling cmd_verify treats the identical condition as exit
# 1, so skipping `own` yielded a green verdict from a comparison of ZERO files (six
# journal entries recorded that line green with `own` never run); and cmd_own's merge
# branch re-snapshotted every file it was NOT given, so `own b.txt` laundered the drift it
# had just caught on a.txt and turned DRIFT/exit 1 into `OK a.txt`/`clean`/exit 0. The test
# drives the LIVE script against a REAL throwaway git repo rather than re-implementing its
# logic, because that logic is git-dir state; verdicts are read from exit codes only, and
# the two mutations (the check branch and the merge branch) each fail named assertions and
# nothing else. Measured ~1s, writing only inside a mktemp dir.
# Gate: scripts/gates.json -> "wtree-guard".
step "wtree guard" "bash scripts/tests/test-wtree-guard.sh" bash scripts/tests/test-wtree-guard.sh

# ── AGENTS.md mirror truthfulness ──────────────────────────────────────────
# Root AGENTS.md is the only copy of the agent rules today: .agents/management/AGENTS.md
# was deleted 2026-09-24 (5ec0ca164) and .prime/AGENTS.md went with the .prime/ tree on
# 08-09-26, so the verifier's MIRRORS list holds one path and bump-version.mjs no longer
# syncs a second one. Twice in 0.0.36 a mirror stated something the repo contradicted:
# `.agents/AGENTS.md` said Go had no CI backstop after dev-ci.yml#static-gates
# started running it, and root AGENTS.md said dev-ci runs on push when it has no
# push trigger. A mirror that governs work under `.agents/` and tells agents their
# changes are unguarded is not a cosmetic problem. Ground truth is read from the
# hook, the workflows and Cargo.toml, never asserted -- so adding a gate or
# bumping the version updates the expectation without editing this script.
# --self-test mutates each mirror and requires a named finding, and reports a
# mutation that changes nothing as WRONG rather than passing because its fixture
# no longer applies.
# Gate: scripts/gates.json -> "agents-mirrors".
step "agents mirrors" "$PYTHON scripts/verify/verify-agents-mirrors.py" "$PYTHON" scripts/verify/verify-agents-mirrors.py
step "agents mirrors self-test" "$PYTHON scripts/verify/verify-agents-mirrors.py --self-test" "$PYTHON" scripts/verify/verify-agents-mirrors.py --self-test

# ── Conventional-commit subjects ───────────────────────────────────────────
# .githooks/commit-msg enforces the subject format locally, but core.hooksPath is
# set by setup-dev.ps1 and is not versioned, so a clone that skips setup has no
# subject gate. The hook's own header names four commits on this range whose
# entire message is a pasted `git status --porcelain` block -- those are why the
# hook exists, and they are exactly what this finds. The rule (type list, regex,
# and the Merge/Revert/fixup/squash/amend exemptions) is EXTRACTED from the hook
# at run time, so local and CI cannot disagree about what is legal.
# Commits older than the hook's introduction are skipped, derived from
# `git log --diff-filter=A` on the hook rather than a hardcoded sha.
# Gate: scripts/gates.json -> "commit-subjects".
# `origin/main`, NOT `main`. This remote has no local `main` branch -- the working branch
# is named for the release (0.0.41) and `main` exists only as a remote-tracking ref, so
# `main..HEAD` was an unknown revision and the step could never pass on any machine.
# Measured 2026-10-23: the bare form refused with "cannot read the commit corpus" (which
# is the checker behaving correctly -- an unknown corpus is not an empty one), while
# origin/main..HEAD graded 1307 commits with 0 non-conforming subjects.
step "commit subjects" "$PYTHON scripts/verify/verify-commit-subjects.py --range origin/main..HEAD" "$PYTHON" scripts/verify/verify-commit-subjects.py --range origin/main..HEAD
step "commit subjects self-test" "$PYTHON scripts/verify/verify-commit-subjects.py --self-test" "$PYTHON" scripts/verify/verify-commit-subjects.py --self-test

# ── Release workflow validation (R36-11) ──────────────────────────────────
# release.yml was renamed to .bak by 23c96330 with an empty commit message and
# nothing replaced it, so tagging produced no installers for a release cycle.
# A workflow that never runs cannot report its own breakage, so this checks
# statically what needs no tag, no key material and no macOS/Windows runner:
# action pins, referenced paths, docker residue, an inventory gate demanding an
# artifact no matrix entry builds, and that a missing UPDATER_PRIVATE_KEY still
# hard-fails rather than publishing an unsigned manifest every client rejects.
# --self-test mutates every one of those guarantees and requires each to be
# caught, so a regression cannot silently turn the gate into a no-op.
# Gate: scripts/gates.json -> "release-workflow".
step "release workflow validation" "$PYTHON scripts/verify/verify-release-workflow.py" "$PYTHON" scripts/verify/verify-release-workflow.py
step "release workflow self-test" "$PYTHON scripts/verify/verify-release-workflow.py --self-test" "$PYTHON" scripts/verify/verify-release-workflow.py --self-test
# The three copies of the ISO-4217 minor-unit exponent (rust map, UI map, SQL
# seeds) are documented as "must stay in sync" in foundation/src/money.rs with
# nothing grading them against each other: verify-no-hardcoded-money-format.py
# polices formatting call sites, not the exponent value.
step "money exponent parity" "$PYTHON scripts/verify/verify-money-exponent-parity.py" "$PYTHON" scripts/verify/verify-money-exponent-parity.py
step "money exponent parity self-test" "$PYTHON scripts/verify/verify-money-exponent-parity.py --self-test" "$PYTHON" scripts/verify/verify-money-exponent-parity.py --self-test
# The Rust and Kotlin QRIS notification parsers carry the same literal
# lists (package allowlist, payment/reject keywords, non-payment labels);
# measured 2026-12-28 the Rust reject list held 16 phrases against the
# Kotlin 81, so non-incoming texts parsed as payments on one side only.
step "qris parser parity" "$PYTHON scripts/verify/verify-qris-parser-parity.py" "$PYTHON" scripts/verify/verify-qris-parser-parity.py
step "qris parser parity self-test" "$PYTHON scripts/verify/verify-qris-parser-parity.py --self-test" "$PYTHON" scripts/verify/verify-qris-parser-parity.py --self-test

# ── Docker build smoke test (optional: --docker-dry-run) ──────────────────
if [ "${1:-}" = "--docker-dry-run" ]; then
    if command -v docker &>/dev/null; then
        step "docker build" "docker build -f ops/docker/Dockerfile.server -t kasir-cloud:local ." docker build -f ops/docker/Dockerfile.server -t kasir-cloud:local .

        SIZE=$(docker run --rm --entrypoint stat kasir-cloud:local --format=%s /app/kasirmu-cloud 2>/dev/null || echo "0")
        if [ "$SIZE" -gt "0" ]; then
            MAX=$((50 * 1024 * 1024))
            if [ "$SIZE" -gt "$MAX" ]; then
                echo -e "${RED}Binary size $SIZE exceeds 50 MB limit${NC}"
                exit 1
            fi
            echo -e "${GREEN}Binary size: $((SIZE / 1024 / 1024)) MB (OK)${NC}"
        else
            echo -e "${YELLOW}⚠ Could not verify binary size (container may have exited)${NC}"
        fi
    else
        echo -e "${YELLOW}⚠ Docker build skipped (docker not found)${NC}"
    fi
fi

# ── Done ──────────────────────────────────────────────────────────────────
total_end=$(date +%s)
echo -e "${GREEN}all checks passed ($((total_end - total_start))s)${NC}"

# ── Commit suggestion ─────────────────────────────────────────────────────
cat <<'COMMIT_GUIDE'

Now make a local commit:

  1. git add <files>     # stage only intended files
  2. git commit          # write a message following the guidelines below

Commit message guidelines:
  • Keep the summary line under 50 characters, imperative mood, no period
  • Leave a blank line after the summary
  • Use bullet points (- or *) for the body — focus on WHAT and WHY, not how
  • Reference related docs/decisions or issue numbers where relevant
  • Keep each bullet under 72 characters

Example:

    feat(sales): add deduction location override via PIN

    - Clicking the badge opens FastPINOverlay for PIN verification
    - Store method overrides deduction location with IMMEDIATE transaction
    - Badge shows "(Override)" indicator after successful override

    References ADR-19

COMMIT_GUIDE
