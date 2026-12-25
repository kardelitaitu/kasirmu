#!/bin/sh
# Regenerate Specta IPC bindings (currency + categories + audit + ...).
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
# The generated event helper declares `any` (tauri-specta boilerplate), which the repo
# lint rejects. The file is generated and never hand-edited, so the disable lives here —
# in the generator — and survives every regeneration.
for f in "$OUT_ABS/desktop.ts" "$OUT_ABS/tablet.ts"; do
    [ -f "$f" ] || continue
    grep -q 'eslint-disable @typescript-eslint/no-explicit-any' "$f" && continue
    tmp="$(mktemp)"
    { head -n 1 "$f"
      printf '%s\n' '/* eslint-disable @typescript-eslint/no-explicit-any, @typescript-eslint/consistent-type-imports --'
      printf '%s\n' '   tauri-specta emits its event-helper boilerplate with `any`; the file is generated, never edited. */'
      tail -n +2 "$f"
    } > "$tmp"
    mv "$tmp" "$f"
done
echo "bindings written to $OUT_ABS"
