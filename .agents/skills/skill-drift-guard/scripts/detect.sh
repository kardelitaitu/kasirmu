#!/usr/bin/env bash
# Skill drift detection — runs the 16 mechanical checks described in
# .agents/skills/skill-drift-guard/SKILL.md and emits a markdown report.
#
# Usage:
#   ./detect.sh                          # all checks, no patches
#   ./detect.sh --check=paths            # one check only
#   ./detect.sh --auto-patch             # auto-patch safe categories
#   ./detect.sh --report                 # write skill-drift-report.md
#   SKIP=api,golden ./detect.sh          # skip named checks (unknown names rejected)
#
# Exit code is the number of manual-review findings (0 = clean).

set -u

# $0 is captured before the `cd` below, so it stays resolvable when the script is
# invoked from a subdirectory. SKIP validation greps this file for its own
# `should_run <name>` call sites rather than consulting a hand-maintained list.
case "$0" in
  /*) SELF="$0" ;;
  *)  SELF="$PWD/$0" ;;
esac

cd "$(git rev-parse --show-toplevel 2>/dev/null || pwd)"

# Tracks every pairs_file created via mktemp so an EXIT trap cleans
# them up on Ctrl-C / SIGTERM (otherwise the killed run leaks /tmp/tmp.*
# pairs files until the OS purges). Fires on EVERY exit (clean included);
# idempotent because each check already does `rm -f "$pairs_file"` at the
# end, so the array is empty by the time a clean-exit trap fires. The array
# length is well-defined under `set -u` thanks to the `declare -a` above,
# so no `:-0` default is needed.
declare -a PAIRS_FILES=()
trap '[ "${#PAIRS_FILES[@]}" -gt 0 ] && rm -f "${PAIRS_FILES[@]}" 2>/dev/null; true' EXIT

# DRIFT_ROOT is the tree every corpus walker reads, defaulting to the repo root the
# `cd` above just established. It exists because the bats suite had no other way to
# present a fixture: three of its nine files APPENDED a fabricated audit footer to a
# TRACKED file and restored it in teardown, so an interrupted run -- a killed shell, a
# CI timeout, a closed laptop -- left "> last audited 30-02-26 by docs-auditor" sitting
# in CONTRIBUTING.md. In a repository whose whole convention is that that footer is
# evidence of a real audit, a test suite is the last thing allowed to invent one. Two
# of the three files did it in the same shared root document, so two concurrent runs
# also restored each other's bytes.
#
# Pointing the corpus at a scratch tree makes a fixture a fixture again: nothing
# outside DRIFT_ROOT is read and nothing inside it is ever restored, so there is no
# window in which the repo holds a lie. Every walker below goes through this one
# variable, so a new check that forgets it fails its own test rather than quietly
# reading the real tree.
#
# Refused if it is not a directory: a typo must not silently fall back to the repo and
# let a test assert against the tree it meant to replace.
DRIFT_ROOT="."
if [ -n "${DRIFT_ROOT_OVERRIDE:-}" ]; then
  if [ ! -d "${DRIFT_ROOT_OVERRIDE}" ]; then
    echo "detect.sh: DRIFT_ROOT_OVERRIDE is not a directory: ${DRIFT_ROOT_OVERRIDE}" >&2
    exit 1
  fi
  DRIFT_ROOT="${DRIFT_ROOT_OVERRIDE%/}"
fi

# The report path is anchored to DRIFT_ROOT, which is "." in production and the
# scratch tree under test. It used to be a bare relative name, which meant two
# concurrent runs wrote the SAME file: a second run's report replaced the first's
# mid-flight, and the teardown that deletes it could remove a file another run was
# still writing. The report is gitignored, so this was never a tracked-file leak --
# it was a shared-mutable-path leak, which is what made concurrent bats runs report
# each other's failures.
REPORT="$DRIFT_ROOT/skill-drift-report.md"
ONLY_CHECK=""
AUTO_PATCH=false
WRITE_REPORT=false
today="$(date +%d-%m-%y)"

for arg in "$@"; do
  case "$arg" in
    --check=*) ONLY_CHECK="${arg#--check=}" ;;
    --auto-patch) AUTO_PATCH=true ;;
    --report) WRITE_REPORT=true ;;
    --help|-h)
      sed -n '2,12p' "$0"
      exit 0
      ;;
  esac
done

# SKIP is validated here, before any check runs, for one reason: a typo that silently
# skips nothing produces output identical to a clean run, and a full run takes ~14
# minutes, so the typo would be discovered the expensive way. The known-name set is
# derived from this file's own `should_run <name>` call sites; a hand-maintained list
# would be the same stale-list defect this script exists to catch.
SKIP_CHECKS="${SKIP:-}"
if [ -n "$SKIP_CHECKS" ]; then
  # Space-padded so membership is a substring test, and every step below is a bash
  # builtin. The first version of this loop ran `tr` once per iteration and
  # `grep -qx` once per name: 16 names, ~32 process spawns, and on Git Bash a spawn
  # costs ~0.4s -- measured 20.6s against a 3.8s floor, i.e. the validator cost more
  # than every check it was validating. The 4 spawns in this pipeline run once.
  KNOWN_CHECKS=" $(grep -oE 'should_run[[:space:]]+[a-z0-9-]+' "$SELF" | awk '{print $2}' | sort -u | tr '\n' ' ') "
  unknown=""
  for skip_name in ${SKIP_CHECKS//,/ }; do
    case "$KNOWN_CHECKS" in
      *" $skip_name "*) ;;
      *) unknown="$unknown $skip_name" ;;
    esac
  done
  if [ -n "$unknown" ]; then
    echo "detect.sh: SKIP names unknown check(s):$unknown" >&2
    echo "detect.sh: known checks:$KNOWN_CHECKS" >&2
    exit 1
  fi
fi

should_run() {
  local name="$1"
  # `--check=` is an explicit "run exactly this one" request, so it wins outright;
  # SKIP only filters the default all-checks run. Without this precedence a name
  # passed to both would silently produce an empty report.
  if [ -n "$ONLY_CHECK" ]; then
    [ "$ONLY_CHECK" = "$name" ] && return 0
    return 1
  fi
  if [ -n "$SKIP_CHECKS" ]; then
    case ",$SKIP_CHECKS," in
      *",$name,"*) return 1 ;;
    esac
  fi
  return 0
}

# Categories that can be auto-patched safely
AUTO_PATCH_CATS=("versions" "audit-date" "cross-refs" "missing-crates")

# Audit-footer regex shared by Check 9 (skills) and Check 10 (project docs).
# If you change this line, both call sites stay in sync because they
# reference $AUDIT_RE. This is the SHAPE check only — date VALUE
# (DD 01-31, MM 01-12) is enforced by batch_validate_audit_dates below,
# called by both Check 9 and Check 10. (An earlier revision of this comment
# named two helpers, `audit_date_of` and `is_real_audit_date`, that the
# script never defined; the value check has always been the batched one.)
AUDIT_RE='^> last audited [0-9]{2}-[0-9]{2}-[0-9]{2} by [^[:space:]]+$'

# Shared Python interpreter for date-validity checks (Check 8,
# batch_validate_audit_dates). Resolved once at script start so the
# value-check helper doesn't pay the `command -v` cost per call. Empty
# if neither python3 nor python is on the host — both Check 8 and
# batch_validate_audit_dates fail-closed in that case (Check 8 reports
# the date as stale under `audit-date`; batch_validate_audit_dates
# surfaces every shape-pass date as invalid under `audit-format` /
# `doc-audit` via its internal `awk -F'\t' '{print "INVALID\t" $0}'`
# fallback when PYTHON_BIN is empty), so a missing Python is loudly
# surfaced, never silently passed through.
PYTHON_BIN="$(command -v python3 2>/dev/null || command -v python 2>/dev/null)"
# Smoke-test: some hosts (notably Windows 10/11 with the Microsoft Store
# stub `python3`) expose a path that returns exit 0 but executes nothing.
# That hidden state silently swallows the value check because
# `cut | "$PYTHON_BIN" -c '...'` produces empty output → $res_file empty
# → no FINDINGS written. Demote such stubs to empty so the awk fail-closed
# path correctly surfaces every shape-pass date as INVALID instead of
# silently passing through.

# Amortize the ~100-500ms `python3 -c 'pass'` cold-start on canonical
# real-Python install paths (Linux distro defaults, Homebrew, pyenv,
# python.org macOS framework). The `[ -x ]` pre-flight still cheap-skips
# non-executable stubs (e.g. Windows Store launchers); this positive-list
# extends that to executable-but-known-real installs. Paths not in the
# list fall through to the smoke-test, which catches unknown / venv /
# programmatic installs at the cost of one cold-start per run.
#
# Each pattern is split into `python3` AND `python3.[0-9]*` (NOT a
# single `python3*` glob) so unrelated helpers — `python3m`,
# `python3-config`, `python3-something` — are NOT trusted. Add patterns
# to the case below as new canonical paths surface; keep the list
# short and conservative.
case "$PYTHON_BIN" in
  /usr/bin/python3|/usr/bin/python3.[0-9]*|\
  /usr/local/bin/python3|/usr/local/bin/python3.[0-9]*|\
  /opt/homebrew/bin/python3|/opt/homebrew/bin/python3.[0-9]*|\
  /opt/python*/bin/python3|/opt/python*/bin/python3.[0-9]*|\
  /usr/local/opt/python*/bin/python3|/usr/local/opt/python*/bin/python3.[0-9]*|\
  /home/*/.pyenv/shims/python3|/home/*/.pyenv/shims/python3.[0-9]*|\
  /Users/*/.pyenv/shims/python3|/Users/*/.pyenv/shims/python3.[0-9]*|\
  /Library/Frameworks/Python.framework/Versions/*/bin/python3|\
  /Library/Frameworks/Python.framework/Versions/*/bin/python3.[0-9]*)
    # Canonical real-Python path; trust without smoke-test. The pyenv
    # entries enumerate /home/* and /Users/* explicitly because bash
    # case-patterns do not tilde-expand (literal `~/` would never match
    # real `command -v python3` resolutions on pyenv hosts).
    ;;
  *)
    [ -n "$PYTHON_BIN" ] && [ -x "$PYTHON_BIN" ] \
      && ! "$PYTHON_BIN" -c 'pass' 2>/dev/null \
      && PYTHON_BIN=""
    ;;
esac

# Audit-footer validation helpers (used by Check 9 and Check 10).
# Two-pass validation: $AUDIT_RE catches SHAPE failures (missing fields,
# wrong separators, year prefix), then `batch_validate_audit_dates` catches
# VALUE failures (day/month out of range, invented dates like 00-00-00 /
# 99-99-99) in a single Python call. Both passes fail-closed when Python is
# missing (see $PYTHON_BIN above).

# The line that marks an audit footer. ONE definition, used by both the
# Check 10 prefilter and the per-file scan below: if the prefilter pattern
# ever drifted narrower than the scan's, files would be skipped and findings
# lost silently — the exact failure mode this whole exercise is about.
FOOTER_RE='^> last audited '

# Project-doc *.md files that actually carry an audit footer, newline-separated.
#
# The grep is folded into `find -exec … +` rather than looping per file: only
# ~104 of ~2000 project markdown files have a footer at all, so the old
# one-grep-per-file loop spawned ~1900 empty greps and, on Windows, that
# process-creation cost dominated the whole script (90s for Check 10 alone,
# ~5min for the bats suite — which is why runs kept getting killed).
#
# `-exec … +` is deliberately used instead of `xargs`: it is POSIX, batches
# the same way, and — unlike xargs — never invokes the command when the set is
# empty. BSD/macOS xargs has no `-r`, so there an empty corpus would hand grep
# no file arguments and it would block forever reading stdin.
#
# $FOOTER_RE is shared with the per-file scan below, so the prefilter can
# never drift narrower than the check and silently drop findings.
md_footer_files() {
  # `-path './X' -prune` rather than `-not -path './X/*'`: the latter filters the
  # OUTPUT but still DESCENDS into the excluded tree, and `target/` is large.
  # Measured 2026-09-30 on this tree: 20.6s vs 4.1s, byte-identical 340-file
  # result set (diff clean). The -path form is deliberately anchored at the root;
  # `-name target` would also prune a nested `crates/*/target`, which is a
  # different (wider) rule than the one this function replaced.
  # The -path values are built from $DRIFT_ROOT rather than written as './x' literals,
  # because this walker is one of the three the bats suite needs to redirect. A literal
  # './node_modules' only means the repo's own node_modules when DRIFT_ROOT is the repo;
  # under a scratch root those prune names would point at siblings that are not there,
  # and the walk would descend into whatever the scratch tree happened to contain.
  # Pruning by NAME alongside the anchored paths keeps both readings correct: the
  # anchored set is root-relative, the name set catches a vendored tree at any depth.
  find "$DRIFT_ROOT" \
    \( -path "$DRIFT_ROOT/.git" -o -path "$DRIFT_ROOT/.agents/skills" \
       -o -path "$DRIFT_ROOT/node_modules" -o -path "$DRIFT_ROOT/target" \
       -o -path "$DRIFT_ROOT/dist" \) -prune -o \
    \( -name .git -o -name node_modules -o -name target -o -name dist \) -prune -o \
    -name '*.md' -exec grep -lE "$FOOTER_RE" {} + 2>/dev/null
}

# Batched Python validation for shape-pass audit-footer dates.
# Reads tab-separated pairs from $2 (each line: "<DD-MM-YY>\t<context>"),
# invokes $PYTHON_BIN ONCE on the date column, then appends a FINDINGS[$1]
# entry for every INVALID date using the context as the formatted message.
#
# Fail-closed: PYTHON_BIN empty → every pair is treated as INVALID.
# Empty pairs_file is a no-op (no Python call, no FINDINGS writes).
# The inner while-read uses < <(paste …) so the FINDINGS write happens in
# the parent shell (subshell from `paste | while` would discard the write).
batch_validate_audit_dates() {
  local cat="$1"
  local pairs_file="$2"
  [ ! -s "$pairs_file" ] && return 0
  local res_file
  res_file="$(mktemp)" || return 1
  if [ -z "$PYTHON_BIN" ]; then
    # PYTHON_BIN empty → every date is INVALID (fail-closed).
    awk -F'\t' '{print "INVALID\t" $0}' "$pairs_file" > "$res_file"
  else
    # `| tr -d '\r'` is load-bearing, not cosmetic: a native Windows Python
    # writes CRLF through a pipe, so `read -r res` below yields $'INVALID\r'
    # and the string comparison never matches. Every invented-date footer then
    # validated as CLEAN on Windows — Checks 9/10's VALUE pass was silently
    # dead on that host while the SHAPE pass (pure grep) kept working, which
    # is exactly why only the value-check test caught it.
    cut -f1 "$pairs_file" | "$PYTHON_BIN" -c '
import sys
from datetime import datetime
for line in sys.stdin:
    d = line.strip()
    if not d:
        print("OK")  # empty line — skip without crashing
        continue
    try:
        datetime.strptime(d, "%d-%m-%y")
        print("OK")
    except Exception:
        print("INVALID")
' | tr -d '\r' > "$res_file"
  fi
  # Defensive: normalise CR on the result column too, so a future writer of
  # res_file cannot re-introduce the same silent pass-through.
  while IFS=$'\t' read -r res date context; do
    res="${res%$'\r'}"
    [ "$res" = "INVALID" ] && FINDINGS[$cat]+="${context}"$'\n'
  done < <(paste "$res_file" "$pairs_file" 2>/dev/null)
  rm -f "$res_file"
}

# Validate audit-footer(s) in a single file. Shape violations are appended
# to FINDINGS[$1] inline; shape-pass dates are appended as "<date>\t<context>"
# pairs to $3 so the caller can batch-validate via `batch_validate_audit_dates`.
# Shared by Check 9 (skills) and Check 10 (project docs) so the inner-loop
# logic is defined exactly once — any future tightening to the shape check,
# value check, or FINDINGS message format lands in both call sites for free.
#
# Caller responsibilities: $pairs_file must already be a writable temp file
# (the mktemp + stderr-capture ceremony is inlined per check since each check
# owns its own pairs_file lifecycle); the file must exist on disk ([ -f ] guard
# makes a missing file a no-op rather than a crash).
audit_footer_check_in_file() {
  local cat="$1"
  local file="$2"
  local pairs_file="$3"
  [ -f "$file" ] || return 0
  local line footer date_part
  # IFS= keeps leading whitespace, -r keeps backslashes.
  while IFS= read -r line; do
    [ -z "$line" ] && continue
    # Trailing-whitespace strip as a pure builtin (was `echo | sed`).
    footer="${line%"${line##*[![:space:]]}"}"
    # `[[ =~ ]]` instead of `echo | grep -qE` — same ERE, no subprocess.
    # $AUDIT_RE MUST stay unquoted: quoting it makes bash match it as a
    # literal string, so every footer would "fail" the shape check.
    if [[ ! $footer =~ $AUDIT_RE ]]; then
      FINDINGS[$cat]+="${file}: footer violates DD-MM-YY + by-clause convention: \`${footer}\`"$'\n'
    else
      # A shape-passing footer is exactly `> last audited DD-MM-YY by <who>`,
      # so the date is the one token after the prefix — no grep needed
      # (was: `audit_date_of` → echo | grep -oE | head -1).
      date_part="${footer#> last audited }"
      date_part="${date_part%% *}"
      if [ -n "$date_part" ]; then
        printf '%s\t%s: shape OK but date [%s] is not a real calendar DD-MM-YY: [%s]\n' \
          "$date_part" "$file" "$date_part" "$footer" >> "$pairs_file"
      fi
    fi
  done < <(grep -E "$FOOTER_RE" "$file" 2>/dev/null)
}

# ── Shell floor: stated, not assumed ───────────────────────────────────────
# Everything above this point is bash-3.2 compatible on purpose. The FINDINGS map
# below is not: associative arrays are bash 4+, and macOS ships /usr/bin/bash
# 3.2, where the first use dies with `declare: -A: invalid option` — a crash that
# reads like a broken script rather than a shell floor. Measured 2026-12-07 on
# the macOS dev machine. Re-exec into a 4+ shell when one is installed; otherwise
# refuse with the install line, the same fail-closed shape as verify-ps-syntax.py.
if [ "${BASH_VERSINFO[0]:-0}" -lt 4 ]; then
  for candidate in /opt/homebrew/bin/bash /usr/local/bin/bash; do
    if [ -x "$candidate" ] && "$candidate" -c '[ "${BASH_VERSINFO[0]}" -ge 4 ]' 2>/dev/null; then
      exec "$candidate" "$0" "$@"
    fi
  done
  printf '%s\n' \
    "detect.sh: REFUSED — needs bash 4+ for associative arrays; this shell is ${BASH_VERSION:-unknown}." \
    "Install one with 'brew install bash' and re-run, or call /opt/homebrew/bin/bash directly." >&2
  exit 2
fi

# Findings: associative array of category -> lines
declare -A FINDINGS
for cat in paths crates api versions golden refs fluent audit-date audit-format doc-audit \
           version-lock crate-prefix ci-jobs workflow-claims git-policy rs-audit-stamp; do
  FINDINGS[$cat]=""
done

# ---------------------------------------------------------------------------
# Check 1 — File path inventory
# ---------------------------------------------------------------------------
if should_run paths; then
  while read -r skill; do
    [ -z "$skill" ] && continue
    # Process substitution, NOT `grep | while`: the FINDINGS write must land
    # in the parent shell. A pipeline runs the loop body in a subshell, so
    # `FINDINGS[paths]+=…` there is discarded when the loop exits and the
    # check silently reports clean. Same invariant as
    # batch_validate_audit_dates above.
    # ONE awk pass per skill emits `line-number <TAB> token`, reproducing the
    # original `grep -oE` token set EXACTLY (same ERE, leftmost-longest, re-run
    # over the residual of each line so one line can yield several tokens) --
    # measured identical over the whole skills corpus: 701 unique tokens both
    # ways, `diff` empty. The vendored-dependency skip is applied INSIDE awk,
    # where the match offset is already known; doing it after the fact needed
    # the line text and was the reason an earlier revision forked a `printf |
    # grep` per line (~82ms on Windows, a 4-minute hang over ~30 skills).
    while IFS=$'\t' read -r lineno path line; do
      [ -z "$path" ] && continue
      case "$path" in
        # Build outputs and installed deps, bare or under a package dir. They exist on a dev
        # machine and never in a clean checkout, so without this the check flags them as drift
        # on CI only -- the `ui/`-prefixed forms were invisible to the bare patterns below.
        http*|https*|file://*|node_modules*|*node_modules*|target/*|dist/*|ui/dist*) continue ;;
      esac
      # Skip regex-truncation artifacts. The extractor has no notion of a
      # glob or an ellipsis, so `crates/kasirmu-*` yields `crates/kasirmu-` and prose
      # like `bash scripts/...` yields `scripts/...`. A real path never ends
      # in `-`, `.` or an ellipsis, so dropping these cannot mask genuine
      # drift — it only stops the check crying wolf on every run.
      case "$path" in
        *[-.]|*...|*..) continue ;;
      esac
      # Skip VENDORED-DEPENDENCY citations. A skill proving a claim about a
      # third-party crate often quotes the cargo-registry path, whose first
      # segment is "<crate>-<version>": `wry-0.55.1/src/android/main_pipe.rs`.
      # The regex above cannot START a match at the '-' between crate name and
      # version digits, so that citation is extracted as the bare token
      # `src/android/main_pipe.rs`, which then hits the `src*` arm below and is
      # reported as missing. That is a false positive, and it is not uniform
      # drift: a citation written `tauri/src/manager/mod.rs` keeps its first
      # segment and is never flagged, while the identical shape under a
      # versioned crate name is. The line context, not the truncated token, is
      # what tells the two apart -- a bare `src/...` token is indistinguishable
      # from a real repo path, so this guard cannot live in the extraction (a
      # token cannot carry the prefix) and has to read the line.
      # This cannot mask genuine drift: a real repo path never carries a
      # `-<digits>.<digits>.<digits>/` segment IMMEDIATELY before it, and the
      # extractor still yields every NON-versioned path on the same line -- so
      # `wry-0.55.1/src/lib.rs and src/does-not-exist.rs` keeps reporting the
      # second path as missing. Only the version-prefixed token is dropped.
      # NB: there is deliberately NO bash-side skip for the truncated sibling
      # (`src/android/main_pipe.rs`) that a vendored citation used to leave behind.
      # awk `continue`s the versioned token BEFORE printing, so that sibling is
      # never emitted and there is nothing left here to swallow. A sentinel that
      # dropped it by SHAPE (`*/*/*/*/*`) was tried and had to be removed: it was
      # unconditional, so it also swallowed real 4+-slash repo paths that had no
      # versioned token anywhere near them -- `crates/kasirmu-core/src/db/x.rs`
      # and `ui/src/features/staff/x.tsx` were both silently missed, which is
      # exactly the weakening this check must not have. Fix the mask in awk (where
      # the vendored form is actually recognised), never by pattern-matching the
      # token alone -- a truncated token is indistinguishable from a real path.
      # A path that exists relative to the SKILL directory is not drift: a
      # vendored skill naming its own bundled helper (`scripts/sync_repo.sh`
      # inside .agents/skills/sentinel-api/) is making a true claim in the
      # only frame its upstream text can use, and resolving solely from the
      # repo root reported it missing. This cannot mask repo drift: the
      # token must exist on disk under the skill dir, and a genuinely
      # missing repo path exists in neither frame. Pinned by
      # tests/check1-vendored-path.bats.
      if [ ! -e "$path" ] && [ ! -e "${skill%/*}/$path" ]; then
        # only flag if the path looks like a project path
        case "$path" in
          src*|ui/*|crates/*|migrations/*|hal/*|docs/*|src-tauri/*|.github/*|scripts/*)
            FINDINGS[paths]+="${skill}: ${path}"$'\n'
            ;;
        esac
      fi
    # AWK is not just the extractor, it is the CONTEXT TEST too, and that is the
    # point: a bare `src/lib.rs` token is indistinguishable from a real repo path,
    # so the vendored-dependency guard below needs the text that PRECEDED the match,
    # not the token. awk knows that offset (`RSTART - 1`, relative to the residual
    # it is scanning) and can answer it in the same single pass over the file -- a
    # `printf | grep` inside the loop would fork per token (~82ms on Windows) and
    # turned this check into a 4-minute hang. A token whose preceding text ends in
    # `<name>-<digits>.<digits>.<digits>/` is the vendored form and is dropped in
    # awk, before it ever reaches the skip/flag logic below.
    done < <(awk '
      {
        line = $0
        while (match(line, /[a-zA-Z_.-]+(\/[a-zA-Z0-9_.-]+)+/)) {
          # `pre` is the text before the token INSIDE the residual being scanned,
          # so it still contains the `<name>-<version>/` that lit up this line. A
          # bare `src/...` token has no such prefix and falls through to print.
          pre = substr(line, 1, RSTART - 1)
          tok = substr(line, RSTART, RLENGTH)
          # `post` is captured BEFORE the residual is advanced, because the marker
          # can sit on EITHER side of the token: "the old path was `X`" names it dead
          # before, while "`X` is untracked" and "a `X` hit that is a dated note"
          # name it dead after.
          post = substr(line, RSTART + RLENGTH)
          line = substr(line, RSTART + RLENGTH)
          if (pre ~ /[a-zA-Z0-9_.-]+-[0-9]+(\.[0-9]+)+\/$/) continue
          # A path NAMED AS DEAD is a correction record, not a claim that it exists.
          #
          # Three live examples were reported as drift on 2026-10-13, none a claim:
          # docs-auditor "the true old path was `ui/src/styles/tokens.css`" (it moved
          # to ui/src/theme/), deploy-cloudflare "deliberately does NOT build the
          # portal (`docs/book` is untracked)", and figma-bridge "a deploy-cloudflare
          # `docs/book` hit that is a dated note". The last one RECORDS that the guard
          # reports it and calls it a false positive -- so the finding had become
          # accepted noise, which is how a gate stops being read.
          #
          # Decided on the TOKEN own surrounding text, like the vendored case above:
          # a bare token cannot say whether the sentence around it is a claim or a
          # correction, and the extractor is the only place the offset is known.
          #
          # THE MARKER MUST BE ADJACENT, AND THE CLAUSE IS THE UNIT.
          #   * `{0,25}$` / `^[^.;]{0,25}` -- not a paragraph-wide window. "old" in an
          #     earlier sentence does not excuse a path named in a later one; case 6 of
          #     tests/check1-dead-path-note.bats pins exactly that.
          #   * the clause is split on `.` and `;`, so a SECOND path on the same line
          #     does not inherit the excuse of the first. Case 7 pins that, because a
          #     context test that reaches across a clause is one step from silencing
          #     real drift -- and an earlier revision of THIS rule did silence cases
          #     5-8, caught by those negative cases before it shipped.
          #
          # awk has no `split`-to-last-element, so the clause is taken with `sub`:
          # `before` keeps the text after the last `.`/`;`, `after` the text before the
          # next one.
          before = pre; after = post
          sub(/.*[.;]/, "", before)
          sub(/[.;].*/, "", after)
          # `\y` (awk word boundary) rather than a `[^a-zA-Z]|$` alternation: the
          # trailing `$` anchor is fragile across the shell/awk quoting layers, and an
          # earlier revision of this rule silently never matched because of it -- the
          # check kept reporting the three known-good lines while looking correct.
          # A STRING, not a regex literal: in awk `d = /re/` assigns the RESULT of
          # matching $0 against /re/ -- a 0 or 1 -- so `$0 ~ d` becomes `$0 ~ 0` and is
          # always false. An earlier revision of this rule was written that way and
          # silently never matched: the check kept reporting the three known-good lines
          # while looking correct, and only the bats probes below exposed it.
          #
          # `\y` (awk word boundary) rather than a `[^a-zA-Z]|$` alternation: the
          # trailing `$` anchor is fragile across the shell/awk quoting layers.
          # PORTABLE BOUNDARIES, not `\y`. `\y` is a GNU-awk operator: BSD awk (the
          # /usr/bin/awk on macOS) reads it as a literal `y`, so the marker never
          # matched and this whole exemption silently stopped firing on the macOS
          # dev host -- measured 2026-12-07, where the guard suite failed 9 of its
          # 40 cases (all in this rule) while the same tests pass on CI gawk. An
          # explicit non-word class is understood by BSD awk, mawk and gawk alike.
          # (No apostrophes in this block: it lives inside the single-quoted awk
          # program, and one would end it -- measured on the first attempt.)
          deadmark = "(^|[^A-Za-z0-9_])(old|gone|untracked|dead|superseded|deprecated|removed|note)([^A-Za-z0-9_]|$)"
          if (before ~ deadmark || after ~ deadmark || before ~ /not build/ || after ~ /not build/) continue
          print NR "\t" tok
        }
      }' "$skill" 2>/dev/null)
  done < <(find "$DRIFT_ROOT/.agents/skills" -name SKILL.md 2>/dev/null)
fi

# ---------------------------------------------------------------------------
# Check 2 — Crate inventory
# ---------------------------------------------------------------------------
if should_run crates; then
  : "${Cargo_FILE:=Cargo.toml}"
  if [ -f "$Cargo_FILE" ]; then
    # Workspace members are NOT all under `crates/`. `apps/cloud-server` is an
    # explicit member whose package is `kasirmu-cloud`, `apps/desktop-tauri` is
    # `kasirmu-app`, `apps/mobile-tauri` is `kasirmu-mobile`, and `foundation`
    # is a member too — none of those names can be derived from a `crates/`
    # path, so the old `crates/`-only grep reported every one of them as
    # "missing in workspace" while the skill docs citing them were correct.
    # Resolved 2026-09-19: walk the real `members` list and read each member
    # directory's own `name`, expanding the `*` globs.
    workspace_crates="$(
      sed -n '/^members = \[/,/^\]/p' "$Cargo_FILE" 2>/dev/null \
        | grep -oE '"[^"]+"' | tr -d '"' \
        | while read -r m; do
            case "$m" in
              *'*')
                for d in "${m%\*}"*/; do
                  [ -f "${d}Cargo.toml" ] && sed -n 's/^[[:space:]]*name[[:space:]]*=[[:space:]]*"\(.*\)"/\1/p' "${d}Cargo.toml" | head -1
                done
                ;;
              *)
                [ -f "$m/Cargo.toml" ] && sed -n 's/^[[:space:]]*name[[:space:]]*=[[:space:]]*"\(.*\)"/\1/p' "$m/Cargo.toml" | head -1
                ;;
            esac
          done | sort -u
    )"
    # A version-placeholder artifact filename is not a crate claim: the
    # android skill names the Gradle-renamed APK with a `-v` version marker
    # and a `<v>` placeholder before `-universal-release.apk`. The bare
    # `kasirmu-[a-z-]+` extraction stopped at the `<` and reported the
    # truncated token ending in `-v` as a crate missing in workspace.
    # Capture an optional `<...>` placeholder with the token, drop ONLY a
    # `-v<...>` version template, and strip any other placeholder suffix so
    # the crate part is still checked: a missing crate carrying a
    # placeholder suffix still fires, and a standalone token ending in `-v`
    # still fires. Pinned by tests/check2-version-placeholder.bats.
    skill_crates="$(cat .agents/skills/*/SKILL.md \
      | grep -oE 'kasirmu-[a-z-]+(<[^>]*>)?' \
      | grep -vE '^kasirmu-([a-z]+-)*v<' \
      | sed -e 's/-<.*//' -e 's/<.*//' \
      | sort -u)"

    while read -r c; do
      [ -z "$c" ] && continue
      if ! echo "$workspace_crates" | grep -qx "$c"; then
        FINDINGS[crates]+="missing in workspace: ${c}"$'\n'
      fi
    done <<< "$skill_crates"
  fi
fi

# ---------------------------------------------------------------------------
# Check 3 — API signature (lightweight; deep check needs cargo doc)
# ---------------------------------------------------------------------------
if should_run api; then
  # Look for code blocks that call known public functions
  while read -r skill; do
    [ -z "$skill" ] && continue
    # Catch calls to Money::from_major / checked_add / zero so we can flag if any change.
    # Taxonomy #4 is about a skill's CODE EXAMPLE going stale, so scan only inside
    # ``` fences — a bare grep also matched prose that merely names a constructor
    # (e.g. "`#[must_use]` on every Money constructor"), which is not a signature
    # claim and produced a permanent stream of un-actionable findings.
    # `< <(…)` not `grep | while`: see the subshell note in Check 1.
    while read -r line; do
      FINDINGS[api]+="${skill}: ${line} (verify signature in foundation/src/money.rs, re-exported by kasirmu-core/src/money.rs)"$'\n'
    done < <(awk '/^```/{f=!f; next} f && /Money::(from_major|checked_add|zero|new)/{print NR": "$0}' "$skill" 2>/dev/null)
  done < <(find "$DRIFT_ROOT/.agents/skills" -name SKILL.md 2>/dev/null)
fi

# ---------------------------------------------------------------------------
# Check 4 — Dependency version drift
# ---------------------------------------------------------------------------
if should_run versions; then
  if [ -f "Cargo.toml" ]; then
    while read -r skill; do
      [ -z "$skill" ] && continue
      # `< <(…)` not `grep | while`: see the subshell note in Check 1.
      # This category is also in AUTO_PATCH_CATS, so a swallowed write
      # silently disables that auto-patch path too.
      while read -r ver; do
        # strip quotes
        v="${ver//\"/}"
        # crude: see if this exact version is still in Cargo.toml
        if ! grep -q "$v" Cargo.toml; then
          FINDINGS[versions]+="${skill}: quoted version ${ver} not in Cargo.toml"$'\n'
        fi
      # Exclude a version that is a JSON FIELD VALUE rather than a dependency claim.
      #
      # This check is "Dependency version drift": it exists so a skill quoting
      # `rusqlite = { version = "0.31" }` or `rust-version = "1.88"` is caught when the
      # real Cargo.toml moves. A quoted version following a JSON-style key is a
      # different thing: desktop-ui-automation quotes the CDP banner
      # `{ "Browser": "Edg/...", "Protocol-Version": "1.3", ... }`, where 1.3 is the
      # browser protocol version and can never appear in Cargo.toml.
      #
      # Narrow on purpose: a match is dropped only when the version is IMMEDIATELY
      # preceded by a `"key":` pair, so project-scaffold's four genuine claims
      # (rust-version "1.88", rusqlite version "0.31", tracing "0.1",
      # tracing-subscriber "0.3") are all still checked.
      done < <(grep -hoE '"[^"]*"[[:space:]]*:[[:space:]]*"[0-9]+\.[0-9]+(\.[0-9]+)?"|"[0-9]+\.[0-9]+(\.[0-9]+)?"' "$skill" 2>/dev/null \
        | grep -vE '^"[^"]*"[[:space:]]*:' | sort -u)
    done < <(find "$DRIFT_ROOT/.agents/skills" -name SKILL.md 2>/dev/null)
  fi
fi

# ---------------------------------------------------------------------------
# Check 5 — Golden rule alignment (mechanical: look for the major ones)
# ---------------------------------------------------------------------------
if should_run golden; then
  for phrase in "i64 minor units" "thiserror" "anyhow" "rusqlite" "Tauri v2"; do
    in_agents="$(grep -c "$phrase" AGENTS.md 2>/dev/null || echo 0)"
    in_skills="$(cat .agents/skills/*/SKILL.md | grep -c "$phrase" 2>/dev/null || echo 0)"
    in_agents="$(echo "$in_agents" | tr -d '\r' | tr -cd '0-9')"
    in_skills="$(echo "$in_skills" | tr -d '\r' | tr -cd '0-9')"
    if [ -z "$in_agents" ]; then in_agents=0; fi
    if [ -z "$in_skills" ]; then in_skills=0; fi

    # heuristic: if AGENTS.md says it but no skill mentions it, flag
    if [ "$in_agents" -gt 0 ] && [ "$in_skills" -eq 0 ]; then
      FINDINGS[golden]+="phrase '${phrase}' in AGENTS.md but not in any skill"$'\n'
    fi
  done
fi

# ---------------------------------------------------------------------------
# Check 6 — Cross-reference integrity
# ---------------------------------------------------------------------------
if should_run refs; then
  # onboarding-guide should reference only existing skills.
  # Overridable for the same reason as Cargo_FILE in Check 2: it lets the
  # test suite point the check at a throwaway fixture instead of mutating
  # the real onboarding-guide (a backup/restore there can leak a probe line
  # into a tracked file if the run is killed mid-test).
  og="${OG_FILE:-.agents/skills/onboarding-guide/SKILL.md}"
  if [ -f "$og" ]; then
    # `< <(…)` not `grep | while`: see the subshell note in Check 1.
    # Also in AUTO_PATCH_CATS — a swallowed write disables that path too.
    while read -r ref; do
      case "$ref" in
        rust-backend|tauri-ipc|ui-components|hal-drivers|project-scaffold|onboarding-guide|skill-drift-guard) continue ;;
      esac
      # Heuristic: anything else in backticks inside the router table is a skill reference
      if [ -d ".agents/skills/$ref" ]; then continue; fi
      # …but only if it resolves to NOTHING else real. The guide backtick-names
      # workspace members (`kasirmu-core`), dependencies (`mlua`, `rusqlite`,
      # `async-trait`) and CI keys (`static-gates`, `continue-on-error`) in the
      # same voice it uses for skills, and token shape cannot tell them apart.
      # Without this, every one of those is a permanent false positive and the
      # check's exit code stops meaning anything. Taxonomy #8 is about a
      # reference to a SKILL that does not exist — not about every kebab token.
      if [ -d "crates/$ref" ] || [ -d "modules/$ref" ] || [ -d "platform/$ref" ] \
         || [ -d "apps/$ref" ] || [ "$ref" = "foundation" ]; then continue; fi
      if grep -qE "^[[:space:]]*\"?${ref}\"?[[:space:]]*=" Cargo.toml 2>/dev/null; then continue; fi
      if grep -rqE "^[[:space:]]+${ref}:" .github/workflows/ 2>/dev/null; then continue; fi
      # skip common non-skill backticks
      case "$ref" in
        src|ui|crates|hal|src-tauri|AGENTS.md|README.md|WHITEPAPER.md|ARCHITECTURE.md|ROADMAP.md) continue ;;
        async|await|pub|fn|let|mut|use|match|impl|trait) continue ;;   # Rust keywords
        # adb subcommands. Same class as the Rust keywords above: the guide's
        # trigger sentence reads `adb devices` ... `adb shell` ... `screencap` and
        # `adb pull`, and only `screencap` loses its prefix in that voice, so it
        # alone reached the skill-ref heuristic. Same sentence names
        # `android-adb-connect` as the skill, one clause later.
        screencap|screencap-pull|pull|exec-out|forward|reverse) continue ;;
      esac
      FINDINGS[refs]+="onboarding-guide: possible missing skill ref \`${ref}\`"$'\n'
    done < <(grep -oE '`[a-z][a-z-]+`' "$og" 2>/dev/null | sort -u | \
      grep -vE '^\`(feat|fix|docs|chore|test|refactor|perf|style|ci|revert|build)\`$' | \
      tr -d '`')
  fi
fi

# ---------------------------------------------------------------------------
# Check 7 — Front-end Fluent ID alignment (no-op if no FTL files exist)
#
# Direction is intentionally one-way: every Fluent id referenced from a skill
# must exist in the active FTL files. The reverse (every FTL id is mentioned
# in a skill) is NOT checked, because FTL files legitimately contain ids that
# no skill has documented yet.
# ---------------------------------------------------------------------------
if should_run fluent; then
  if [ -d "shared-ui/locales" ]; then
    while read -r skill; do
      [ -z "$skill" ] && continue
      # Permissive pattern: any non-empty id. Trust the FTL to define the format.
      # `< <(…)` not `grep | while`: see the subshell note in Check 1.
      while read -r ftl_id; do
        if ! grep -rqE "^${ftl_id}\s*=" shared-ui/locales/ 2>/dev/null; then
          FINDINGS[fluent]+="${skill}: Fluent id '${ftl_id}' not found in shared-ui/locales/"$'\n'
        fi
      # Skip PLACEHOLDER ids. A skill documenting an error message must write a
      # stand-in for the value it cannot know: desktop-ui-automation lists
      # `element data-testid="X" is disabled -- refusing to click` and four siblings,
      # where X is the testid a reader substitutes. Requiring an FTL key for it is
      # unsatisfiable -- the skill would have to name a real id the message does not
      # have. Same shape as the dead-path note in Check 1: a template is not a claim.
      #
      # Narrow on purpose: only single-uppercase-letter and angle-bracket placeholders
      # are dropped, so a real FTL id is still checked.
      done < <(grep -hoE 'id="[^"]+"' "$skill" 2>/dev/null | sort -u \
        | sed 's/id="//;s/"$//' | grep -vE '^[A-Z]$|^<[^>]*>$')
    done < <(find "$DRIFT_ROOT/.agents/skills" -name SKILL.md 2>/dev/null)
  fi
  # else: no front-end yet, silently skip
fi

# ---------------------------------------------------------------------------
# Check 8 — Audit-date freshness
# ---------------------------------------------------------------------------
if should_run audit-date; then
  today="$(date +%d-%m-%y)"
  while read -r skill; do
    [ -z "$skill" ] && continue
    last="$(grep -oE 'last audited [0-9]{2}-[0-9]{2}-[0-9]{2}' "$skill" 2>/dev/null | tail -1 | awk '{print $3}')"
    if [ -z "$last" ]; then
      FINDINGS[audit-date]+="${skill}: missing audit date"$'\n'
      continue
    fi
    py_cmd="$PYTHON_BIN"
    if [ -z "$py_cmd" ]; then
      # No python on host — fail-closed: report as stale (age=9999).
      age=9999
    else
      age="$($py_cmd -c "
from datetime import datetime
try:
    d = datetime.strptime('$last', '%d-%m-%y')
    print((datetime.now() - d).days)
except Exception:
    print(9999)
" 2>/dev/null || echo 9999)"
    fi
    if [ "${age:-9999}" -gt 30 ]; then
      FINDINGS[audit-date]+="${skill}: last audited ${last} (${age} days ago)"$'\n'
    fi
  done < <(find "$DRIFT_ROOT/.agents/skills" -name SKILL.md 2>/dev/null)
fi

# ---------------------------------------------------------------------------
# Check 9 — Audit-date format enforcement
#
# Asserts every `> last audited ...` footer in a skill file matches the
# project convention exactly: `^> last audited [0-9]{2}-[0-9]{2}-[0-9]{2}
# by [^[:space:]]+$`. Wrong-format footers (e.g. YYYY-MM-DD, missing
# by-clause) are reported separately from Check 8's "stale" category so
# triage is unambiguous. Format fixes are ALWAYS manual — Check 8's parser
# can silently mis-accept a 4-digit year as a coincidentally-valid 2-digit
# date (see Pitfall #8 in SKILL.md for the worked example).
# ---------------------------------------------------------------------------
if should_run audit-format; then
  pairs_file="$(mktemp 2>/tmp/mktemp.err)" || { echo "detect.sh: mktemp failed for audit-format: $(cat /tmp/mktemp.err)" >&2; rm -f /tmp/mktemp.err; exit 1; }
  rm -f /tmp/mktemp.err
  PAIRS_FILES+=("$pairs_file")  # tracked for EXIT-trap cleanup if killed mid-run
  while read -r skill; do
    [ -z "$skill" ] && continue
    audit_footer_check_in_file audit-format "$skill" "$pairs_file"
  done < <(find "$DRIFT_ROOT/.agents/skills" -name SKILL.md 2>/dev/null)
  batch_validate_audit_dates audit-format "$pairs_file"
  rm -f "$pairs_file"
fi

# ---------------------------------------------------------------------------
# Check 10 — Audit-date format enforcement (project docs, non-skill)
#
# Mirrors Check 9 against every `*.md` file outside `.agents/skills/` so
# the audit-footer convention enforced for skills also fires for human-
# maintained docs (CONTRIBUTING.md, AGENTS.md, docs/guides/developer/QUICKSTART.md, crate/app/
# module README.md files, etc.). The audit-date format is a project-wide
# convention — its drift would re-accumulate silently without this check.
# Format fixes are ALWAYS manual — same reasoning as Check 9.
# ---------------------------------------------------------------------------
if should_run doc-audit; then
  pairs_file="$(mktemp 2>/tmp/mktemp.err)" || { echo "detect.sh: mktemp failed for doc-audit: $(cat /tmp/mktemp.err)" >&2; rm -f /tmp/mktemp.err; exit 1; }
  rm -f /tmp/mktemp.err
  PAIRS_FILES+=("$pairs_file")  # tracked for EXIT-trap cleanup if killed mid-run
  # Corpus is prefiltered to footer-bearing files — see md_footer_files above.
  # Accepted limitation: `grep -l` delimits its output with newlines, so a
  # filename containing a literal newline would be mis-parsed here. The
  # prefilter is a set-membership test only; every file it does hand to the
  # helper is still read and scanned in full below.
  while IFS= read -r file; do
    [ -z "$file" ] && continue
    audit_footer_check_in_file doc-audit "$file" "$pairs_file"
  done < <(md_footer_files)
  batch_validate_audit_dates doc-audit "$pairs_file"
  rm -f "$pairs_file"
fi

# ---------------------------------------------------------------------------
# Helpers for Checks 11–15 (all added 18-09-26)
# ---------------------------------------------------------------------------

# Print a skill with its HTML audit-stamp comments removed. Audit stamps are
# the history of what an earlier audit *claimed*; they are full of numbers
# (old version locks, old job counts) that are correctly stale and must never
# be re-reported. Without this, Check 11 fires on every superseded stamp.
#
# Also terminates a comment on a line ending in `)>`: docs-auditor's stamp is
# closed that way (see §7 of the audit record), and an unterminated `<!--`
# would otherwise swallow the rest of that file and blind every prose check
# to it — a silent coverage hole of exactly the kind this script exists to
# prevent.
strip_skill_comments() {
  awk '
    {
      if (inC) {
        if (index($0, "-->") > 0 || $0 ~ /\)\>[ \t]*$/) inC = 0
        next
      }
      line = $0
      while (1) {
        s = index(line, "<!--")
        if (s == 0) break
        e = index(substr(line, s), "-->")
        if (e > 0) { line = substr(line, 1, s-1) substr(line, s+e+2) }
        else { inC = 1; line = substr(line, 1, s-1); break }
      }
      print line
    }
  ' "$1" 2>/dev/null
}

# Number words -> int, for job-count claims written as prose ("eleven jobs").
num_word_to_int() {
  case "$(printf '%s' "$1" | tr -d '*' | tr 'A-Z' 'a-z')" in
    one) echo 1 ;; two) echo 2 ;; three) echo 3 ;; four) echo 4 ;; five) echo 5 ;;
    six) echo 6 ;; seven) echo 7 ;; eight) echo 8 ;; nine) echo 9 ;; ten) echo 10 ;;
    eleven) echo 11 ;; twelve) echo 12 ;; thirteen) echo 13 ;; fourteen) echo 14 ;;
    fifteen) echo 15 ;; sixteen) echo 16 ;; seventeen) echo 17 ;; eighteen) echo 18 ;;
    nineteen) echo 19 ;; twenty) echo 20 ;;
    *) echo "" ;;
  esac
}

# ---------------------------------------------------------------------------
# Check 11 — Version-lock claims (taxonomy #12)
#
# The workspace version is locked. A skill that restates it goes stale the
# moment the lock moves, and the stale number then propagates into PR titles
# and branch names. Scoped deliberately to EXPLICIT lock assertions
# ("Version is locked at `0.0.NN`", "version = ...", "As of 0.0.NN") rather
# than to every `0.0.NN` in the file -- and the `version =` arm now requires the
# word to START a token. The bare form also matched a FLAG: desktop-ui-automation
# documents `--webview-exe-version=0.0.41`, the WebView2 RUNTIME version, not a
# claim about this workspace, and it was reported as lock drift on 2026-12-07.
# A `(^|[^[:alnum:]_-])` guard keeps `version = "0.0.NN"` out of reach of
# `something-version=...`, which is the only difference from the old pattern.
# It also avoids every `0.0.NN` in the file: docs-auditor legitimately quotes
# 0.0.21/0.0.22/0.0.23 as worked examples of *other documents'* headers, and
# exit-animation quotes `0.0.3` as the branch a historical commit landed on.
# A wider net produced false positives on both.
# ---------------------------------------------------------------------------
if should_run version-lock; then
  : "${Version_FILE:=Cargo.toml}"
  if [ -f "$Version_FILE" ]; then
    locked="$(awk '/^\[workspace\.package\]/{f=1;next} /^\[/{f=0} f && /^version[[:space:]]*=/{gsub(/[^0-9.]/,"");print;exit}' "$Version_FILE" 2>/dev/null)"
    if [ -n "$locked" ]; then
      while read -r skill; do
        [ -z "$skill" ] && continue
        # `< <(…)` not `grep | while`: see the subshell note in Check 1.
        while read -r claimed; do
          [ "$claimed" = "$locked" ] && continue
          FINDINGS[version-lock]+="${skill}: claims version ${claimed}, workspace is locked at ${locked}"$'\n'
        done < <(strip_skill_comments "$skill" \
          | grep -inE 'version (is )?locked|locked at|(^|[^[:alnum:]_-])version[[:space:]]*=|as of 0\.0\.|workspace version' 2>/dev/null \
          | grep -oE '0\.0\.[0-9]+' | sort -u)
      done < <(find "$DRIFT_ROOT/.agents/skills" -name SKILL.md 2>/dev/null)
    fi
  fi
fi

# ---------------------------------------------------------------------------
# Check 12 — Stale crate-name prefix (taxonomy #13)
#
# Crates were renamed `oz-*` -> `kasirmu-*`; the skills kept teaching the old
# prefix for months because no check compared a skill's crate vocabulary
# against the workspace's actual naming. Check 2 cannot see this: it greps
# the CURRENT prefix, so a reference to a retired prefix simply does not
# match and is never considered.
#
# `PREFIX_ALLOWLIST` holds the exceptions, SPACE-separated, matched by PREFIX
# (so `oz-pos` also covers `oz-pos-cloud`). Two entries today:
#   oz-pos   — the Northflank project id and the historical repo label, not a crate.
#   oz-cloud — a pre-rebrand binary path (`/app/oz-cloud-server`) that
#              northflank-deploy-diagnosis names deliberately, as history.
# It is matched in a LOOP, not with `case "$tok" in ${PREFIX_ALLOWLIST}*)`:
# a case pattern is not word-split, so that form was effectively SINGLE-ENTRY
# — the two-entry string became the one literal pattern `oz-pos oz-cloud*`,
# which matched NEITHER `oz-cloud` NOR the previously-working `oz-pos-cloud`.
# Only `oz-*` matched, and that silently disabled the check. Measured 2026-09-19.
#
# Matching is case-SENSITIVE deliberately. An earlier `-i` match flagged
# `OZ_DB_PATH` and `OZ_TEST_PG_URL` — environment variables that keep the
# `OZ_` prefix by design and have nothing to do with crate naming.
# ---------------------------------------------------------------------------
if should_run crate-prefix; then
  : "${STALE_CRATE_PREFIX:=oz}"
  : "${PREFIX_ALLOWLIST:=oz-pos oz-cloud}"
  while read -r skill; do
    [ -z "$skill" ] && continue
    # `< <(…)` not `grep | while`: see the subshell note in Check 1.
    while read -r tok; do
      # Unquoted on purpose: word splitting is what turns the space-separated
      # list into one pattern per entry. Quoting it here restores the bug.
      allowed=""
      for allowed_prefix in $PREFIX_ALLOWLIST; do
        case "$tok" in "$allowed_prefix"*) allowed=1; break ;; esac
      done
      [ -n "$allowed" ] && continue
      FINDINGS[crate-prefix]+="${skill}: stale crate-name reference '${tok}' (workspace crates use the 'kasirmu-' prefix)"$'\n'
    done < <(strip_skill_comments "$skill" 2>/dev/null \
      | grep -oE "(^|[^a-zA-Z0-9_])${STALE_CRATE_PREFIX}[-_][a-z0-9]+" \
      | grep -oE "${STALE_CRATE_PREFIX}[-_][a-z0-9]+" | sort -u)
  done < <(find "$DRIFT_ROOT/.agents/skills" -name SKILL.md 2>/dev/null)
fi

# ---------------------------------------------------------------------------
# Check 13 — CI job-count claims (taxonomy #14)
#
# Only counts claims where `dev-ci` precedes the number on the same line, so
# a sentence about a *different* set (e.g. northflank's seven `needs` jobs)
# is not compared against the workflow total.
# ---------------------------------------------------------------------------
if should_run ci-jobs; then
  wf=".github/workflows/dev-ci.yml"
  if [ -f "$wf" ]; then
    actual_jobs="$(awk '/^jobs:/{f=1;next} /^[^[:space:]]/{f=0} f && /^  [a-z][a-z0-9_-]*:$/{n++} END{print n+0}' "$wf" 2>/dev/null)"
    while read -r skill; do
      [ -z "$skill" ] && continue
      # `< <(…)` not `grep | while`: see the subshell note in Check 1.
      while read -r tok; do
        t="${tok//\*/}"; t="${t%+}"
        if [[ "$t" =~ ^[0-9]+$ ]]; then n="$t"; else n="$(num_word_to_int "$t")"; fi
        [ -z "$n" ] && continue
        [ "$n" = "$actual_jobs" ] && continue
        FINDINGS[ci-jobs]+="${skill}: claims ${tok} dev-ci jobs, workflow defines ${actual_jobs}"$'\n'
      done < <(strip_skill_comments "$skill" 2>/dev/null \
        | grep -oiE "dev-ci[^j]{0,60}jobs" 2>/dev/null \
        | grep -oiE "(\*\*[a-z]+\*\*|[0-9]+\+?)[[:space:]]+jobs" \
        | sed -E 's/[[:space:]]+[jJ][oO][bB][sS]$//' | sort -u)
    done < <(find "$DRIFT_ROOT/.agents/skills" -name SKILL.md 2>/dev/null)
  fi
fi

# ---------------------------------------------------------------------------
# Check 14 — Workflow-truth claims (taxonomy #15)
#
# Verifies three sentences a skill can assert about CI: that there is exactly
# one active workflow, that the workflow has no push trigger, and that the
# dormant workflows sit at the workflows root. All three were asserted
# wrongly at once on 18-09-26: `release.yml` had been restored, `.bak` files
# had moved into `attic/`, and `on.push` had been re-declared — while the
# skill still said "the ONE active workflow", "no push trigger" and
# "*.yml.bak". Nothing in the original taxonomy could see any of it.
# ---------------------------------------------------------------------------
if should_run workflow-claims; then
  wf_dir=".github/workflows"
  if [ -d "$wf_dir" ]; then
    active_wf="$(find "$wf_dir" -maxdepth 1 -name '*.yml' ! -name '*.bak' 2>/dev/null | wc -l | tr -d ' ')"
    bak_at_root="$(find "$wf_dir" -maxdepth 1 -name '*.bak' 2>/dev/null | wc -l | tr -d ' ')"
    has_push="$(awk '/^on:/{f=1;next} /^[^[:space:]]/{f=0} f && /^[[:space:]]+push:[[:space:]]*$/{print 1;exit}' "$wf_dir/dev-ci.yml" 2>/dev/null)"
    has_push="${has_push:-0}"
    while read -r skill; do
      [ -z "$skill" ] && continue
      # `< <(…)` not `grep | while`: see the subshell note in Check 1.
      while read -r msg; do
        FINDINGS[workflow-claims]+="${skill}: ${msg}"$'\n'
      done < <(strip_skill_comments "$skill" 2>/dev/null | awk \
        -v active="$active_wf" -v bak="$bak_at_root" -v push="$has_push" '
        {
          l = tolower($0)
          if ((index(l,"single active workflow") || index(l,"only active workflow") || index(l,"one active workflow")) \
              && active != 1)
            print "claims a single active workflow, but " active " live workflow(s) exist under .github/workflows/"
          if ((index(l,"no push trigger") || index(l,"has no push") || index(l,"does not have a push trigger")) && push == 1)
            print "claims the workflow has no push trigger, but dev-ci.yml declares on.push"
          # Guard on "attic": a line naming the attic/ subdirectory is stating
          # the correct location and must not be flagged.
          if (index($0, "*.yml.bak") && index(l, "attic") == 0 && bak == 0)
            print "claims dormant workflows are *.yml.bak at the workflows root, but none are there (see .github/workflows/attic/)"
        }')
    done < <(find "$DRIFT_ROOT/.agents/skills" -name SKILL.md 2>/dev/null)
  fi
fi

# ---------------------------------------------------------------------------
# Check 15 — Repo git-policy violations in skill examples (taxonomy #16)
#
# AGENTS.md forbids `git add` / `git commit -a` / `--amend` / `git stash`.
# A skill that teaches the forbidden form teaches it to every future agent.
# Only COMMAND lines are checked — a line that starts with `git`, or any line
# inside a fenced block. Prose that merely warns about a command
# ("avoid broad `git add -A`") is instruction, not example, and is skipped;
# matching it produced false positives in `tdd`.
# ---------------------------------------------------------------------------
if should_run git-policy; then
  while read -r skill; do
    [ -z "$skill" ] && continue
    # `< <(…)` not `grep | while`: see the subshell note in Check 1.
    while read -r hit; do
      FINDINGS[git-policy]+="${skill}: ${hit}"$'\n'
    done < <(strip_skill_comments "$skill" 2>/dev/null | awk '
      /^```/ { fence = !fence; next }
      {
        l = $0
        sub(/^[ \t>-]+/, "", l)
        is_cmd = (fence || l ~ /^git[ \t]/)
        if (!is_cmd) next
        if (l ~ /^git[ \t]+add[ \t]/) {
          # AGENTS.md §3 sanctions exactly ONE `git add` form: the new-file
          # chain, `git add -- <new path> && git commit -m "…" -- <paths>`,
          # which exists because a pathspec commit cannot add an untracked
          # file. Allowed narrowly 2026-09-19 — the `add` must name a single
          # `--`-delimited path AND be chained straight into a `git commit`.
          # Every other form (bare, -A, ., a directory) stays forbidden.
          if (l !~ /^git[ \t]+add[ \t]+--[ \t]+[^&]+&&[ \t]*git[ \t]+commit[ \t]/)
            print NR": forbidden \`git add\` (use a pathspec commit)"
        }
        if (l ~ /^git[ \t]+commit[ \t]+(-a|--amend)/) print NR": forbidden \`git commit -a\` / \`--amend\`"
        if (l ~ /^git[ \t]+stash/) print NR": forbidden \`git stash\`"
        if (l ~ /^git[ \t]+stage/) print NR": forbidden \`git stage\`"
      }')
  done < <(find "$DRIFT_ROOT/.agents/skills" -name SKILL.md 2>/dev/null)
fi

# ---------------------------------------------------------------------------
# Check 16 — Unsubstituted audit-stamp placeholder in .rs headers (taxonomy #17)
#
# A Rust audit stamp is a `/* … */` block comment whose first line reads
# `last audited <DD-MM-YY> by <who>`, with `FIXED <DD-MM-YY>` notes on the
# findings line. NOTHING checked it: AUDIT_RE and FOOTER_RE (Checks 9/10) both
# require a leading `> ` markdown blockquote, and Check 10's corpus is
# md_footer_files (`*.md` only) — so no `.rs` file was ever in a corpus this
# guard reads. Measured 2026-09-30: `grep -rn '^> last audited' --include='*.rs'`
# returns 0, and the unsubstituted template had survived in 31 production
# files / 43 occurrences. Same defect class as a lint declared but inert: a
# convention with no instrument behind it rots silently, and Check 10's own
# comment claims the convention "would re-accumulate silently without this
# check" — it did, in `.rs`.
#
# Scope is deliberately NARROW: the literal placeholder token, not the footer
# shape. The `.rs` stamp is a different convention (block comment, richer
# fields) and imposing the markdown footer regex on it would be wrong. An
# unknown date is legitimate and is written `(date unknown)`; what is
# forbidden is leaving the template in place, which reads as a date to a
# careless reader and as nothing to a careful one. Scoped to `.rs` because
# every other file type that mentions the token (AGENTS.md, the skill docs,
# docs-auditor's own checker, this script) documents the convention on purpose.
#
# Corpus is a PRUNED `find`, not `find . -not -path …`: `-not -path` filters
# the OUTPUT but still DESCENDS into target/ and node_modules/, which on a box
# with several cargo target lanes made every tree-walking check take minutes.
# `-prune` skips the traversal itself.
#
# The scan is BATCHED into one `-exec grep … +` per find batch, never one
# `grep` per file. The per-file form was written first and measured here: 1,383
# `.rs` files x one process spawn each took over 60s on Git Bash and the run
# had to be killed, where the batched form finishes in ~1s. This is the same
# 15x regression Check 10's perf test pins for the markdown corpus.
# `-H` forces the filename prefix even when a batch holds a single file.
# ---------------------------------------------------------------------------
if should_run rs-audit-stamp; then
  while IFS= read -r hit; do
    [ -z "$hit" ] && continue
    loc="${hit%%:*}"; rest="${hit#*:}"; line="${rest%%:*}"
    FINDINGS[rs-audit-stamp]+="${loc}:${line}: unsubstituted audit-stamp placeholder — \`DD-MM-YY\` was never replaced (use a real date, or \`(date unknown)\`)"$'\n'
  done < <(find "$DRIFT_ROOT" \
             \( -path "$DRIFT_ROOT/.git" -o -name .git -o -name target \
                -o -name node_modules -o -name dist \) -prune -o \
             -name '*.rs' -exec grep -nHE 'DD-MM-YY' {} + 2>/dev/null)
fi

# ---------------------------------------------------------------------------
# Auto-patch (safe categories only)
# ---------------------------------------------------------------------------
if $AUTO_PATCH; then
  if [ -n "${FINDINGS[audit-date]}" ]; then
    for skill in .agents/skills/*/SKILL.md; do
      sed -i "s/^> last audited .* by .*/> last audited $today by skill-drift-guard/" "$skill"
    done
    echo "auto-patched: audit dates bumped to $today"
  fi
  if [ -n "${FINDINGS[versions]}" ]; then
    echo "auto-patch: versions — manual review needed, listing:"
    echo "${FINDINGS[versions]}"
  fi
  if [ -n "${FINDINGS[refs]}" ]; then
    echo "auto-patch: refs — manual review needed, listing:"
    echo "${FINDINGS[refs]}"
  fi
fi

# ---------------------------------------------------------------------------
# Emit report
# ---------------------------------------------------------------------------
manual_count=0
report=""
report+="# Skill drift report — $today"$'\n\n'

for cat in paths crates api versions golden refs fluent audit-date audit-format doc-audit \
           version-lock crate-prefix ci-jobs workflow-claims git-policy rs-audit-stamp; do
  body="${FINDINGS[$cat]}"
  if [ -z "$body" ]; then continue; fi
  manual_count=$((manual_count + $(echo "$body" | grep -c . || true)))
  report+="## $cat"$'\n\n'
  report+="\`\`\`"$'\n'
  report+="$body"
  report+="\`\`\`"$'\n\n'
done

if [ "$manual_count" -eq 0 ]; then
  report+="No drift detected. All skills are in sync with the code."$'\n'
fi

if $WRITE_REPORT || [ "$manual_count" -gt 0 ]; then
  echo "$report" > "$REPORT"
  echo "wrote $REPORT ($manual_count findings)"
fi

echo "$report"
exit "$manual_count"
