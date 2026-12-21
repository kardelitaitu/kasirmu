#!/usr/bin/env bash
# Create a new git worktree for an autonomous agent and APFS Copy-on-Write
# clone `target/` and `ui/node_modules/` in seconds with ~0 extra disk space.
#
# Usage:
#   bash scripts/dev/new-mac-worktree.sh <worktree-path> <new-branch-name> [base-ref]
#
# Example:
#   bash scripts/dev/new-mac-worktree.sh /Volumes/SSD/worktrees/kasirmu-agent-2 agent/my-feature HEAD

set -euo pipefail

if [[ $# -lt 2 ]]; then
  echo "Usage: $0 <worktree-path> <branch-name> [base-ref]" >&2
  exit 1
fi

WT_PATH="$1"
BRANCH="$2"
BASE_REF="${3:-HEAD}"
ROOT_DIR="$(cd "$(dirname "$0")/../.." && pwd)"

echo "==> Creating git worktree at ${WT_PATH} (branch: ${BRANCH} from ${BASE_REF})"
git -C "${ROOT_DIR}" worktree add -b "${BRANCH}" "${WT_PATH}" "${BASE_REF}"

clone_cow() {
  local src="$1"
  local dst="$2"
  if [[ ! -d "${src}" ]]; then
    return 0
  fi
  echo "==> APFS CoW cloning ${src} -> ${dst}"
  if cp -cR "${src}" "${dst}" 2>/dev/null; then
    echo "    Done (instant APFS clone, ~0 extra disk bytes)"
  else
    echo "    Note: destination is on a different volume or non-APFS; skipping CoW clone."
    rm -rf "${dst}"
  fi
}

clone_cow "${ROOT_DIR}/target" "${WT_PATH}/target"
clone_cow "${ROOT_DIR}/ui/node_modules" "${WT_PATH}/ui/node_modules"

echo ""
echo "Worktree ready: ${WT_PATH}"
echo "Tip: Both source and worktree must live on the same APFS volume for instant zero-copy CoW clones."
