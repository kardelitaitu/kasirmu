#!/usr/bin/env bash
# ci-fast: local mirror of the fast PR tier for changed areas.
# Routes by changed paths vs origin/main (or $1 base ref); fail-open to
# running an area when routing is unsure. CI remains the verdict.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
base="${1:-origin/main}"
files="$(git diff --name-only "$base"...HEAD 2>/dev/null || true)"
files="$files
$(git status --porcelain | cut -c4-)"
run_rust=0; run_ui=0; run_website=0; run_go=0
if [ -z "$(echo "$files" | tr -d '[:space:]')" ]; then run_rust=1; run_ui=1; fi
echo "$files" | grep -qE '^(crates/|foundation/|platform/|apps/(desktop|mobile)-tauri/|Cargo\.(toml|lock)|\.cargo/)' && run_rust=1 || true
echo "$files" | grep -qE '^ui/' && run_ui=1 || true
echo "$files" | grep -qE '^website/' && run_website=1 || true
echo "$files" | grep -qE '^apps/license-server/' && run_go=1 || true
export CARGO_INCREMENTAL=0
if [ "$run_rust" = 1 ]; then
  cargo fmt --all -- --check
  cargo clippy --workspace --all-features -- -D warnings
  cargo nextest run --workspace --all-features
fi
if [ "$run_ui" = 1 ]; then
  (cd ui && npm run typecheck && npm run lint && npm run test:coverage)
fi
if [ "$run_website" = 1 ]; then
  (cd website && npm run check && npm run build)
fi
if [ "$run_go" = 1 ]; then
  go -C apps/license-server vet ./...
  go -C apps/license-server test -short ./...
fi
echo "ci-fast: OK (rust=$run_rust ui=$run_ui website=$run_website go=$run_go)"
