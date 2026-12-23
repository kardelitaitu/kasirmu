#!/usr/bin/env bash
# RLS cutover acceptance harness — what CI runs, and what an operator can run
# locally before a cutover.
#
# It builds a THROWAWAY database from the generated Postgres schema
# (crates/kasirmu-core/migrations/20260813_init.pg.sql), applies BOTH shipped
# cutover scripts, logs in as the `oz_app` role they create, and requires the
# live posture to read `enforced` with every protected table granted.
#
# Needs a SUPERUSER connection URL: the harness creates a database and a role.
# Never point this at production — it creates and drops databases.
#
#   bash scripts/db/rls-cutover-acceptance.sh
#   OZ_TEST_PG_URL=postgres://user:pass@host:5432/postgres \
#     bash scripts/db/rls-cutover-acceptance.sh
#
# Defaults to the local OrbStack dev container documented in AGENTS.md §5.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
url="${OZ_TEST_PG_URL:-postgres://postgres:postgres@localhost:15432/postgres}"

command -v cargo >/dev/null 2>&1 || {
    echo "cargo is not on PATH; add it (AGENTS.md §5) and re-run" >&2
    exit 2
}

cd "$root"
OZ_TEST_PG_URL="$url" cargo test -p kasirmu-cloud --features pg-tests \
    --bin kasirmu-cloud pg_rls_cutover_acceptance -- --nocapture
