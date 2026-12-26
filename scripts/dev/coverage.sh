#!/usr/bin/env bash
# scripts/dev/coverage.sh — generate Rust + UI coverage reports in coverage/.
#
# Outputs (relative to workspace root):
#   coverage/rust/index.html   # cargo-llvm-cov HTML report
#   coverage/rust/coverage.json
#   coverage/rust/lcov.info
#   coverage/ui/index.html     # vitest v8 HTML report
#   coverage/ui/coverage-final.json
#   coverage/ui/lcov.info
#
# Usage:
#   bash scripts/dev/coverage.sh           # both Rust + UI
#   bash scripts/dev/coverage.sh rust      # Rust only
#   bash scripts/dev/coverage.sh ui        # UI only
#
# Requirements:
#   rust: cargo install cargo-llvm-cov
#         # On Debian/Ubuntu: apt install llvm-tools (for llvm-cov + llvm-profdata)
#         # On macOS:        brew install llvm  (then add to PATH: export PATH="$(brew --prefix llvm)/bin:$PATH")
#         # On Windows:      choco install llvm  (llvm-cov ships in the llvm package)
#   ui:   npm ci --no-audit --no-fund --ignore-scripts (handled by the test:coverage npm script)
#   rust: a REACHABLE Postgres when the pg-tests feature is on — --all-features
#         turns it on, and R17's ruling (pg_tests.rs) makes an unreachable PG
#         panic fail-loud there, not skip. Without Docker/PG up, the run stops at
#         kasirmu-api with 12 pg_* FAILED and writes no report (measured
#         2026-11-08: 376 passed / 12 failed, all pg_* names).
#
# Measuring against the floors? Read _measurement_protocol in
# scripts/coverage-floors.json first: sequential runs only (the shared
# llvm-cov-target contaminates silently under concurrency), clean profraw
# first, dev profile pinned (never --release), no `llvm-cov report`
# regeneration as evidence, and run twice requiring identical denominators
# when the number matters. Phantom denominators: profraw-only clean
# leaves stale objects after splits/renames; a denominator implausible
# against file size means phantom -- full `cargo llvm-cov clean` in a
# quiet window, re-measure twice, never lower a floor on a phantom
# number. See stale_object_phantom in scripts/coverage-floors.json.
# This script produces a report; it enforces
# nothing -- scripts/verify/verify-coverage-floors.py is the gate.
#
# Why llvm-cov and not tarpaulin:
#   - tarpaulin is Linux-only (uses ptrace); llvm-cov works on every OS the project targets.
#   - llvm-cov uses LLVM source-based instrumentation; wider and more accurate than tarpaulin.
#   - The .tarpaulin.toml file is kept for Linux-only quick runs.

set -euo pipefail

cd "$(dirname "$0")/../.."
ROOT="$PWD"

# Derive the MSVC env on a checkout whose VS registration is broken (r115 block,
# extracted 2026-11-08): cargo llvm-cov builds test binaries, which link. Inert on
# a healthy machine -- derives only when vswhere finds no instance.
. "${ROOT}/scripts/msvc-env.sh"

target="${1:-all}"

step() {
    printf '\n\033[1;34m▶ %s\033[0m\n' "$1"
}

err() {
    printf '\033[1;31m✗ %s\033[0m\n' "$1" >&2
}

# Track hard-failures across both targets so callers see the full picture.
ERRORS=()

# ── Rust coverage ───────────────────────────────────────────────────────
if [[ "$target" == "all" || "$target" == "rust" ]]; then
    step "Rust coverage via cargo-llvm-cov → coverage/rust/"
    if ! command -v cargo-llvm-cov >/dev/null 2>&1; then
        err "cargo-llvm-cov not installed. Install with: cargo install cargo-llvm-cov"
        err "On Linux you also need llvm-tools: apt install llvm-tools (or equivalent)."
        ERRORS+=("rust: cargo-llvm-cov missing")
    elif ! command -v llvm-cov >/dev/null 2>&1 && ! command -v llvm-cov-14 >/dev/null 2>&1 && ! command -v llvm-cov-15 >/dev/null 2>&1 && ! command -v llvm-cov-16 >/dev/null 2>&1; then
        err "llvm-cov (or versioned llvm-cov-NN) not on PATH. Install with:"
        err "  Debian/Ubuntu: apt install llvm-tools"
        err "  macOS:        brew install llvm && export PATH=\"\$(brew --prefix llvm)/bin:\$PATH\""
        err "  Windows:      choco install llvm"
        ERRORS+=("rust: llvm-cov missing")
    else
        mkdir -p coverage/rust
        # Scope matches the coverage-floors gate: every workspace member,
        # including the two Tauri shells (floored 2026-12-26; generated shell
        # shims and *.generated.rs are excluded from the shell denominators by
        # verify-coverage-floors.py). `cargo-llvm-cov` 0.8.x rejects combining
        # `--html`/`--text`/`--json` flags, so we add `--text` separately
        # (uses stdout, no extra output file). The HTML report is the
        # implicit default when `--output-dir` is set.
        cargo llvm-cov \
            --workspace \
            --all-features \
            --text \
            --output-dir "$ROOT/coverage/rust"
        step "rust done → coverage/rust/index.html (text summary above)"
    fi
fi

# ── UI coverage ──────────────────────────────────────────────────────────
if [[ "$target" == "all" || "$target" == "ui" ]]; then
    step "UI coverage via vitest → coverage/ui/"
    if [[ ! -d ui/node_modules ]]; then
        err "ui/node_modules missing. Run: cd ui && npm ci --no-audit --no-fund --ignore-scripts"
        ERRORS+=("ui: ui/node_modules missing")
    elif [[ ! -f ui/node_modules/.bin/vitest ]]; then
        err "ui/node_modules/.bin/vitest missing. Run: cd ui && npm ci --no-audit --no-fund --ignore-scripts"
        ERRORS+=("ui: vitest not installed")
    else
        (cd ui && npm run test:coverage)
        step "ui done → coverage/ui/index.html"
    fi
fi

# ── Summary ──────────────────────────────────────────────────────────────
step "coverage report: $ROOT/coverage/{rust,ui}/index.html"

if (( ${#ERRORS[@]} > 0 )); then
    err "coverage failed:"
    for e in "${ERRORS[@]}"; do
        err "  - $e"
    done
    exit 1
fi
