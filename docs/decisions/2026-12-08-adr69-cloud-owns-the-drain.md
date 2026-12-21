---
num: 69
area: cloud
title: "ADR-69: The cloud owns the drain — queued terminal sales materialize at push, not in a later sweep"
status: ACCEPTED — Option A (materialize inside the push transaction)
---

# ADR-69: The cloud owns the drain — queued terminal sales materialize at push, not in a later sweep

**Status:** ACCEPTED — Option A (materialize inside the push transaction)
**Date:** 2026-12-08
**Recorded against:** branch `0.0.42`
**Owner:** cloud/sync lane (implementation post-freeze; see §6)
**Related:** ARCH-01 (`docs/records/findings/audit-open-findings.md`), `docs/plans/_active/plan-freeze-window-0.0.42.md` §3.5, `apps/cloud-server/src/sync_store.rs`, `apps/cloud-server/src/email_pg/analytics.rs`, `crates/kasirmu-core/migrations/20260813_init.pg.sql`
**Tags:** cloud, sync, offline-queue, reporting, tenancy

---

## 1. Context

A POS terminal that loses the network queues its work in `offline_queue` and pushes it to
`POST /api/sync/push` when the link returns. The cloud accepts those items and stores them
— `SyncStore::push_batch` (`apps/cloud-server/src/sync_store.rs:181`) inserts into
`offline_queue` and returns a per-item `PushOutcome`. **Nothing then reads that table to
write revenue.**

The report surface does not read the queue either. The daily-revenue aggregate
(`apps/cloud-server/src/email_pg/analytics.rs:187`) opens with

```sql
SELECT … FROM sales s1
 WHERE s1.status = 'completed' AND s1.tenant_id = $3
```

and joins `sale_lines` and `refunds` to it. So the report's truth is the PG revenue
tables, and those are populated by exactly two things today: the
`migrate_sqlite_to_pg` cutover tool, and the REST `POST /api/v1/sales` path. A sale that
only ever travelled through the queue is stored, acknowledged to the terminal, and
**invisible to every report the merchant is emailed.**

This is ARCH-01, and it was recorded rather than silently patched because the fix is an
ownership question, not a missing `UPDATE`: who owns the write into the cloud revenue
tables, what makes a replay idempotent, and where the tenant attribution of a queued row
comes from.

### 1.1 What the tree already gives us

The pieces needed for a decision already exist; none of them is a new invention:

- `offline_queue` carries **`sale_id`** and **`origin_terminal_id`** alongside the opaque
  `payload` and `action` (`crates/kasirmu-core/migrations/20260813_init.pg.sql:365-366`,
  written by the INSERT at `apps/cloud-server/src/sync_store.rs:222`). The sale id is
  **generated on the terminal**, so it is stable across retries.
- The REST path already has an idempotency contract for that same id —
  `sale_idempotency (tenant_id, key, sale_id)`
  (`crates/kasirmu-core/migrations/20260813_init.pg.sql:641-643`).
- Tenant attribution on the push path comes from the **authenticated** push context, never
  from the payload: `push_batch(items, tenant_id)` takes the tenant as a parameter and
  writes it into every row.
- Queued actions are named strings — `complete_sale`, `void_sale`, and friends — so the
  drain is a small dispatch over a known vocabulary, not a general interpreter.

## 2. The decision

**D1 — The cloud owns the drain.** Terminals never write cloud revenue tables directly.
A terminal's authority ends at the queue; materializing that queue into `sales`,
`sale_lines` and `refunds` is the cloud's job, performed under the cloud's own tenancy
rules. The terminal cannot be the authority for `tenant_id` on a cloud row, and RLS is
meaningless if it could.

**D2 — Materialization happens at push, inside the same transaction as the queue insert.**
An item is either stored *and* applied, or neither. There is no window in which the cloud
has acknowledged a sale it will only apply later — that window is what makes an
out-of-band sweep hard to reason about, and it is the same class of gap this ADR exists to
close.

**D3 — Idempotency is the terminal's sale id, checked by the existing
`sale_idempotency` contract.** A retried push carries the same id and must be a no-op,
not a second sale. The mechanism is already in the schema; the drain reuses it rather than
inventing a second key.

**D4 — One materializer, shared with REST.** `POST /api/v1/sales` and the drain must call
the same function. Two code paths that both write `sales`/`sale_lines`/`refunds` will
diverge — this repository has paid for that lesson before (CUR-02: the PG INSERT silently
dropped five tender columns that `pg::get_sale` reads).

**D5 — Failure is at-least-once, never at-most-once.** If materialization fails, the
transaction rolls back and the item is not acknowledged; the terminal retries. Losing a
sale is the one outcome that is never acceptable, and D3 is what makes retrying safe.

## 3. Options considered

### Option A — Materialize inside the push transaction — **ADOPTED**

The push handler dispatches `action` to the shared materializer within the same
transaction that inserts the queue row. A rejected/duplicate item short-circuits to
`Rejected` exactly as it does today.

- **For:** no acknowledged-but-unapplied window (D2); tenant from auth (D1); retry safety
  from the terminal id (D3); one materializer (D4); no new table, no new schema, no new
  money path.
- **Against:** push latency now includes the sale write. Acceptable — the push is already a
  batched, retried, background operation, and a 500-item page is already chunked
  (`MULTIROW_CHUNK = 500`).

### Option B — An out-of-band drain worker

A job polls `offline_queue` for pending rows and applies them, marking each `synced`.

- **For:** push stays cheap; a failed materialization is retried without involving the
  terminal.
- **Against:** it re-creates the gap in a new form — an item is acknowledged at push and
  applied *later*, so "the terminal says it synced, the report disagrees" remains possible
  for as long as the worker is behind, and becomes permanent if the worker is down and
  nobody notices. It also needs its own liveness signal, its own tenant scoping, and its
  own idempotency, all of which A gets for free from the request context. The worker is
  the right shape only if push latency is measurably a problem; nothing measures that
  today.

### Option C — Reports read the queue instead of materializing

Leave the revenue tables alone and teach the report queries to union in queued payloads.

- **Rejected on principle.** The payload is opaque JSON by contract; teaching every report
  to parse it moves the schema of a sale into the reporting layer, duplicates the money
  rules (rounding, tender currency, refund netting) into SQL that no test covers, and
  guarantees the local and cloud reports disagree. It also cannot answer a refund, which
  is a *separate* queue action against a sale that may not be materialized yet.

## 4. Consequences

- **Positive:** a merchant's emailed report can finally reflect a terminal sale. The queue
  stops being a write-only table. ARCH-01 closes at the mechanism level rather than by
  re-scoping a report.
- **Positive:** no schema migration, no new table, no change to the money representation.
  The freeze's schema and money invariants are untouched.
- **Negative:** the push path gets slower and gains a failure mode it did not have —
  a malformed payload can now fail a push that previously succeeded. Mitigation is
  per-item isolation (the existing SAVEPOINT/per-item outcome machinery), so one bad item
  cannot take its batch down.
- **Negative:** cutover history stays as it is. Rows queued *before* this lands are not
  retroactively materialized; that is a backfill decision, listed in §5 as explicitly not
  taken here.

## 5. What this ADR does NOT decide

Stated so the decision cannot be read as wider than it is:

- **No backfill** of historical `offline_queue` rows into the revenue tables. Whether
  that is worth doing, and whether it would double-count against the cutover copy, is a
  separate question with its own evidence requirement.
- **No change to refund netting semantics.** ADR-65-adjacent reporting rules are untouched;
  a queued `void_sale` materializes as a refund row through the same rules the REST path
  uses.
- **No implementation under the freeze.** This ADR is a decision, not a work order: the
  freeze declaration permits critical fixes, test hardening and release automation, and
  this is none of those.
- **No promise that Option A survives contact with measurement.** If the added push
  latency proves material, a later ADR may move the materialization out of band — but it
  would have to solve the acknowledged-but-unapplied window that B leaves open, and it
  would supersede this record rather than quietly contradict it.

## 6. Implementation sketch (post-freeze, owner: cloud/sync lane)

1. Extract the REST sale-write into a shared `materialize_sale(tx, tenant_id, payload)`
   in the cloud server; have `POST /api/v1/sales` call it (D4). Pure refactor, provable
   by the existing route tests.
2. Dispatch `action` inside `push_batch`'s transaction: `complete_sale` →
   `materialize_sale`, `void_sale` → the refund path, everything else → today's
   behaviour (stored only).
3. Idempotency through `sale_idempotency` on the terminal's sale id (D3).
4. Tests: a pushed `complete_sale` appears in the daily-revenue aggregate; a retried push
   does not double it; a malformed payload rejects its own item and leaves its batch
   intact; a foreign tenant's queued row cannot land under another tenant.
5. Acceptance: the report aggregate returns the queued sale, and the existing REST and
   cutover tests stay green.

## 7. Status of the underlying finding

ARCH-01 in `docs/records/findings/audit-open-findings.md` stays **open** until §6 lands
and is proven — this ADR decides the shape of the fix, it does not perform it. **The
finding already carries the pointer** (line 43 records that the decision is taken and
names this record), so a reader who starts at the finding learns that the ownership
question is answered and only the work remains.

<!-- Audit stamp: 2026-12-08 · docs-auditor · status: ACCURATE AFTER REPAIR — 2 coordinate
     corrections and 1 stale "to do" that had already been done; the decision itself is untouched.
     This is a decision-only record (implementation is explicitly deferred to §6 post-freeze), and it
     is unusually careful: it states what it does NOT decide, names the option it rejected and why,
     and refuses to claim an implementation it did not perform. Everything it says the tree already
     gives it, the tree does give.
     VERIFIED AGAINST THE TREE, one anchor at a time:
       · `SyncStore::push_batch` at `apps/cloud-server/src/sync_store.rs:181`, taking
         `(items, tenant_id)` — so tenant attribution is a parameter, exactly as §1.1 claims.
       · the queue INSERT at `apps/cloud-server/src/sync_store.rs:222`, writing `origin_terminal_id`
         and `sale_id` among its eleven columns.
       · `offline_queue` really does carry both columns in
         `crates/kasirmu-core/migrations/20260813_init.pg.sql`.
       · `sale_idempotency` really does key on `(tenant_id, key, sale_id)`.
       · `MULTIROW_CHUNK = 500` at `apps/cloud-server/src/sync_store.rs:79`, so Option A's "a
         500-item page is already chunked" is a real constant and not a guess.
       · the daily-revenue aggregate at `apps/cloud-server/src/email_pg/analytics.rs:187` opens the
         CTE it quotes, and the `status = 'completed' AND tenant_id = $3` filter is there.
       · `complete_sale` / `void_sale` are a real action vocabulary (`kasirmu-core/src/db/offline.rs`
         is the table the conflict-resolution tests cite them from).
       · "populated by exactly two things today" — the `migrate_sqlite_to_pg` cutover bin exists
         (`apps/cloud-server/src/bin/migrate_sqlite_to_pg/`), and `POST /api/v1/sales` is the REST
         path; no third writer was found.
       · ARCH-01 exists at `docs/records/findings/audit-open-findings.md:43` and is genuinely open.
       · `docs/plans/_active/plan-freeze-window-0.0.42.md` §3.5 is "ARCH-01 — decide, do not build"
         (line 123), with the matching checklist row at line 171.
     REPAIRED: (1) `init.pg.sql:366` cited for BOTH columns — `sale_id` is at 366 and
     `origin_terminal_id` at 365, so the citation is now the range `:365-366`; (2)
     `sale_idempotency`'s triple was given as `:641-644`, but 644 is `created_at`, so the triple is
     `:641-643`; (3) §7 said the finding "should gain a pointer to this record when it is next
     touched" — it already has one, and it records the decision in full. A "should" that has already
     happened reads as outstanding work to everyone who comes after, which is the one way this
     document could waste a reader's time.
     NOT MEASURED: the claim that no third writer populates the revenue tables was checked by
     reading the cutover bin and the REST route, not by tracing every INSERT in the cloud server —
     a broader grep would be the way to falsify it. The ARCH-01 finding's own OPEN status was read,
     not re-derived. No implementation exists to verify: §6 is a sketch, and this ADR is honest that
     it is one. -->

> last audited 08-12-26 by docs-auditor
