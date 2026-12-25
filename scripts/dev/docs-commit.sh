#!/usr/bin/env bash
# scripts/dev/docs-commit.sh — commit docs without index-ordering/pollution errors.
#
# The problem (measured repeatedly 2026-12-25): docs/records/README.md and
# docs/index.json are GENERATED, in that order (the docs index indexes the
# records README's line count/headings). Regenerating them in the shared
# working tree picks up every other lane's dirty doc, producing an index
# that is red at the commit it lands in; forgetting either regeneration
# leaves a required CI gate red. The pre-commit hook grades the staged
# tree, but it only refuses — it does not produce the correct indexes.
#
# This helper computes the indexes the way the hook grades them: it
# materializes HEAD's docs tree in a temp dir, overlays ONLY the named
# docs' working-tree contents, regenerates records index first, then docs
# index, and verifies both --check green in that temp tree. Other lanes'
# dirty docs never enter the computation.
#
# Usage:
#   scripts/dev/docs-commit.sh -m "docs(x): subject" -- docs/a.md [docs/b.md ...]
#       Dry run (default): writes NOTHING. Shows what would change and
#       prints the exact command to execute.
#   scripts/dev/docs-commit.sh --write -m "..." -- docs/a.md
#       Writes the two generated indexes into the working tree and prints
#       the exact pathspec commit command for you to run.
#   scripts/dev/docs-commit.sh --commit -m "..." -- docs/a.md
#       Writes the indexes and executes the pathspec commit (named docs +
#       generated indexes only). Nothing is pushed, ever.
#   scripts/dev/docs-commit.sh --self-test
#       Exercises the helper in a throwaway git repo under $TMPDIR.
#
# Conservative refusals (fix the state, then re-run):
#   - a named path is not an existing docs/**/*.md file (deletions and
#     renames are deliberately unsupported in v1 — do those manually);
#   - a named path is itself generated (docs/records/README.md);
#   - a named path or a generated index has STAGED changes (the shared
#     index belongs to whichever lane staged them; this helper never
#     stages tracked files and will not guess);
#   - --write/--commit would overwrite a working-tree index that differs
#     from both HEAD and the computed result (another lane's uncommitted
#     regeneration — clobbering it would lose their work);
#   - HEAD moved between computing and committing.
#
# Known inherent limit, stated plainly: a pathspec commit sweeps the
# WHOLE working-tree content of each named doc. If another lane has
# uncommitted hunks in a doc you name, they land in your commit. The
# dry run prints the diff stat of every named doc against HEAD so you
# can see exactly what you are about to sweep. Untracked (new) docs are
# supported: the printed/executed command adds them in the same line
# (git add -- <new> && git commit ... -- <all>), per shared-checkout rules.
set -uo pipefail

GENERATED_RECORDS="docs/records/README.md"
GENERATED_DOCS="docs/index.json"
MODE="dry-run"
MESSAGE=""
PATHS=()

usage() { sed -n '2,49p' "$0" | sed 's/^# \{0,1\}//'; }

die() { echo "error: $*" >&2; exit 1; }
note() { echo "  $*"; }


# Locate node portably (same precedent as the hook's PYTHON probe): the
# generators need it, and a non-interactive SSH shell on the macOS dev host
# has /opt/homebrew/bin off PATH, where a bare `node` fails misleadingly.
NODE=""
for candidate in node /opt/homebrew/bin/node /usr/local/bin/node; do
  if command -v "$candidate" >/dev/null 2>&1; then NODE="$candidate"; break; fi
done

while [ $# -gt 0 ]; do
  case "$1" in
    --help|-h) usage; exit 0 ;;
    --self-test) MODE="self-test"; shift ;;
    --commit) MODE="commit"; shift ;;
    --write) MODE="write"; shift ;;
    -m) [ $# -ge 2 ] || die "-m needs a message"; MESSAGE="$2"; shift 2 ;;
    --) shift; while [ $# -gt 0 ]; do PATHS+=("$1"); shift; done ;;
    -*) die "unknown option: $1 (see --help)" ;;
    *) PATHS+=("$1"); shift ;;
  esac
done

# ── self-test ────────────────────────────────────────────────────────────────
if [ "$MODE" = "self-test" ]; then
  SELF="$(cd "$(dirname "$0")" && pwd)/$(basename "$0")"
  SRC_ROOT="$(git -C "$(dirname "$0")" rev-parse --show-toplevel 2>/dev/null)" \
    || die "self-test: cannot find repo root from $0"
  [ -n "$NODE" ] || die "self-test: node not found (PATH, /opt/homebrew/bin, /usr/local/bin)"
  TMP="$(mktemp -d "${TMPDIR:-/tmp}/docs-commit-test.XXXXXX")"
  trap 'rm -rf "$TMP"' EXIT
  pass=0; fail=0
  ok()  { echo "  ok   $1"; pass=$((pass+1)); }
  bad() { echo "  FAIL $1"; fail=$((fail+1)); }
  check() { # check <label> <cmd...>
    local label="$1"; shift
    if "$@" >/dev/null 2>&1; then ok "$label"; else bad "$label"; fi
  }

  R="$TMP/repo"
  mkdir -p "$R/docs/decisions" "$R/docs/records/journal" "$R/scripts/dev"
  cp "$SRC_ROOT/scripts/dev/generate-docs-index.mjs" "$R/scripts/dev/"
  cp "$SRC_ROOT/scripts/dev/generate-records-index.mjs" "$R/scripts/dev/"
  cp "$SELF" "$R/scripts/dev/docs-commit.sh"
  chmod +x "$R/scripts/dev/docs-commit.sh"
  printf '# Docs\n' > "$R/docs/README.md"
  printf -- '---\nnum: 1\ntitle: Test ADR\nstatus: Accepted\n---\n# ADR 1\n' \
    > "$R/docs/decisions/2026-01-01-adr01-test.md"
  printf '# Journal\nentry one\n' > "$R/docs/records/journal/JOURNAL-part-1.md"
  printf '# Guide\nhello\n' > "$R/docs/guide.md"
  printf '# Other\nclean\n' > "$R/docs/other.md"
  printf 'placeholder\n' > "$R/docs/records/README.md"
  (cd "$R" && "$NODE" scripts/dev/generate-records-index.mjs >/dev/null \
             && "$NODE" scripts/dev/generate-docs-index.mjs >/dev/null)
  git -C "$R" init -q -b main
  git -C "$R" config user.email test@example.invalid
  git -C "$R" config user.name "docs-commit self-test"
  git -C "$R" config commit.gpgsign false
  git -C "$R" add -A
  git -C "$R" commit -qm "init"

  # Pollution: another lane's dirty doc + our named edit.
  printf '# Other\nDIRTY OTHER LANE\n' > "$R/docs/other.md"
  printf '# Guide\nhello\nworld\n' > "$R/docs/guide.md"
  before="$(cat "$R/docs/index.json" "$R/docs/records/README.md" | shasum | cut -d' ' -f1)"
  out="$(cd "$R" && bash scripts/dev/docs-commit.sh -m "docs: guide" -- docs/guide.md 2>&1)" \
    && ok "dry-run exits 0 in dirty tree" || bad "dry-run exits 0 in dirty tree"
  after="$(cat "$R/docs/index.json" "$R/docs/records/README.md" | shasum | cut -d' ' -f1)"
  [ "$before" = "$after" ] && ok "dry-run writes nothing" || bad "dry-run writes nothing"
  case "$out" in *"docs/other.md"*) ok "dry-run names excluded dirty doc" ;;
    *) bad "dry-run names excluded dirty doc" ;; esac
  case "$out" in *"--commit"*) ok "dry-run prints execute command" ;;
    *) bad "dry-run prints execute command" ;; esac

  # Commit: only guide + indexes land; pollution stays dirty; HEAD indexes green.
  (cd "$R" && bash scripts/dev/docs-commit.sh --commit -m "docs: guide" -- docs/guide.md >/dev/null 2>&1) \
    && ok "--commit exits 0" || bad "--commit exits 0"
  files="$(git -C "$R" show --name-only --format= HEAD | sort | tr '\n' ' ')"
  [ "$files" = "docs/guide.md docs/index.json " ] \
    && ok "commit contains exactly named doc + changed index" \
    || bad "commit contains exactly named doc + changed index (got: $files)"
  git -C "$R" diff --quiet -- docs/other.md \
    && bad "other lane's dirty doc untouched" || ok "other lane's dirty doc untouched"
  if grep -q "DIRTY OTHER LANE" "$R/docs/index.json"; then
    bad "index not polluted by dirty doc"
  else ok "index not polluted by dirty doc"; fi
  mkdir -p "$TMP/headtree"
  git -C "$R" archive HEAD docs scripts/dev | tar -x -C "$TMP/headtree"
  check "records --check green at HEAD" \
    env KASIRMU_RECORDS_ROOT="$TMP/headtree" "$NODE" "$TMP/headtree/scripts/dev/generate-records-index.mjs" --check
  check "docs --check green at HEAD" \
    env KASIRMU_DOCS_ROOT="$TMP/headtree" "$NODE" "$TMP/headtree/scripts/dev/generate-docs-index.mjs" --check
  [ -z "$(git -C "$R" diff --cached --name-only)" ] \
    && ok "shared index left empty" || bad "shared index left empty"

  # New untracked doc + records ordering: a new record changes BOTH indexes.
  printf '# Snapshot\nnew record\n' > "$R/docs/records/snapshot-x.md"
  (cd "$R" && bash scripts/dev/docs-commit.sh --commit -m "docs: snapshot" -- docs/records/snapshot-x.md >/dev/null 2>&1) \
    && ok "new untracked record commits" || bad "new untracked record commits"
  files="$(git -C "$R" show --name-only --format= HEAD | sort | tr '\n' ' ')"
  [ "$files" = "docs/index.json docs/records/README.md docs/records/snapshot-x.md " ] \
    && ok "both indexes regenerated, records first" \
    || bad "both indexes regenerated, records first (got: $files)"

  # Refusals.
  printf '# Guide\nstaged edit\n' > "$R/docs/guide.md"
  git -C "$R" add -- docs/guide.md
  if (cd "$R" && bash scripts/dev/docs-commit.sh -m x -- docs/guide.md >/dev/null 2>&1); then
    bad "refuses staged named doc"
  else ok "refuses staged named doc"; fi
  git -C "$R" reset -q -- docs/guide.md
  git -C "$R" checkout -q -- docs/guide.md
  if (cd "$R" && bash scripts/dev/docs-commit.sh -m x -- docs/records/README.md >/dev/null 2>&1); then
    bad "refuses generated file as input"
  else ok "refuses generated file as input"; fi
  if (cd "$R" && bash scripts/dev/docs-commit.sh -- docs/guide.md >/dev/null 2>&1); then
    bad "refuses missing -m"
  else ok "refuses missing -m"; fi
  if (cd "$R" && bash scripts/dev/docs-commit.sh -m x -- README.md >/dev/null 2>&1); then
    bad "refuses non-docs path"
  else ok "refuses non-docs path"; fi

  echo "docs-commit self-test: $pass passed, $fail failed"
  [ "$fail" -eq 0 ]
  exit $?
fi

# ── main path ────────────────────────────────────────────────────────────────
[ -n "$MESSAGE" ] || die "missing -m <message> (see --help)"
[ "${#PATHS[@]}" -gt 0 ] || die "no doc paths given (see --help)"
[ -n "$NODE" ] || die "node not found (PATH, /opt/homebrew/bin, /usr/local/bin) — generators need it"
ROOT="$(git rev-parse --show-toplevel 2>/dev/null)" || die "not in a git repo"
cd "$ROOT" || die "cannot cd to repo root $ROOT"
HEAD0="$(git rev-parse HEAD)"

# Validate + classify named paths.
UNTRACKED=()
for p in "${PATHS[@]}"; do
  case "$p" in
    docs/*.md) ;;
    *) die "not a docs/**/*.md path: $p" ;;
  esac
  [ "$p" = "$GENERATED_RECORDS" ] && die "$p is generated — name the source docs instead"
  [ -f "$p" ] || die "does not exist (deletions/renames unsupported in v1): $p"
  if ! git ls-files --error-unmatch -- "$p" >/dev/null 2>&1; then
    UNTRACKED+=("$p")
  fi
done
# No staged changes to named paths or generated indexes.
for p in "${PATHS[@]}" "$GENERATED_RECORDS" "$GENERATED_DOCS"; do
  if ! git diff --cached --quiet -- "$p"; then
    die "staged changes exist for $p — shared index is ambiguous; unstage or commit them first"
  fi
done

# Materialize HEAD tree (docs + generators; audit/ only if present at HEAD).
TMP="$(mktemp -d "${TMPDIR:-/tmp}/docs-commit.XXXXXX")"
trap 'rm -rf "$TMP"' EXIT
ARCHIVE_PATHS=(docs scripts/dev/generate-docs-index.mjs scripts/dev/generate-records-index.mjs)
if git cat-file -e "HEAD:audit" 2>/dev/null; then ARCHIVE_PATHS+=(audit); fi
git archive HEAD "${ARCHIVE_PATHS[@]}" | tar -x -C "$TMP" \
  || die "failed to materialize HEAD docs tree"

# Overlay ONLY the named docs' working-tree contents.
for p in "${PATHS[@]}"; do
  mkdir -p "$TMP/$(dirname "$p")"
  cp "$p" "$TMP/$p" || die "cannot copy $p into temp tree"
done

# Regenerate records first, then docs (docs index covers records README).
KASIRMU_RECORDS_ROOT="$TMP" "$NODE" "$TMP/scripts/dev/generate-records-index.mjs" >/dev/null \
  || die "records index generation failed"
KASIRMU_DOCS_ROOT="$TMP" "$NODE" "$TMP/scripts/dev/generate-docs-index.mjs" >/dev/null \
  || die "docs index generation failed"
# Prove the computed tree is gate-green before offering to commit it.
KASIRMU_RECORDS_ROOT="$TMP" "$NODE" "$TMP/scripts/dev/generate-records-index.mjs" --check >/dev/null \
  || die "internal: records --check red on computed tree"
KASIRMU_DOCS_ROOT="$TMP" "$NODE" "$TMP/scripts/dev/generate-docs-index.mjs" --check >/dev/null \
  || die "internal: docs --check red on computed tree"

# Which generated files change vs HEAD? Would writing clobber a lane?
CHANGED_GENERATED=()
for g in "$GENERATED_RECORDS" "$GENERATED_DOCS"; do
  git show "HEAD:$g" > "$TMP/head-version" 2>/dev/null || : > "$TMP/head-version"
  if ! cmp -s "$TMP/$g" "$TMP/head-version"; then
    CHANGED_GENERATED+=("$g")
  fi
  if [ -f "$g" ] && ! cmp -s "$g" "$TMP/head-version" && ! cmp -s "$g" "$TMP/$g"; then
    if [ "$MODE" = "dry-run" ]; then
      echo "warning: working-tree $g differs from HEAD and from the computed index" >&2
      echo "         (another lane's regeneration?) — --write/--commit will refuse" >&2
    else
      die "working-tree $g differs from HEAD and from computed index; refusing to clobber another lane's regeneration"
    fi
  fi
done

COMMIT_PATHS=("${PATHS[@]}")
for g in "${CHANGED_GENERATED[@]:-}"; do [ -n "$g" ] && COMMIT_PATHS+=("$g"); done

quote() { printf '%q' "$1"; }
print_commit_command() {
  local cmd=""
  if [ "${#UNTRACKED[@]}" -gt 0 ]; then
    cmd="git add --"
    for p in "${UNTRACKED[@]}"; do cmd="$cmd $(quote "$p")"; done
    cmd="$cmd && "
  fi
  cmd="${cmd}git commit -m $(quote "$MESSAGE") --"
  for p in "${COMMIT_PATHS[@]}"; do cmd="$cmd $(quote "$p")"; done
  echo "$cmd"
}

echo "docs-commit: HEAD ${HEAD0:0:9}, mode $MODE"
echo "named docs (whole working-tree content will be swept):"
for p in "${PATHS[@]}"; do
  if git ls-files --error-unmatch -- "$p" >/dev/null 2>&1; then
    stat="$(git diff --stat HEAD -- "$p" | tail -n 1)"
    note "$p ${stat:-"(unchanged vs HEAD)"}"
  else
    note "$p (new, untracked)"
  fi
done
# Other dirty docs are excluded by construction; name them so it is visible.
OTHER_DIRTY="$(git status --porcelain -- docs | sed 's/^...//' | while IFS= read -r f; do
  skip=0
  for p in "${PATHS[@]}" "$GENERATED_RECORDS" "$GENERATED_DOCS"; do
    [ "$f" = "$p" ] && skip=1
  done
  [ "$skip" -eq 0 ] && echo "$f"
done)"
if [ -n "$OTHER_DIRTY" ]; then
  echo "excluded dirty docs (other lanes, not in computation or commit):"
  echo "$OTHER_DIRTY" | head -n 10 | while IFS= read -r f; do note "$f"; done
  extra="$(echo "$OTHER_DIRTY" | wc -l | tr -d ' ')"
  [ "$extra" -gt 10 ] && note "... and $((extra - 10)) more"
fi
if [ "${#CHANGED_GENERATED[@]}" -gt 0 ]; then
  echo "generated indexes that change vs HEAD: ${CHANGED_GENERATED[*]}"
else
  echo "generated indexes already current vs HEAD (no index files in commit)"
fi
echo "computed tree: records --check and docs --check both green"

if [ "$MODE" = "dry-run" ]; then
  echo
  echo "dry run — nothing written. To execute:"
  printf '  scripts/dev/docs-commit.sh --commit -m %s --' "$(quote "$MESSAGE")"
  for p in "${PATHS[@]}"; do printf ' %s' "$(quote "$p")"; done
  echo
  echo "equivalent manual form (after --write):"
  echo "  $(print_commit_command)"
  exit 0
fi

# --write / --commit: put computed indexes in the working tree.
for g in "$GENERATED_RECORDS" "$GENERATED_DOCS"; do
  cp "$TMP/$g" "$g" || die "cannot write $g"
done
echo "wrote generated indexes to working tree"

if [ "$MODE" = "write" ]; then
  echo "now run:"
  echo "  $(print_commit_command)"
  exit 0
fi

# --commit: HEAD must not have moved under us.
[ "$(git rev-parse HEAD)" = "$HEAD0" ] \
  || die "HEAD moved during computation; re-run (indexes already written, they may be stale)"
echo "executing: $(print_commit_command)"
if [ "${#UNTRACKED[@]}" -gt 0 ]; then
  git add -- "${UNTRACKED[@]}" || die "git add of new docs failed"
fi
git commit -m "$MESSAGE" -- "${COMMIT_PATHS[@]}" || die "git commit failed"
echo "committed $(git rev-parse --short HEAD):"
git show --name-only --format='  %h %s' HEAD | sed 's/^/  /'
echo "nothing pushed."
