#!/usr/bin/env bash
# Report a coverage artifact to DeepSource (report-only; callers set
# continue-on-error so this can never redden a required job).
# Usage: report-deepsource-coverage.sh <key> <value-file>
# Auth: GitHub Actions OIDC (--use-oidc), no DSN secret. The report is
# pinned to the PR head commit via --commit because required jobs check
# out the merge commit, and DeepSource associates coverage by commit.
# CLI is pinned by version + sha256 (linux/amd64, the CI runner arch)
# instead of curl|sh: https://cli.deepsource.com/manifest.json (2.0.57).
set -euo pipefail
key="$1"; file="$2"
version="2.0.57"
archive="deepsource_${version}_linux_amd64.tar.gz"
sha256="7a22daa62328fde38e275674ed0b52b780b2ac48f4af8f1b92eff0a347b81ab0"
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
curl --proto '=https' --tlsv1.2 -fsSL -o "$tmp/$archive" "https://cli.deepsource.com/build/$archive"
echo "$sha256  $tmp/$archive" | sha256sum -c -
tar -xzf "$tmp/$archive" -C "$tmp"
# UI LCOV paths are relative to ui/ (reportsDirectory ../coverage/ui);
# DeepSource matches repo-root-relative paths.
if [ "$key" = "javascript" ]; then
  sed -i 's|^SF:src/|SF:ui/src/|' "$file"
fi
# Go cover profiles name files by module path
# (github.com/kasirmu/license-server/<pkg>/<file>.go); DeepSource
# matches repo-root-relative paths, so map the module prefix onto
# the directory the module lives in or every Go file is unmapped.
if [ "$key" = "go" ]; then
  sed -i 's|^github.com/kasirmu/license-server/|apps/license-server/|' "$file"
fi
"$tmp/deepsource" report --analyzer test-coverage --key "$key" \
  --value-file "$file" --commit "${HEAD_SHA:?}" --use-oidc
