#!/usr/bin/env bash
# Asserts the UI typecheck gate STILL EXISTS and still discriminates.
#
# 2026-12-10 repair (TG-1, register `audit-open-findings.md:1041`): the gate moved.
# It used to be a bash step inside .githooks/pre-commit (`STAGED_TS=...`), and this
# self-test pulled that step out of the hook VERBATIM and drove it against a
# throwaway repo with a stubbed npm. When the step relocated to pre-push
# (scripts/run-pre-push.py) plus dev-ci.yml, this file took an early branch --
# "UI typecheck relocated to pre-push ... TYPECHECK GATE: PASS" -- and exited 0
# having asserted NOTHING. A self-test whose subject moved reads as coverage while
# enforcing none, which is the GI-4 shape pointed at a detector. A relocation is a
# FAILURE here, not a pass, and the exit names the file that has to change.
#
# What the gate is now, and therefore what this test owns:
#   1. scope -- which pushes owe a typecheck: the route flag in .githooks/pre-push
#      (`want '^ui/|^shared-ui/locales/'` -> --ui). Extracted VERBATIM from the hook
#      and driven here. A re-implementation is forbidden: a copy of the trigger
#      logic passes forever while the real one silently never runs.
#   2. verdict -- scripts/run-pre-push.py's planner: routed vs skipped vs NAMED
#      skip, and a drop that can never read as a total. The planner carries its own
#      live copy of those assertions (--self-test), so this file RUNS IT rather
#      than restating them.
#   3. backstop -- dev-ci.yml still carries a ui typecheck step, so the gate is not
#      local-only (the GI-5 shape: a gate with no off-machine backstop).
#
# What this test deliberately no longer owns: `KASIRMU_SKIP_TYPECHECK` (no reader
# anywhere in the tree since the relocation -- asserting on it would be a second
# tautology) and the old "npm aborts the commit" cases (a pre-push gate aborts a
# push, not a commit, and the planner's --self-test already pins that a failed
# task fails the run).
set -u

HOOK=".githooks/pre-push"
ORCH="scripts/run-pre-push.py"
CI=".github/workflows/dev-ci.yml"
[ -f "$HOOK" ] || { echo "FATAL: $HOOK not found (run from repo root)"; exit 1; }
[ -f "$ORCH" ] || { echo "FATAL: $ORCH not found (run from repo root)"; exit 1; }

REPOROOT="$(pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

FAIL=0
expect() { # what, condition
  if [ "$2" = 1 ]; then echo "      FAIL $1"; FAIL=1; else echo "      ok   $1"; fi
}
fatal() { echo "FATAL: $1"; FAIL=1; }

# ── 1. The gate exists where this test thinks it does ───────────────────────
# Every anchor below is a relocation detector. If one moves, this test FAILS and
# names the new owner instead of passing over the gap.
echo "anchors (a move here is a FAILURE, not a pass):"

[ -f "$CI" ] || fatal "$CI missing -- the gate has no CI backstop at all"
grep -q '^def plan_area_tasks(' "$ORCH" \
  || fatal "the planner's decision function plan_area_tasks is gone from $ORCH"
# NOTE: '"ui typecheck"' occurs five times in the orchestrator -- twice as a
# task list, once in the self-test's own fixture copy of that list, and twice
# more as summary-fixture strings. The anchor must match the PRODUCTION
# builder, not the fixture, so it pins the npm-variable form that only the real
# builder uses. Matching the fixture would let production stop building the
# check while the anchor still passed -- the GI-4 shape again, one layer down.
grep -qE '"ui typecheck", \[npm, "run", "typecheck"\]' "$ORCH" \
  || fatal "the ui typecheck task is no longer built by $ORCH (production task list)"
grep -q '"run", "typecheck"' "$ORCH" \
  || fatal "the typecheck command itself changed -- check it still runs tsc"
grep -q -- '--self-test' "$ORCH" \
  || fatal "$ORCH lost its --self-test; the live planner assertions are gone"
grep -qE "\^ui/\|\^shared-ui/locales/" "$HOOK" \
  || fatal "the --ui route predicate moved in $HOOK -- re-point this test"
grep -q 'name: UI typecheck' "$CI" \
  || fatal "dev-ci.yml no longer names a UI typecheck step -- the gate is local-only (GI-5)"

# ── 2. The live planner's own self-test ────────────────────────────────────
# Not a copy: run-pre-push.py's --self-test is the live routing/skip/accounting
# assertion set. A green here means the verdict half of the gate is intact.
PY=python3.12
command -v "$PY" >/dev/null 2>&1 || PY=python3
echo ""
echo "live planner self-test ($PY $ORCH --self-test):"
if "$PY" "$ORCH" --self-test > "$TMP/planner.log" 2>&1; then
  echo "      ok   the planner's own assertions pass ($(grep -c 'ok  ' "$TMP/planner.log") checks)"
else
  cat "$TMP/planner.log"
  fatal "the planner self-test failed -- see above"
fi

# ── 3. Extract the LIVE route block from the hook, verbatim ─────────────────
# `want()` plus the FLAGS dispatch that turns a changed-file list into route
# flags. Extracted, never re-implemented: the block below is the hook's own text
# with one printf appended so its verdict is observable.
START=$(grep -n '^want() {' "$HOOK" | head -1 | cut -d: -f1 || true)
[ -n "$START" ] || fatal "could not find the route helper want() in $HOOK"
END=$(awk -v s="$START" 'NR<=s{next} /^fi[[:space:]]*$/{print NR; exit}' "$HOOK")
[ -n "${END:-}" ] || fatal "no closing ^fi after the want() helper at L$START"
sed -n "${START},${END}p" "$HOOK" > "$TMP/drive.sh"
printf 'printf "%%s\\n" "$FLAGS"\n' >> "$TMP/drive.sh"
grep -q -- '--ui' "$TMP/drive.sh" \
  || fatal "the extracted block does not contain --ui: extraction is wrong (hook L${START}-L${END})"
echo ""
echo "extracted $(wc -l < "$TMP/drive.sh" | tr -d ' ') lines of live route logic (hook L${START}-L${END})"

# ── 4. Drive it against a real fixture repo ─────────────────────────────────
FIX="$TMP/fix"
mkdir -p "$FIX" && cd "$FIX" || exit 1
git init -q .
git config user.email t@t; git config user.name t
git config core.autocrlf false
mkdir -p ui/src/features/kds ui/src/api shared-ui/locales \
         apps/desktop-tauri/src .github/workflows docs
printf 'export const a = 1;\n'   > ui/src/features/kds/A.tsx
printf 'export const b = 1;\n'   > ui/src/api/kds.ts
printf '.x { color: red }\n'     > ui/src/features/kds/KdsScreen.css
printf 'export const l = 1;\n'   > shared-ui/locales/en.ftl
printf 'fn main() {}\n'          > apps/desktop-tauri/src/lib.rs
printf 'name: dev-ci\n'          > .github/workflows/dev-ci.yml
printf '# d\n'                   > docs/x.md
printf 'x\n'                     > README.md
git add -A && git commit -q -m "chore: fixture base"

CHANGED="$FIX/.git/changed.txt"
route_flags() { # route_all, files...   -> writes the flag string to $LAST_FLAGS
  : > "$CHANGED"
  local f
  for f in "${@:2}"; do printf '%s\n' "$f" >> "$CHANGED"; done
  LAST_FLAGS=$(ROUTE_ALL="$1" CHANGED_FILE="$CHANGED" bash "$TMP/drive.sh" 2>&1)
}
has_ui() { printf '%s' "$LAST_FLAGS" | grep -q -- '--ui'; }

echo ""
echo "cases (a push's changed files -> does it owe a typecheck):"

route_flags 0 ui/src/features/kds/A.tsx
echo "  ui/src/features/kds/A.tsx                       -> '$LAST_FLAGS'"
expect "nested .tsx route -> --ui" $(has_ui && echo 0 || echo 1)

route_flags 0 ui/src/api/kds.ts
echo "  ui/src/api/kds.ts                               -> '$LAST_FLAGS'"
expect ".ts route -> --ui" $(has_ui && echo 0 || echo 1)

# The route is AREA-based, not extension-based: any path under ui/ owes a
# typecheck, so a stylesheet edit ships too. Pinned because the pre-commit step
# this replaced was extension-based and the difference is a real regression risk.
route_flags 0 ui/src/features/kds/KdsScreen.css
echo "  ui/src/features/kds/KdsScreen.css               -> '$LAST_FLAGS'"
expect "a .css under ui/ still routes --ui (area, not extension)" $(has_ui && echo 0 || echo 1)

route_flags 0 shared-ui/locales/en.ftl
echo "  shared-ui/locales/en.ftl                        -> '$LAST_FLAGS'"
expect "the shared Fluent corpus routes --ui" $(has_ui && echo 0 || echo 1)

# THE case the old test owned: a pathspec that matches nothing. A Rust/CI/docs
# push must not owe a typecheck, and must not report one either.
route_flags 0 apps/desktop-tauri/src/lib.rs .github/workflows/dev-ci.yml docs/x.md README.md
echo "  rust + ci + docs + readme                       -> '$LAST_FLAGS'"
expect "non-UI paths route --ui OFF" $(has_ui && echo 1 || echo 0)

route_flags 0
echo "  (empty index)                                   -> '$LAST_FLAGS'"
expect "an empty index routes --ui OFF" $(has_ui && echo 1 || echo 0)

route_flags 1 README.md
echo "  ROUTE_ALL=1                                     -> '$LAST_FLAGS'"
# The whole-tree route emits --all, not --ui; scripts/run-pre-push.py treats
# --all as "route every area" (run_ui = "--ui" in argv or "--all" in argv).
# Pinned as the literal string, so the hook renaming the flag is a FAILURE here.
expect "ROUTE_ALL=1 (new branch / whole-tree push) still owes a typecheck" \
       $(printf '%s' "$LAST_FLAGS" | grep -qE -- '--ui|--all' && echo 0 || echo 1)

cd "$REPOROOT" || exit 1
echo ""
[ "$FAIL" = 0 ] && { echo "TYPECHECK GATE: PASS"; exit 0; }
echo "TYPECHECK GATE: FAIL"; exit 1