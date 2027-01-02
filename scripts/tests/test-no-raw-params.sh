#!/usr/bin/env bash
# Prove verify-no-raw-params.sh can still FAIL, and still PASS the shape it must not flag.
#
# WHY THIS EXISTS
# ---------------
# The gate greps for one literal per parameter name -- `store_id: String` and
# `user_id: String` -- inside apps/desktop-tauri/src/commands. Two things can silently
# empty its corpus and leave it printing PASS forever:
#
#   1. a command MOVES out of that directory, or the directory is renamed;
#   2. the parameter TYPE changes shape (UUID, i64, Option<String>) so the literal no
#      longer matches, while the unscoped parameter is still there.
#
# Neither is hypothetical in kind: this project has already shipped a gate that
# exempted every file it scanned, and another whose detector stopped matching after a
# rename. A detector of this shape needs a planted violation to stay honest.
#
# MEASURED 2026-10-23: with a probe file declaring a command that takes
# `store_id: String` and has no `_scoped` twin, the gate reported VIOLATION and
# FAIL: 1. So the detector was alive. Nothing in the tree PINNED that -- this does.
#
# The probe is written into the REAL command directory because that is the tree the
# gate walks. It is removed on every exit path by the trap, and the name is chosen to
# sort first and be obvious in `git status` if a run is killed.
#
# Usage: bash scripts/tests/test-no-raw-params.sh   (from the workspace root)
# Exit 0 = the gate is proven both ways. Non-zero = it is not, and says which way.

set -uo pipefail

cd "$(dirname "$0")/../.." || exit 1

GATE="scripts/verify/verify-no-raw-params.sh"
PROBE_DIR="apps/desktop-tauri/src/commands"
PROBE="$PROBE_DIR/__zz_falsification_probe.rs"

[ -f "$GATE" ] || { echo "FATAL: $GATE not found"; exit 1; }
[ -d "$PROBE_DIR" ] || { echo "FATAL: $PROBE_DIR not found -- the gate corpus is gone"; exit 1; }

cleanup() { rm -f "$PROBE"; }
trap cleanup EXIT
trap 'cleanup; exit 130' INT TERM

fails=0
note() { printf "  %-52s %s\n" "$1" "$2"; }

# ── CASE 1: a real violation MUST fire ─────────────────────────────────────
# A command with `store_id: String` and no `_scoped` twin is exactly the shape
# ADR #7 Phase 4 forbids. If the gate returns 0 here it is deaf.
cat > "$PROBE" <<PROBE_EOF
//! Falsification probe -- written and deleted by scripts/tests/test-no-raw-params.sh.
#[tauri::command]
pub async fn probe_ungated_command(store_id: String) -> Result<(), String> {
    Ok(())
}
PROBE_EOF

set +e
out1=$(bash "$GATE" 2>&1); rc1=$?
set -e

if [ "$rc1" -ne 1 ]; then
  note "a planted violation FIRES" "FAIL (rc=$rc1, want 1)"
  printf "%s\n" "$out1" | tail -5 | sed "s/^/      /"
  echo "      the gate did not fail a real unscoped parameter -- it is deaf in the"
  echo "      direction that matters most."
  fails=$((fails + 1))
elif ! printf "%s" "$out1" | grep -q "VIOLATION in .*__zz_falsification_probe.rs"; then
  note "a planted violation FIRES" "FAIL (rc=1 but the probe is not named)"
  printf "%s\n" "$out1" | tail -5 | sed "s/^/      /"
  echo "      a failure that does not name the file cannot be acted on, and may be"
  echo "      failing for an unrelated reason."
  fails=$((fails + 1))
else
  note "a planted violation FIRES" "ok"
fi

# ── CASE 2: the SAME parameter WITH a _scoped twin must NOT fire ───────────
# This is the backward-compat shape the gate deliberately allows. A gate that fails
# here fails every legitimate deprecation and would be turned off within a day.
cat > "$PROBE" <<PROBE_EOF
//! Falsification probe -- written and deleted by scripts/tests/test-no-raw-params.sh.
#[tauri::command]
pub async fn probe_paired_command(store_id: String) -> Result<(), String> {
    Ok(())
}

#[tauri::command]
pub async fn probe_paired_command_scoped(session_token: String) -> Result<(), String> {
    Ok(())
}
PROBE_EOF

set +e
out2=$(bash "$GATE" 2>&1); rc2=$?
set -e

if [ "$rc2" -ne 0 ]; then
  note "the paired shape stays quiet" "FAIL (rc=$rc2, want 0)"
  printf "%s\n" "$out2" | tail -5 | sed "s/^/      /"
  echo "      a deprecated command with a _scoped twin is ALLOWED; failing it would make"
  echo "      every legitimate deprecation a build break."
  fails=$((fails + 1))
else
  note "the paired shape stays quiet" "ok"
fi

# ── CASE 3: the Option<String> shape MUST fire ─────────────────────────────
# The same raw parameter wrapped in Option is the same ADR #7 regression --
# the caller still names the store -- but it does not contain either literal
# the gate historically grepped for, so it passed silently. The shape is not
# hypothetical: _scoped commands in the tree already take
# `store_id: Option<String>`, so an unscoped twin in that shape is one edit
# away. The probe-named assertion is the discriminating one here: the gate
# may already be red for unrelated violations, and rc alone would not prove
# THIS parameter was seen.
cat > "$PROBE" <<PROBE_EOF
//! Falsification probe -- written and deleted by scripts/tests/test-no-raw-params.sh.
#[tauri::command]
pub async fn probe_optional_command(store_id: Option<String>) -> Result<(), String> {
    Ok(())
}
PROBE_EOF

set +e
out3=$(bash "$GATE" 2>&1); rc3=$?
set -e

if [ "$rc3" -ne 1 ]; then
  note "an Option<String> raw parameter FIRES" "FAIL (rc=$rc3, want 1)"
  printf "%s\n" "$out3" | tail -5 | sed "s/^/      /"
  echo "      an optional raw store_id is still a raw store_id; the gate is deaf"
  echo "      to the type shape the tree already uses in its _scoped commands."
  fails=$((fails + 1))
elif ! printf "%s" "$out3" | grep -q "VIOLATION in .*__zz_falsification_probe.rs"; then
  note "an Option<String> raw parameter FIRES" "FAIL (rc=1 but the probe is not named)"
  printf "%s\n" "$out3" | tail -5 | sed "s/^/      /"
  echo "      the gate failed for some other reason and never saw the optional"
  echo "      parameter -- the Option<String> shape still evades the detector."
  fails=$((fails + 1))
else
  note "an Option<String> raw parameter FIRES" "ok"
fi

# ── CASE 4: a pub(super) legacy seam WITH a _scoped twin must NOT fire ────
# The desktop workspace-assignment seams are cfg(test) `pub(super)` fns that
# refuse; their _scoped twins are the registered commands. An owner
# extractor that only matched bare `pub async fn` resolved them to an
# unknown caller and failed the gate on a paired shape.
cat > "$PROBE" <<PROBE_EOF
//! Falsification probe -- written and deleted by scripts/tests/test-no-raw-params.sh.
pub(super) async fn probe_seam_command(user_id: String) -> Result<(), String> {
    Ok(())
}

#[tauri::command]
pub async fn probe_seam_command_scoped(session_token: String) -> Result<(), String> {
    Ok(())
}
PROBE_EOF

set +e
out4=$(bash "$GATE" 2>&1); rc4=$?
set -e

if [ "$rc4" -ne 0 ]; then
  note "a pub(super) paired seam stays quiet" "FAIL (rc=$rc4, want 0)"
  printf "%s\n" "$out4" | tail -5 | sed "s/^/      /"
  fails=$((fails + 1))
else
  note "a pub(super) paired seam stays quiet" "ok"
fi

# ── CASE 5: a pub(super) fn WITHOUT a twin MUST still fire ────────────────
# Recognising restricted visibility must not become an exemption: the same
# seam shape with no _scoped twin is still a raw parameter.
cat > "$PROBE" <<PROBE_EOF
//! Falsification probe -- written and deleted by scripts/tests/test-no-raw-params.sh.
pub(super) async fn probe_unpaired_seam(user_id: String) -> Result<(), String> {
    Ok(())
}
PROBE_EOF

set +e
out5=$(bash "$GATE" 2>&1); rc5=$?
set -e

if [ "$rc5" -ne 1 ] || ! printf "%s" "$out5" | grep -q "VIOLATION in .*__zz_falsification_probe.rs"; then
  note "a pub(super) unpaired seam FIRES" "FAIL (rc=$rc5, want 1 naming the probe)"
  printf "%s\n" "$out5" | tail -5 | sed "s/^/      /"
  fails=$((fails + 1))
else
  note "a pub(super) unpaired seam FIRES" "ok"
fi

cleanup

if [ "$fails" -ne 0 ]; then
  echo "no-raw-params falsification: $fails case(s) failed." >&2
  exit 1
fi
echo "no-raw-params falsification: all directions proven (fires on raw, optional raw, and unpaired pub(super) parameters, silent on paired shapes)."
exit 0
