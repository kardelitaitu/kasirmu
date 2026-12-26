#!/usr/bin/env bash
# scripts/dev/doctor.sh — macOS developer-environment doctor for kasir.mu.
#
# Checks the prerequisites that otherwise fail later with misleading errors:
# Python >= 3.12 for the gates (macOS system python3 is 3.9), cargo/rustfmt
# against the rust-toolchain.toml pin, sccache (required as rustc-wrapper by
# .cargo/config.toml), Node against .nvmrc, core.hooksPath, Postgres
# reachability for the pg tests (warn only), and that both Tauri configs
# point their dev/build commands at the real ui/ directory.
#
# Usage:
#   bash scripts/dev/doctor.sh          read-only checks (default)
#   bash scripts/dev/doctor.sh --fix    set core.hooksPath=.githooks, then re-check
#   bash scripts/dev/doctor.sh --help
#
# --fix is explicit consent to overwrite a foreign core.hooksPath (e.g. a
# fresh clone has it unset, so no hooks run until it is set); it prints
# old -> new before writing. Without --fix doctor never writes anything.
# setup-mac.sh, by contrast, refuses to clobber a foreign value.
#
# Prints PASS / WARN / FAIL per item. Exit code is nonzero only on FAIL
# (something that will break a build, a gate, or `cargo tauri dev`).
# Unknown arguments exit 2.

set -uo pipefail

FIX=0
for arg in "$@"; do
  case "${arg}" in
    --help|-h)
      sed -n '2,${/^#/!q; s/^# \{0,1\}//; p;}' "$0"
      exit 0
      ;;
    --fix)
      FIX=1
      ;;
    *)
      echo "doctor.sh: unknown argument: ${arg} (try --help)" >&2
      exit 2
      ;;
  esac
done

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/../.." && pwd)"
cd "${REPO_ROOT}" || exit 2

# Non-login shells (hooks, agents, CI-like invocations) miss Homebrew and the
# rustup shims; probe the standard locations instead of trusting PATH alone.
export PATH="/opt/homebrew/bin:/opt/homebrew/opt/rustup/bin:${HOME}/.cargo/bin:${PATH}"

PASS_COUNT=0
WARN_COUNT=0
FAIL_COUNT=0

pass() { PASS_COUNT=$((PASS_COUNT + 1)); printf 'PASS  %s\n' "$1"; }
warn() { WARN_COUNT=$((WARN_COUNT + 1)); printf 'WARN  %s\n' "$1"; }
fail() { FAIL_COUNT=$((FAIL_COUNT + 1)); printf 'FAIL  %s\n' "$1"; }

echo "kasir.mu dev doctor — ${REPO_ROOT}"
echo

# --- Python >= 3.12 (gates) -------------------------------------------------
PY_OK=""
for candidate in python3.13 python3.12 python3.14 python3; do
  if command -v "${candidate}" >/dev/null 2>&1; then
    if "${candidate}" -c 'import sys; raise SystemExit(0 if sys.version_info >= (3, 12) else 1)' 2>/dev/null; then
      PY_OK="${candidate} ($("${candidate}" --version 2>&1)) at $(command -v "${candidate}")"
      break
    fi
  fi
done
if [[ -n "${PY_OK}" ]]; then
  pass "python >= 3.12: ${PY_OK}"
else
  fail "python >= 3.12 not found (system python3 is $(python3 --version 2>&1)); gates need it — brew install python@3.12"
fi

# --- cargo / rustfmt / toolchain pin ---------------------------------------
PIN="$(sed -n 's/^[[:space:]]*channel[[:space:]]*=[[:space:]]*"\([^"]*\)".*/\1/p' rust-toolchain.toml | head -n 1)"
if command -v cargo >/dev/null 2>&1; then
  RUSTC_VERSION="$(rustc --version 2>/dev/null || echo unknown)"
  if [[ -n "${PIN}" && "${RUSTC_VERSION}" == *"${PIN}"* ]]; then
    pass "cargo + rustc ${RUSTC_VERSION} matches rust-toolchain.toml pin ${PIN}"
  else
    warn "cargo present but rustc is '${RUSTC_VERSION}', pin is '${PIN:-unknown}' — rustup should auto-install the pin on first cargo run"
  fi
else
  fail "cargo not found — install rustup (brew install rustup, shims in /opt/homebrew/opt/rustup/bin)"
fi
if command -v rustfmt >/dev/null 2>&1; then
  pass "rustfmt: $(rustfmt --version 2>/dev/null | head -n 1)"
else
  fail "rustfmt not found — rustup component add rustfmt (pinned in rust-toolchain.toml)"
fi

# --- sccache (rustc-wrapper in .cargo/config.toml) --------------------------
if command -v sccache >/dev/null 2>&1; then
  pass "sccache: $(sccache --version 2>/dev/null | head -n 1)"
else
  fail "sccache not found but .cargo/config.toml sets it as rustc-wrapper — brew install sccache"
fi

# --- Node vs .nvmrc ----------------------------------------------------------
WANT_NODE="$(tr -d '[:space:]v' < .nvmrc 2>/dev/null)"
if command -v node >/dev/null 2>&1; then
  HAVE_NODE="$(node --version 2>/dev/null | tr -d 'v')"
  HAVE_MAJOR="${HAVE_NODE%%.*}"
  if [[ -n "${WANT_NODE}" && "${HAVE_MAJOR}" == "${WANT_NODE%%.*}" ]]; then
    pass "node v${HAVE_NODE} matches .nvmrc (${WANT_NODE})"
  else
    warn "node v${HAVE_NODE} but .nvmrc wants ${WANT_NODE:-unknown} — UI tooling is pinned to that major"
  fi
else
  fail "node not found (.nvmrc wants ${WANT_NODE:-unknown}) — install via nvm or brew"
fi
if command -v npm >/dev/null 2>&1; then
  pass "npm: $(npm --version 2>/dev/null)"
else
  fail "npm not found — needed by the Tauri beforeDev/beforeBuild commands"
fi

# --- git hooks ---------------------------------------------------------------
# Fresh clones have core.hooksPath unset (git config is not versioned), so no
# hooks run until it is set. --fix writes it (explicit consent, so a foreign
# value is overwritten) and the check below then re-reads it; without --fix
# this section is read-only.
HOOKS_PATH="$(git config core.hooksPath 2>/dev/null || true)"
if [[ "${FIX}" -eq 1 && "${HOOKS_PATH}" != ".githooks" ]]; then
  echo "FIX   core.hooksPath: '${HOOKS_PATH:-unset}' -> '.githooks'"
  if git config core.hooksPath .githooks; then
    HOOKS_PATH="$(git config core.hooksPath 2>/dev/null || true)"
  else
    echo "doctor.sh: --fix could not write git config core.hooksPath" >&2
    HOOKS_PATH="$(git config core.hooksPath 2>/dev/null || true)"
  fi
fi
if [[ "${HOOKS_PATH}" == ".githooks" ]]; then
  pass "core.hooksPath = .githooks"
else
  fail "core.hooksPath is '${HOOKS_PATH:-unset}', want .githooks — run: bash scripts/dev/doctor.sh --fix (or git config core.hooksPath .githooks); fresh clones have no gates until set"
fi

# --- Postgres for pg tests (warn only) ---------------------------------------
if (exec 3<>"/dev/tcp/127.0.0.1/15432") 2>/dev/null; then
  exec 3>&- 3<&-
  pass "postgres reachable at localhost:15432 (pg tests can run)"
else
  warn "postgres not reachable at localhost:15432 — pg tests / full check.sh will fail until it is up"
fi

# --- Tauri configs point at the real ui/ -------------------------------------
for shell in desktop-tauri mobile-tauri; do
  conf="apps/${shell}/tauri.conf.json"
  if [[ ! -f "${conf}" ]]; then
    fail "${conf} missing"
    continue
  fi
  if grep -q -- '--prefix ../../ui' "${conf}" && [[ -d "apps/${shell}/../../ui" ]]; then
    pass "${conf}: dev/build commands resolve to ui/ (../../ui exists)"
  else
    fail "${conf}: beforeDev/beforeBuild command does not resolve to ui/ (want --prefix ../../ui; ../ui is nonexistent apps/ui)"
  fi
done

echo
echo "doctor: ${PASS_COUNT} pass, ${WARN_COUNT} warn, ${FAIL_COUNT} fail"
if [[ "${FAIL_COUNT}" -gt 0 ]]; then
  exit 1
fi
exit 0
