#!/usr/bin/env bash
# Asserts scripts/dev/wtree-guard.sh STILL discriminates.
#
# Two defects this file exists to keep closed (register `audit-open-findings.md`,
# entries WGUARD-NOCLAIM-01 and WGUARD-RESTAMP-01, 2026-12-10 round 32, area 8):
#
#   1. `check` printed "wtree-guard: nothing claimed" and exited **0**. The
#      sibling subcommand `verify` treats the IDENTICAL condition as a hard
#      failure (`scripts/dev/wtree-guard.sh:100`), and `check` is the command the
#      TDD and bug-hunt skills name as the last step before every commit — so
#      an agent that skipped `own` got a green verdict from a guard that looked
#      at nothing. That is the TG-1 shape pointed at the repo's own drift
#      guard: verification that reads as coverage and enforces none. It had
#      already been recorded as a green line eight-plus times in
#      `docs/records/journal/JOURNAL-part-9.md` before anyone noticed.
#   2. `own`'s merge branch re-snapshotted every file it was NOT given. Owning a
#      second file rewrote the first file's stamp to its current blob, so a
#      foreign edit that `check` had just reported as DRIFT became "OK / clean"
#      — the exact hazard the script's header says it exists for, erased by an
#      unrelated command.
#
# The verdict is read from the guard's own exit code, never from its message:
# every "it printed the right words but exited 0" pass below is a FAIL. No case
# is skipped because the population is empty — an empty population is the
# defect.
#
# Drives the REAL script against a REAL throwaway repo, exactly as
# scripts/tests/test-typecheck-gate.sh does, because the guard's logic is its git-dir
# state and a fixture would assert nothing about that.
set -u

GUARD_REL="scripts/dev/wtree-guard.sh"
[ -f "$GUARD_REL" ] || { echo "FATAL: $GUARD_REL not found (run from repo root)"; exit 1; }
GUARD="$(pwd)/$GUARD_REL"

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

FAIL=0
expect() { # what, condition (1 = pass)
  if [ "$2" = 1 ]; then echo "      ok   $1"; else echo "      FAIL $1"; FAIL=1; fi
}
fatal() { echo "FATAL: $1"; FAIL=1; }

# Run the guard inside the throwaway repo; echo the exit code.
guard() { ( cd "$TMP" && bash "$GUARD" "$@" >/dev/null 2>&1; echo $? ); }
guard_out() { ( cd "$TMP" && bash "$GUARD" "$@" 2>&1 ); }

newrepo() {
  rm -rf "$TMP"; TMP="$(mktemp -d)"
  ( cd "$TMP" && git init -q . \
    && git config user.email guard@test && git config user.name guard \
    && git config commit.gpgsign false \
    && printf 'v1\n' > a.txt && git add a.txt && git commit -qm init )
}

# ── 0. The subject exists where this test thinks it does ────────────────────
# A relocation detector: if the guard moves, this test names it instead of
# passing over the gap.
echo "anchors (a move here is a FAILURE, not a pass):"
[ -f "$GUARD" ] || fatal "$GUARD_REL missing"
grep -q '^cmd_check()' "$GUARD" || fatal "cmd_check is gone from $GUARD_REL"
grep -q '^cmd_own()' "$GUARD"   || fatal "cmd_own is gone from $GUARD_REL"
grep -q 'nothing claimed' "$GUARD" || fatal "the 'nothing claimed' message moved"

# ── 1. `check` on a repo where nothing was ever claimed ─────────────────────
echo "1. checking with no claim must FAIL, not assert nothing:"
newrepo
rc="$(guard check)"
[ "$rc" = "1" ] && c=1 || c=0
expect "check with no claim exits 1 (got $rc)" $c
msg="$(guard_out check)"
case "$msg" in
  *clean*) c=0 ;;
  *) c=1 ;;
esac
expect "and the message is not the 'clean' verdict" "$c"

# ── 2. `check` after `release` is the same condition ────────────────────────
echo "2. checking after release must FAIL too:"
newrepo
( cd "$TMP" && bash "$GUARD" own a.txt >/dev/null )
( cd "$TMP" && bash "$GUARD" release >/dev/null )
rc="$(guard check)"
[ "$rc" = "1" ] && c=1 || c=0
expect "check after release exits 1 (got $rc)" $c

# ── 3. `status` stays informational: no claim is not an error ───────────────
echo "3. status must still report 'no claim' without failing:"
newrepo
rc="$(guard status)"
[ "$rc" = "0" ] && c=1 || c=0
expect "status with no claim exits 0 (got $rc)" $c
msg="$(guard_out status)"
case "$msg" in
  *"no claim"*) c=1 ;;
  *) c=0 ;;
esac
expect "and says so" "$c"

# ── 4. `verify` with no claim must still fail (the precedent this copies) ────
echo "4. verify with no claim still fails:"
newrepo
rc="$(guard verify)"
[ "$rc" = "1" ] && c=1 || c=0
expect "verify with no claim exits 1 (got $rc)" $c

# ── 5. The control: the guard still catches the drift it exists for ─────────
echo "5. drift, revert and deletion are still caught:"
newrepo
( cd "$TMP" && bash "$GUARD" own a.txt >/dev/null && bash "$GUARD" verify >/dev/null )
printf 'v2\n' > "$TMP/a.txt"
rc="$(guard check)"
[ "$rc" = "1" ] && c=1 || c=0
expect "content changed after the stamp exits 1 (got $rc)" $c

newrepo
printf 'v2\n' > "$TMP/a.txt"             # the agent's in-flight edit, stamped as good
( cd "$TMP" && bash "$GUARD" own a.txt >/dev/null && bash "$GUARD" verify >/dev/null )
( cd "$TMP" && git checkout -- a.txt )   # ...and a checkout silently reverts it to HEAD
rc="$(guard check)"
[ "$rc" = "1" ] && c=1 || c=0
expect "a reverted file exits 1 (got $rc)" $c
msg="$(guard_out check)"
case "$msg" in
  *REVERTED*) c=1 ;;
  *) c=0 ;;
esac
expect "and is reported as REVERTED" "$c"

newrepo
printf 'v2\n' > "$TMP/a.txt"             # in-flight edit, stamped as good
( cd "$TMP" && bash "$GUARD" own a.txt >/dev/null && bash "$GUARD" verify >/dev/null )
rm -f "$TMP/a.txt"                       # and then the file disappears entirely
rc="$(guard check)"
[ "$rc" = "1" ] && c=1 || c=0
expect "a deleted file exits 1 (got $rc)" $c

# ── 6. The control: a verified claim with no drift is still clean ───────────
echo "6. a verified, unchanged claim is still clean:"
newrepo
( cd "$TMP" && bash "$GUARD" own a.txt >/dev/null && bash "$GUARD" verify >/dev/null )
rc="$(guard check)"
[ "$rc" = "0" ] && c=1 || c=0
expect "no drift exits 0 (got $rc)" $c

# ── 7. `own` must PRESERVE a stamp, never re-snapshot a file it was not given
echo "7. owning a second file must not rewrite the first file's stamp:"
newrepo
( cd "$TMP" && bash "$GUARD" own a.txt >/dev/null && bash "$GUARD" verify >/dev/null )
stamp_before="$(awk '$2=="a.txt"{print $3}' "$TMP/.git/oz-wtree-guard")"
# A foreign edit lands on the already-claimed file...
printf 'v2\n' > "$TMP/a.txt"
rc="$(guard check)"
[ "$rc" = "1" ] && c=1 || c=0
expect "the foreign edit is reported as drift first (got $rc)" $c
# ...and then an UNRELATED second own must not launder it into a clean baseline.
printf 'b1\n' > "$TMP/b.txt"
( cd "$TMP" && bash "$GUARD" own b.txt >/dev/null )
stamp_after="$(awk '$2=="a.txt"{print $3}' "$TMP/.git/oz-wtree-guard")"
[ "$stamp_before" = "$stamp_after" ] && c=1 || c=0
expect "a.txt's stamp is unchanged by owning b.txt ($stamp_before vs $stamp_after)" $c
rc="$(guard check)"
[ "$rc" = "1" ] && c=1 || c=0
expect "so the foreign edit is still drift (got $rc)" $c
msg="$(guard_out check)"
case "$msg" in
  *DRIFT*a.txt*|*OK*a.txt*) c=1 ;;
  *) c=0 ;;
esac
# Only 'clean' would be the laundering; DRIFT or REVERTED both name the file.
case "$(guard_out check)" in
  *clean*) c=0 ;;
  *) c=1 ;;
esac
expect "and the verdict is not 'clean'" "$c"

# ── 8. A second own of the SAME file still re-claims it (the merge's job) ───
echo "8. owning an already-claimed file still refreshes it and the others survive:"
newrepo
( cd "$TMP" && bash "$GUARD" own a.txt >/dev/null && bash "$GUARD" verify >/dev/null )
printf 'b1\n' > "$TMP/b.txt"
( cd "$TMP" && bash "$GUARD" own b.txt >/dev/null && bash "$GUARD" verify >/dev/null )
( cd "$TMP" && bash "$GUARD" own b.txt >/dev/null )
rc="$(guard check)"
[ "$rc" = "0" ] && c=1 || c=0
expect "re-owning a file you already hold exits 0 (got $rc)" $c
listed="$(awk '$1=="FILE"{print $2}' "$TMP/.git/oz-wtree-guard" | sort | tr '\n' ' ')"
[ "$listed" = "a.txt b.txt " ] && c=1 || c=0
expect "both files are still claimed ($listed)" $c

echo
if [ "$FAIL" = "1" ]; then
  echo "WTREE-GUARD TEST: FAIL"
  exit 1
fi
echo "WTREE-GUARD TEST: PASS"
exit 0