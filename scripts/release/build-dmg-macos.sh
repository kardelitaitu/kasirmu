#!/usr/bin/env bash
# scripts/release/build-dmg-macos.sh
#
# Build the kasir.mu macOS desktop installer (DMG) on this machine, and VERIFY
# the produced artifact instead of trusting the exit code.
#
# WHY THIS SCRIPT EXISTS (measured 2026-12-14 on macOS 26.5, Apple M4 Pro):
#
#   `cargo tauri build --bundles dmg` fails at the very last step, after the
#   app has already compiled successfully, with:
#
#     error running bundle_dmg.sh: ... Finder got an error: AppleEvent timed
#     out. (-1712) / Failed running AppleScript
#
#   tauri's vendored create-dmg prettifies the DMG with Finder AppleScript
#   (icon positions, background picture, window size). That AppleEvent requires
#   the calling process to hold the macOS Automation permission for Finder, and
#   a terminal/harness process cannot answer the TCC prompt. Measured: a bare
#   `osascript -e 'tell application "Finder" to get name of startup disk'` never
#   returns either, so this is host-level, not project-level.
#
#   The bundler itself documents the escape hatch: it passes --skip-jenkins to
#   create-dmg whenever the CI env var is set (opt-out: TAURI_BUNDLER_DMG_IGNORE_CI).
#   --skip-jenkins skips ONLY the Finder cosmetics - the .app is still built,
#   signed as configured, and wrapped in a mountable, Applications-symlinked
#   DMG; the window just has no custom icon layout or background.
#
#   So CI=1 is not a hack around a broken build, it is the bundler's own
#   non-interactive path. The cost is cosmetic and is stated at the end of the
#   run so nobody wonders why the DMG window looks plain.
#
# WHAT THIS SCRIPT DOES NOT DO
#
#   It does not sign with a Developer ID, and it does not notarize, UNLESS the
#   caller exports APPLE_* credentials as described below. (CI's release.yml
#   now wires those secrets through its "Configure macOS code signing" step;
#   with none set it still produces the same ad-hoc build.) An ad-hoc/linker-signed .app is produced,
#   which macOS quarantines on download: the user must right-click -> Open, or
#   run `xattr -dr com.apple.quarantine`. To sign for real, export
#   APPLE_SIGNING_IDENTITY (plus APPLE_CERTIFICATE and APPLE_CERTIFICATE_PASSWORD
#   on CI) and tauri uses it; notarization additionally needs APPLE_ID +
#   APPLE_PASSWORD + APPLE_TEAM_ID, or the APPLE_API_KEY trio.
#
# UPDATER ARTIFACTS (bundle list + signing key)
#
#   apps/desktop-tauri/tauri.conf.json commits createUpdaterArtifacts: true, so
#   the macOS build archives the .app into the updater payload (*.app.tar.gz)
#   and signs it with TAURI_SIGNING_PRIVATE_KEY. That only happens when the
#   bundle list includes `app`: a Dmg target alone builds the .app but never
#   adds PackageType::MacOsBundle, so `--bundles dmg` emits a DMG and NO
#   updater payload at all. This script therefore passes --bundles app,dmg,
#   the same list release.yml uses, and fails closed before compiling when the
#   signing key is missing (wrap the seed with scripts/release/updater-key-from-seed.py).
#   Pass --skip-updater-signing to build a DMG-only local copy with
#   createUpdaterArtifacts disabled instead.
#
# USAGE
#   bash scripts/release/build-dmg-macos.sh
#   bash scripts/release/build-dmg-macos.sh --skip-frontend          # reuse existing ui/dist
#   bash scripts/release/build-dmg-macos.sh --skip-updater-signing   # DMG only, no updater payload
#   bash scripts/release/build-dmg-macos.sh --target universal-apple-darwin
#   bash scripts/release/build-dmg-macos.sh --no-verify              # skip the DMG checks
#
# EXIT CODES
#   0 = DMG built (and verified, unless --no-verify)
#   1 = a preflight check or the build itself failed
#   2 = the DMG was built but a verification check failed
#
# Bash 3.2 compatible on purpose (AGENTS.md section 5): no mapfile, no
# associative arrays, no case-modifying parameter expansion.

set -euo pipefail

# Put the toolchain on PATH FIRST. The login PATH does not always carry cargo
# (measured 2026-12-14 in this harness: /opt/homebrew/bin was there, rustup
# shims and ~/.cargo/bin were not), and .cargo/config.toml sets
# rustc-wrapper = "sccache", so a PATH miss reads as "cargo: command not found".
DAY_PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:/opt/homebrew/bin:$PATH"
export PATH="$DAY_PATH"

# Resolve the host triple from RUSTC, not from uname -m. Under Rosetta (and in
# this harness's shell) uname -m reports x86_64 on an Apple Silicon machine,
# which would ask rustup for a target the machine does not need and does not
# have - measured 2026-12-14: uname -m = x86_64, rustc -vV host =
# aarch64-apple-darwin, rustup targets = aarch64-apple-darwin only, so a
# uname-derived default failed its own preflight.
HOST_TRIPLE=""
if command -v rustc >/dev/null 2>&1; then
  HOST_TRIPLE="$(rustc -vV 2>/dev/null | sed -n 's/^host: //p')"
fi
if [ -z "$HOST_TRIPLE" ]; then
  HOST_TRIPLE="$(uname -m)-apple-darwin"
fi

TARGET="$HOST_TRIPLE"
SKIP_FRONTEND=0
SKIP_UPDATER_SIGNING=0
VERIFY=1

usage() {
  sed -n '2,/^set -euo pipefail/p' "$0" | sed '$d' | sed 's/^# \{0,1\}//'
  exit 0
}

while [ $# -gt 0 ]; do
  case "$1" in
    --skip-frontend) SKIP_FRONTEND=1 ;;
    --skip-updater-signing) SKIP_UPDATER_SIGNING=1 ;;
    --no-verify)     VERIFY=0 ;;
    --target)        shift; TARGET="${1:?--target needs a value}" ;;
    -h|--help)       usage ;;
    *) printf 'Unknown option: %s (try --help)\n' "$1" >&2; exit 1 ;;
  esac
  shift
done

ok()   { printf '  [ok]   %s\n' "$*"; }
bad()  { printf '  [FAIL] %s\n' "$*" >&2; }
warn() { printf '  [warn] %s\n' "$*"; }

# ── 0. Location ───────────────────────────────────────────────────────────────
# AGENTS.md: never hardcode the checkout root.
ROOT="$(git rev-parse --show-toplevel 2>/dev/null || true)"
if [ -z "$ROOT" ]; then
  ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
fi
APP_DIR="$ROOT/apps/desktop-tauri"
if [ ! -f "$APP_DIR/tauri.conf.json" ]; then
  bad "not a kasir.mu checkout: $APP_DIR/tauri.conf.json is missing"
  exit 1
fi


printf '== kasir.mu macOS DMG build ==\n'
printf '   root:   %s\n' "$ROOT"
printf '   target: %s\n\n' "$TARGET"

# ── 1. Preflight ──────────────────────────────────────────────────────────────
printf 'Preflight:\n'
PREFLIGHT_FAILED=0

if [ "$(uname -s)" != "Darwin" ]; then
  bad "this script builds a macOS DMG and only runs on macOS (uname -s = $(uname -s))"
  PREFLIGHT_FAILED=1
else
  ok "macOS $(sw_vers -productVersion) on ${HOST_TRIPLE%%-*}"
fi

if command -v cargo >/dev/null 2>&1; then
  ok "cargo $(cargo --version | awk '{print $2}') ($(command -v cargo))"
else
  bad "cargo not on PATH - run scripts/dev/setup-mac.sh, or add ~/.cargo/bin to PATH"
  PREFLIGHT_FAILED=1
fi

if command -v rustup >/dev/null 2>&1; then
  ok "rustup $(rustup --version 2>/dev/null | head -1 | awk '{print $2}')"
else
  bad "rustup not on PATH - rust-toolchain.toml pins 1.98.1 and cargo cannot honour it without rustup"
  PREFLIGHT_FAILED=1
fi

if command -v rustup >/dev/null 2>&1; then
  case "$TARGET" in
    universal-apple-darwin)
      MISSING=""
      for t in aarch64-apple-darwin x86_64-apple-darwin; do
        rustup target list --installed | grep -qx "$t" || MISSING="$MISSING $t"
      done
      if [ -n "$MISSING" ]; then
        bad "universal build needs both Apple targets; missing:$MISSING
           Fix: rustup target add x86_64-apple-darwin aarch64-apple-darwin"
        PREFLIGHT_FAILED=1
      else
        ok "universal: both aarch64- and x86_64-apple-darwin installed"
      fi
      ;;
    *)
      if rustup target list --installed | grep -qx "$TARGET"; then
        ok "rust target $TARGET installed"
      else
        bad "rust target $TARGET is not installed
           Fix: rustup target add $TARGET"
        PREFLIGHT_FAILED=1
      fi
      ;;
  esac
fi

if command -v cargo-tauri >/dev/null 2>&1; then
  ok "cargo-tauri $(cargo tauri --version 2>/dev/null | awk '{print $2}')"
else
  bad "cargo-tauri not found
         Fix: cargo install tauri-cli --version '^2' --locked"
  PREFLIGHT_FAILED=1
fi

# .cargo/config.toml pins rustc-wrapper = "sccache"; without the binary every
# cargo invocation in this repo fails, so this is fatal, not a warning.
if command -v sccache >/dev/null 2>&1; then
  ok "sccache $(sccache --version | awk '{print $2}') (required by .cargo/config.toml)"
else
  bad "sccache not found - .cargo/config.toml sets rustc-wrapper = sccache, so cargo cannot compile
         Fix: brew install sccache"
  PREFLIGHT_FAILED=1
fi

if xcode-select -p >/dev/null 2>&1; then
  ok "Xcode tools: $(xcode-select -p)"
else
  bad "no Xcode command line tools
         Fix: xcode-select --install"
  PREFLIGHT_FAILED=1
fi

if command -v node >/dev/null 2>&1; then
  ok "node $(node --version)"
else
  bad "node not found - the Tauri beforeBuildCommand runs the UI build"
  PREFLIGHT_FAILED=1
fi

if [ -d "$ROOT/ui/node_modules" ]; then
  ok "ui/node_modules present"
else
  bad "ui/node_modules is missing
         Fix: cd ui && npm ci --no-audit --no-fund"
  PREFLIGHT_FAILED=1
fi

if [ "$SKIP_UPDATER_SIGNING" -eq 1 ]; then
  warn "updater artifact signing skipped (--skip-updater-signing): DMG-only build"
elif [ -z "${TAURI_SIGNING_PRIVATE_KEY:-}" ]; then
  bad "TAURI_SIGNING_PRIVATE_KEY is not set
         The committed bundle.createUpdaterArtifacts: true makes the macOS build
         archive and sign the updater payload, and the bundler fails without the
         key. Set it (wrap the Ed25519 seed with:
           python scripts/release/updater-key-from-seed.py --pubkey-file kasirmu-updater.key.pub --out /tmp/tauri-updater.key
         then export TAURI_SIGNING_PRIVATE_KEY=\"\$(cat /tmp/tauri-updater.key)\"),
         or pass --skip-updater-signing for a DMG-only build."
  PREFLIGHT_FAILED=1
else
  ok "TAURI_SIGNING_PRIVATE_KEY is set (updater payload will be signed)"
fi

if [ "$PREFLIGHT_FAILED" -ne 0 ]; then
  printf '\nPreflight FAILED - fix the [FAIL] lines above, then re-run.\n' >&2
  exit 1
fi

# ── 2. Signing posture (reported, never assumed) ──────────────────────────────
printf '\nSigning:\n'
if [ -n "${APPLE_SIGNING_IDENTITY:-}" ]; then
  ok "APPLE_SIGNING_IDENTITY=$APPLE_SIGNING_IDENTITY (signing enabled)"
else
  IDENT_COUNT="$(security find-identity -v -p codesigning 2>/dev/null | grep -c 'Developer ID Application' || true)"
  if [ "${IDENT_COUNT:-0}" -gt 0 ]; then
    warn "no APPLE_SIGNING_IDENTITY set, but $IDENT_COUNT 'Developer ID Application' identity/ies exist in the keychain."
    printf '         Export the one you want, e.g.:\n'
    printf '           export APPLE_SIGNING_IDENTITY="Developer ID Application: <NAME> (<TEAMID>)"\n'
  else
    warn "no Developer ID identity and no APPLE_SIGNING_IDENTITY - the .app will be ad-hoc signed."
    printf '         Consequence: a downloaded DMG is quarantined; the user must right-click -> Open,\n'
    printf '         or run: xattr -dr com.apple.quarantine /Applications/kasir.mu.app\n'
    printf '         Notarization additionally needs APPLE_ID + APPLE_PASSWORD + APPLE_TEAM_ID,\n'
    printf '         or APPLE_API_KEY + APPLE_API_ISSUER + APPLE_API_KEY_PATH.\n'
  fi
fi

# ── 3. Build ──────────────────────────────────────────────────────────────────
printf '\nBuild:\n'
# The one line that matters: CI=1 makes tauri's own bundler pass --skip-jenkins
# to create-dmg, skipping the Finder AppleEvent that hangs without Automation
# permission. TAURI_BUNDLER_DMG_IGNORE_CI is honoured deliberately - if an
# operator set it, their build needs the cosmetics and this script should say so
# rather than silently produce a plain DMG.
if [ -n "${TAURI_BUNDLER_DMG_IGNORE_CI:-}" ]; then
  bad "TAURI_BUNDLER_DMG_IGNORE_CI is set, which disables the non-interactive DMG path.
         Unset it (unset TAURI_BUNDLER_DMG_IGNORE_CI) or expect the Finder AppleEvent timeout."
  exit 1
fi
# CI must be the literal "true": tauri's clap parser maps the env var onto a
# --ci flag whose only accepted values are true/false, so the common CI=1 shell
# convention aborts the build with
#   error: invalid value '1' for '--ci' [possible values: true, false]
export CI=true
# Per-run temp dir: tauri's own build-server state has collided between
# concurrent runs on a shared TMP.
BUILD_TMP="$ROOT/target/dmg-tmp"
mkdir -p "$BUILD_TMP"
export TMP="$BUILD_TMP"
export TEMP="$BUILD_TMP"
export TMPDIR="$BUILD_TMP"

# app,dmg -- "app" makes the bundler archive+sign the updater payload; see the
# UPDATER ARTIFACTS note at the top of this file.
TAURI_ARGS="build --bundles app,dmg --target $TARGET"
if [ "$SKIP_FRONTEND" -eq 1 ]; then
  TAURI_ARGS="$TAURI_ARGS -c {\"build\":{\"beforeBuildCommand\":null}}"
fi
if [ "$SKIP_UPDATER_SIGNING" -eq 1 ]; then
  TAURI_ARGS="$TAURI_ARGS -c {\"bundle\":{\"createUpdaterArtifacts\":false}}"
fi

printf '  $ cd apps/desktop-tauri && cargo tauri %s\n\n' "$TAURI_ARGS"
# shellcheck disable=SC2086  # deliberate word splitting of TAURI_ARGS
if ! ( cd "$APP_DIR" && cargo tauri $TAURI_ARGS ); then
  printf '\nBuild FAILED - see the cargo/tauri output above.\n' >&2
  exit 1
fi

# ── 4. Locate and verify the artifact ────────────────────────────────────────
printf '\nArtifact:\n'
# Both layouts are real: tauri writes under target/<triple>/release/bundle when
# --target is passed explicitly (which this script always does), while an earlier
# plain build leaves an artifact under target/release/bundle. Search the
# explicit-target path FIRST and fall back, so the file verified is always the
# one this run produced - measured 2026-12-14: a host-triple comparison here
# chose the stale target/release copy and verified the previous build.
CANDIDATE_DIRS="$ROOT/target/$TARGET/release/bundle"
if [ "$TARGET" = "$HOST_TRIPLE" ]; then
  CANDIDATE_DIRS="$CANDIDATE_DIRS $ROOT/target/release/bundle"
fi

# Newest file matching "$1"/*."$2" by mtime, without a pipe.
# `ls -t ... | head -1` dies with SIGPIPE (141) once a directory holds
# enough matches that `ls` writes after `head` has exited; this script runs
# under `set -euo pipefail`, so the assignment dies with the shell. A glob loop
# is Bash 3.2 compatible and never spawns a pipeline.
newest_matching() {
  local dir="$1" suffix="$2" newest="" f
  for f in "$dir"/*."$suffix"; do
    [ -f "$f" ] || continue
    if [ -z "$newest" ] || [ "$f" -nt "$newest" ]; then
      newest="$f"
    fi
  done
  printf '%s' "$newest"
}

DMG=""
BUNDLE_DIR=""
for d in $CANDIDATE_DIRS; do
  CAND="$(newest_matching "$d/dmg" dmg)"
  if [ -n "$CAND" ] && [ -f "$CAND" ]; then
    DMG="$CAND"
    BUNDLE_DIR="$d"
    break
  fi
done
DMG_SIZE="$(du -h "$DMG" | awk '{print $1}')"
DMG_SHA="$(shasum -a 256 "$DMG" | awk '{print $1}')"
ok "$DMG ($DMG_SIZE)"
printf '   sha256: %s\n' "$DMG_SHA"

if [ "$SKIP_UPDATER_SIGNING" -eq 1 ]; then
  printf '   (updater payload skipped: --skip-updater-signing)\n'
else
  # `*.app.tar.gz` has a compound suffix, so spell out the loop rather than
  # call newest_matching (which appends a single `$suffix`).
  UPDATER_PAYLOAD=""
  for f in "$BUNDLE_DIR"/macos/*.app.tar.gz; do
    [ -f "$f" ] || continue
    if [ -z "$UPDATER_PAYLOAD" ] || [ "$f" -nt "$UPDATER_PAYLOAD" ]; then
      UPDATER_PAYLOAD="$f"
    fi
  done
  if [ -z "$UPDATER_PAYLOAD" ] || [ ! -f "$UPDATER_PAYLOAD" ] || [ ! -f "$UPDATER_PAYLOAD.sig" ]; then
    bad "the DMG was built but the signed macOS updater payload (*.app.tar.gz + .sig) is missing under $BUNDLE_DIR/macos
         The build promises an updater payload; do not ship this DMG as a release artifact."
    exit 2
  fi
  UPDATER_SIZE="$(du -h "$UPDATER_PAYLOAD" | awk '{print $1}')"
  UPDATER_SHA="$(shasum -a 256 "$UPDATER_PAYLOAD" | awk '{print $1}')"
  ok "$UPDATER_PAYLOAD ($UPDATER_SIZE)"
  printf '   sha256: %s\n' "$UPDATER_SHA"
  printf '   signature: %s\n' "$UPDATER_PAYLOAD.sig"
fi

if [ "$VERIFY" -eq 0 ]; then
  printf '\n(--no-verify: skipped the mount/plist/spctl checks)\n'
  printf '\nDone.\n'
  exit 0
fi

printf '\nVerify:\n'
VERIFY_FAILED=0

if hdiutil verify "$DMG" >/tmp/kasir-dmg-verify.$$ 2>&1; then
  ok "hdiutil verify: checksum VALID"
else
  bad "hdiutil verify failed:"
  sed 's/^/           /' /tmp/kasir-dmg-verify.$$ >&2
  VERIFY_FAILED=1
fi
rm -f /tmp/kasir-dmg-verify.$$

MOUNT="$(mktemp -d "${TMPDIR:-/tmp}/kasir-dmg.XXXXXX")"
cleanup() {
  hdiutil detach "$MOUNT" -quiet >/dev/null 2>&1 || true
  rmdir "$MOUNT" 2>/dev/null || true
}
trap cleanup EXIT

if hdiutil attach "$DMG" -mountpoint "$MOUNT" -nobrowse -quiet >/dev/null 2>&1; then
  APP="$(find "$MOUNT" -maxdepth 1 -name 'kasir.mu.app' -print -quit 2>/dev/null || true)"
  if [ -z "$APP" ]; then
    APP="$(find "$MOUNT" -maxdepth 1 -name '*.app' -print -quit 2>/dev/null || true)"
  fi
  if [ -z "$APP" ]; then
    bad "the DMG mounts but contains no .app"
    VERIFY_FAILED=1
  else
    ok "mounts with $(basename "$APP")"
    PLIST="$APP/Contents/Info.plist"
    APP_ID="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$PLIST" 2>/dev/null || echo '?')"
    APP_VER="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$PLIST" 2>/dev/null || echo '?')"
    CONF_VER="$(node -e "console.log(require('$APP_DIR/tauri.conf.json').version)" 2>/dev/null || echo '?')"
    if [ "$APP_ID" = "mu.kasir.app" ]; then
      ok "bundle id $APP_ID"
    else
      bad "bundle id is '$APP_ID', expected mu.kasir.app"
      VERIFY_FAILED=1
    fi
    if [ "$APP_VER" = "$CONF_VER" ]; then
      ok "version $APP_VER matches tauri.conf.json"
    else
      bad "DMG version '$APP_VER' != tauri.conf.json '$CONF_VER'"
      VERIFY_FAILED=1
    fi

    if [ -L "$MOUNT/Applications" ]; then
      ok "Applications symlink present (drag-to-install works)"
    else
      warn "no Applications symlink in the DMG"
    fi

    ARCH=""
    for exe in "$APP"/Contents/MacOS/*; do
      [ -f "$exe" ] || continue
      ARCH="$(file -b "$exe" 2>/dev/null || true)"
      break
    done
    ok "executable arch: $ARCH"

    SIG="$(codesign -dv "$APP" 2>&1 | sed -n 's/^Signature=//p')"
    if [ "$SIG" = "adhoc" ] || [ -z "$SIG" ]; then
      warn "ad-hoc signed - Gatekeeper blocks a QUARANTINED copy (release.yml builds the same way)"
    else
      ok "signed ($SIG)"
    fi

    if spctl -a -vv "$APP" >/dev/null 2>&1; then
      ok "spctl: accepted by Gatekeeper"
    else
      warn "spctl: rejected (expected without a Developer ID + notarization ticket)"
    fi
  fi
  cleanup
  trap - EXIT
else
  bad "the DMG built but does not mount - do not ship it"
  VERIFY_FAILED=1
fi

printf '\n'
if [ "$VERIFY_FAILED" -ne 0 ]; then
  printf 'VERIFY FAILED - the artifact exists but did not pass the checks above.\n' >&2
  exit 2
fi
printf 'Done: %s\n' "$DMG"
printf 'Note: the DMG window has no custom icon layout or background - tauri skipped\n'
printf '      the Finder cosmetics because no Automation permission is available.\n'
exit 0
