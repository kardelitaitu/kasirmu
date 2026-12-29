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
# Usage: bash scripts/verify/verify-rust-cov-preflight.sh [--self-test]
#   --self-test exercises ONLY the service-URL parsing/refusal logic below
#   (no cargo, no network beyond a loopback listener it binds itself).
set -euo pipefail

# ── the service lanes ────────────────────────────────────────────────────────
# A service-gated module reports zero coverage while its tests look tested: the
# skip is at the top of each test, so review sees the file, coverage sees dark,
# and nothing complains. Round 242 found kasirmu-cloud at 91.5% for exactly this
# reason -- redis_backend.rs read 23/131 lines because nobody exported
# OZ_TEST_REDIS_URL. Demand both, and prove the endpoints accept a connection.
#
# The endpoint parse is part of the proof, not a detail: a mis-parse either
# false-refuses a healthy lane (postgresql:// and rediss:// carried no default
# port, an IPv6 literal parsed as host "[", a query string with no path glued
# itself to the host) or -- worse -- probes the WRONG endpoint and reports a
# lane reachable while the real one is dark (a query value containing
# @host:port used to win over the authority, a non-numeric port silently fell
# back to the default, and any scheme at all was probed, so a redis URL in
# OZ_TEST_PG_URL "proved" postgres reachable). parse_endpoint therefore
# REFUSES anything it cannot read exactly; --self-test pins the matrix.

EP_HOST=""
EP_PORT=""
EP_ERROR=""

# parse_endpoint <postgres|redis> <url>
# Sets EP_HOST/EP_PORT and returns 0, or sets EP_ERROR and returns 1.
# Never echoes the URL: it may carry a password.
parse_endpoint() {
  local service="$1" url="$2"
  local scheme rest authority hostport host port tail default_port
  EP_HOST=""; EP_PORT=""; EP_ERROR=""
  case "$url" in
    *://*) scheme="${url%%://*}"; rest="${url#*://}" ;;
    *) EP_ERROR="no scheme:// in URL"; return 1 ;;
  esac
  # Schemes are case-insensitive (RFC 3986); POSTGRES:// is a postgres URL.
  scheme="$(printf '%s' "$scheme" | tr '[:upper:]' '[:lower:]')"
  case "$service:$scheme" in
    postgres:postgres|postgres:postgresql) default_port=5432 ;;
    redis:redis|redis:rediss) default_port=6379 ;;
    *) EP_ERROR="scheme '$scheme' is not a $service URL"; return 1 ;;
  esac
  # Authority ends at the first path/query/fragment delimiter, so a query
  # value can never smuggle its own @host:port past the real authority.
  authority="${rest%%[/?#]*}"
  # Userinfo ends at the LAST @: a password may itself contain @ or :.
  case "$authority" in
    *@*) hostport="${authority##*@}" ;;
    *) hostport="$authority" ;;
  esac
  if [ -z "$hostport" ]; then EP_ERROR="empty host"; return 1; fi
  case "$hostport" in
    \[*\]*)
      host="${hostport#\[}"; host="${host%%\]*}"
      tail="${hostport#*\]}"
      case "$tail" in
        "") port="" ;;
        :*) port="${tail#:}" ;;
        *) EP_ERROR="garbage after IPv6 literal"; return 1 ;;
      esac
      case "$host" in
        ""|*[!0-9A-Fa-f:.]*) EP_ERROR="bad IPv6 literal"; return 1 ;;
      esac
      ;;
    *)
      case "$hostport" in
        *:*)
          host="${hostport%%:*}"; port="${hostport#*:}"
          case "$port" in
            *:*)
              EP_ERROR="extra colon (unbracketed IPv6 must be [..])"
              return 1 ;;
          esac
          ;;
        *) host="$hostport"; port="" ;;
      esac
      case "$host" in
        ""|*[!A-Za-z0-9._-]*) EP_ERROR="bad host"; return 1 ;;
      esac
      ;;
  esac
  # An absent or empty port means the scheme default; a PRESENT port must be
  # exactly a port -- "abc" used to fall back to the default and probe an
  # endpoint the operator never named.
  if [ -z "$port" ]; then port="$default_port"; fi
  case "$port" in
    *[!0-9]*) EP_ERROR="non-numeric port '$port'"; return 1 ;;
  esac
  port="$((10#$port))"
  if [ "$port" -lt 1 ] || [ "$port" -gt 65535 ]; then
    EP_ERROR="port $port out of range"
    return 1
  fi
  EP_HOST="$host"
  EP_PORT="$port"
}

# host:port out of a URL, TCP-connect with bash's own /dev/tcp (no redis-cli needed).
probe_service() {
  local name="$1" url="$2"
  if ! parse_endpoint "$name" "$url"; then
    echo "rust-cov-preflight: $name URL refused: $EP_ERROR" >&2
    exit 2
  fi
  if (exec 3<>/dev/tcp/"$EP_HOST"/"$EP_PORT") 2>/dev/null; then
    echo "  $name reachable at $EP_HOST:$EP_PORT"
  else
    echo "rust-cov-preflight: $name is NOT reachable at $EP_HOST:$EP_PORT" >&2
    exit 2
  fi
}

self_test() {
  local fails=0 cases=0
  ok() { # <service> <url> <want-host> <want-port>
    cases=$((cases + 1))
    if parse_endpoint "$1" "$2"; then
      if [ "$EP_HOST" != "$3" ] || [ "$EP_PORT" != "$4" ]; then
        echo "FAIL parse $2 -> $EP_HOST:$EP_PORT, want $3:$4"
        fails=$((fails + 1))
      fi
    else
      echo "FAIL parse $2 refused ($EP_ERROR), want $3:$4"
      fails=$((fails + 1))
    fi
  }
  bad() { # <service> <url> -- must refuse, never guess an endpoint
    cases=$((cases + 1))
    if parse_endpoint "$1" "$2"; then
      echo "FAIL parse $2 accepted as $EP_HOST:$EP_PORT, want refusal"
      fails=$((fails + 1))
    fi
  }
  # Scheme spellings and default ports.
  ok postgres 'postgres://localhost:5432/db' localhost 5432
  ok postgres 'postgres://localhost/db' localhost 5432
  ok postgres 'postgresql://localhost/db' localhost 5432
  ok postgres 'postgresql://user:pass@localhost/db?sslmode=require' localhost 5432
  ok redis 'redis://localhost' localhost 6379
  ok redis 'rediss://localhost' localhost 6379
  ok redis 'rediss://:pass@localhost:6380/0' localhost 6380
  ok postgres 'POSTGRES://localhost:5432/db' localhost 5432
  ok postgres 'Postgres://localhost/db' localhost 5432
  ok redis 'REDISS://localhost' localhost 6379
  # Userinfo: password may contain @ and :; last @ wins.
  ok postgres 'postgres://user:p@ss@localhost:5432/db' localhost 5432
  ok postgres 'postgres://user:p:ss@localhost:5432/db' localhost 5432
  ok postgres 'postgres://user@localhost/db#frag' localhost 5432
  # Path/query/fragment never leak into the endpoint.
  ok postgres 'postgres://localhost?sslmode=require' localhost 5432
  ok postgres 'postgres://localhost:5432?sslmode=require' localhost 5432
  ok postgres 'postgres://localhost/db?x=@evil:1234' localhost 5432
  ok redis 'redis://localhost:6379/0' localhost 6379
  # IPv6 literals, bracketed, with and without a port.
  ok postgres 'postgres://[::1]:5432/db' '::1' 5432
  ok postgres 'postgres://[::1]/db' '::1' 5432
  ok redis 'redis://user:pass@[2001:db8::1]' '2001:db8::1' 6379
  # Empty port is the scheme default (URL grammar), leading zeros are decimal.
  ok postgres 'postgres://localhost:/db' localhost 5432
  ok postgres 'postgres://localhost:05432/db' localhost 5432
  # Refusals: wrong lane, garbage, and ports that are not ports.
  bad postgres 'redis://localhost:6379/0'
  bad redis 'postgres://localhost:5432/db'
  bad postgres 'mysql://localhost:3306/db'
  bad postgres 'garbage'
  bad postgres ''
  bad postgres 'postgres://'
  bad postgres 'postgres:///db'
  bad postgres 'postgres://localhost:abc/db'
  bad postgres 'postgres://localhost:5432abc/db'
  bad postgres 'postgres://localhost:99999/db'
  bad postgres 'postgres://localhost:0/db'
  bad postgres 'postgres://::1/db'
  bad postgres 'postgres://[::1]x/db'
  bad postgres 'postgres://local host/db'
  bad redis 'rediss://localhost:notaport'
  # Unset service vars refuse by name, exit 2, before any cargo runs.
  local self="${BASH_SOURCE[0]}" out rc
  cases=$((cases + 1))
  out="$(env -u OZ_TEST_PG_URL -u OZ_TEST_REDIS_URL bash "$self" 2>&1)" && rc=0 || rc=$?
  if [ "$rc" -ne 2 ]; then
    echo "FAIL unset vars exit $rc, want 2"; fails=$((fails + 1))
  fi
  case "$out" in
    *OZ_TEST_PG_URL*) ;;
    *) echo "FAIL unset refusal does not name OZ_TEST_PG_URL: $out"
       fails=$((fails + 1)) ;;
  esac
  cases=$((cases + 1))
  out="$(env -u OZ_TEST_REDIS_URL OZ_TEST_PG_URL='postgres://127.0.0.1:1/db' \
    bash "$self" 2>&1)" && rc=0 || rc=$?
  if [ "$rc" -ne 2 ]; then
    echo "FAIL unset redis exit $rc, want 2"; fails=$((fails + 1))
  fi
  case "$out" in
    *OZ_TEST_REDIS_URL*) ;;
    *) echo "FAIL unset refusal does not name OZ_TEST_REDIS_URL: $out"
       fails=$((fails + 1)) ;;
  esac
  # A refused endpoint (nothing listening) exits 2 naming host:port; run in a
  # subshell because probe_service exits. Port 1 on loopback is refused.
  cases=$((cases + 1))
  out="$(probe_service postgres 'postgres://127.0.0.1:1/db' 2>&1)" && rc=0 || rc=$?
  if [ "$rc" -ne 2 ]; then
    echo "FAIL refused probe exit $rc, want 2"; fails=$((fails + 1))
  fi
  case "$out" in
    *'NOT reachable at 127.0.0.1:1'*) ;;
    *) echo "FAIL refused probe message: $out"; fails=$((fails + 1)) ;;
  esac
  # A reachable endpoint reports reachable: bind an ephemeral loopback port
  # with python3 (the gates' interpreter) and probe it before it closes.
  if command -v python3 >/dev/null 2>&1; then
    cases=$((cases + 1))
    local port_file listener_pid port
    port_file="$(mktemp)"
    python3 -c '
import socket, sys, time
s = socket.socket()
s.bind(("127.0.0.1", 0))
s.listen(1)
open(sys.argv[1], "w").write(str(s.getsockname()[1]))
time.sleep(10)
' "$port_file" &
    listener_pid=$!
    port=""
    local tries=0
    while [ -z "$port" ] && [ "$tries" -lt 50 ]; do
      port="$(cat "$port_file" 2>/dev/null || true)"
      [ -n "$port" ] || sleep 0.1
      tries=$((tries + 1))
    done
    out="$(probe_service redis "redis://127.0.0.1:$port/0" 2>&1)" && rc=0 || rc=$?
    kill "$listener_pid" 2>/dev/null || true
    rm -f "$port_file"
    if [ "$rc" -ne 0 ]; then
      echo "FAIL reachable probe exit $rc: $out"; fails=$((fails + 1))
    fi
    case "$out" in
      *"redis reachable at 127.0.0.1:$port"*) ;;
      *) echo "FAIL reachable probe message: $out"; fails=$((fails + 1)) ;;
    esac
  fi
  if [ "$fails" -ne 0 ]; then
    echo "rust-cov-preflight self-test: $fails of $cases cases FAILED" >&2
    return 1
  fi
  echo "rust-cov-preflight self-test: OK ($cases cases)"
}

if [ "${1:-}" = "--self-test" ]; then
  self_test
  exit $?
elif [ -n "${1:-}" ]; then
  # A mistyped flag must not silently fall through to the cargo suites.
  echo "usage: bash scripts/verify/verify-rust-cov-preflight.sh [--self-test]" >&2
  exit 2
fi

cd "$(git rev-parse --show-toplevel)"

for v in OZ_TEST_PG_URL OZ_TEST_REDIS_URL; do
  if [ -z "$(eval echo \"\${$v:-}\")" ]; then
    echo "rust-cov-preflight: $v is unset -- a service-gated lane would measure as dark" >&2
    exit 2
  fi
done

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
