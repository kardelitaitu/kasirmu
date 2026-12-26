#!/usr/bin/env bash
# Prove the pre-commit hook grades the COMMIT (the index tree), not the
# working tree around it.
#
# The shared checkout is the normal state of this repo: other lanes hold
# dirty hunks while a commit is made, and a pathspec commit
# (`git commit -- path`) presents a temp index holding exactly the pathspec
# files. A section that reads working-tree copies therefore false-reds on
# another lane's dirt (staged-good / WT-bad) or false-greens a commit whose
# staged content is bad but whose working tree was since fixed
# (staged-bad / WT-good). The hook materializes the index tree once and
# grades that; this test pins the behaviour end to end.
#
# Hermetic by construction: the REAL hook is copied into a throwaway repo
# whose verify scripts are minimal fakes with the same contract as the real
# ones -- ROOT derived from __file__ (so the copy that runs decides which
# tree is graded), positional/staged content read from the git index where
# the real script does that, corpus/bundles read under ROOT. rustfmt, cargo,
# go and gofmt are PATH fakes that grade the files/cwd they are handed, so
# the test measures WHICH copy the hook passes, fast. (The hook prepends
# Homebrew to PATH, so on the dev host the real rustfmt/go shadow the
# fakes; the fixture violations are therefore genuine for the real tools
# too -- unformatted Rust, a vet printf mismatch -- and the markers are
# for hosts where the fakes win.) The fakes are deliberately dumb; the
# real scripts have their own
# self-tests. What is under test here is the hook's tree selection.

set -uo pipefail

HOOK=".githooks/pre-commit"
[ -f "$HOOK" ] || { echo "FATAL: $HOOK not found (run from repo root)"; exit 1; }
REPOROOT="$(pwd)"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
FIX="$TMP/repo"
FAKEBIN="$TMP/fakebin"
mkdir -p "$FIX" "$FAKEBIN"

pass=0; fail=0
ok()   { pass=$((pass+1)); printf '  ok    %s\n' "$1"; }
bad()  { fail=$((fail+1)); printf '  FAIL  %s\n' "$1"; }
# expect_rc <desc> <want:0|1> <cmd...> ; output kept in $OUT
expect_rc() {
  local desc="$1" want="$2"; shift 2
  OUT="$("$@" 2>&1)"; local rc=$?
  if { [ "$want" = 0 ] && [ "$rc" = 0 ]; } || { [ "$want" = 1 ] && [ "$rc" != 0 ]; }; then
    ok "$desc"
  else
    bad "$desc (want rc=$want, got rc=$rc)"
    printf '%s\n' "$OUT" | sed 's/^/          /'
  fi
}

# ── Section count: verify-agents-mirrors grades it; materialization must
#    not add a tenth section.
SECTIONS=$(grep -c '^# ──' "$HOOK")
if [ "$SECTIONS" = 9 ]; then
  ok "hook section count == 9"
else
  bad "hook section count == 9 (got $SECTIONS)"
fi

# ── PATH fakes: grade exactly the copy they are handed ────────────────
cat > "$FAKEBIN/rustfmt" <<'EOF'
#!/bin/sh
# --check --edition 2024 <files...>: refuse a file carrying BADFMT.
for f in "$@"; do
  case "$f" in --*) continue;; esac
  if grep -q BADFMT "$f" 2>/dev/null; then echo "fake-rustfmt: drift in $f" >&2; exit 1; fi
  [ -f "$f" ] || { echo "fake-rustfmt: missing $f" >&2; exit 1; }
done
exit 0
EOF
cat > "$FAKEBIN/cargo" <<'EOF'
#!/bin/sh
exit 0
EOF
cat > "$FAKEBIN/gofmt" <<'EOF'
#!/bin/sh
# gofmt -w <files...>: no-op (fixture files are already formatted).
exit 0
EOF
cat > "$FAKEBIN/go" <<'EOF'
#!/bin/sh
# go vet ./... : refuse if any .go under cwd carries VETBAD.
if grep -rq VETBAD --include='*.go' . 2>/dev/null; then
  echo "fake-go-vet: VETBAD under $(pwd)" >&2; exit 1
fi
exit 0
EOF
chmod +x "$FAKEBIN"/*
export PATH="$FAKEBIN:$PATH"

# ── Fixture repo with fake verify scripts (real contracts, dumb bodies) ─
cd "$FIX" || exit 1
git init -q .
git config user.email test@example.invalid
git config user.name "Hook Test"
git config core.hooksPath .githooks
mkdir -p .githooks scripts/verify scripts/dev scripts/db \
  ui/src/features shared-ui/locales crates/kasirmu-core/migrations \
  crates/kasirmu-core/src docs/records/journal docs/decisions \
  apps/license-server src
cp "$REPOROOT/$HOOK" .githooks/pre-commit
chmod +x .githooks/pre-commit

# Bundle parity: positional content from the INDEX blob (as the real
# script), bundles read under ROOT=__file__ parents[2] (as the real one).
cat > scripts/verify/verify-bundle-parity.py <<'EOF'
import re, subprocess, sys
from pathlib import Path
ROOT = Path(__file__).resolve().parents[2]
bundles = ""
for p in sorted((ROOT / "shared-ui/locales").glob("*.ftl")):
    bundles += p.read_text()
keys = set(re.findall(r"^([a-z][a-z0-9-]*) =", bundles, re.M))
paths = [a for a in sys.argv[1:] if not a.startswith("-")]
# Drop flag values the hook passes (--scan-dirs <value>).
paths = [p for p in paths if "," not in p]
missing = []
for rel in paths:
    try:
        text = subprocess.run(["git", "show", f":{rel}"], cwd=ROOT,
                              capture_output=True, text=True, check=True).stdout
    except Exception:
        text = (ROOT / rel).read_text() if (ROOT / rel).exists() else ""
    for k in re.findall(r"key:([a-z][a-z0-9-]*)", text):
        if k not in keys:
            missing.append(k)
if missing:
    print(f"fake-bundle-parity: missing {sorted(set(missing))} (ROOT={ROOT})")
    sys.exit(1)
EOF

# FTL dedupe: duplicates among locales under ROOT.
cat > scripts/dev/dedupe-ftl.py <<'EOF'
import re, sys
from pathlib import Path
ROOT = Path(__file__).resolve().parents[2]
for p in sorted((ROOT / "shared-ui/locales").glob("*.ftl")):
    seen = set()
    for k in re.findall(r"^([a-z][a-z0-9-]*) =", p.read_text(), re.M):
        if k in seen:
            print(f"fake-dedupe: duplicate {k} in {p.name}")
            sys.exit(1)
        seen.add(k)
EOF

# Migration lint: --staged-only scope + bytes from the git index, cwd=ROOT
# (as the real script); an unreadable index is a refusal (exit 2).
cat > scripts/verify/verify-migration-column-types.py <<'EOF'
import subprocess, sys
from pathlib import Path
ROOT = Path(__file__).resolve().parents[2]
try:
    out = subprocess.run(
        ["git", "diff", "--cached", "--name-only", "--",
         "crates/kasirmu-core/migrations/"],
        cwd=ROOT, capture_output=True, text=True, check=True).stdout
except Exception as exc:
    print(f"fake-migration: cannot read git index for {ROOT}: {exc}")
    sys.exit(2)
for rel in [p for p in out.splitlines() if p]:
    blob = subprocess.run(["git", "show", f":{rel}"], cwd=ROOT,
                          capture_output=True, text=True, check=True).stdout
    if "REAL" in blob:
        print(f"fake-migration: float column in {rel}")
        sys.exit(1)
EOF

# PG drift: --check compares migration chain vs PG file, both under ROOT.
cat > scripts/db/generate-pg-migration.py <<'EOF'
import sys
from pathlib import Path
ROOT = Path(__file__).resolve().parents[2]
mig = ROOT / "crates/kasirmu-core/migrations"
chain = "".join(p.read_text() for p in sorted(mig.glob("*.sql"))
                if not p.name.endswith(".pg.sql"))
pg = (mig / "init.pg.sql").read_text()
if ("DRIFTTOKEN" in chain) != ("DRIFTTOKEN" in pg):
    print(f"fake-pg: drift (ROOT={ROOT})")
    sys.exit(1)
EOF

# Records / docs index generators: --check reads under their root
# (env override when set, else __file__), STALE marker means drift.
cat > scripts/dev/generate-records-index.mjs <<'EOF'
import { readFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
const ROOT = process.env.KASIRMU_RECORDS_ROOT
  ? resolve(process.env.KASIRMU_RECORDS_ROOT)
  : join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const text = readFileSync(join(ROOT, 'docs/records/README.md'), 'utf8');
if (text.includes('STALE')) { console.error('fake-records: stale'); process.exit(1); }
EOF
cat > scripts/dev/generate-docs-index.mjs <<'EOF'
import { readFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
const ROOT = process.env.KASIRMU_DOCS_ROOT
  ? resolve(process.env.KASIRMU_DOCS_ROOT)
  : join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const text = readFileSync(join(ROOT, 'docs/index.json'), 'utf8');
if (text.includes('STALE')) { console.error('fake-docs: stale'); process.exit(1); }
EOF

# FTL orphans: --staged-only diff from git cwd=ROOT; an added orphan- key
# in the staged diff is the violation. Unreadable index refuses (exit 2).
cat > scripts/verify/verify-ftl-orphans.py <<'EOF'
import subprocess, sys
from pathlib import Path
ROOT = Path(__file__).resolve().parents[2]
try:
    diff = subprocess.run(
        ["git", "diff", "--cached", "-U0", "--", "shared-ui/locales", "ui/src"],
        cwd=ROOT, capture_output=True, text=True, check=True).stdout
except Exception as exc:
    print(f"fake-orphans: cannot read staged diff for {ROOT}: {exc}")
    sys.exit(2)
for line in diff.splitlines():
    if line.startswith("+orphan-"):
        print(f"fake-orphans: {line[1:]}")
        sys.exit(1)
EOF

# Baseline tree: everything clean.
printf 'good-key = Good\n'            > shared-ui/locales/main.ftl
printf 'good-key = Bagus\n'           > shared-ui/locales/main.id.ftl
printf 'export const x = "key:good-key";\n' > ui/src/features/demo.tsx
printf 'CREATE TABLE t (id INTEGER);\n' > crates/kasirmu-core/migrations/001_init.sql
printf 'CREATE TABLE t (id INTEGER);\n' > crates/kasirmu-core/migrations/init.pg.sql
printf '// registry\n'                > crates/kasirmu-core/src/migrations.rs
printf '# Records\n'                  > docs/records/README.md
printf '{"docs":[]}\n'                > docs/index.json
printf '# Journal\n'                  > docs/records/journal/JOURNAL-part-99.md
printf 'package main\n'               > apps/license-server/main.go
printf 'module example.invalid/x\n\ngo 1.22\n' > apps/license-server/go.mod
printf '[package]\nname = "fixture"\nversion = "0.0.0"\nedition = "2021"\n' > Cargo.toml
printf 'fn main() {}\n'               > src/main.rs
git add -A
git -c core.hooksPath=/dev/null commit -qm baseline
BASE=$(git rev-parse HEAD)

reset_fixture() {
  git reset -q --hard "$BASE"
  git clean -qfd
}
run_hook() { bash .githooks/pre-commit; }

echo "commit-tree grading:"

# (4) Empty staged set: WT dirt alone never materializes or refuses.
reset_fixture
printf 'export const x = "key:missing-key";\n' > ui/src/features/demo.tsx
expect_rc "empty staged set + dirty WT exits clean" 0 run_hook

# (1) Pathspec commit with a violating file is refused, even though the
#     WT bundle (not in the pathspec) already defines the key. The temp
#     index presents exactly the pathspec file; grading WT bundles would
#     wave this commit through.
reset_fixture
printf 'export const x = "key:missing-key";\n' > ui/src/features/demo.tsx
printf 'good-key = Good\nmissing-key = Here in WT only\n' > shared-ui/locales/main.ftl
expect_rc "pathspec commit with violating file refused" 1 \
  git commit -qm pathspec -- ui/src/features/demo.tsx
if [ "$(git rev-parse HEAD)" = "$BASE" ]; then
  ok "pathspec refusal left HEAD unchanged"
else
  bad "pathspec refusal left HEAD unchanged"
fi

# (2) Staged-good / WT-bad other files must not false-red: bundle key
#     removed in WT only, duplicate FTL in WT only, stale indexes in WT
#     only, VETBAD go file in WT only, BADFMT rs in WT only.
reset_fixture
printf 'export const x = "key:good-key"; // staged edit\n' > ui/src/features/demo.tsx
printf 'good-key = Good\nnew-key = New\n' > shared-ui/locales/main.ftl
printf '# Records\n<!-- staged -->\n' > docs/records/README.md
printf 'package main\n\nvar staged = 1\n' > apps/license-server/main.go
printf 'fn main() {\n    println!("staged");\n}\n' > src/main.rs
git add ui/src/features/demo.tsx shared-ui/locales/main.ftl \
  docs/records/README.md apps/license-server/main.go src/main.rs
# WT-only dirt in OTHER files (another lane's in-flight work):
printf 'good-key = Bagus\ngood-key = Duplikat\n' > shared-ui/locales/main.id.ftl
printf '{"docs":["STALE"]}\n' > docs/index.json
printf 'package main\n\nimport "fmt"\n\n// VETBAD\nfunc other() { fmt.Printf("%%d\\n", "x") }\n' \
  > apps/license-server/other.go
printf 'fn other( ) { } // BADFMT\n' > src/other.rs
# ...and the staged rs file itself dirtied in WT after staging:
printf 'fn main( ) { } // BADFMT in WT only\n' > src/main.rs
expect_rc "staged-good / WT-bad does not false-red" 0 run_hook

# (2b) Migration + orphan git-env proof: tree copies of scripts that shell
#      out to git must still resolve the REAL index. Staged migration is
#      clean, WT copy carries a float column; staged FTL adds a referenced
#      key. Without git env wiring the tree copies refuse (exit 2).
reset_fixture
printf 'CREATE TABLE t (id INTEGER);\nCREATE TABLE u (id INTEGER);\n' \
  > crates/kasirmu-core/migrations/001_init.sql
printf 'good-key = Good\nnew-key = New\n' > shared-ui/locales/main.ftl
git add crates/kasirmu-core/migrations/001_init.sql shared-ui/locales/main.ftl
printf 'CREATE TABLE t (amount REAL);\n' > crates/kasirmu-core/migrations/001_init.sql
expect_rc "staged-good migration/FTL, WT-bad, git env resolves" 0 run_hook

# (3) Staged-bad / WT-good must not false-green, per surface.
reset_fixture
printf 'export const x = "key:missing-key";\n' > ui/src/features/demo.tsx
git add ui/src/features/demo.tsx
printf 'good-key = Good\nmissing-key = Fixed in WT only\n' > shared-ui/locales/main.ftl
expect_rc "staged-bad bundle parity / WT-good refused" 1 run_hook

reset_fixture
printf 'good-key = Good\ngood-key = Dup\n' > shared-ui/locales/main.ftl
git add shared-ui/locales/main.ftl
printf 'good-key = Good\n' > shared-ui/locales/main.ftl
expect_rc "staged-bad FTL dedupe / WT-good refused" 1 run_hook

reset_fixture
printf 'CREATE TABLE t (id INTEGER); -- DRIFTTOKEN\n' \
  > crates/kasirmu-core/migrations/001_init.sql
git add crates/kasirmu-core/migrations/001_init.sql
printf 'CREATE TABLE t (id INTEGER); -- DRIFTTOKEN\n' \
  > crates/kasirmu-core/migrations/init.pg.sql
expect_rc "staged-bad PG drift / WT-good refused" 1 run_hook

reset_fixture
printf 'fn main( ) { } // BADFMT\n' > src/main.rs
git add src/main.rs
printf 'fn main() {}\n' > src/main.rs
expect_rc "staged-bad rustfmt / WT-good refused" 1 run_hook

reset_fixture
printf 'good-key = Good\norphan-key = Orphan\n' > shared-ui/locales/main.ftl
git add shared-ui/locales/main.ftl
printf 'good-key = Good\n' > shared-ui/locales/main.ftl
expect_rc "staged-bad FTL orphan / WT-good refused" 1 run_hook

# Journal line count grades the tree: staged part over the warning line,
# WT copy truncated. Warning only -- hook still passes, but must warn
# with the STAGED count. (Docs/records index fakes stay clean in index.)
reset_fixture
{ printf '# Journal\n'; i=0; while [ "$i" -lt 1904 ]; do printf 'line\n'; i=$((i+1)); done; } \
  > docs/records/journal/JOURNAL-part-99.md
git add docs/records/journal/JOURNAL-part-99.md
printf '# Journal\n' > docs/records/journal/JOURNAL-part-99.md
OUT="$(run_hook 2>&1)"; rc=$?
if [ "$rc" = 0 ]; then ok "journal warning is not a refusal"; else
  bad "journal warning is not a refusal (rc=$rc)"; printf '%s\n' "$OUT" | sed 's/^/          /'
fi
case "$OUT" in
  *"1905 lines"*) ok "journal count graded from commit tree (1905)" ;;
  *) bad "journal count graded from commit tree (1905)"
     printf '%s\n' "$OUT" | sed 's/^/          /' ;;
esac

# Materialization failure fails closed: a trigger fired but the tree
# cannot be built -> refuse, never silently grade the working tree.
reset_fixture
printf 'export const x = "key:good-key"; // staged\n' > ui/src/features/demo.tsx
git add ui/src/features/demo.tsx
expect_rc "materialization failure fails closed" 1 \
  env TMPDIR="$TMP/no-such-dir" bash .githooks/pre-commit

echo
echo "$pass/$((pass+fail)) cases correct"
[ "$fail" -eq 0 ] || { echo "FAIL: pre-commit grades the working tree, not the commit"; exit 1; }
echo "PASS: pre-commit grades the materialized commit tree."
