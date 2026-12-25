#!/bin/sh
# Regenerate Specta IPC bindings (pilot: currency + categories).
# Usage: scripts/dev/gen-ipc-bindings.sh [output-dir]
# Default output dir: ui/src/api/generated
set -eu
cd "$(dirname "$0")/../.."
OUT="${1:-ui/src/api/generated}"
mkdir -p "$OUT"
OUT_ABS="$(cd "$OUT" && pwd)"
export RUSTC_WRAPPER="${RUSTC_WRAPPER-}"
IPC_BINDINGS_OUT="$OUT_ABS/desktop.ts" cargo test -p kasirmu-app --lib export_ipc_bindings -- --ignored --exact ipc_specta::tests::export_ipc_bindings
IPC_BINDINGS_OUT="$OUT_ABS/tablet.ts" cargo test -p kasirmu-mobile --lib export_ipc_bindings -- --ignored --exact ipc_specta::tests::export_ipc_bindings
echo "bindings written to $OUT_ABS"
