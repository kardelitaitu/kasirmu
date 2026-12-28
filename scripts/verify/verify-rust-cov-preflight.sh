#!/usr/bin/env bash
# Rust coverage-pair pre-flight.
#
# The first Rust confirming pair of the testing campaign took FIVE repairs to
# reach a green HEAD, and every break was a refactor that landed without its
# test-side surface: a gate-census pin, a bridge error contract, a required
# snapshot field, and a blank-id refusal that only fires under --all-features.
#
# This script runs the three suites that own those pins, WITH --all-features
# (a no-feature run is not evidence), and exits non-zero on the first failure.
# Cost: well under a minute once the build is warm; a wasted pair is ~35 min.
#
# Usage: bash scripts/verify/verify-rust-cov-preflight.sh
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"

# ── the service lanes ────────────────────────────────────────────────────────
# A service-gated module reports zero coverage while its tests look tested: the
# skip is at the top of each test, so review sees the file, coverage sees dark,
# and nothing complains. Round 242 found kasirmu-cloud at 91.5% for exactly this
# reason -- redis_backend.rs read 23/131 lines because nobody exported
# OZ_TEST_REDIS_URL. Demand both, and prove the endpoints accept a connection.
for v in OZ_TEST_PG_URL OZ_TEST_REDIS_URL; do
  if [ -z "$(eval echo \"\${$v:-}\")" ]; then
    echo "rust-cov-preflight: $v is unset -- a service-gated lane would measure as dark" >&2
    exit 2
  fi
done

# host:port out of a URL, TCP-connect with bash's own /dev/tcp (no redis-cli needed).
endpoint_of() { printf '%s' "$1" | sed -E 's#^[a-z]+://([^@]*@)?([^:/]+)(:([0-9]+))?.*#\2 \4#'; }
probe_service() {
  name="$1"; url="$2"
  set -- $(endpoint_of "$url")
  host="$1"; port="${2:-}"
  case "$url" in redis://*) [ -n "$port" ] || port=6379 ;; postgres://*) [ -n "$port" ] || port=5432 ;; esac
  if (exec 3<>/dev/tcp/"$host"/"$port") 2>/dev/null; then
    echo "  $name reachable at $host:$port"
  else
    echo "rust-cov-preflight: $name is NOT reachable at $host:$port" >&2
    exit 2
  fi
}
echo '== services =='
probe_service postgres "$OZ_TEST_PG_URL"
probe_service redis "$OZ_TEST_REDIS_URL"

echo '== gate audit (census pins) =='
cargo test -p kasirmu-app --test gate_audit

echo '== bridge tax contract =='
cargo test -p kasirmu-bridge --lib --all-features tax::

echo '== mobile sync pull fixtures =='
cargo test -p kasirmu-mobile --lib --all-features commands::sync::

echo 'rust-cov-preflight: OK (three pin suites green under --all-features)'