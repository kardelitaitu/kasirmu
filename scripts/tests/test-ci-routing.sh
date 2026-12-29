#!/usr/bin/env bash
# Regression test for dev-ci.yml's path router.
#
# Why this exists: commit c5ec6381 ("ci: route dev-ci jobs by changed paths")
# shipped ONLY the workflow YAML. The 0.0.36 release notes claim the routing
# logic "is tested by extracting the real shell body from the YAML and running it
# against 11 synthetic diffs" -- but no such test was committed, so the claim
# described something that existed nowhere reproducible. This file makes it true.
#
# Design: the shell body is EXTRACTED from the workflow rather than copied, so
# the test cannot drift from what CI actually runs. A copied fixture would keep
# passing after someone edited the YAML -- the exact failure mode this prevents.
#
# Pure bash, deliberately. A Python driver shelling out with piped stdio hangs in
# this repo's Windows sandbox (see AGENTS.md notes on named pipes).
#
# Usage: bash scripts/tests/test-ci-routing.sh

set -uo pipefail

WF=".github/workflows/dev-ci.yml"
KEYS="rust ui i18n website docs release go ops"

[ -f "$WF" ] || { echo "FATAL: $WF not found (run from repo root)"; exit 1; }

# ── Extract the Route step's shell body ─────────────────────────────
# From the line after `run: |` under `id: route`, take the indented block,
# stopping at the first line that is not blank and not indented at least 10
# spaces (i.e. the next YAML key).
BODY="$(awk '
  /^        id: route[[:space:]]*$/ { inroute=1; next }
  inroute && /^        run: \|[[:space:]]*$/ { capture=1; next }
  capture {
    if ($0 ~ /^          /) { sub(/^          /, ""); print; next }
    if ($0 ~ /^[[:space:]]*$/) { print; next }
    exit
  }
' "$WF")"

if [ -z "${BODY//[[:space:]]/}" ]; then
  echo "FATAL: could not extract the Route step body from $WF"
  echo "       (the test breaks loudly rather than silently testing nothing)"
  exit 1
fi

# ── Run one synthetic diff through the real body ────────────────────
# The body calls `git diff --name-only` and appends key=value to $GITHUB_OUTPUT.
# A shell function named `git` shadows the binary, so no repository is needed.
# The body's all() helper calls `exit 0`, hence a subshell per case.
run_case() {
  listing="$1"
  event="${2:-pull_request}"
  out="$(mktemp)"
  : > "$out"

  (
    GITHUB_OUTPUT="$out"
    BASE=base-sha
    HEAD_SHA=head-sha
    EVENT="$event"
    export GITHUB_OUTPUT BASE HEAD_SHA EVENT

    git() { printf '%s\n' "$listing"; }

    # shellcheck disable=SC2154  # BODY is expanded intentionally
    eval "$BODY"
  ) >/dev/null 2>&1

  cat "$out"
  rm -f "$out"
}

get_val() { # get_val <outputs> <key>
  printf '%s\n' "$1" | grep "^$2=" | head -1 | cut -d= -f2-
}

pass=0; fail=0

# check <description> <expected-string "k=v ..."> <files> [event]
check() {
  desc="$1"; want="$2"; files="$3"; event="${4:-pull_request}"
  got="$(run_case "$files" "$event")"
  bad=""
  for k in $KEYS; do
    w="$(printf '%s' "$want" | tr ' ' '\n' | grep "^$k=" | cut -d= -f2-)"
    g="$(get_val "$got" "$k")"
    [ -z "$w" ] && continue
    if [ "$g" != "$w" ]; then bad="$bad $k:want=$w,got=${g:-<unset>}"; fi
  done
  if [ -n "$bad" ]; then
    fail=$((fail+1))
    printf '  FAIL  %-26s %s\n' "$desc" "$bad"
  else
    pass=$((pass+1))
    line=""
    for k in $KEYS; do line="$line $k=$(get_val "$got" "$k")"; done
    printf '  ok    %-26s %s\n' "$desc" "${line# }"
  fi
}

echo "dev-ci.yml path router: $(printf '%s' "$BODY" | wc -l | tr -d ' ') body lines extracted"
echo

# Each bucket must fire ALONE -- a router that over-triggers wastes exactly the
# runner minutes this mechanism exists to save.
check "rust crate"          "rust=true ui=false i18n=false website=false docs=false release=false" "crates/kasirmu-core/src/db.rs"
check "rust lockfile"       "rust=true ui=false i18n=false website=false docs=false release=false" "Cargo.lock"
check "ui tsx"              "rust=false ui=true i18n=true website=false docs=false release=false"  "ui/src/features/reports/DashboardScreen.tsx"
check "ui lockfile"         "rust=false ui=true i18n=false website=false docs=false release=false" "ui/package-lock.json"
check "ftl bundle"          "rust=false ui=true i18n=true website=false docs=false release=false"  "shared-ui/locales/en/reports.ftl"
check "website only"        "rust=false ui=false i18n=false website=true docs=false release=false" "website/src/pages/index.astro"
# prototypes/ is outside website/ but its HTML is copied into
# website/public/dev/ verbatim by website/scripts/sync-dev-files.mjs on prebuild
# (public/dev/ is gitignored - it is generated there), so it reaches the build and
# check:seo's heading rule. Pinned because before this
# rule the path matched NO bucket and a prototypes-only PR ran no job at all.
#
# NOTE: the generator's path is website/scripts/, NOT the repo-root scripts/.
# An earlier revision of this comment named it as a repo-root path and a later
# revision of this comment wrongly concluded "nothing regenerates it" - both
# from searching only scripts/. website/scripts/sync-dev-files.mjs has existed
# all along and is wired in website/scripts/prebuild.mjs phase 1.
# rule the path matched NO bucket and a prototypes-only PR ran no job at all.
check "prototype html"      "rust=false ui=false i18n=false website=true docs=false release=false" "prototypes/kds-prototype.html"
# Go is its own bucket because apps/license-server is a SEPARATE Go module, not a
# cargo workspace member -- the `rust` rule deliberately does not match it. Before
# this rule existed the path matched NO bucket at all and was covered only because
# the Go steps sat in the ungated static-gates job; once they moved to `go-gate`
# (2026-09-24) a license-server-only PR would have run no Go check whatsoever.
check "license-server go"   "rust=false ui=false i18n=false website=false docs=false release=false go=true" "apps/license-server/main.go"
check "license-server mod"  "rust=false ui=false i18n=false website=false docs=false release=false go=true" "apps/license-server/go.sum"
# The coverage-floor verifier and its floors file are part of the go gate:
# a PR touching only them must still run go-gate, or the gate could be
# weakened without ever being exercised (same reasoning as the i18n scripts).
check "go cov verifier"     "rust=false ui=false i18n=false website=false docs=true release=false go=true" "scripts/verify/verify-go-coverage-floors.py"
check "go cov floors"       "rust=false ui=false i18n=false website=false docs=true release=false go=true" "scripts/go-coverage-floors.json"
check "i18n script"         "rust=false ui=false i18n=true website=false docs=true release=false" "scripts/verify/verify-bundle-parity.py"
# Docs must route to the drift checker: a docs-only PR is precisely the change
# that can make CI docs lie, and before this output existed it ran nothing.
check "docs only"           "rust=false ui=false i18n=false website=false docs=true release=false" "docs/operations/ci-pipeline.md"
# docs/releases/ matches BOTH rules. Pinned deliberately: it is the one path that
# legitimately belongs to two buckets, and a router that made them mutually
# exclusive would silently stop checking release docs for drift.
check "release doc (both)"  "rust=false ui=false i18n=false website=false docs=true release=true"  "docs/records/releases/checklist.md"
# The legacy shape is pinned too: docs/releases/ moved to docs/records/releases/ on
# 2026-10-02, and the router must keep matching both so a revert cannot quietly
# stop exercising the release chain. This case failed until the pattern was
# widened to ^docs/(records/)?releases/ -- see docs/plans/_done/done-todo-docs-restructure.md 6c.
check "release doc (legacy)" "rust=false ui=false i18n=false website=false docs=true release=true"  "docs/releases/checklist.md"
check "gate manifest"       "rust=false ui=false i18n=false website=false docs=true release=false" "scripts/gates.json"
check "drift checker"       "rust=false ui=false i18n=false website=false docs=true release=false" "scripts/verify/verify-ci-docs-drift.py"
check "gate matrix gen"     "rust=false ui=false i18n=false website=false docs=true release=false" "scripts/dev/generate-ci-gate-matrix.py"
# Release toolchain. Each of these can break a shipped auto-update while every
# other CI job stays green, which is the whole reason this bucket exists.
check "updater compat"      "rust=false ui=false i18n=false website=false docs=true release=true" "scripts/checks/check-updater-compat.mjs"
check "release version gate" "rust=false ui=false i18n=false website=false docs=true release=true" "scripts/checks/check-release-version.mjs"
check "manifest generator"  "rust=false ui=false i18n=false website=false docs=true release=true" "scripts/release/generate-latest-json.mjs"
# The tauri.conf.json pubkey: rotate or typo it and every client rejects the
# signature. It also matches the `rust` rule via apps/desktop-tauri/, so both
# must be true -- a single-bucket assertion here would be wrong.
check "tauri updater pubkey" "rust=true ui=false i18n=false website=false docs=false release=true" "apps/desktop-tauri/tauri.conf.json"
check "release workflow"    "rust=false ui=false i18n=false website=false docs=true release=true"  ".github/workflows/release.yml"
# The workflow gating everything must never be able to route itself away.
check "this workflow"       "rust=true ui=true i18n=true website=true docs=true release=true go=true ops=true"     ".github/workflows/dev-ci.yml"
check "mixed rust+website"  "rust=true ui=false i18n=false website=true docs=false release=false go=false"  "$(printf 'crates/kasirmu-api/src/lib.rs\nwebsite/src/site.css')"
check "ops compose"         "rust=false ui=false i18n=false website=false docs=false release=false go=false ops=true" "ops/docker/docker-compose.yml"
check "ops installer"       "rust=false ui=false i18n=false website=false docs=false release=false go=false ops=true" "ops/install/install.sh"
check "unified shell"       "rust=false ui=false i18n=false website=false docs=false release=false go=false ops=true" "apps/unified/healthcheck.sh"
check "assets manifest"     "rust=false ui=false i18n=false website=false docs=false release=false go=false ops=true" "assets/tier-badges/manifest.json"
check "githooks"            "rust=false ui=false i18n=false website=false docs=true release=false go=false ops=false" ".githooks/pre-commit"
check "scripts general"     "rust=false ui=false i18n=false website=false docs=true release=false go=false ops=false" "scripts/dev/coverage.sh"
check "unrelated file"      "rust=false ui=false i18n=false website=false docs=false release=false go=false" "README.md"
# Non-PR events must always run the full matrix. `go` is asserted here rather
# than left to default, because `go-gate` is path-gated AND sits in
# northflank-deploy's `needs`: if `all()` stopped setting `go`, every deploy
# that does not touch Go would be skipped silently rather than failing loudly.
check "dispatch event"      "rust=true ui=true i18n=true website=true docs=true release=true go=true ops=true"     "README.md" "workflow_dispatch"

# ── The size the router used to be blind to ─────────────────────────
# Every case above is 1-2 paths, and that is precisely why this defect survived
# them. The router routed each bucket with
#
#     printf '%s\n' "$files" | grep -qE '<pattern>' && echo x=true || echo x=false
#
# `grep -q` exits at its FIRST match, which closes the pipe while printf is
# still writing. printf then takes SIGPIPE, and `set -o pipefail` -- which the
# Route body sets -- turns that into a failed pipeline, so the `||` branch ran
# and the bucket was reported ABSENT even though it had matched. It only bites
# once the diff exceeds the 64 KiB pipe buffer (~1,400 paths), so a fixture of
# one or two paths can never reach it. Measured on run 36682329958
# (2026-09-30): a 1,729-file diff reported rust=false docs=false go=false
# release=false while that same diff contained 548 `crates/`, 280 `docs/`, 73
# `platform/` and 16 `apps/license-server/` paths, and the job log carried five
# `printf: write error: Broken pipe` lines. The buckets whose first match sat
# late in the list (ui, i18n, website) happened to come out right, which is the
# race: WHICH buckets go wrong varies run to run, so a green bucket here is not
# evidence the router works. 3,000 paths / ~81,000 bytes is deliberately larger
# than that buffer. Generated with printf's format reuse -- no external `seq`.
big="$(printf 'crates/probe%05d/src/lib.rs\n' {1..1500}; printf 'docs/notes/probe%05d.md\n' {1..1500})"
check "large diff (rust+docs)" "rust=true ui=false i18n=false website=false docs=true release=false go=false" "$big"

echo
echo "$pass/$((pass+fail)) routing cases correct"
if [ "$fail" -ne 0 ]; then
  echo "FAIL: $fail routing case(s) wrong"
  exit 1
fi
echo "PASS: dev-ci.yml path router behaves as specified"
