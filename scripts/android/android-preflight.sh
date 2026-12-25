#!/usr/bin/env bash
# scripts/android/android-preflight.sh
#
# Preflight guard for the Android tablet build (apps/mobile-tauri). Fails fast,
# with the exact remediation, on the environment traps documented in
# apps/mobile-tauri/AGENTS.md and .agents/skills/android-apk-build/SKILL.md:
#
#   1. PATHEXT unset in Git Bash          -> tauri CLI dies in ~2 s
#   2. Gradle JVM not JDK 21              -> buildSrc config dies on the
#      (Android Studio's JBR tracks        `JavaVersion.parse` of the raw
#      the newest JDK, measured 25.0.3)    version string
#   3. ANDROID_HOME / ANDROID_NDK_HOME unset or missing
#   4. aarch64-linux-android rust target missing; cargo-ndk absent
#   5. CARGO_BUILD_JOBS capped (user scope or process) -> ~10x slower builds
#   6. shared %TEMP% in use               -> WebSocket RPC race between
#      concurrent `cargo tauri android` invocations (advisory)
#
# Precedence note (matches Gradle): `org.gradle.java.home` in
# ~/.gradle/gradle.properties WINS over JAVA_HOME. The check therefore
# validates the pin when present and only falls back to JAVA_HOME when the
# pin is absent; a wrong JAVA_HOME with a valid pin is a warning, not a
# failure, because Gradle never sees it.
#
# Usage (macOS or Git Bash on Windows — never WSL):
#   bash scripts/android/android-preflight.sh
#   bash scripts/android/android-preflight.sh -- cargo tauri android build --apk
#   or from PowerShell:
#   & 'C:\Program Files\Git\bin\bash.exe' -c 'bash scripts/android/android-preflight.sh'
# On macOS, unset Android variables are resolved from the installed JDK 21,
# Android SDK, and the CI-pinned NDK 30.0.14904198. Explicit values win.
# A project-local sdk.dir in gen/android/local.properties is authoritative;
# if invalid, preflight fails rather than choosing a conflicting SDK.
# Use `-- <command> [args...]` to run a build in the discovered environment;
# values cannot be exported back to a parent shell that ran this script.
#
# Exit codes: 0 = all fatal checks passed (warnings may exist), 1 = fatal.
set -o pipefail

if [ "$#" -gt 0 ] && { [ "$1" != "--" ] || [ "$#" -lt 2 ]; }; then
  printf 'Usage: %s [-- <command> [args...]]\n' "$0" >&2
  exit 2
fi

FAILED=0

fail() { printf 'FAIL: %s\n\n' "$*"; FAILED=1; }
warn() { printf 'WARN: %s\n' "$*"; }
ok()   { printf 'ok:   %s\n' "$*"; }
note() { printf 'note: %s\n' "$*"; }

# Normalize a Windows path for use inside Git Bash (no-op elsewhere).
to_unix() {
  if command -v cygpath >/dev/null 2>&1; then
    cygpath -u "$1" 2>/dev/null || printf '%s' "$1"
  else
    printf '%s' "$1"
  fi
}

# java_major <java-home>  -> prints the major version ("21") or "" if the
# home does not contain a runnable java. Reads stderr on purpose: java
# -version reports its version there.
java_major() {
  local home cand
  home="$(to_unix "$1")"
  for cand in "$home/bin/java" "$home/bin/java.exe"; do
    if [ -e "$cand" ]; then
      local out v
      out="$("$cand" -version 2>&1)" || { printf ''; return; }
      v="$(printf '%s\n' "$out" | sed -n 's/.*version "\([0-9][0-9]*\)\..*/\1/p' | head -n 1)"
      printf '%s' "$v"
      return
    fi
  done
  printf ''
}

is_macos() {
  [ "$(uname -s 2>/dev/null)" = "Darwin" ]
}

# Discover a JDK 21 only when JAVA_HOME is unset. Never mask an explicitly
# configured but invalid path with a machine-specific fallback.
mac_jdk21() {
  local candidate
  if [ -x /usr/libexec/java_home ]; then
    candidate="$(/usr/libexec/java_home -v 21 2>/dev/null || true)"
    if [ -n "$candidate" ] && [ "$(java_major "$candidate")" = "21" ]; then
      printf '%s' "$candidate"
      return 0
    fi
  fi
  for candidate in \
    /opt/homebrew/opt/openjdk@21/libexec/openjdk.jdk/Contents/Home \
    /usr/local/opt/openjdk@21/libexec/openjdk.jdk/Contents/Home; do
    if [ -d "$candidate" ] && [ "$(java_major "$candidate")" = "21" ]; then
      printf '%s' "$candidate"
      return 0
    fi
  done
  return 1
}

sdk_has_android_prereqs() {
  [ -x "$1/platform-tools/adb" ] \
    && [ -f "$1/platforms/android-36/source.properties" ] \
    && [ -f "$1/ndk/30.0.14904198/source.properties" ] \
    && [ -d "$1/ndk/30.0.14904198/toolchains/llvm/prebuilt" ]
}

# Resolve a project-local sdk.dir exactly as Gradle does: absolute values are
# used directly; relative values are rooted at gen/android/. A configured but
# invalid path is an error, not permission to choose a different SDK.
mac_local_android_sdk() {
  local repo_root local_properties sdk_dir
  repo_root="$(cd -- "$(dirname -- "$0")/../.." && pwd)"
  local_properties="$repo_root/apps/mobile-tauri/gen/android/local.properties"
  [ -f "$local_properties" ] || return 1
  sdk_dir="$(sed -n 's/^[[:space:]]*sdk\.dir[[:space:]]*=[[:space:]]*//p' "$local_properties" \
    | head -n 1 | tr -d '\r' | sed 's/\\\\/\\/g;s/\\ / /g')"
  [ -n "$sdk_dir" ] || return 1
  sdk_dir="$(to_unix "$sdk_dir")"
  case "$sdk_dir" in
    /*) ;;
    *) sdk_dir="$repo_root/apps/mobile-tauri/gen/android/$sdk_dir" ;;
  esac
  if [[ "$sdk_dir" == /* ]] && sdk_has_android_prereqs "$sdk_dir"; then
    printf '%s' "$sdk_dir"
    return 0
  fi
  printf 'Invalid sdk.dir in %s: %s\n' "$local_properties" "$sdk_dir"
  return 3
}

# Discover a single SDK only when neither SDK environment variable is set.
# The project-local sdk.dir wins; otherwise require the conventional macOS SDK
# or one unambiguous /Volumes/*/sdk install.
mac_android_sdk() {
  local repo_root candidate sdk_dir local_rc
  local -a candidates=()
  if sdk_dir="$(mac_local_android_sdk)"; then
    printf '%s' "$sdk_dir"
    return 0
  else
    local_rc=$?
    if [ "$local_rc" -eq 3 ]; then
      printf '%s' "$sdk_dir"
      return 3
    fi
  fi
  if sdk_has_android_prereqs "$HOME/Library/Android/sdk"; then
    printf '%s' "$HOME/Library/Android/sdk"
    return 0
  fi
  for candidate in /Volumes/*/sdk; do
    [ -d "$candidate" ] || continue
    sdk_has_android_prereqs "$candidate" || continue
    candidates+=("$candidate")
  done
  if [ "${#candidates[@]}" -eq 1 ]; then
    printf '%s' "${candidates[0]}"
    return 0
  fi
  if [ "${#candidates[@]}" -gt 1 ]; then
    printf '%s\n' "${candidates[@]}"
    return 2
  fi
  return 1
}

printf '== Android build preflight ==\n\n'

# Fill only unset values for this preflight process; explicit configuration
# remains authoritative. These values are not exported back to the caller.
if is_macos; then
  # Non-login shells may omit Homebrew and rustup's shim directories. Add only
  # known local tool locations to this process so the existing prerequisite
  # checks can see the same rustup/cargo-ndk installed for the login shell.
  TOOL_PATH=""
  for TOOL_DIR in /opt/homebrew/bin "$HOME/.cargo/bin" /usr/local/bin \
    /opt/homebrew/opt/rustup/bin /usr/local/opt/rustup/bin; do
    if [ -d "$TOOL_DIR" ] && [[ ":$PATH:$TOOL_PATH:" != *":$TOOL_DIR:"* ]]; then
      TOOL_PATH="${TOOL_PATH:+$TOOL_PATH:}$TOOL_DIR"
    fi
  done
  PATH="${TOOL_PATH}${PATH:+:$PATH}"
  export PATH

  if [ -z "${JAVA_HOME:-}" ]; then
    AUTO_JAVA_HOME="$(mac_jdk21 2>/dev/null || true)"
    if [ -n "$AUTO_JAVA_HOME" ]; then
      JAVA_HOME="$AUTO_JAVA_HOME"
      note "resolved JAVA_HOME from the installed JDK 21: $JAVA_HOME"
    fi
  fi
  if [ -z "${ANDROID_HOME:-}" ] && [ -n "${ANDROID_SDK_ROOT:-}" ]; then
    ANDROID_HOME="$ANDROID_SDK_ROOT"
  fi
  if [ -z "${ANDROID_HOME:-}" ]; then
    if AUTO_SDK="$(mac_android_sdk)"; then
      ANDROID_HOME="$AUTO_SDK"
      note "resolved ANDROID_HOME from the installed Android SDK: $ANDROID_HOME"
    else
      SDK_RC=$?
      if [ "$SDK_RC" -eq 2 ]; then
        fail "multiple Android SDKs meet the required platform/NDK versions; set ANDROID_HOME explicitly: $AUTO_SDK"
      elif [ "$SDK_RC" -eq 3 ]; then
        fail "$AUTO_SDK"
      fi
    fi
  fi
  if [ -n "${ANDROID_HOME:-}" ]; then
    if LOCAL_SDK="$(mac_local_android_sdk)"; then
      if [ "$(to_unix "$ANDROID_HOME")" != "$LOCAL_SDK" ]; then
        fail "ANDROID_HOME ($ANDROID_HOME) disagrees with sdk.dir in apps/mobile-tauri/gen/android/local.properties ($LOCAL_SDK); align them before building."
      fi
    else
      LOCAL_SDK_RC=$?
      if [ "$LOCAL_SDK_RC" -eq 3 ]; then
        fail "$LOCAL_SDK"
      fi
    fi
  fi
  if [ -n "${ANDROID_HOME:-}" ] && [ -n "${ANDROID_SDK_ROOT:-}" ] \
    && [ "$(to_unix "$ANDROID_HOME")" != "$(to_unix "$ANDROID_SDK_ROOT")" ]; then
    fail "ANDROID_HOME and ANDROID_SDK_ROOT refer to different SDKs ($ANDROID_HOME vs $ANDROID_SDK_ROOT); set both to the same SDK directory."
  fi
  if [ -z "${ANDROID_NDK_HOME:-}" ] && [ -n "${ANDROID_HOME:-}" ]; then
    if [ -d "$ANDROID_HOME/ndk/30.0.14904198" ]; then
      ANDROID_NDK_HOME="$ANDROID_HOME/ndk/30.0.14904198"
      note "resolved ANDROID_NDK_HOME from the CI-pinned NDK: $ANDROID_NDK_HOME"
    fi
  fi
fi

# ── 1. PATHEXT (Git Bash only; MSYSTEM is set under Git Bash, absent elsewhere) ─
if [ -n "${MSYSTEM:-}" ] && [ -z "${PATHEXT:-}" ]; then
  fail "PATHEXT is unset — 'cargo tauri android' dies in ~2 s with 'The PATHEXT environment variable isn't set'.
      Fix: export PATHEXT='.COM;.EXE;.BAT;.CMD;.VBS;.VBE;.JS;.JSE;.WSF;.WSH;.MSC'"
else
  ok "PATHEXT is set"
fi

# ── 2. Effective Gradle JVM must be JDK 21 ─────────────────────────────────────
GRADLE_PROPS="${HOME}/.gradle/gradle.properties"
PIN=""
if [ -f "$GRADLE_PROPS" ]; then
  # Accepts both `key=value` and `key value`, strips CR and surrounding quotes.
  PIN="$(sed -n 's/^[[:space:]]*org\.gradle\.java\.home[[:space:]]*[=][[:space:]]*\(.*\)$/\1/p' "$GRADLE_PROPS" \
    | head -n 1 | tr -d '\r' | sed 's/^"\(.*\)"$/\1/')"
fi

JH_MAJ=""
if [ -n "$PIN" ]; then
  JH_MAJ="$(java_major "$PIN")"
  if [ "$JH_MAJ" = "21" ]; then
    ok "org.gradle.java.home pin -> JDK $JH_MAJ ($PIN)"
  else
    fail "org.gradle.java.home in $GRADLE_PROPS does not point at a runnable JDK 21 (got '${JH_MAJ:-nothing}' at $PIN).
      Fix: set it to the JDK 21 path, e.g. org.gradle.java.home=C:/Users/<you>/AppData/Local/Programs/Java/jdk-21.0.12.1+1"
  fi
  # With a valid pin Gradle ignores JAVA_HOME, but the stale value still misleads
  # tooling that reads it directly (and every human who trusts it) — warn only.
  if [ -n "${JAVA_HOME:-}" ]; then
    JH_MAJ="$(java_major "$JAVA_HOME")"
    if [ "$JH_MAJ" != "21" ]; then
      warn "JAVA_HOME points at a non-21 JVM (major='${JH_MAJ:-missing}': $JAVA_HOME). The gradle.properties pin wins for Gradle, but fix the user-scope JAVA_HOME (HKCU\\Environment) and reopen the terminal — never Android Studio's JBR, which measured 25.0.3."
    else
      ok "JAVA_HOME -> JDK $JH_MAJ"
    fi
  fi
else
  if [ -z "${JAVA_HOME:-}" ]; then
    if is_macos; then
      fail "JAVA_HOME is unset and no org.gradle.java.home pin exists in $GRADLE_PROPS; no JDK 21 was discovered.
      Fix: install JDK 21 (for example, brew install openjdk@21), or set JAVA_HOME to its home directory; durable alternative: pin org.gradle.java.home in $GRADLE_PROPS."
    else
      fail "JAVA_HOME is unset and no org.gradle.java.home pin exists in $GRADLE_PROPS.
      Fix: setx JAVA_HOME 'C:\\Users\\<you>\\AppData\\Local\\Programs\\Java\\jdk-21.0.12.1+1' (user scope), then open a new terminal.
      Durable alternative: add org.gradle.java.home=<jdk-21 path> to $GRADLE_PROPS — it takes precedence over JAVA_HOME."
    fi
  else
    JH_MAJ="$(java_major "$JAVA_HOME")"
    if [ "$JH_MAJ" = "21" ]; then
      ok "JAVA_HOME -> JDK $JH_MAJ ($JAVA_HOME)"
    else
      fail "JAVA_HOME is not a JDK 21 (major='${JH_MAJ:-missing}': $JAVA_HOME). Android Studio's bundled JBR tracks the newest JDK and breaks Gradle configuration ('> 25.0.3' during ':buildSrc').
      Fix: export JAVA_HOME='/opt/homebrew/opt/openjdk@21/libexec/openjdk.jdk/Contents/Home' in ~/.zprofile (macOS, added 2026-12-08) or setx JAVA_HOME '<jdk-21 path>' (Windows user scope), then open a new terminal; durable alternative: pin org.gradle.java.home in $GRADLE_PROPS."
    fi
  fi
fi

# ── 3. Android SDK / NDK ───────────────────────────────────────────────────────
if [ -z "${ANDROID_HOME:-}" ]; then
  if is_macos; then
    fail "ANDROID_HOME and ANDROID_SDK_ROOT are unset, and no valid SDK was discovered.
      Fix: install Android SDK platform 36 and NDK 30.0.14904198, or set ANDROID_HOME to the SDK path."
  else
    fail "ANDROID_HOME is unset.
      Fix: setx ANDROID_HOME 'C:\\Users\\<you>\\AppData\\Local\\Android\\Sdk' (user scope), then open a new terminal."
  fi
elif [ ! -d "$(to_unix "$ANDROID_HOME")" ]; then
  # macOS: the SDK may live on an external volume (measured 2026-12-08 on this
  # machine: 3.1 GiB under /Volumes/External/sdk). An unmounted enclosure leaves
  # the variables SET but pointing at nothing, which is a different failure from
  # an unset variable and deserves its own diagnosis.
  VOL="${ANDROID_HOME#/Volumes/}"
  VOL="/Volumes/${VOL%%/*}"
  if [ "${ANDROID_HOME#/Volumes/}" != "$ANDROID_HOME" ] && [ ! -d "$VOL" ]; then
    fail "ANDROID_HOME is on an external volume that is NOT MOUNTED: $ANDROID_HOME
      Fix (macOS): mount $VOL (the enclosure holding the SDK), or re-point ANDROID_HOME at an SDK on the internal disk."
  else
    fail "ANDROID_HOME points at a missing directory: $ANDROID_HOME"
  fi
else
  ok "ANDROID_HOME -> $ANDROID_HOME"
fi

if [ -z "${ANDROID_NDK_HOME:-}" ]; then
  if is_macos; then
    fail "ANDROID_NDK_HOME is unset and the CI-pinned NDK 30.0.14904198 was not found under ANDROID_HOME.
      Fix: install NDK 30.0.14904198 in the SDK, or set ANDROID_NDK_HOME explicitly."
  else
    fail "ANDROID_NDK_HOME is unset (expected e.g. <SDK>\\ndk\\30.0.14904198).
      Fix: setx ANDROID_NDK_HOME '<SDK>\\ndk\\30.0.14904198' (user scope), then open a new terminal."
  fi
elif [ ! -d "$(to_unix "$ANDROID_NDK_HOME")" ]; then
  fail "ANDROID_NDK_HOME points at a missing directory: $ANDROID_NDK_HOME"
else
  ok "ANDROID_NDK_HOME -> $ANDROID_NDK_HOME"
fi

# ── 4. Rust cross-compile prerequisites ────────────────────────────────────────
if command -v rustup >/dev/null 2>&1; then
  if rustup target list --installed 2>/dev/null | grep -q '^aarch64-linux-android$'; then
    ok "rust target aarch64-linux-android installed"
  else
    fail "rust target aarch64-linux-android is missing.
      Fix: rustup target add aarch64-linux-android"
  fi
else
  warn "rustup not found on PATH — cannot verify the aarch64-linux-android target."
fi
if command -v cargo-ndk >/dev/null 2>&1; then
  ok "cargo-ndk found"
else
  warn "cargo-ndk not found on PATH.
      Fix: cargo install cargo-ndk"
fi

# ── 5. CARGO_BUILD_JOBS cap (process scope, then user scope) ───────────────────
CBJ_SRC=""
if [ -n "${CARGO_BUILD_JOBS:-}" ]; then
  CBJ_SRC="process environment"
elif command -v reg.exe >/dev/null 2>&1 \
  && reg.exe query "HKCU\\Environment" /v CARGO_BUILD_JOBS >/dev/null 2>&1; then
  CBJ_SRC="user scope (HKCU\\Environment)"
fi
if [ -n "$CBJ_SRC" ]; then
  warn "CARGO_BUILD_JOBS is set in the $CBJ_SRC — it silently caps cargo parallelism (~10x slower cross-compile on a many-thread CPU).
      Fix (user scope): [Environment]::SetEnvironmentVariable('CARGO_BUILD_JOBS',\$null,'User'), then open a new terminal.
      Check: [Environment]::GetEnvironmentVariable('CARGO_BUILD_JOBS','User')   # expect nothing"
else
  ok "CARGO_BUILD_JOBS not capped"
fi

# ── 6. Shared %TEMP% — WebSocket RPC race between concurrent tauri CLI runs ────
case "$(to_unix "${TMP:-${TEMP:-}}")" in
  */AppData/Local/Temp|*/AppData/Local/Temp/)
    note "TMP/TEMP is the host-shared temp dir — two concurrent 'cargo tauri android' runs clobber each other's <identifier>-server-addr file and :app:rustBuild* panics with 'failed to read CLI options / ConnectionRefused'.
      Fix for the second run: export TMP=/tmp/tauri-cli-\$\$ TEMP=\$TMP TMPDIR=\$TMP"
    ;;
  "" ) note "TMP/TEMP unset — cargo will use its default temp resolution." ;;
  * ) ok "TMP is a per-process dir ($(to_unix "${TMP:-}"))" ;;
esac

printf '\n'
if [ "$FAILED" -ne 0 ]; then
  printf 'Preflight FAILED — fix the FAIL lines above, then re-run.\n'
  exit 1
fi
printf 'Preflight OK — environment is ready for the Android build.\n'
if [ "$#" -gt 0 ]; then
  if [ "$1" != "--" ]; then
    printf 'Usage: %s [-- <command> [args...]]\n' "$0" >&2
    exit 2
  fi
  shift
  if [ "$#" -eq 0 ]; then
    printf 'Expected a command after --.\n' >&2
    exit 2
  fi
  export JAVA_HOME ANDROID_HOME ANDROID_NDK_HOME
  ANDROID_SDK_ROOT="$ANDROID_HOME"
  export ANDROID_SDK_ROOT
  exec "$@"
fi
exit 0
