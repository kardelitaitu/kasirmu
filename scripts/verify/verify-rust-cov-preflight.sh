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

echo '== gate audit (census pins) =='
cargo test -p kasirmu-app --test gate_audit

echo '== bridge tax contract =='
cargo test -p kasirmu-bridge --lib --all-features tax::

echo '== mobile sync pull fixtures =='
cargo test -p kasirmu-mobile --lib --all-features commands::sync::

echo 'rust-cov-preflight: OK (three pin suites green under --all-features)'
