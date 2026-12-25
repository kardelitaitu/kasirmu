#!/usr/bin/env bats
#
# Test: check2-version-placeholder.bats
#
# Pins Check 2's (crate inventory) handling of a version-placeholder
# artifact filename. The android-apk-build skill names the Gradle-renamed
# APK with a placeholder version segment: the product stem, then `-v`,
# then the placeholder, then `-universal-release.apk`. Check 2 extracted
# claimed crates with `grep -oE 'kasirmu-[a-z-]+'`, which stops at the
# placeholder's `<` and yields the truncated stem ending in `-v` — then
# reported that truncation as a crate "missing in workspace". It is not a
# crate claim at all: `-v<...>` is a version marker in a filename
# template, and the skill text is accurate as written.
#
# The exclusion must stay NARROW, or it becomes a hole in the check: only
# a `-v` segment immediately followed by a `<...>` placeholder is a
# version template. A standalone token ending in `-v` is still a crate
# claim and must fire, and a placeholder suffix after a genuinely missing
# crate name must not hide that name. All three directions are pinned
# here; a fix that simply allow-lists the truncated token passes case 1
# and fails case 2.
#
# The probe lives in its own skill directory and is removed in teardown;
# no tracked file is ever touched (same contract as
# crate-prefix-allowlist.bats). Assertions match whole finding lines, so
# a longer missing-crate name that merely starts with the truncated token
# cannot satisfy or defeat them by substring.

setup() {
  PROJECT_ROOT="$(cd "$(dirname "$BATS_TEST_FILENAME")/../../../.." && pwd)"
  cd "$PROJECT_ROOT"
  PROBE_DIR="$PROJECT_ROOT/.agents/skills/__crate_probe__"
  PROBE="$PROBE_DIR/SKILL.md"
}

teardown() {
  rm -rf "$PROBE_DIR"
  rm -f "$PROJECT_ROOT/skill-drift-report.md"
}

write_probe() {
  mkdir -p "$PROBE_DIR"
  cat > "$PROBE" <<'PROBE_EOF'
---
name: __crate_probe__
description: temporary crate-inventory fixture
---

PROBE_EOF
  printf '%s\n' "$1" >> "$PROBE"
}

@test "crates: version-placeholder artifact filename is not a crate claim, a missing crate beside it still fires" {
  write_probe 'Artifact: `kasirmu-v<v>-universal-release.apk`. Missing crate: `kasirmu-nonexistent-probe`.'
  run bash "$PROJECT_ROOT/.agents/skills/skill-drift-guard/scripts/detect.sh" \
      --check=crates
  [ "$status" -ne 0 ]
  printf '%s\n' "$output" | grep -qx 'missing in workspace: kasirmu-nonexistent-probe'
  ! printf '%s\n' "$output" | grep -qx 'missing in workspace: kasirmu-v'
}

@test "crates: a standalone token ending in -v is still a crate claim and fires" {
  write_probe 'A crate named `kasirmu-v` is claimed here.'
  run bash "$PROJECT_ROOT/.agents/skills/skill-drift-guard/scripts/detect.sh" \
      --check=crates
  [ "$status" -ne 0 ]
  printf '%s\n' "$output" | grep -qx 'missing in workspace: kasirmu-v'
}

@test "crates: a placeholder suffix does not hide a genuinely missing crate" {
  write_probe 'Artifact: `kasirmu-nonexistent-probe-<v>.apk`.'
  run bash "$PROJECT_ROOT/.agents/skills/skill-drift-guard/scripts/detect.sh" \
      --check=crates
  [ "$status" -ne 0 ]
  printf '%s\n' "$output" | grep -qx 'missing in workspace: kasirmu-nonexistent-probe'
}
