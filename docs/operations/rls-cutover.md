# RLS cutover — apply, accept, roll back

PostgreSQL row-level security is what makes the cloud server tenant-isolated at
the database layer. This page is the operator procedure: what the scripts do,
how to prove the result, and how to undo it. It is the runbook the code comments
in `scripts/db/rls-cutover*.sql` point at.

## 1. What "cut over" means

The generated schema (`crates/kasirmu-core/migrations/20260813_init.pg.sql`)
already creates a `tenant_isolation` policy on every tenant table. A policy is
inert while the role reading it is a superuser or owns the table, which is the
normal state of a fresh dev database. The cutover makes the policy effective:

| Piece | Script | Effect |
|---|---|---|
| Role + grants + FORCE on the main set | `scripts/db/rls-cutover.sql` | Creates `oz_app` (NOLOGIN) and the read/write roles, `GRANT`s the protected tables, `ALTER TABLE … FORCE ROW LEVEL SECURITY` on 24 tables |
| FORCE on the remainder | `scripts/db/rls-cutover-force-remaining.sql` | FORCEs `sale_lines`, `sale_idempotency`, `locations`, `edc_terminals`, `receipt_number_counters`, `entity_index_cursors`, `entity_index_tombstones` |

Both scripts are pure, idempotent SQL, executed verbatim by the tests
(`include_str!`). The authoritative table list is `EXPECTED_RLS_TABLES` in
`apps/cloud-server/src/db.rs`, pinned to the generator's `RLS_TABLES` by a unit
test — 31 tables today (promoted 2026-12-23: `snapshot_versions`,
`webhook_endpoints`). Never hand-maintain a count in prose here: re-derive it.

The policy the cutover relies on scopes **both** `USING` and `WITH CHECK` to
`tenant_id = current_setting('oz.tenant_id', true)`. The posture checks below
verify that exact predicate on every protected table, plus FORCE and RLS
enabled, plus one policy per table, plus the connection role's `SELECT` grant.

## 2. Preflight

1. **Back up first.** Take a dump before any DDL:
   `docker exec <container> pg_dump -U postgres -Fc <db> > pre-cutover.dump`
   (production: the managed snapshot/backup equivalent).
2. **Use a superuser connection.** The scripts create roles and run `ALTER
   TABLE`, so a normal application role cannot apply them.
3. **Confirm the target.** `SELECT current_database(), current_user;` and note
   which container/host you are on. The cutover is safe to re-run but never
   safe to aim at the wrong database.
4. **Check the app role.** The scripts expect the generated names (`oz_app`,
   `oz_webhook_resolver`, …). A database built by an older revision still works:
   both scripts are idempotent, so run them in order regardless.

Local dev container (AGENTS.md §5):

```bash
docker exec -i oz-pg-test-15432 psql -U postgres -d postgres -v ON_ERROR_STOP=1 \
  -f /dev/stdin < scripts/db/rls-cutover.sql
docker exec -i oz-pg-test-15432 psql -U postgres -d postgres -v ON_ERROR_STOP=1 \
  -f /dev/stdin < scripts/db/rls-cutover-force-remaining.sql
```

## 3. Apply

Run in order as a superuser, with `ON_ERROR_STOP=1`:

1. `scripts/db/rls-cutover.sql`
2. `scripts/db/rls-cutover-force-remaining.sql`

Do not stop between them: the first leaves 24 of 31 tables forced, which reads
as `partially_enforced` — a legitimate intermediate state, not an accepted one.
The boot gate (see §5) refuses that state in production.

## 4. Accept — prove it took

Acceptance has three independent signals; a real cutover should satisfy all of
them.

### 4.1 The harness (CI and local)

`scripts/db/rls-cutover-acceptance.sh` builds a throwaway database from
`PG_INIT`, applies both scripts, logs in as `oz_app`, and requires the verdict
`enforced` with every protected table granted. It needs a **superuser URL**
because it creates a database and a role; it never touches existing data.

```bash
bash scripts/db/rls-cutover-acceptance.sh
OZ_TEST_PG_URL=postgres://postgres:postgres@localhost:15432/postgres \
  bash scripts/db/rls-cutover-acceptance.sh
```

CI runs the same script as the `rls-cutover-acceptance` job in
`.github/workflows/dev-ci.yml` on every Rust change, so a script or schema edit
that breaks cutover fails CI before it can reach a deployment.

### 4.2 The live acceptance test (operator, opt-in)

`pg_integration_rls_cutover_is_complete` in
`apps/cloud-server/src/db_tests.rs` is opt-in because it must connect **as the
cutover role** to a database you already cut over:

```bash
OZ_RLS_CUTOVER_ACCEPTANCE=1 \
OZ_TEST_PG_URL=postgres://oz_app:<password>@host:5432/<db> \
  cargo test -p kasirmu-cloud --features pg-tests --bin kasirmu-cloud \
  pg_integration_rls_cutover_is_complete -- --nocapture
```

The test refuses a superuser URL (`cutover acceptance requires a non-superuser
role`); that panic is the guard, not a flake. Set `OZ_RLS_CUTOVER_ACCEPTANCE=1`
only for this run — the default CI suite leaves it unset and skips the test.

### 4.3 Runtime surfaces

`GET /health` carries:

```json
{
  "rls_posture": "enforced",
  "rls_protected_tables": 31,
  "rls_forced_tables": 31,
  "rls_granted_tables": 31
}
```

`rls_granted_tables` below `rls_protected_tables` means the schema is
policy-complete but the process's role is missing a `GRANT` — the verdict reads
`incomplete_policy_set` rather than `enforced`, which is the desired failure
direction (requests would fail closed with permission denied).

`GET /metrics` exposes the same counts as gauges, updated by the health probe:

| Metric | Meaning |
|---|---|
| `oz_rls_enforced` | 1 only when the last probe read `enforced` |
| `oz_rls_protected_tables` | Tables carrying the tenant policy |
| `oz_rls_forced_tables` | Tables with FORCE |
| `oz_rls_granted_tables` | Tables the connection role can read |
| `oz_rls_expected_policies` | Generator's expected total |
| `oz_tenantless_rejections_total` | Requests refused for a JWT with no tenant claim |

Alert on `oz_rls_enforced == 0` in production, and treat any drop from
`expected` in `oz_rls_protected_tables` as a schema regression.

## 5. Boot gate

`report_rls_posture` refuses to boot unless the posture is `enforced` — in
**every** environment (ADR-83 D2), not only when `OZ_PRODUCTION=1`. A catalog
that cannot be read is refused too: unknown is not enforced. `OZ_PRODUCTION` no
longer gates this; it only shapes the environment (TLS requirement, JSON logs,
API-secret requirement).

`OZ_ALLOW_RLS_UNENFORCED=1` (legacy alias `OZ_ALLOW_INERT_RLS=1`) overrides
that refusal deliberately and is an emergency/cutover lever, not a normal
setting — setting it means "run with tenant isolation not proven". It is logged
at ERROR on every boot and reported on `/health` as
`"rls_unenforced_waived":true` with `"posture_ok":false`, so the weakened
state is auditable. Never set it to silence a failed cutover; fix the cutover.

## 6. Roll back

FORCE is the switch that matters, and it is non-transactional — plan the window.

1. **Drop FORCE on every protected table.** Query `EXPECTED_RLS_TABLES` or iterate
   `pg_class.relforcerowsecurity`. Per table:
   `ALTER TABLE <table> NO FORCE ROW LEVEL SECURITY;`
2. **Leave the roles and grants.** They are inert without FORCE and removing
   them is how a second attempt loses its path back. `oz_app` staying NOLOGIN
   is the expected steady state.
3. **Restore the dump only if data or schema also changed.** The cutover itself
   changes no data; a dump restore is for a wider incident and should be done
   before step 1 if both are needed.
4. **Verify the rollback direction.** `/health` must read
   `bypassed_by_owner_role` (no table forced) or `partially_enforced` (some
   forced) — *not* `enforced`. Run the acceptance harness only against the
   throwaway database, never the live one, after a rollback.

Every process refuses to boot after a rollback, `OZ_PRODUCTION` or not; that
is the gate working. Roll back the application deploy together with the DDL, or
set `OZ_ALLOW_RLS_UNENFORCED=1` for the rollback window and remove it
immediately after.

## 7. Reading the verdicts

| `rls_posture` | Meaning | Action |
|---|---|---|
| `enforced` | Every expected table has RLS, FORCE, one correctly-scoped policy, and the role can read it | None |
| `partially_enforced` | Some tables are FORCEd, some not | Finish §3 (usually the completion script) |
| `bypassed_by_owner_role` | No table is FORCEd | Apply both scripts |
| `bypassed_by_superuser` | The connection role is a superuser | Connect as `oz_app`, not `postgres` |
| `bypassed_by_role_attribute` | The role has `BYPASSRLS` | Use `oz_app`; never grant `BYPASSRLS` to an app role |
| `incomplete_policy_set` | Missing policy/RLS/FORCE, or the role lacks a table `GRANT` | Compare the three counts on `/health`; re-run the scripts, check grants |
| `no_protected_tables` | The generated schema is not applied here | Apply `PG_INIT` first |
| `unknown` | The catalog read failed | Check DB connectivity and logs |
| `not_applicable` | SQLite | None |

## 8. References

- Scripts: `scripts/db/rls-cutover.sql`, `scripts/db/rls-cutover-force-remaining.sql`
- Harness: `scripts/db/rls-cutover-acceptance.sh`; CI job `rls-cutover-acceptance`
- Runtime check: `EXPECTED_RLS_TABLES` and `RlsPosture` in `apps/cloud-server/src/db.rs`
- Health/metrics: `apps/cloud-server/src/main.rs` (`health_handler`), `apps/cloud-server/src/metrics.rs`
- Tenant guard (JWT must carry a tenant): `require_tenant_claim_middleware` in `crates/kasirmu-api/src/auth.rs`
- Schema generator: `scripts/db/generate-pg-migration.py` (`RLS_TABLES`, `RLS_EXEMPT`)

- [ ] Pilot schema freeze (ADR-79 G6.1): this deploy carries no cloud PG schema change.
