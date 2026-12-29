# Boolean B: CHECK migration slice design

Status: slices 1-2 landed 2026-12-29 (census baseline, verify-boolean-reads
gate wired into gates.json / check.sh / dev-ci static-gates / pre-commit
drift), plus exact `pg_bool` and sync-ingest BoolOrInt refusals. This plan
is the ready-to-start design for slice 3 (CHECK migrations) and slice 4
(re-bank). The migration was deliberately not half-landed in the census run:
it rebuilds 21 tables and extends the PG generator, which deserves its own
verified slice.

## Census facts the design rests on

- 32 boolean-shaped columns in the final migrated SQLite schema, PG twin in
  parity: 5 already `CHECK (col IN (0, 1))`, 24 pending-check across 21
  tables, 3 exempt priority-ordering integers (`kds_routing_rules.priority`,
  `offline_queue.priority`, `outbox.priority`). `kds_orders.priority` is a
  boolean flag and is pending-check.
- No TEXT and no nullable boolean columns: every pending column is
  `INTEGER NOT NULL` with default 0 or 1, so `IN (0, 1)` breaks no
  NULL/TEXT semantics.
- None of the 21 pending tables carries a trigger, and the schema has no
  views, so table rebuilds need index recreation only (49 named indexes
  across the 21 tables; `users` 9, `tax_rates` 8, `products` 6 are the
  largest). Inbound foreign keys exist (for example into `products`,
  `users`, `locations`, `terminals`), so rebuilds run under
  `PRAGMA defer_foreign_keys = ON` like the payments/product-type rebuild
  precedents.
- 31 baselined projection read sites (26 baseline entries) remain after the exact-door slice;
  85 fail-closed `= 1` SQL reads and the exact helpers already agree with
  the repair ruling below.

## Repair ruling (already approved)

Existing rows outside {0, 1} are repaired fail-closed to 0 with a logged
list, because every `= 1` eligibility gate already treats those rows as
inactive today: 0 is the only value that changes no gate behaviour.
Normalizing nonzero to 1 would activate rows the gates currently refuse;
refusing the migration would strand a corrupt install.

Logged list: a dedicated `boolean_repair_log` table (id, table_name,
column_name, row_id, old_value, repaired_at), written by the migration
before each repair UPDATE. Not `audit_log`: that table is hash-chained and
a migration cannot extend the chain honestly. The repair table is local
evidence; it needs a PG twin entry via the generator (RLS-exempt with a
documented reason, like other local bookkeeping) and the schema-surface
pins move by exactly one table.

## SQLite slice

1. One migration file appended at the registry tail, generated -- not
   hand-written -- from the final migrated schema: for each of the 21
   tables, emit repair-log INSERT + repair UPDATE per pending column, then
   the rebuild (`CREATE TABLE <t>_new` with the final DDL plus
   `CHECK (col IN (0, 1))` on each pending column, copy, drop, rename,
   recreate named indexes verbatim from sqlite_master). Generation script
   lives beside the PG generator and is re-runnable; the generated SQL is
   committed and reviewed as text.
2. Idempotency / drift re-apply: the runner re-applies a migration whose
   file was edited. A rebuild consumes the state it transforms, so this
   migration joins the DB-03 set pinned by
   `cosmetic_edit_to_any_migration_re_applies_cleanly` -- update that pin
   in the same change with the reason, and freeze the file after landing.
3. Timing proof before shipping: apply the migration to a realistic
   fixture (seeded store DB with large `products` / `users` / `kds_orders`)
   and record wall time in the commit message; rebuilds copy whole tables
   on merchant hardware at boot.
4. Tests: fresh DB has CHECK on all 29 boolean columns (gate flips the 24
   baseline entries pending-check -> check in the same change; the gate
   fails if the flip is forgotten); upgraded DB with planted 2/-1 rows in
   every pending column repairs to 0, logs each row, and afterwards
   refuses INSERT/UPDATE of 2/-1 by CHECK; foreign-key check clean;
   schema-surface pins updated only for the repair table.

## PostgreSQL parity

Fresh PG databases get the CHECKs for free: regenerate
`20260813_init.pg.sql` with `scripts/db/generate-pg-migration.py` after the
SQLite migration lands (the generator dumps final SQLite state). Existing
PG databases do not: `CREATE TABLE IF NOT EXISTS` is inert for constraints,
and the generator's convergence section currently reconciles columns and
dropped indexes only. Extend the generator with a boolean-CHECK convergence
block, generated from the same census: per pending column, a guarded DO
block that (a) logs corrupt rows with RAISE NOTICE (table, column, id, old
value), (b) updates them to 0, (c) adds the named constraint
`chk_<table>_<column>_boolean` if absent. Determinism proof is the
generator's existing `--check` double-render; add a generator self-test
fixture with a pre-existing table lacking the constraint.

## Sync ingest

Already exact: cloud `pg_bool`, api `pg_bool`, and the location
BoolOrInt deserializer refuse 2/-1 by name. Remaining ingest doors to
audit in this slice: snapshot materialize paths that write boolean columns
from JSON (`apps/cloud-server/src/sync_store/sqlite.rs` bool-get reads are
baselined; the write side must refuse a non-boolean JSON number for a
boolean column by name rather than letting the new CHECK surface as an
unnamed constraint error). Each refusal gets a planted 2/-1 test.

## Slice 4: re-bank

Remove refusal arms only where CHECK + gate make them provably unreachable
and the door does not face an untrusted writer. Keep exact refusals on
sync/import/PG doors (foreign writers, pre-migration rows). The
`!= 0` projections on now-CHECKed columns (pinned, dead_lettered) become
safe but stay baselined until converted to the exact helper or deleted;
return any freed core lines to the ceiling buffer, do not spend them.

## Risks

- Rebuild order vs inbound FKs: defer_foreign_keys plus a final
  `PRAGMA foreign_key_check` assertion in tests; never `foreign_keys=OFF`
  silently.
- Older sync peers sending 2/-1: refused by name at ingest (above), never
  silently coerced; the CHECK is the backstop, not the error message.
- A merchant DB with a corrupt row in a unique-indexed boolean-adjacent
  column (for example `locations.is_primary` partial unique): repair to 0
  cannot violate a partial `= 1` unique index, but the fixture test must
  plant that case explicitly.
