#!/usr/bin/env bash
# One-time Apple Silicon macOS developer setup for kasir.mu.
#
# Configures machine-local Cargo parallelism (matched to Performance cores),
# unpacked macOS split-debuginfo, sccache (20 GB, or custom SCCACHE_DIR on an
# external APFS TB4 SSD), and checks required CLI tools.
#
# Usage:
#   bash scripts/dev/setup-mac.sh
#   SCCACHE_DIR=/Volumes/MySSD/.sccache SCCACHE_CACHE_SIZE=50G bash scripts/dev/setup-mac.sh

set -euo pipefail

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "ERROR: scripts/dev/setup-mac.sh is intended for macOS." >&2
  exit 1
fi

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
echo "Tip: Exclude your dev/worktree folders from Spotlight (System Settings -> Spotlight -> Search Privacy)"
echo "     and format any external TB4 NVMe SSD as APFS so scripts/dev/new-mac-worktree.sh can instant-clone target/."
