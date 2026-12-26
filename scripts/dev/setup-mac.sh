#!/usr/bin/env bash
# One-time Apple Silicon macOS developer setup for kasir.mu.
#
# Enables the repo git hooks (core.hooksPath=.githooks; a fresh clone has it
# unset because git config is not versioned, so no gates run until set),
# verifies Python >= 3.12 for the gates, configures machine-local Cargo
# parallelism (matched to Performance cores), unpacked macOS split-debuginfo,
# sccache (20 GB, or custom SCCACHE_DIR on an external APFS TB4 SSD), checks
# required CLI tools, and finally runs scripts/dev/doctor.sh — a doctor
# failure makes setup fail as incomplete.
#
# Hooks clobber rule: setup sets core.hooksPath only when it is unset (or
# already .githooks). A foreign value is never silently overwritten: setup
# warns loudly, leaves it untouched, and exits nonzero as incomplete. To
# overwrite a foreign value deliberately, run doctor.sh --fix (explicit
# consent; it prints old -> new).
#
# Usage:
#   bash scripts/dev/setup-mac.sh
#   bash scripts/dev/setup-mac.sh --hooks-only   # only the hooksPath step
#   SCCACHE_DIR=/Volumes/MySSD/.sccache SCCACHE_CACHE_SIZE=50G bash scripts/dev/setup-mac.sh
#
# --hooks-only touches nothing but this repo's git config (no HOME, .cargo,
# or .zprofile writes), so it is safe to run anywhere, including tests.

set -euo pipefail

HOOKS_ONLY=0
for arg in "$@"; do
  case "${arg}" in
    --help|-h)
      sed -n '2,${/^#/!q; s/^# \{0,1\}//; p;}' "$0"
      exit 0
      ;;
    --hooks-only)
      HOOKS_ONLY=1
      ;;
    *)
      echo "setup-mac.sh: unknown argument: ${arg} (try --help)" >&2
      exit 2
      ;;
  esac
done

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"

# Non-login shells miss Homebrew and the rustup shims; probe the standard
# locations instead of trusting PATH alone (same prefixes as doctor.sh).
export PATH="/opt/homebrew/bin:/usr/local/bin:/opt/homebrew/opt/rustup/bin:${HOME}/.cargo/bin:${PATH}"

ensure_hooks_path() {
  local current
  current="$(git -C "${REPO_ROOT}" config core.hooksPath 2>/dev/null || true)"
  case "${current}" in
    .githooks)
      echo "==> core.hooksPath already .githooks"
      return 0
      ;;
    "")
      if git -C "${REPO_ROOT}" config core.hooksPath .githooks; then
        echo "==> Set core.hooksPath to .githooks (was unset; fresh clones have no hooks until set)"
        return 0
      fi
      echo "ERROR: could not set core.hooksPath in ${REPO_ROOT} (not a git checkout?)" >&2
      return 1
      ;;
    *)
      echo "ERROR: core.hooksPath is '${current}', not .githooks — refusing to overwrite it." >&2
      echo "       Hooks from .githooks will NOT run. If '${current}' is stale, overwrite it" >&2
      echo "       deliberately with: bash scripts/dev/doctor.sh --fix" >&2
      return 1
      ;;
  esac
}

verify_python() {
  local candidate
  for candidate in python3.13 python3.12 python3.14 python3; do
    if command -v "${candidate}" >/dev/null 2>&1 \
      && "${candidate}" -c 'import sys; raise SystemExit(0 if sys.version_info >= (3, 12) else 1)' 2>/dev/null; then
      echo "==> Python >= 3.12: ${candidate} ($("${candidate}" --version 2>&1)) at $(command -v "${candidate}")"
      return 0
    fi
  done
  echo "ERROR: Python >= 3.12 not found (system python3 is $(python3 --version 2>&1)); gates need it — brew install python@3.12" >&2
  return 1
}

if [[ "${HOOKS_ONLY}" -eq 1 ]]; then
  ensure_hooks_path || exit 1
  exit 0
fi

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "ERROR: scripts/dev/setup-mac.sh is intended for macOS." >&2
  exit 1
fi

SETUP_INCOMPLETE=0
ensure_hooks_path || SETUP_INCOMPLETE=1
verify_python || SETUP_INCOMPLETE=1

P_CORES="$(sysctl -n hw.perflevel0.logicalcpu 2>/dev/null || sysctl -n hw.ncpu)"
JOBS="${CARGO_BUILD_JOBS:-$P_CORES}"
CACHE_SIZE="${SCCACHE_CACHE_SIZE:-20G}"

echo "==> Detected ${P_CORES} Apple Silicon performance cores -> setting Cargo jobs = ${JOBS}"

mkdir -p "${HOME}/.cargo"
CARGO_CFG="${HOME}/.cargo/config.toml"
if [[ -f "${CARGO_CFG}" ]] && grep -q '^\[build\]' "${CARGO_CFG}"; then
  echo "==> ${CARGO_CFG} already has a [build] section; skipping overwrite."
else
  cat >> "${CARGO_CFG}" <<EOF

# Apple Silicon tuning for kasir.mu (added by scripts/dev/setup-mac.sh)
[build]
jobs = ${JOBS}

[profile.dev]
split-debuginfo = "unpacked"
EOF
  echo "==> Updated ${CARGO_CFG}"
fi

ZPROFILE="${HOME}/.zprofile"
if ! grep -q 'CARGO_PROFILE_DEV_SPLIT_DEBUGINFO' "${ZPROFILE}" 2>/dev/null; then
  {
    echo ""
    echo "# Apple Silicon Rust dev optimizations (kasir.mu)"
    echo "export CARGO_PROFILE_DEV_SPLIT_DEBUGINFO=unpacked"
    echo "export SCCACHE_CACHE_SIZE=\"${CACHE_SIZE}\""
    if [[ -n "${SCCACHE_DIR:-}" ]]; then
      echo "export SCCACHE_DIR=\"${SCCACHE_DIR}\""
    fi
  } >> "${ZPROFILE}"
  echo "==> Added Cargo/sccache exports to ${ZPROFILE}"
else
  echo "==> ${ZPROFILE} already configured."
fi

# Android / Gradle JDK 21 pin (when openjdk@21 & Android SDK are installed)
JDK21_HOME="/opt/homebrew/opt/openjdk@21/libexec/openjdk.jdk/Contents/Home"
SDK_ROOT="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
if [[ -d "${JDK21_HOME}" ]]; then
  mkdir -p "${HOME}/.gradle"
  GRADLE_PROPS="${HOME}/.gradle/gradle.properties"
  if ! grep -q '^org\.gradle\.java\.home=' "${GRADLE_PROPS}" 2>/dev/null; then
    echo "org.gradle.java.home=${JDK21_HOME}" >> "${GRADLE_PROPS}"
    echo "==> Pinned Gradle to JDK 21 in ${GRADLE_PROPS}"
  fi
  if ! grep -q 'ANDROID_HOME' "${ZPROFILE}" 2>/dev/null && [[ -d "${SDK_ROOT}" ]]; then
    NDK_LATEST="$(ls -1d "${SDK_ROOT}"/ndk/* 2>/dev/null | sort -V | tail -n 1 || true)"
    {
      echo ""
      echo "# Android / Tauri mobile toolchain (kasir.mu)"
      echo "export JAVA_HOME=\"${JDK21_HOME}\""
      echo "export ANDROID_HOME=\"${SDK_ROOT}\""
      echo "export ANDROID_SDK_ROOT=\"${SDK_ROOT}\""
      if [[ -n "${NDK_LATEST}" ]]; then
        echo "export ANDROID_NDK_HOME=\"${NDK_LATEST}\""
      fi
      echo 'export PATH="$JAVA_HOME/bin:$ANDROID_HOME/platform-tools:$PATH"'
    } >> "${ZPROFILE}"
    echo "==> Added Android/JDK 21 exports to ${ZPROFILE}"
  fi
fi

if command -v sccache >/dev/null 2>&1; then
  export SCCACHE_CACHE_SIZE="${CACHE_SIZE}"
  sccache --stop-server >/dev/null 2>&1 || true
  sccache --start-server >/dev/null 2>&1 || true
  echo "==> Restarted sccache server (cache size: ${CACHE_SIZE})"
else
  echo "WARN: sccache not installed. Run: brew install sccache"
fi

echo ""
echo "==> Toolchain check:"
for tool in git brew rustup cargo sccache cargo-nextest node npm docker; do
  if command -v "${tool}" >/dev/null 2>&1; then
    printf "  [ok] %s -> %s\n" "${tool}" "$(command -v "${tool}")"
  else
    printf "  [--] %s (not installed)\n" "${tool}"
  fi
done

echo ""
echo "==> Running doctor (scripts/dev/doctor.sh):"
if [[ -f "${REPO_ROOT}/scripts/dev/doctor.sh" ]]; then
  if ! bash "${REPO_ROOT}/scripts/dev/doctor.sh"; then
    echo "ERROR: doctor reported FAIL items (above)." >&2
    SETUP_INCOMPLETE=1
  fi
else
  echo "ERROR: scripts/dev/doctor.sh not found under ${REPO_ROOT}." >&2
  SETUP_INCOMPLETE=1
fi

echo ""
echo "Tip: Exclude your dev/worktree folders from Spotlight (System Settings -> Spotlight -> Search Privacy)"
echo "     and format any external TB4 NVMe SSD as APFS so scripts/dev/new-mac-worktree.sh can instant-clone target/."

if [[ "${SETUP_INCOMPLETE}" -ne 0 ]]; then
  echo "" >&2
  echo "ERROR: setup incomplete — fix the ERROR/FAIL items above, then re-run: bash scripts/dev/setup-mac.sh" >&2
  exit 1
fi
echo ""
echo "==> Setup complete (hooks enabled, doctor green)."
