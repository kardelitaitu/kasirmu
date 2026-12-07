## The tablet's Memo surface is structurally empty — KDS Memos have no data path

Verified end to end at `f5d6482f` while reviewing the in-flight expiry-sweep
daemon. Three links, each checked rather than assumed:

1. **The tablet opens its own SQLite file** — `resolve_db_path(app)` →
   `Connection::open(&db_path)` (`mobile-tauri/src/state.rs:104-111`), separate
   from desktop's `StoreDatabaseManager::new(db_dir, …)`
   (`desktop-tauri/src/state.rs:303`).
2. **Memos can only be authored on desktop.** `apps/mobile-tauri/src/commands/
   memo.rs` has exactly two commands — `list_active_memos_scoped:99` and
   `acknowledge_memo_scoped:116`. Desktop has four, adding
   `create_memo_scoped:120` and `publish_memo_scoped:149`.
3. **Memos are not in the sync path.** `sync_pull.rs` references only `products`,
   `tax_rates` and `users`; `memos`/`memo_recipients` appear nowhere in the sync
   or cloud-API code. The 21 "memo" hits under `crates/oz-api/src` are all
   `in-memory` / `open_in_memory` substrings.

So the tablet's `memos` table is **always empty**, and therefore:

- `list_active_memos_scoped` on tablet can only ever return `[]`, and
  `acknowledge_memo_scoped` can only ever fail to find a recipient;
- **the KDS banner cannot display a Memo no matter where it is mounted.** This
  is upstream of the round-17 mount defect, not the same defect — fixing the
  mount moves an empty box;
- the `tablet memo expiry sweep` daemon now in flight will sweep an empty table
  every five minutes, forever. Harmless, but it advertises a capability the
  deployment does not have.

**This reflects on my own round-11 advice and should be said plainly.** I told
the next agent to *register* the read pair on tablet rather than allowlist it,
because the spec puts Memos on KDS. That was right about intent and it correctly
avoided the Legal Entities failure — but registering commands is not the same as
giving them data. The allowlist would have kept the gap visible; the registration
made it invisible. Treat "registered on tablet" as wiring, not capability.

**What actually unblocks KDS Memos**, in ascending cost: declare Phase 2's KDS
cadence requirement a Phase 3 item and say so in the spec (cheapest, and possibly
the honest reading); or route the KDS read through shared cloud-server Postgres
instead of the local file; or sync `memos` + `memo_recipients` to the tablet,
which drags in the tenant-isolation work — `memo_recipients.tenant_id` exists
now, but `terminals.tenant_id` still does not, so the fan-out cannot be scoped
per tenant yet.

> **Update 2026-09-07:** the tenant-isolation half of option three is DONE:
> `terminals.tenant_id` landed as `56653839` (with a backfill to the `default`
> sentinel), and the fan-out was narrowed to per-tenant as `7ed4412b` — both
> branches of `publish_memo`'s recipient fan-out now filter on the memo's
> tenant, with cross-tenant exclusion tests. What remains open is unchanged and
> is the actual blocker: the tablet's `memos` table is still structurally empty
> (memos are not in `sync_pull`, authoring is desktop-only), so the KDS banner
> has a mount and a cadence but no data until one of the three options above is
> chosen. That choice is an owner decision; see the implementation journal.
>
> **Ruled 2026-09-07: option two — cloud read.** The KDS/tablet Memo read
> routes through the shared cloud-server Postgres instead of the
> structurally-empty local file. Scope this choice buys: memos must reach the
> cloud database (authoring stays desktop-local, so a desktop → cloud write
> path for `memos`/`memo_recipients` is part of the slice), the read endpoint
> must be tenant-scoped (`terminals.tenant_id` landed `56653839` and the
> `7ed4412b` fan-out filter carries over), and the read path needs the same
> isolation care the sync option would have — just on the cloud side.

### Cloud-read design (2026-09-07) — REST serving layer, not queue replication

Grounded in how the cloud actually works today, verified before writing:
the sync queue (`POST /api/sync/push|pull` + `SyncQueue::apply_remote` in
`platform/sync/src/queue.rs`) replicates pushed items into each receiving
terminal's **local** database — that is precisely the rejected *sync* option.
The REST surface (`crates/oz-api/src/routes/*` + `pg.rs`) is what writes and
serves from cloud Postgres directly, with RLS (`set_config('oz.tenant_id')`)
and JWT claims (`tenant_id`, `terminal_id` from terminal client-credentials,
`crates/oz-api/src/auth.rs:58`). So the cloud read is built as REST:

**Write half — desktop → cloud, full-state reconciliation.** A new
`POST /api/v1/memos/sync` accepts the tenant's **complete memo state** from
the desktop (every non-deleted memo row + its `memo_locations` +
`memo_recipients`, including `archived_at` on archived rows) and reconciles
PG with it in one transaction: upsert rows `ON CONFLICT (id)`, insert missing
targeting/recipients, and DELETE any PG memo of that tenant absent from the
snapshot (self-healing — a dropped desktop row, including a retention
delete, propagates by omission; no tombstones, no sync markers, no schema).
Desktop pushes best-effort at write time (publish/stop/revise) and
re-pushes the full state on the existing 5-minute memo daemon tick, so a
failed or offline push self-corrects within one cycle; memos are few
(live for days), so the snapshot is bounded. Auth: the same JWT the sync
stack already mints; the server stamps `tenant_id` from claims, never the
body (the push_handler pattern).

**Read half — `GET /api/v1/memos/active?terminal_id=`.** Serves the exact
`MemoDisplayDto` envelope the banner already consumes (`memos` +
server-issued `cadence` from `oz_core::memo` constants — one source of
truth, no drift), reading PG `memos` joined `memo_recipients` where
`status='published' AND expires_at > now`, tenant = claims, ordered
Location-above-Organization (the `7ed4412b`/`list_active_for_terminal`
semantics, ported to PG with RLS). `terminal_id` comes from the query and
must equal `claims.terminal_id` when the token is terminal-scoped (defense
in depth, matching `require_admin_write`'s pattern of scoping device
credentials).

**Tablet integration.** `list_active_memos_scoped` (tablet command) gains a
cloud path: when sync is configured (the existing `SyncConfig`), it fetches
the cloud endpoint and maps the response 1:1; when unconfigured or
unreachable it falls back to the local read (structurally empty — the
banner is silent, exactly today's behaviour, with a `tracing::warn`).
No new UI surface, no parity-gate change (the command name and DTO are
unchanged; the switch is inside the command).

**Work breakdown, in order:** (1) `crates/oz-api/src/pg.rs`:
`sync_memos` (the reconciling upsert) + `list_active_memos_for_terminal`,
both RLS-scoped, with tests; (2) `crates/oz-api/src/routes/memos.rs`: the
two endpoints + auth guards + route registration + tests; (3) desktop:
push-at-write + daemon reconciliation in the memo sweep (requires the
desktop's sync config/token plumbing — reuse, do not invent, the pg sync
daemon's credentials path); (4) tablet: the cloud-first read with local
fallback; (5) cloud retention mirror: the push handler deletes PG archives
past `RETENTION_WINDOW_DAYS` for the tenant (piggyback maintenance — no new
daemon). Each numbered step is one commit.

- **Progress (2026-09-06, round 6):** step (2)'s schema-independent half LANDED
  as `cf69ec3c` — `oz-core::memo` (MemoScope, MemoStatus + DeliveryStatus state
  machines, MemoDuration + expiry, `may_stop` rule, cadence constants; 16
  tests). It needs no migration, so it shipped ahead of the window. Remaining:
  step (1) migration + store (persists these validated states), then (3)-(5).

## `revise_memo` discards its UPDATE's affected-row count — a TOCTOU the new sweep daemon just made reachable

> **✅ RESOLVED 2026-09-06 — committed as `e7b47b83`** (`fix(core): guard
> revise_memo against the expiry-sweep TOCTOU`). The fix is the suggested one:
> `revise_memo` now captures the UPDATE's affected-row count and, on 0 rows
> (sweep raced it to `expired` mid-transaction), errors out before the revision
> INSERT, so the transaction rolls back and `memo_revisions` can never hold a
> revision the memo never had. Everything below is the original finding, kept
> for the reasoning.

Reviewed `e560138e` (Memo revise) on commit. The design is otherwise careful:
tenant-scoped read, non-blank validation, `Published`-only gate, prior revision
rows never mutated, and `published_at`/`expires_at` deliberately left alone so a
correction cannot extend a memo's life. It uses a transaction, as required.

But the guard it wrote into the UPDATE is never read:

```rust
tx.execute(
    "UPDATE memos SET title=?2, body=?3, revision=?4, updated_at=?5
     WHERE tenant_id = ?1 AND id = ?6 AND status = 'published'",
    params![...],
)?;                                    // <- rows-affected discarded
tx.execute("INSERT INTO memo_revisions (...) VALUES (...)", ...)?;
```

**Its own file does this correctly three functions earlier.** `mark_delivered`
(`memos.rs:353-362`) runs the same shape — conditional UPDATE with a status guard
— captures `let changed = …`, and handles `if changed == 0`. So this is a
deviation from local convention, not a matter of taste.

The interleaving that matters:

1. `get_memo` reads the memo: `status = published`, `revision = 1`
2. the expiry sweep transitions it to `expired`
3. the UPDATE's `status = 'published'` predicate matches **0 rows** — silently
4. the INSERT still writes a `revision = 2` row, and the transaction commits
5. the final `get_memo` returns `revision = 1`, `status = expired`

`memo_revisions` now holds a revision the memo never had. That is precisely the
audit-integrity property the feature is named for, broken by the one step that
checks nothing.

**Why this is new rather than pre-existing:** step 2 needs a concurrent writer
that moves `published → expired`, and until `5ee1064a` (the commit immediately
before) the only such writer was a user-facing action. `5ee1064a` added a daemon
that does it on a timer every five minutes. The two commits are individually
fine; it is their combination that opens the window.

**Not empirically proven, and it would be dishonest to imply it was.** The race
cannot be made deterministic from outside: the read happens before
`unchecked_transaction()`, and the test `Store` shares one mutex-guarded
connection, so nothing can interleave between them. A test that hand-ran the two
statements would only demonstrate the author's own SQL, not this code path. The
claim rests on reading the affected-row count away, which is a static fact, plus
the file's own convention at `:360`.

Suggested fix, matching `mark_delivered`: capture the count and, if 0, roll back
the revision insert by returning an error before `tx.commit()` — the transaction
makes that free, since nothing has been written yet.

### Separate, smaller point: `revise_memo` has no path to a user, and no plan step owns one

`git grep revise_memo` returns the definition (`memos.rs:206`) and five call
sites, **all in `memos_tests.rs`**. No command in either shell, no UI reference.
For contrast, `publish_memo` shows up in `apps/desktop-tauri/src/commands/
memo.rs` *and* `lib.rs` — the shape a wired feature has.

That is not sloppiness: the commit is honestly scoped as `feat(core)`, and a
core-first slice is a reasonable way to build. The gap is that **the Phase 2 plan
has no step that would ever wire it.** Step 3's chain is `memo:write` constant →
schema + 8-state machine → owner/admin IPC → deferred manager scoping → display
surfaces. Revise is not named in it, and the word does not appear in any of the
three todo files as a task. Meanwhile the spec states the requirement directly,
at the top of this file: "published content is immutable; corrections create a
new revision" (`todo-global-saas-2.md:28`).

So a spec'd behaviour now has a tested core implementation and no owner for the
last mile — which is the mirror image of round 21's finding, where the tablet had
wiring with no data. Both directions of the same failure: **capability and
wiring get tracked as if they were one thing.** Worth one checkbox naming the
IPC + UI slice, or an explicit note that corrections are out of scope for Phase
2, so the next agent does not have to rediscover which it is.

**Ruled 2026-09-07: corrections are in scope.** The plan step now exists —
see the `revise_memo_scoped` checkbox in the P1 list above (IPC gated
`memo:write`, published-only; the TOCTOU guard is already in the store).

## Assist-pass notes (2026-09-06, DSH) — applies to Memo steps (3) and (4)

**Static-gate baseline: all 24 CI gates pass at HEAD.** Ran the whole
`dev-ci.yml#static-gates` set locally (architecture-boundaries, money-format,
windows-config, unwrap-panic, release-workflow +selftest, pg-schema-drift,
migration-column-types, test-shadow-copies, ipc-parity, invoke-parity,
scoped-reads +selftest, topology-parity, feature-registry,
plugin-guide-parity, ci-docs-drift, ftl-orphans-selftest, bundle-parity-full,
lint-i18n, no-raw-params, scoped-coverage, eol-guard-selftest,
typecheck-gate-selftest) — **24 pass / 0 fail**. Worth stating because nothing
else does: `dev-ci.yml` has no `push` trigger and the pre-commit hook is
opt-in, so on this branch these gates are otherwise unrun until a PR. Re-run
them before declaring a slice verified. UI baseline alongside it: 495 files /
**8798 passed / 5 skipped**, typecheck and eslint clean.

**Hazard for step (4) display surfaces — an unanchored dialog regex makes a
green test that proves nothing.** Found and fixed in `b907b985`. PosScreen has
two controls whose names are substrings of each other ("Save as open bill" vs
"View open bills") opening two modals likewise nested as strings ("Open bill"
vs "Open bills list"). A test clicking `/open bills/i` and asserting
`getByRole('dialog', { name: /open bill/i })` passes against the LIST modal
while believing it opened the INPUT one — and it dragged two correct tests
into `it.skip` that then looked unfixable. Six tests were recovered; four
needed nothing at all, one skip comment blaming "FTL variable interpolation
complexity" was simply false.

Memo will hit exactly this: Organization Memo vs Location Memo are two scopes
with near-identical labels, and the surfaces stack (Location above
Organization). **Anchor the accessible names (`/^open bill$/` style) wherever
one label is a substring of another**, and when a test in a new area fails,
check which control the test actually clicked before assuming the assertion is
wrong.

**Method that made this safe on a shared tree:** establish the skip/no-skip
split by running the file with every `it.skip` flipped, then `git checkout --`
the same file inside the *same* bash invocation, so the working tree was never
left modified while other agents were committing. Every commit this pass used
an explicit pathspec; `b907b985` landed clean alongside an in-flight Memo
migration touching `migrations.rs`/`init.pg.sql`.

### Tenant-isolation gap in the committed Memo schema (`7fed26cc`)

Aimed at the memo store being written right now (`db/mod.rs` + `memo.rs` are
the in-flight files). **Not a blocker claim — a decision to make explicitly
before the store's queries are fixed in shape.**

`memo_revisions` and `memo_recipients` carry **no `tenant_id` column**. The
consequence is not just "RLS cannot cover them" — it is that **they cannot be
tenant-filtered in either backend.** SQLite here is a single shared database
filtered by predicate (`db/offline.rs:275,309,361` — `WHERE … AND tenant_id =
?1`), so a missing column removes the filter there too, not only on Postgres.
Isolation for these two tables rests entirely on every future caller routing
through `memos`.

The sharper problem is that **nothing will ever surface this as debt.** The
generator's to-do block is built from tables that *have* `tenant_id` but are
not covered — `init.pg.sql` currently lists exactly: `image_refs`,
`legal_entities`, `memos`, `sale_lines`, `snapshot_versions`,
`webhook_endpoints`. `memos` is tracked; the two child tables are invisible to
the only mechanism that watches this, because they lack the column the
mechanism keys on.

This deviates from an unambiguous convention in this repo. Child tables get
`tenant_id` denormalized onto them precisely so they can be covered:
`20260814_sale_lines_tenant.sql`, `20260814_tenant_uniqueness.sql`
(`bundle_items`, `product_bundles`, `product_taxes`, `product_variants`),
`20260827_refunds_tenant.sql`, `20260831_per_tenant_unique_rebuild.sql`
(`product_activity`). Three of those are child tables that **are** in
`RLS_TABLES` today — so the pattern is proven in practice, not theoretical.

Why it will actually bite: the migration ships
`idx_memo_recipients_terminal ON memo_recipients(terminal_id,
delivery_status)`, which exists to answer "what is pending at this terminal" —
a query that never touches `memos`. That index is the tell that a direct read
is planned. Phase 1's P0 list also requires isolation tests to cover **Memos**
by name.

Two ways to close it; pick one deliberately:

1. **Follow the convention.** Add `tenant_id TEXT NOT NULL` to both child
   tables, populate it on insert, then add all three Memo tables to
   `RLS_TABLES` in `scripts/generate-pg-migration.py` once the write path sets
   it. Regenerate `init.pg.sql` — pre-commit step 7 and CI both police drift.
2. **Keep the schema and make the dependency explicit.** Forbid direct reads
   on the child tables (every query joins `memos` for its tenant predicate)
   and pin that with the Phase 1 isolation test, so a later caller cannot
   regress it silently.

Option 1 matches how every other child table here was handled. Option 2 is
defensible only if the isolation test genuinely lands — without it the gap is
both real and untracked, which is the combination worth avoiding. Raised for
the owner to decide, deliberately not edited: the migration is committed and
the store is mid-write by another agent.

**Concrete instance — now COMMITTED in `ebddda1f`, not merely in-flight.**
`crates/oz-core/src/db/memos.rs`, Organization-Memo fan-out:

```rust
// Organization Memo: every registered terminal.
None => { let mut s = tx.prepare("SELECT id FROM terminals ORDER BY id")?; … }
```

`terminals` has **no `tenant_id` column** — verified absent from the
`CREATE TABLE terminals` block in *both* `20260813_init.sql` and
`20260813_init.pg.sql`, and `20260907_add_location_tenant_id.sql` adds the
column to `locations` and `user_location_access` only. So terminal tenancy is
transitive: `terminals.bound_location_id → locations.tenant_id`.

That query applies no such filter, so publishing an Organization Memo inserts
a `memo_recipients` row for **every terminal in the shared database, across all
tenants**. The store is otherwise careful — `publish_memo` validates via
`get_memo(tenant_id, …)` and `WHERE tenant_id = ?1 AND id = ?4 AND status =
'draft'` — which makes this one branch a genuine oversight rather than a
convention. Consequences: cross-tenant rows in a tenant's memo, a plausible
path for one company's staff memo to surface on another company's terminal,
and unbounded row growth on every publish. The Location-Memo branch directly
above it *is* scoped (`WHERE bound_location_id = ?1`, and that location is
tenant-validated), so only the `None` arm needs the join.

Suggested shape, matching how tenancy already works for this table:

```sql
SELECT t.id FROM terminals t
  JOIN locations l ON t.bound_location_id = l.id
 WHERE l.tenant_id = ?1
 ORDER BY t.id
```

Note this also silently excludes unbound terminals (`bound_location_id IS
NULL`), which is arguably correct — an unbound terminal belongs to no location,
so it has no provable tenant. Worth stating explicitly in the Memo spec,
because "every registered terminal" currently reads as including them.

**Severity, stated honestly:** latent, not live. Every write path still pins
the staged sentinel — `DEFAULT_TENANT_ID: &str = "default"` in
`legal_entities.rs:17`, and the Phase 1 journal records the sentinel being kept
"until tenant claims are available in the session context" — so today exactly
one tenant exists and the fan-out cannot cross a boundary that isn't there.
The defect is that it becomes cross-tenant data **the moment tenant claims
land**, with no test and no schema constraint to catch it, and by then
`memo_recipients` rows are already persisted. Fixing the query now costs one
JOIN; fixing it later means a backfill plus an isolation incident. Treat it as
cheap-now/expensive-later, not as a shipping blocker.

**The scoping gap predates Memos; Memos is what makes it persist data.**
`db/terminals.rs:22` already runs an unfiltered `FROM terminals ORDER BY name`,
and every other terminal query in that file keys off `id`/`device_id` with no
tenant predicate either. That has been tolerable because terminals were only
ever *read* within a single-tenant install. Writing per-terminal rows into a
tenant-owned table is new: it converts a latent read-side scoping gap into
persisted cross-tenant rows. Phase 1's isolation list names Memos
specifically, so the test that closes this belongs to that P0 item rather than
to the Memo feature alone.

**The specific test that is missing (checked against `memos_tests.rs` as
written now).** The file already has `get_is_tenant_scoped` (cross-tenant read
rejection), `location_memo_fans_out_only_bound_terminals`, and
`publish_fans_out_one_pending_recipient_per_terminal`. What none of them do is
put a **second tenant's** terminal in the database and assert the
Organization-Memo fan-out skips it. `publish_fans_out_one_pending_recipient_per_terminal`
is the one that matters: with a single tenant seeded it passes either way, so
today it would still pass *after* the bug is fixed — it does not pin the
behavior.

The existing helpers make it a ~10-line addition; `seed_terminal` already takes
`bound_location`, and `seed_location` already writes `tenant_id`:

```rust
#[test]
fn org_memo_fanout_excludes_other_tenants_terminals() {
    let store = store();
    // two tenants, one location each, one terminal each
    seed_location_with_tenant(&store, "loc-a", "tenant-a");
    seed_location_with_tenant(&store, "loc-b", "tenant-b");
    seed_terminal(&store, "term-a", Some("loc-a"));
    seed_terminal(&store, "term-b", Some("loc-b"));

    let memo = store.create_memo_draft(&new_memo("tenant-a", None)).unwrap();
    store.publish_memo("tenant-a", &memo.id).unwrap();

    // tenant-b's terminal must NOT receive tenant-a's organization memo
    assert_eq!(recipient_count(&store, &memo.id), 1);
}
```

`seed_location` currently hardcodes `'default'` (`memos_tests.rs:29`), so it
needs a tenant parameter or a sibling — hence the `seed_location_tenant` name
above. Without that the test cannot be written at all, **which is itself the
tell: the fixture cannot express a second tenant, so no fan-out test ever could
have caught this.** Worth checking the same limitation in the Legal Entity and
Location store fixtures.

**One thing the existing tests settle, and it changes the fix.**
`publish_fans_out_one_pending_recipient_per_terminal` seeds both terminals with
`bound_location = None` and asserts 2 recipients — so **unbound terminals do
receive Organization Memos today**, which answers the open question raised
above in the "yes" direction. That means the suggested JOIN is not safe as
written: `JOIN locations ON t.bound_location_id = l.id` silently drops every
unbound terminal and turns that test red. Either:

1. keep unbound terminals in scope and give `terminals` a real `tenant_id`
   (the convention every other child table here followed), or
2. accept that unbound terminals stop receiving org memos, and change that
   test deliberately with the reason recorded.

Option 1 is the only one that is both tenant-safe and behavior-preserving.
Option 2 quietly changes what "every registered terminal" means in the spec.

### Reconciliation — `5f263d11` fixed the schema half and rebutted the rest

**The substantive part was accepted and is verified fixed.**
`20260910_memo_child_tenant_id.sql` denormalizes `tenant_id` onto both child
tables, backfills from the owning memo, adds tenant-scoped indexes, and the
store populates it on both inserts. Confirmed against the regenerated PG init:
`memo_recipients` and `memo_revisions` now appear in the generator's
not-yet-covered list (it went 4 → 6 → **8**), so the *invisibility* problem —
the part that would have let this rot unnoticed — is genuinely closed. Choosing
a follow-up migration over editing `7fed26cc` is also right: the runner
enforces DB-02 checksum-fails-closed on applied migrations.

**The rebuttal is real but over-reads its citation.** `edc_terminals.rs:4` does
say "multi-tenancy that does not exist", quoted accurately — but in context it
argues something narrower: *do not write `'default'` explicitly on inserts,
because that would imply callers thread a tenant when none does yet.* That is a
comment-honesty rule about the write path, not an architectural ruling that
`terminals` should never be tenant-scoped. Phase 1's premise is making the
platform safe to call multi-tenant, and `legal_entities.rs:6` explicitly
anticipates "future tenant claims … supply the resolved tenant".

**Their fix also weakens my own original claim, and that should be said
plainly.** I wrote that one company's staff memo could surface on another
company's terminal. With `memo_recipients.tenant_id` now NOT NULL and populated
from the memo, a correctly-written read (`WHERE terminal_id = ? AND tenant_id =
?`) filters foreign rows out. What survives is narrower: **(a)** unbounded row
growth — every publish still writes one recipient row per terminal in the whole
database — and **(b)** those rows assert a tenant claim about a terminal the
tenant does not own, which is false data even while nothing reads it wrongly.
Neither is a shipping blocker on a single-tenant desktop.

**Still genuinely unresolved: the question cannot be tested.** `seed_location`
hardcodes `'default'` (`memos_tests.rs:29`), so no fixture can place a location
— and therefore a bound terminal — in a second tenant. The new
`publish_populates_child_table_tenant_id` asserts `"default"` for both children,
which confirms plumbing, not isolation. So the fan-out dispute cannot be settled
by a test in either direction today. Prerequisite for closure: a tenant
parameter on `seed_location`. The assertion after that is one line.

**Net:** the durable finding (untracked, unfilterable child tables) is fixed.
The behavioral finding is deferred with a defensible rationale that cites
slightly more than its source says.

## `memos.location_id ON DELETE CASCADE` inverts the schema's own convention

> ### ✅ RESOLVED — committed as `f5d6482f`
>
> The Memo agent picked **option 2 (RESTRICT)** — the one this note called "the
> only option that cannot lose data by accident" — and the migration header
> cites both **CUST-11** and the nine-FK enumeration from the round-14
> correction, so the precedent did the work rather than the preference.
> Verified against the working tree rather than taken on faith:
>
> - **Both** instances fixed, not just the headline one: `memos.location_id`
>   *and* `memo_recipients.terminal_id` → `ON DELETE RESTRICT`.
> - **Correctly left alone:** `memo_revisions.memo_id` and
>   `memo_recipients.memo_id` stay `ON DELETE CASCADE` — true child tables that
>   must go with their memo. That distinction was not spelled out in this note;
>   getting it right is what stops the fix from breaking publish.
> - Reached the generated PG schema: `20260813_init.pg.sql:753` and `:1065` now
>   read `ON DELETE RESTRICT`. `generate-pg-migration.py --check` green (109
>   tables, 134 indexes); `verify-migration-column-types.py` green.
> - Registered in `migrations.rs` via `include_str!`, using the
>   `20260831_per_tenant_unique_rebuild` table-rebuild pattern, since SQLite
>   cannot alter a column's FK in place.
> - Checked the remaining `terminal_id … ON DELETE CASCADE` edges for the same
>   class of problem and they are **not** it: `terminal_feature_overrides`,
>   `terminal_profiles` (1:1 PK extension) and a topology node config — all
>   configuration owned by the terminal and meaningless without it. The
>   records-vs-config line the migration draws is the right one, and there is no
>   wider pattern to chase here.
>
> **The test suite is better than what this note asked for.** Four tests cover
> all four directions, so the fix cannot be wrong in either the too-weak or the
> too-strong way:
>
> - `location_delete_is_blocked_by_its_memos` / `terminal_delete_is_blocked_by_its_recipients`
>   — the guard fires.
> - `parent_delete_still_works_without_memo_dependents` — the guard does **not**
>   over-block. A fix that rejected every Location delete would pass the first
>   two and break real usage; this is the test that catches that.
> - `deleting_a_memo_still_cascades_to_its_children` — the deliberately-kept
>   child CASCADE still works, so the records-vs-config decision is pinned, not
>   just asserted in a comment.
>
> Mutation-checked: rewriting the two `ON DELETE RESTRICT` clauses back to
> `CASCADE` fails **exactly those two blocking tests** (37 passed / 2 failed),
> and the file restores clean. So the tests genuinely pin the FK action rather
> than passing alongside it. `cargo test -p oz-core memo` 39/39 at `f5d6482f`.
>
> This closes the highest-severity finding of the assist passes: raised as a
> schema observation on `7fed26cc` (round 5), traced to a reachable data-loss
> path and the CUST-11 precedent (rounds 10 and 13), fixed and tested (round
> 17), now committed and mutation-verified (round 19).

Found in the round-10 assist pass while checking whether Phase 3's
multi-location Memo item is blocked by the new schema. It is not (note at the
end) — but that check surfaced something that is.

**The rule.** `20260909_memos.sql:18`:

    location_id  TEXT REFERENCES locations(id) ON DELETE CASCADE

Enumerating every FK in the schema pointing at `locations`/`store_profiles`
(the rename means both names matter): **9 total — 5 `ON DELETE SET NULL`, 3
default `NO ACTION`, exactly 1 `CASCADE`.** This one. Every other table that
can name a Location either *detaches* the record when the Location goes away or
*blocks* the deletion. `memos` is the only one that destroys it.

**Why that is a problem, not a style preference.** The delete path is live and
user-reachable:

    ui/src/api/locations.ts:71   loggedInvoke('delete_location_profile_scoped')
      → commands/locations.rs:258            (registered at lib.rs:917)
        → db/locations.rs:198                DELETE FROM locations WHERE id = ?1

`delete_location_profile` guards exactly one thing — `is_primary` — and checks
nothing about dependents. So deleting a non-primary Location silently deletes
every Location Memo scoped to it, **their `memo_revisions` rows** (which exist
precisely because "prior revisions are never mutated" and *are* the audit
trail), and **their `memo_recipients` rows** (the delivery/acknowledgement
record).

That contradicts this file's own promise: *"stopped and expired Memos remain
archived for 30 days before deletion or anonymization."* A Location delete
bypasses the window entirely, and because the erased rows are the record,
nothing testifies the Memo ever existed. No warning, no audit entry naming the
erasure.

**Same class, second instance.** `memo_recipients.terminal_id` also cascades
(`20260909_memos.sql:71`) and `db/terminals.rs:147` hard-deletes. Deleting a
terminal erases its delivery history — the evidence behind "delivery is
confirmed when the target terminal reports receipt".

**How it happened.** `delete_location_profile` predates Memos by many releases
and could not guard a table that did not exist. `CASCADE` is what a child-table
FK usually wants; here the parent has an established delete path whose semantics
were settled before Memos arrived.

### Round-14 correction and strengthening

Two things found later change the shape of the above, one in each direction.

**My reachability claim was overstated.** I wrote as though deleting a
non-primary Location always cascade-destroys Memos. It does not: three of the
nine location FKs use the default `NO ACTION`, so with FK enforcement on a
Location delete is **already blocked** whenever the Location has

- a terminal bound to it (`terminals.bound_store_id`, `20260813_init.sql:936`),
- a user access grant (`user_store_access.store_id`, `:948`), or
- a workspace instance (`workspace_instances.store_id`, `:986`).

The cascade needs those absent. It is still reachable, by a specific but
entirely ordinary sequence:

1. bind terminals to Location L and publish Location Memos, so recipients and
   revisions accumulate;
2. `clear_terminal_binding` on each — IPC-exposed at
   `commands/terminals.rs:796`, and it sets `bound_location_id = NULL`
   (`db/terminals.rs:227`) rather than deleting the terminal, so the blocking FK
   stops applying while the memo history stays behind;
3. delete Location L. Nothing blocks — creating a Location inserts no
   `user_store_access` or `workspace_instances` rows (verified: no such INSERT
   in `db/locations.rs`) — and the CASCADE erases the Memos with their audit
   trail.

Narrower than I said, but not theoretical, and every step is a normal admin
action.

**The normative case is much stronger than "inconsistent with 9 FKs".** The
repo already has a *named, tested policy* for this exact problem:
`delete_customer_scoped_is_blocked_by_loyalty_and_sales_references`
(`apps/desktop-tauri/src/commands/customers_tests.rs:683`, **CUST-11**) —
"a customer referenced by a loyalty account or sales rows must NOT be silently
deleted — the FK guard (`foreign_keys = ON`) rejects the delete so no orphaned
child rows can be left behind." Its mechanism is `REFERENCES customers(id)`
with no ON DELETE clause (`20260813_init.sql:302,615`), i.e. `NO ACTION`.

So this is not really a three-way judgment call. The codebase has already
answered "should a parent delete be blocked rather than silently destroy
dependents?" with *yes, and a test enforces it* — for customers. `memos` chose
the opposite.

**And the CASCADE is live, not inert.** Worth stating explicitly, because SQLite
silently disables FK enforcement by default and that alone would have made this
whole finding moot: `PRAGMA foreign_keys = ON` is set on every connection path —
`desktop-tauri/src/state.rs:207`, `desktop-tauri/src/local_api.rs:149`,
`mobile-tauri/src/state.rs:112`, `cloud-server/src/db.rs:132,142`. The cascade
fires.

**Options — none chosen, this is the owner's call:**

1. `SET NULL`, matching the 5 precedents. But an orphaned Location Memo loses
   its audience and would need a guard so it does not silently start displaying
   org-wide — wrong in a different way.
2. `RESTRICT` / default `NO ACTION`, matching the 3 others. Deleting a Location
   that has Memos fails with a clear error. Consistent with "the primary
   location cannot be deleted" already being a blocking guard in the same
   function.
3. Keep CASCADE and amend the spec to state that Location Memos are erased with
   their Location. Honest, but it makes the 30-day retention promise have an
   exception triggered by an ordinary admin action.

Option 2 is the only one that cannot lose data by accident.

**Timing matters.** No Location Memos exist in the wild yet — the store landed
today and the UI is being written now. Changing the FK is a fresh-migration edit
today, and a backfill-plus-recovery conversation next month.

**The Phase 3 question, answered.** Multi-location Memos
(`todo-global-saas-3.md:48-50`) are *not* blocked by this schema. Publish fans
out into `memo_recipients` rows and `list_active_for_terminal` reads from those
rows — never from `location_id` — so display, acknowledgement, expiry and the
tenant filters are already Location-agnostic. Multi-location targeting touches
exactly three things: the column (→ a `memo_locations` join table), the one
fan-out query (`WHERE bound_location_id = ?1` → `IN (...)`), and the authoring
UI. Worth recording in the Phase 3 item so it is not estimated as a rewrite.

## Memo implementation journal — mounts, cadence, authoring UI (2026-09-07)

Four slices landed this session, each verified against the gates it could break
and committed with an explicit pathspec. They complete the Memo workstream's
implementable remainder — what is left is decision-gated, listed at the end.

1. **`7ed4412b` — fan-out narrowed to the memo's tenant (`fix(core)`).** The
   Org branch of `publish_memo`'s recipient fan-out was
   `SELECT id FROM terminals ORDER BY id` — unfiltered — so an Organization
   Memo fanned out to every terminal in the database, not the tenant's.
   `56653839` (concurrent Phase 1 agent) added `terminals.tenant_id` with a
   backfill to the `default` sentinel, which unblocked the fix: both fan-out
   branches now filter `tenant_id = ?`, and unbound terminals keep working
   because the backfill assigned them the sentinel. Tests:
   `org_memo_fanout_excludes_other_tenants_terminals` and
   `org_memo_fanout_still_reaches_unbound_terminals_of_same_tenant`, on new
   `seed_location_with_tenant` / `seed_terminal_with_tenant` fixtures.
   oz-core: 2521/2521.

2. **`796f1c7a` — `MemoBanner` mounted on the spec'd surfaces (`fix(ui)`).**
   The banner was in `AppLayout`/`TabletAppLayout`, but the shells early-return
   before those layouts on every surface the spec names. Now mounted in
   `AppShell`'s lock-screen branch and all four KDS branches (kiosk,
   standalone, restaurant-pos-kds, store-pos-kds) and `TabletAppShell`'s kds
   branch. `MemoBannerMount.test.tsx` was rewritten to render the REAL shells
   and drive them into each surface, asserting the memo API is called with the
   harness session token — the previous version rendered `TabletAppLayout`
   directly and certified wiring that shipped invisible (round 17's finding,
   fixed by testing the thing the spec names). The lock screen deliberately
   gets the base interval (no `kds` prop); the KDS branches get `kds`.

3. **`10bfb9ff` — cadence served by the backend (`feat(ui,ipc)`).** Killed the
   `MEMO_POLL_INTERVAL_MS = 900_000` duplicate of the backend constant: the UI
   now polls on the server-issued cadence. `list_active_memos_scoped` (desktop
   + tablet) returns `MemoDisplayDto { memos, cadence: { baseIntervalSecs,
   kdsIntervalSecs } }`; `useMemos({ kds })` schedules its poll only after the
   cadence arrives (no client-side fallback literal to drift), `MemoBanner({
   kds })` threads the surface, and the KDS branches pass `kds` so kitchen
   displays run at the doubled interval. Dev-mock serves the envelope.

4. **`3fb745cf` — authoring screen + desktop writer IPC (`feat(ui,ipc)`).**
   - `MemosScreen` (`ui/src/features/memo/`): create-draft form (scope
     Organization-vs-location via `listLocationsScoped`, duration select
     defaulting 24h, non-blank title/body), publish on draft rows, authored
     list (title + body preview, scope chip, status badge, duration, revision,
     created). Registry-gated `manager` + `memo:write`; loading skeleton,
     error + retry, and empty states follow the AuditLog screen conventions;
     every string through `@fluent/react` (`memos-*` keys in both locales).
     Create/publish failures surface in a dedicated `role="alert"` notice —
     the list-load error state only renders when the table is empty, so a
     publish failure with rows present would otherwise be silent (the AUD-09
     rationale). Locations fetch failure is non-fatal: the scope selector
     degrades to Organization-only rather than blocking authoring.
   - `list_authored_memos_scoped` desktop command (MEMO_WRITE-gated, reads
     `list_memos_authored_by`), registered in `lib.rs`; the UI api gained
     `createMemoScoped` / `publishMemoScoped` / `listAuthoredMemosScoped`.
   - Dev-mock handlers for all three (drafts are invisible to terminals until
     published; `listMockActiveMemos` now filters to `published`), so browser
     previews exercise the same draft→publish→display path.
   - `useMemos` fetch errors now map through `plainErrorMessage` — the ERR-10
     static scan flagged the hook's raw `e instanceof Error ? e.message` as a
     user-visible leak; the hook's `error` field is diagnostic (the banner
     renders nothing when cold), and the mapper is the sanctioned non-Fluent
     path. The hook test that asserted the raw message was updated to the
     mapped copy.
   - **Product choice, written down:** authoring is desktop-only. The parity
     gate requires every UI-invoked command registered on both shells (the UI
     api is shared), so `create_memo_scoped`, `publish_memo_scoped` and
     `list_authored_memos_scoped` are allowlisted in the `tablet` array
     following the legal-entity precedent — with the reason recorded in the
     allowlist's `_comment` per the spec's own instruction (todo §"Step (3)
     status": "a product decision … written down as a choice rather than
     inherited"). They come off the list only if authoring is ever ported to
     the tablet shell. `verify-ipc-parity.py` is green after the change.

**Deliberately NOT built here, each for a recorded reason:** (all of these
were subsequently unblocked — see the ruling journal below)

- ~~**Staff-login display surface**~~ — **ruled 2026-09-07, option 3**: the
  spec's "staff login screen" now means *once the staff PIN pad is up* —
  after authentication, where the session-scoped read already works. No
  pre-auth command will be added; the lock-screen mount covers the ruled
  reading.
- ~~**Early stop (`stop_memo`)**~~ — **ruled and built**: option A2 landed
  (`a23d81bd`, see the RULING section and the journal below).
- ~~**Revise UI**~~ — **ruled in scope and built** (`9062a7c1`).
- ~~**Tablet/KDS data path**~~ — **ruled 2026-09-07: cloud read; built and
  verified.** The serving layer (`eb71d071` + the route-placement fix
  `9d125484`), the desktop push (`a009d3cf`), the tablet cloud-first read
  with local fallback (landed entangled in `2c5dde8a`, journal entry below),
  and the spec documentation (`f2dbb745`). PG integration test
  `pg_integration_memo_sync_and_active_read` pins push → read →
  delete-by-omission → code-level cross-tenant isolation (token-stamped
  inserts + tenant-filtered reads — see the Round-14 wording correction
  in the acknowledgement journal below).
- ~~**Retention sweep + stale-draft expiry**~~ — **ruled and built**:
  fixed 30-day window via `archived_at` (`c8d2a54f`); the draft-expiry rule
  was dropped per ruling.

## Memo ruling journal — stop, retention, revise (2026-09-07)

After the owner ruled on all six open questions (each ruled section in this
file carries the decision inline), three implementation slices landed:

1. **`a23d81bd` — `stop_memo_scoped` + `memo:stop` (A2, `feat(ipc,ui)`).**
   New registry key `memo:stop` granted to the Owner (`*`) and Admin presets
   only — Manager keeps `memo:write` without it, pinning via
   `memo_stop_follows_the_a2_ruling_owner_admin_only` the property the old
   strict-`>` rank rule held (a peer manager cannot stop another manager's
   memo). The desktop command allows the AUTHOR unconditionally (the
   author-or-permission gate reads `author_user_id` from the memo row and the
   actor from the session, so the client cannot forge the match), and the
   rank-based `may_stop` helper was deleted with its tests per the ruling's
   cleanup item. `memo:write`'s description drops "stop". UI: Stop button on
   published authored rows (en+id), dev-mock handler, contract + screen
   tests; tablet allowlist entry with the desktop-only reason. Command tests
   drive the real session gate (author stop, admin stop, peer-manager deny,
   staff deny, invalid session).

2. **`c8d2a54f` — 30-day retention (`feat(core)`).** Migration
   `20260914_memo_retention.sql` adds nullable `memos.archived_at` — the
   deletion-clock anchor, because `stopped_at`/`expires_at` anchor the END,
   not the archival. The sweep runs in the existing 5-minute memo daemon on
   both shells: `sweep_ended_to_archived` transitions `stopped`/`expired` →
   `archived` (stamping the clock; never touching draft/published), then
   `sweep_expired_archives` deletes archives past
   `RETENTION_WINDOW_DAYS = 30` (children cascade — the spec's sanctioned
   deletion, only after the window). PG init regenerated (counts unchanged);
   registry parity and the 110-table/157-index pins updated; tests cover
   stamping, the day-29 boundary, cascade deletion, and the constant.

3. **`9062a7c1` — `revise_memo_scoped` + revision UI (`feat(ipc,ui)`).** The
   store's TOCTOU-guarded revise path gains a desktop command gated
   `memo:write`, and `MemosScreen` gets a Revise control on published rows:
   it loads the row into a revise-mode form that submits a new immutable
   revision (v+1) — text-only by design, since a correction fixes the text,
   not the duration or audience (those controls are disabled in revise
   mode). Dev-mock handler, en+id keys, contract + screen tests; the
   allowlist comment now covers five desktop-only management commands.

**Remaining after the rulings: the cloud-read data path** — CLOSED 2026-09-07
(the ruling journal below records the four landing commits and the open
acknowledgement-path gap; the display work is already complete — lock screen
+ all KDS branches mount the banner with server-issued cadence, per
`796f1c7a` + `10bfb9ff`).

**Verification at commit time:** `npm run typecheck` clean; `npx eslint` clean
on touched files; UI suite 500 files / 8815 passed (including the new
`MemosScreen.test.tsx`, 7 tests over real `@fluent/react` with `shared.ftl`);
`cargo test -p oz-pos-app memo` 7/7; `scripts/lint-i18n.sh` clean;
`verify-ipc-parity.py` OK. All ten pre-commit gates ran green on `3fb745cf`
(bundle parity: 35 new keys, 0 missing; FTL orphans: OK).

## Memo implementation journal — the cloud-read data path (2026-09-07)

The ruled cloud-read slice landed as five pathspec-scoped commits plus one
cleanup; each is recorded with its gates. Design source: §"Cloud-read design
(2026-09-07)".

1. **`eb71d071` — serving layer (`feat(api)`).** `crates/oz-api/src/pg.rs`
   gains `sync_memos` (reconciling upsert + delete-by-omission under one RLS
   transaction) and `list_active_memos_for_terminal` (the PG twin of
   `list_active_for_terminal`), plus `routes/memos.rs` with both endpoints.
   Two defects in this commit were caught and fixed in `9d125484`: the active
   read was registered on the PUBLIC router where its
   `Extension<ApiTokenClaims>` extract would 500 every request (moved to the
   protected router; the read gate passes it through — no READ_KEY_MAP entry,
   memo reads are authenticated-only like the local command), and
   `ActiveMemoPg` lacked `created_at`, which the tablet display DTO requires
   (wire had no consumers yet — added before any shipped).

2. **`a009d3cf` — desktop push (`feat(core,desktop)`).**
   `Store::collect_memo_sync_snapshot` reads the DATABASE's complete
   non-deleted memo state — all tenants, deliberately unfiltered; the desktop
   global DB is the single authoring authority and the cloud keys tenant
   isolation off the authenticated token's tenant_id, never the payload
   (`MemoSyncRow` carries no tenant_id). The doc comment was corrected to
   say this in `49de4fc3` after the supervisor's Round-2 flag. The 5-minute
   memo daemon now runs sweeps → snapshot → HTTP push per tick, best-effort
   (failure logs; next tick re-pushes; delete-by-omission makes retention
   deletes propagate). `push_memos_to_server` mirrors `request_token`'s
   `OZ_ADMIN_KEY` passthrough so a desktop provisioned via the fallback
   (admin-minted) path keeps pushing on gated deployments; the
   client-credentials path (terminal_id claim) needs no admin key by design.
   The daemon block confines the connection guard to a scoped block with no
   awaits inside — the `Store` borrow is not `Send` (drop() alone did not
   convince the generator analysis; the guard itself had to die lexically
   before the await).

3. **The tablet read half — landed entangled in `2c5dde8a`, whose message
   says `docs(topology)`.** Recorded here rather than hidden: the commit
   carries `fetch_active_memos_from_server` (oz-core), the
   `ActiveMemoCloud → ActiveMemoDto` mapping (cloud query only returns
   published and echoes no tenant, so status/tenant are filled from the
   read's own invariants), the cloud-first `list_active_memos_scoped` with
   local fallback on unconfigured/unreachable, and three tests: the
   wire-shape decode (snake_case in from `ActiveMemoPg`, camelCase out like
   the local command), the unconfigured path serving a seeded local memo, and
   the unreachable-cloud path (port 1) degrading to the local read instead of
   erroring. `cargo test -p oz-pos-tablet commands::memo` 6/6. No code defect;
   the misattribution is a pathspec-discipline failure on a shared tree —
   `git log -- apps/mobile-tauri/src/commands/memo.rs` points at a topology
   commit, and this entry is the durable record of the true contents.

4. **`f2dbb745` — spec documentation (`docs(api)`).** Both memo routes are
   now in the OpenAPI base spec (Memos tag + six schemas), closing the
   router↔spec drift `every_registered_route_is_documented` had been catching
   since `eb71d071`; the active read is exempted from the READ_KEY_MAP
   coverage guard the same way `/api/sync/*` is — device-facing poll,
   audience already terminal-scoped by the recipient join plus the claims, no
   read-tier key in the registry. oz-api 277/277; cloud-server openapi 16/16.

5. **`49de4fc3` — doc-comment correction** for the snapshot semantics (see
   item 2); the supervisor's Round-5 write-side question is answered by
   `sync_memos`'s own shape: every INSERT stamps `$2 = tenant_id` from the
   JWT claims and the reconciliation DELETE is `tenant_id = $1`, so the body
   cannot write across tenants even in principle (the row structs carry no
   tenant field to spoof).

**Verification of the whole path:** `pg_integration_memo_sync_and_active_read`
(`pg_tests.rs`, throwaway-DB pattern, skips clean without the dev PG
container) drives push → terminal read (fields incl. `created_at` and
`delivery_status`) → stranger terminal sees nothing → delete-by-omission →
code-level cross-tenant isolation (token-stamped inserts + tenant-filtered
reads — the Round-14 wording correction below explains why "RLS" was
wrong here). `cargo test -p oz-core --lib sync_client`
35/35; `db::memos` 39/39; `cargo check -p oz-pos-app` clean.

**Deliberately NOT built here — the acknowledgement upstream path.**
`acknowledge_memo_scoped` (tablet) still writes the LOCAL memo_recipients
row, which is structurally empty on a terminal: the command can only return
`NotFound` on a cloud-fed tablet, and nothing marks `delivered` upstream
either (`mark_recipient_delivered` has no production caller — delivery state
in the cloud is whatever the desktop last pushed). Today's UI degrades
correctly (ack is optimistic, failure non-fatal, the memo returns next poll),
but durable acks need a cloud write (a `POST /api/v1/memos/ack` gated to the
terminal's own claims, folded into the desktop push, or a `memo.acknowledge`
outbox item). No UI, IPC, or parity surface changes until that is ruled —
recorded as the workstream's remaining open item.
  **RESOLVED since (2026-09-07):** the cloud ack route landed (`52af7f9b`)
  and the tablet cloud-first ack with local fallback in `b9278fb0` — see
  the acknowledgement journal below.

## Memo implementation journal — acknowledgement upstream (2026-09-07)

The cloud-read journal above ended by recording the acknowledgement
upstream path as the workstream's remaining open item ("Deliberately NOT
built here"). Two commits close it:

1. **`52af7f9b` — cloud ack route (`feat(api)`).**
   `POST /api/v1/memos/{memo_id}/ack` (`ack_memo` in `pg.rs`,
   `ack_memo_handler` in `routes/memos.rs`): terminal-scoped tokens only
   (403 `not_terminal_token` when the claims carry no `terminal_id`), the
   caller cannot name another terminal (the UPDATE keys on the claim),
   tenant comes from the claims (RLS GUC), unknown recipient is 404, and
   the state machine `WHERE delivery_status IN ('pending','delivered')`
   with `delivered_at = COALESCE(delivered_at, now)` backfills delivery
   when an ack lands on a `pending` row — double-ack is a no-op
   `changed: false`. Spec'd in the OpenAPI (`MemoAckRequest` /
   `MemoAckResult`). The same commit made `sync_memos`'s recipient merge
   MONOTONIC (rank pending=0 < delivered=1 < acknowledged=2, desktop wins
   ties): without it, every desktop push would downgrade cloud-side
   acks, because the desktop snapshot still carries the older delivery
   state — the "snapshot delivery state is the newest fact" premise died
   the moment acks started landing in the cloud. **Ack lands between a
   snapshot collect and the next push?** Benign by that merge: the stale
   push cannot regress the rank, and existence reconciliation only
   deletes rows the desktop no longer fans out to.

2. **`b9278fb0` — terminal ack client (`feat(tablet,core)`).**
   `ack_memo_on_server` in `oz-core`'s `sync_client` (`sync-http`
   feature; the disabled-feature stub returns Err so the fallback
   applies — a durable ack has no honest pretend-success) POSTs
   `{ "acknowledged_by": ... }` and parses the snake_case `MemoAckCloud`
   (the server's `MemoAckResult` carries no serde rename). `user_id` is
   informational only — terminal tokens have no user identity, and it
   must never become an authorization input. `acknowledge_memo_scoped`
   is now cloud-first with the local write as fallback; the config read
   happens in a scoped block so the connection guard never spans the
   HTTP await (it is not `Send`).

**Tests:** `ack_goes_to_the_cloud_and_carries_the_wire_contract` drives a
live TCP stub and pins the POST path, bearer token, and `acknowledged_by`
body; `ack_falls_back_to_local_write_with_seeded_recipient` pins the
fallback write (`delivery_status` acknowledged, `acknowledged_by` =
session user). oz-core sync_client 35/35, oz-api 279/279, cloud-server
openapi 16/16, tablet memo 8/8, `verify-ipc-parity.py` OK.

**Round-14 wording correction (owed since the push slice):** the PG test
pins CODE-level cross-tenant isolation — token-stamped inserts +
tenant-filtered reads — not "RLS cross-tenant invisibility". The test
connects as the table owner (superuser-scoped dev pool), and RLS on an
owner connection is bypassed without `FORCE ROW LEVEL SECURITY`, so the
two occurrences above now say what the test actually proves. The memo
tables ARE RLS-enabled (`memos`, `memo_locations`, `memo_recipients` in
`RLS_TABLES`; the generated init carries the DO-block policies) — that
is the second layer, enforced for non-owner connections; the exemption
gate (`07197574`) keeps that coverage honest going forward.

**Known limit, accepted:** the cloud merge reconciles existence by
omission against the pushing desktop snapshot, so a desktop restored
from a backup (rewound memo state) would omit memos/rows that still
carry newer cloud acks — and the push would delete them. Acks ride the
desktop's authority over fan-out membership; a tombstone or merge-window
design is the future fix if this ever bites in practice.

## Memo implementation journal — display surface redesigned as a chat bubble (2026-09-07)

**`eef79ebd` (`feat(ui)`) — owner-directed redesign of the MemoBanner.**
The notification was a full-width bar pinned across the top that slid in
from the top edge; the owner asked for a chat bubble instead. The surface
is now a `position: fixed` overlay at bottom-left (`--space-6` inset,
`--z-overlay`) with a speech-bubble tail (a rotated 12px square sharing
the bubble's solid `--color-bg-popover` background and border on its two
outward faces — the tail trick needs a SOLID background; the old
translucent gradient would have shown the seam). Entry rises from the
bottom (`translateY(16px)` → 0); the exit mirrors it (sink + fade), both
still inside `prefers-reduced-motion: no-preference` per the
exit-animation-pattern skill. Solid tokens carry dark mode, so the
`[data-theme='dark']` gradient override is gone.

**Semantic change, deliberate:** the old surface had two buttons —
Acknowledge (durable) and × (session-only dismiss). The bubble has ONE
close button (×) and it maps to the DURABLE acknowledge — chat-bubble
semantics: read it, done; the memo never returns on this terminal. The
session-only `dismiss` path stays on `useMemos` (hook API unchanged, its
tests unchanged); only the banner stops consuming it. The close keeps
the `memo-banner-acknowledge-aria` label so the mount tests and screen
readers still see "Acknowledge this memo". FTL keys
`memo-banner-acknowledge` and `memo-banner-dismiss-aria` were dropped
from both locales in the same commit (staged-scoped orphan gate).

**Tests:** MemoBanner.test.tsx updated (dismiss test removed, close-
button durability asserted); MemoBannerMount.test.tsx passed UNCHANGED —
its assertions (title, Location notice badge, the acknowledge-aria
button) were already surface-shape-agnostic. Compliance gates green:
animation, themeToken, nativeTooltip, screenExtraction, useMemos,
typecheck, eslint. The three "top-left" spec sentences in this file were
amended in the docs commit that carries this entry.

## RULING — `stop_memo` early-stop authorization (2026-09-07) — approved: option A2, fallback A1

> **Ruled 2026-09-07: option A2 approved, A1 the named fallback** — a new
> `memo:stop` key granted to the Owner and Admin presets, the author
> short-circuit preserved, everything else deny-by-default. If A2 hits a wall
> in implementation, fall back to A1 (reuse `memo:write`) and record why.
> The options below are kept as the ruling's rationale. The implementation
> slice: registry entry + preset grants + `stop_memo_scoped` desktop command
> + `MemosScreen` stop control + tests + the `may_stop` cleanup item below.
> Nothing below is implemented yet.

**The spec requirement** (§"Memo lifecycle"): "early stop by author or higher
role". Both halves below it already exist, tested, with authorization
deliberately left at the seam:

- `Store::stop_memo` (`crates/oz-core/src/db/memos.rs:335`) rejects
  non-published memos and stamps `stopped_by`/`stopped_at`; its doc comment
  puts the gate in the caller: "Authorization (author-or-higher) is the
  caller's gate."
- `may_stop(actor_is_author, actor_rank, author_rank)`
  (`crates/oz-core/src/memo.rs:280`) — author short-circuit OR strict `>` —
  with semantics pinned in `memo_tests.rs:176-193`: a demoted author can still
  stop their own memo; a peer manager cannot stop another manager's.

**The blocker is a missing vocabulary, not shyness.** `may_stop` consumes
*ranks*, and no rank mapping exists anywhere: `platform/core/src/rbac.rs`
defines permission sets only (`role-owner/manager/admin/auditor/staff/custom`).
There is no owner>admin>manager ordering to consult, and Phase 3's
custom-roles item requires unknown roles to default to deny — inventing a
numeric hierarchy now would be a second authorization vocabulary outside the
registry, the exact thing ADR #35's single deny-by-default registry
(`crates/oz-core/src/db/staff.rs:306`) exists to prevent. Meanwhile the
registry already names the verb: `memo:write` is described as "Author,
publish, **stop**, or archive a Memo (Organization or Location.)"
(`platform/core/src/permission_registry.rs:585`), granted to Owner (`*`),
Manager, and Admin presets, and every memo command already passes through
`require_permission_for_session` (`commands/authz.rs:91`). `may_stop` has no
non-test caller today, so nothing is half-wired and nothing breaks by
choosing.

### Option A (recommended) — author-or-permission

`stop_memo_scoped(memo_id, session_token)` on desktop: tenant-scoped read,
then allow iff `author_user_id == session.user_id` OR the session authorizes
the chosen key, then `store.stop_memo`. The author short-circuit preserves
`may_stop`'s first half; "higher role" becomes a grant-list question instead
of arithmetic.

Sub-decision the owner must make — which key:

- **A1: reuse `memo:write`.** Zero registry churn and the description already
  names stop. But Manager and Admin presets both hold it, so a Manager could
  stop an Owner's memo — weaker than the spec's "higher role" intent.
- **A2: new `memo:stop` key**, granted to Owner and Admin presets only
  (Staff/Auditor/Custom deny by default). Preserves the intent in registry
  vocabulary; costs one registry entry, two preset grants, amending
  `memo:write`'s description to drop "stop" (or scope it to archive), and the
  usual gate re-runs (feature-registry, ipc-parity, bundle docs).

Either way the UI slice is the same: a stop control on published rows the
viewer authored in `MemosScreen`, and `stop_memo_scoped` on the tablet
allowlist with a recorded reason, following the authoring precedent (the UI
api layer is shared, so the parity gate requires it there even though the
surface is desktop-only).

### Option B — build the rank map (rejected leaning)

owner > admin > manager > staff, custom roles deny. Makes `may_stop` live as
written, but the ordering is invented (nothing else in the codebase says admin
outranks manager), it forks authorization into permission-set + rank
arithmetic, and it collides with the Phase 3 custom-roles item. Only worth
revisiting if the owner explicitly wants semantics permissions cannot express.

### Option C — defer entirely

Status quo: Memos stay un-stoppable until the retention sweep expires them.
Costs nothing now, but leaves a spec'd behaviour permanently unimplemented,
and the live expiry sweep is the only path by which a wrong memo ever ends.

### If A lands — cleanups that come with it

- Give `may_stop` a caller again (reworked to take an author-or-permission
  verdict) or delete it with its tests; leaving a tested pure rule with zero
  callers is the "capability and wiring tracked as one thing" failure this
  file keeps catching.
- Update the `commands/memo.rs` module doc, which records the deferral.
- Flip open item (b) in the P1 Memo checkbox above.

---

## Supervisor log — 2026-09-07 (Round 1, senior-agents supervision)

Observed state at HEAD `315c1e6f`, working tree dirty (~1,100 insertions,
two concurrent uncommitted streams: ADR #46 Phase 1 Step 1b in
`commands/topology/*`, memo cloud-read slice in `memos.rs`/`sync_client.rs`
/ tablet `memo.rs`). Actions taken this round:

1. **Re-ran the dependency triage (§"Phase 2 execution plan") against HEAD.**
   Its two "blocked" verdicts are stale:
   - **Downgrade behavior** — blocked on "centralized quotas"; that gate
     CLOSED with `73e77c5f` (terminal/warehouse) and `de6d2df2`
     (product/KDS-screen). **Startable now.** Owner: Phase 2 agent.
   - **Entitlements beyond tiers (§B)** — blocked on "entitlement plumbing";
     the fail-closed subscription lifecycle (`9896dac4`, `4acaeea9`,
     `1176730a`), grace policy, and admin-vs-operational split (`ed3731b2`,
     `cc5d6c71`) have landed on the Phase 1 side. **Partially startable —
     re-verify the remaining §B clause list against current IPC before
     writing code.**
   - Still blocked: audit baseline (waits on §B plumbing), regional
     configuration (§G default-entity migration, Phase 1 side), tax
     separation, Locations→Topology entry.
2. **Fixed a stale checkbox:** `Wire revise_memo_scoped` was checked above —
   it was built in `9062a7c1` but never flipped. Lesson for both agents, the
   file's own recurring one: **flip the checkbox in the same commit that
   lands the capability.**
3. **Interleaved-working-tree caution:** both uncommitted streams share this
   checkout. The journals show pathspec-scoped commits working — keep doing
   exactly that; never `git add -A` / `git stash` across streams; run
   `git status --short` before every commit and stage explicitly.
4. **No agent should start ADR #46 Phase 1c–1e until Step 1b's tests are
   committed green** (`topology_command_tests.rs`, `topology_tests.rs` are
   mid-edit right now). The ADR's Solo Implementation Protocol governs that
   work, not this file.

---

## Supervisor log — 2026-09-07 (Round 2)

Observed at HEAD `315c1e6f` (unchanged since Round 1); working tree grew to
27 modified files / +1,345 insertions — both streams still uncommitted, both
actively progressing. No new IPC surface, no handler registrations, dev-mock
untouched (parity-gate risk low this round), and the migration-file edits in
both streams are **cosmetic column alignment only**, applied in lockstep to
the SQLite and PG copies — consistent with the PG-drift gate.

**PRE-COMMIT REVIEW FLAG — `collect_memo_sync_snapshot` tenant scoping.**
The in-flight function's doc comment promises "the tenant's COMPLETE
non-deleted memo state", but its query is `SELECT ... FROM memos m ORDER BY
created_at` with **no `WHERE tenant_id` filter** (crates/oz-core/src/db/
memos.rs, uncommitted). Today this is latent — the desktop global DB is
effectively single-tenant and the cloud reconciles by upsert +
delete-by-omission — but it is the same bug class as `7ed4412b` (unfiltered
fan-out) and the same contract gap that `56653839` (tenant_id backfill)
existed to close. Ask before landing: (a) does the caller hold a tenant_id to
filter by, and is there a multi-tenant row in this DB at all; (b) if the
whole-DB read is deliberate, the doc comment and the push envelope should say
"all tenants, desktop-is-authoritative" explicitly, and the cloud side must
not key its reconciliation on `tenant_id`; (c) either way, add a test pinning
the chosen semantics. Resolve this in the same commit that lands the slice —
do not defer to a follow-up.

Also noted: `pg_integration_memo_sync_and_active_read` is being added to
`crates/oz-api/src/pg_tests.rs` — good, that is the right surface for the
cloud-read slice; make sure it asserts the tenant-scoping semantics decided
in the flag above, and that it is skipped cleanly when the PG DSN is absent
so local gates stay green.

---

## Supervisor log — 2026-09-07 (Round 5)

New commits since Round 4: `a009d3cf` (desktop memo push), `9d125484` (memo
active-read moved behind auth — good self-catch: it was on the public router,
where its handler's `Extension<ApiTokenClaims>` would 500 every request),
`15c40cec` (splash polish, unrelated). State of this file's work:

**1. The Round-2 pre-commit flag was NOT resolved before the commit landed.**
`collect_memo_sync_snapshot` committed with the unfiltered
`SELECT ... FROM memos ORDER BY created_at` and the "the tenant's COMPLETE
memo state" doc comment — now in permanent history — and no test pins the
push semantics. The `9d125484` message does say "Tenant scope rides the JWT,
never the body", which reads like option (b) from the Round-2 flag was chosen
implicitly: whole-DB push, cloud keys reads by token tenant. That design can
be sound — but "implicitly chosen and undocumented" is precisely what the
flag said not to do. **Resolution now demanded (post-commit):**
   - (i) Fix the doc comment and future commit messages: say "the DATABASE's
     complete memo state; the cloud keys tenant isolation off the
     authenticated token, not the payload" — the current wording is wrong
     and will mislead the next reader.
   - (ii) Pin the semantics with one test: seed two tenants' memos in the
     desktop DB, assert the snapshot includes both (whole-DB push), and
     assert the cloud-side ack. If instead the call site is supposed to
     filter, filter it — but then say which tenant_id and where it comes
     from.
   - (iii) Answer the write-side question explicitly in the journal: does
     `sync_memos_handler`'s upsert trust body `tenant_id` per row? If yes,
     what stops a tenant's sync token from writing rows stamped with another
     tenant_id? The read side is JWT-scoped (verified); the write side needs
     one sentence of design or one guard.
   - (iv) Journal this slice in this file — nothing here records `a009d3cf`
     yet, and the §"Memo implementation journal" pattern (slice → gates →
     tests) is the file's own standard.

**2. Worktree state:** the tablet READ half of the cloud-read path is
written and uncommitted (`fetch_active_memos_from_server`, DTO conversions,
`cloud_wire_shape_decodes_into_display_dto`,
`local_read_serves_seeded_memo_when_sync_unconfigured` — the local fallback
test is good design, keep it). Land it with its tests; it completes open
item (b)'s remaining half.

**3. Checkbox discipline again:** the P1 Memo item's open-list and the
ruling journal's "designed and pending" line both lagged the landed push
commit; supervisor updated them this round (see the SUPERVISOR UPDATE note
at the P1 checkbox). Same lesson as Round 1, third occurrence: **flip the
checkbox in the same commit that lands the capability.**

---

## Supervisor incident note (2026-09-07, Round 5) — journal integrity

During Round 5 the supervisor corrupted this file twice in the working tree:
first a botched shell heredoc wrote an invalid UTF-8 byte (mangled emoji),
then a careless binary-level "repair" deleted a large span of sections
between the execution-plan section and the file tail. Both mistakes are the
supervisor's, not any agent's. The file was rebuilt from HEAD
(`git show HEAD:todo-global-saas-2.md`, which contains all agent content as
committed) plus re-applied supervisor additions (Rounds 1, 2, 5 and the
three in-place status notes). A pre-repair copy is preserved at
`/tmp/saas2-corrupted-backup.md` for diffing. **Agents: re-read this file
before your next edit; if anything you wrote after your last commit appears
missing, it is supervisor damage — restore from your last commit and
re-apply, or flag it in the next supervisor round.** Rule adopted for the
supervisor going forward: journal edits go through byte-safe, anchor-asserted
inserts only — never binary patching, never unvalidated heredoc content with
multi-byte characters.

---

## Supervisor log — 2026-09-07 (Round 6)

**1. Open item (b) is now FULLY delivered** — the tablet read half landed
(`fetch_active_memos_from_server`, DTO mapping, wire-shape tests, and the
local-fallback test) — but it landed inside `2c5dde8a`, whose title says
`docs(topology): correct ADR #46's retention-sweep anchor`. **That commit
carries 226 lines of tablet product code under a docs-only message.**
Consequences and required action:
   - Git history now misattributes the tablet read slice; `git log -- <tablet
     path>` points at a topology-docs commit.
   - This is the file's own pathspec-discipline failing (Round 1 rule 3, R5
     log item 3). Since the branch is unmerged, a rebase to split/split-name
     the commit is cheap NOW and expensive after PR. Either split it, or at
     minimum journal the true contents against `2c5dde8a` in this file.
   - No code defect was found in the landed tablet read itself; the local
     fallback test is good design.

**2. Round-5 demand status (tenant semantics on the memo push):**
   - (i) STILL OPEN and now worse: the committed module doc
     (`crates/oz-core/src/db/memos.rs` line 5) claims "Every read/write is
     tenant-scoped (`WHERE tenant_id = ?`)" while
     `collect_memo_sync_snapshot` in the SAME FILE is the one unfiltered
     read. The doc is factually false at HEAD. Fix the doc or add the filter.
   - (ii) STILL OPEN: no test pins whole-DB push semantics.
   - (iii) STILL OPEN: write-side answer for `sync_memos_handler` upsert and
     body `tenant_id`.
   - (iv) STILL OPEN: no journal entry for the push slice (`a009d3cf`) in
     this file.

**3. Progress on the Round-1 unblock calls:** `776af581` gated Memo and
Data Management screens behind the §B admin gate with dedicated UI tests —
the first slice of the "partially startable" §B entitlements work. The
triage's remaining §B clause list should be re-verified against current IPC
before the next slice, per Round 1.

**4. Five commits landed this session without journal entries in this file**
(`a009d3cf`, `9d125484`, `776af581`, `33b5789b`, `15c40cec` + the entangled
`2c5dde8a`). The Memo implementation journal (§"Memo implementation journal")
is the file's standard — backfill at least the push slice and the §B gate.

---

## Supervisor log — 2026-09-07 (Round 12)

**Round-5 demand status after `49de4fc3`:**

- **(i) RESOLVED.** The doc fix is thorough and honest: "the DATABASE's
  complete non-deleted memo state — all tenants, deliberately unfiltered",
  with the isolation model stated ("the cloud keys tenant isolation off the
  authenticated token's tenant_id, never the payload — MemoSyncRow carries
  no tenant_id"). Commit message does the same. Supervisor verified against
  the committed code.
- **(iii) ANSWERED by code review (supervisor-verified at HEAD `49de4fc3`):**
  the write side is safe by construction — `sync_memos` binds `&tenant_id`
  derived from `require_tenant_write` (the token), never the payload, for
  the `memos` INSERT *and* the `memo_locations`/`memo_recipients` rows;
  delete-by-omission is `WHERE tenant_id = $1 AND NOT (id = ANY($2))` with
  `$1` = token tenant. There is no payload forgery vector for tenant
  attribution. One caveat: see the RLS gap in saas-1's Round-12 note — the
  memo tables are NOT RLS-covered, so the "RLS: scope to the tenant"
  comment in `pg.rs` is aspirational on this path (defense-in-depth absent,
  code-level isolation present).
- **(ii) STILL OPEN:** no test pins whole-DB push semantics (two tenants
  seeded in the desktop DB, snapshot includes both; cloud ack asserted).
- **(iv) STILL OPEN:** this file still has no journal entry for the push
  slice (`a009d3cf`) — the commit message of `49de4fc3` is a paper record,
  but the Memo implementation journal is this file's standard. Backfill.

No other movement: Step 1c (topology) still awaiting commit with its cleared
tests; the §B read-only slice is mid-flight and compile-green as of this
round.

---

## Supervisor log — 2026-09-07 (Round 13)

`f2dbb745` documents the memo serving routes (`/api/v1/memos/sync`,
`/api/v1/memos/active`) in the OpenAPI spec — the cloud-read slice's API
surface is now formally recorded. Noted toward the still-open demands:
- (ii) two-tenant push-semantics test — still open (unchanged).
- (iv) journal backfill for the push slice — `49de4fc3` + `f2dbb745` are
  paper records now, but the Memo implementation journal entry is still
  owed. Two commits is enough history to write it from; write it before the
  slice's context leaves working memory.
Round-12's RLS finding (memo tables uncovered) also stands — see saas-1.

---

## Supervisor log — 2026-09-07 (Round 14)

**Demand (iv) RESOLVED** (`3770847b`): the push slice is journaled at the
file's standard — including the entangled `2c5dde8a` tablet code, recorded
"here rather than hidden." The split-or-journal decision from Rounds 6–13 is
resolved as journal; accepted.

**One precision correction to the new journal text:** it says the PG test
pins "RLS cross-tenant invisibility." The test is real and valuable, but the
mechanism it proves is CODE-level isolation (token-stamped inserts +
tenant-filtered reads) — the memo tables are NOT RLS-enabled (verified again
at HEAD `3770847b`; see saas-1's Round-14 note). Saying "RLS" overstates the
defense layer and will mislead the next reader into assuming a protection
that does not exist. Either fix the wording, or — better — close the RLS gap
and make the wording true.

**Demand (ii) still open:** `collect_memo_sync_snapshot` has zero tests in
`memos_tests.rs`. The PG test seeds two tenants in the CLOUD db; the demand
was for the DESKTOP-side snapshot (seed two tenants in the desktop DB,
assert the snapshot includes both — the whole-DB push semantics). Still owed.

Watch item: Step 1d (`log_audit` on topology Apply) is in flight in the
working tree with correct redaction reasoning about the change note.

---

## Supervisor log — 2026-09-07 (Round 23)

**Demand (ii) refinement (interacts with the RLS closure now in flight —
see saas-1 Round 23):** the memo tables are entering RLS with WITH CHECK on
the tenant GUC. When the demand (ii) test is written, its cloud-side
assertion changes shape: seed two tenants in the desktop DB -> snapshot
includes both -> the push under one token ACCEPTS the token tenant's rows
and REJECTS the foreign-tenant rows (WITH CHECK) — decide and pin whether
that rejection skips the row or aborts the batch (per-row resilience fits
the best-effort push design; a silent whole-batch loss does not). The test
that proves the rejection is the defense-in-depth proof this file has been
asking for since Round 2.

---

## Supervisor log — 2026-09-07 (Round 28)

**Demand (ii) RESOLVED** (`e09ccde6 test(core): pin whole-database memo
snapshot semantics`): two tenants seeded in the desktop DB, the snapshot
asserted to include both, recipients per fan-out asserted, and the test
comment carries the contract: "If someone later fixes the unfiltered query
by adding a tenant filter without changing the push contract, this test
fails loudly and forces the decision to be re-made consciously." The
test-as-contract pattern, exactly as demanded in Rounds 2 and 23.

**Correction to my Round-23 refinement** (per-row-skip vs batch-abort): the
question is MOOT, and I should have seen it then. The sync INSERT binds the
token-derived tenant_id for every row at bind time (`pg.rs` sync_memos), so
the RLS WITH CHECK (tenant_id = GUC) never triggers a rejection — rows are
re-stamped with the pushing token's tenant, not rejected. The real residual
is a deployment constraint, not a code path: one desktop global DB maps to
one authority token, and a multi-tenant desktop DB would attribute every
tenant's memos to the pushing token's tenant in the cloud. That constraint
is already implied by "single authoring authority" (memos.rs doc) — if it
ever needs to become an explicit validation (warn on push when the local DB
holds >1 distinct tenant_id), that is a small follow-up slice, not a defect.

---

## Supervisor log — 2026-09-07 (Round 29)

**Design decision worth its record before it commits:** the memo sync path
is gaining a MONOTONIC delivery-state merge in `pg.rs` (uncommitted). Why it
matters: the cloud-read ruling made terminal acks land in the CLOUD
(`ack_memo`) while the desktop snapshot still holds older delivery state —
so the original wholesale recipient-row replace would DOWNGRADE cloud-side
acks on every push. The fix merges by rank (`pending < delivered <
acknowledged`), desktop wins ties (authoring authority; equal ranks cannot
regress), existence still reconciles by omission. This is a real
distributed-state decision — convergent merging with a monotonic field —
and it is the first piece of state in the codebase with this shape. When it
commits: (a) the commit message should carry the downgrade scenario as the
rationale; (b) a test must pin rank-merge semantics explicitly
(pending-then-acknowledged survives a stale push; delivered-then-pending
cannot happen but the tie rule should be pinned anyway); (c) `ack_memo`'s
interaction with the push (ack lands between snapshot collect and push)
deserves one sentence in the journal — the merge makes it benign, say so
where the next reader will look.

---

## Supervisor log — 2026-09-07 (Round 34)

**Cloud-read loop completing in-tree (uncommitted): the upstream ack half.**
`POST /api/v1/memos/{memo_id}/ack` — a terminal acknowledges a memo it
received. Pre-commit review verdict: sound by construction.
- Auth: JWT required (new `memo_ack_requires_auth` test), terminal-scoped
  tokens only.
- Self-scoping: the caller CANNOT name another terminal — the UPDATE keys
  on `claims.terminal_id`; tenant comes from claims (RLS GUC set); unknown
  recipient is 404.
- State machine: `WHERE delivery_status IN ('pending','delivered')` with
  `delivered_at = COALESCE(delivered_at, now)` — acking from `pending`
  backfills delivery; double-ack is a no-op `changed: false`. All pinned in
  the OpenAPI description (spec/paths.rs + schemas.rs updated too).
- Convergence: the spec text explicitly states the ack survives stale
  pushes via the monotonic merge — the two halves of the design now
  reference each other in the docs.
- `acknowledged_by` is correctly documented as a display fact (terminal
  tokens carry no user identity) — keep it that way; it must never become
  an authorization input.

With this landed, the memo cloud-read path is end-to-end: publish on
desktop -> push -> terminal read (cloud-first, local fallback) -> ack ->
monotonic merge back. Remaining owed on this stream: the rank-merge TEST
conditions from Round 29 (still absent), and the slice journal entry.

---

## Supervisor log — 2026-09-07 (Round 35)

**Memo cloud-read loop: COMMITTED END-TO-END** (`52af7f9b`). All three
Round-29 conditions verified in the commit:
1. Rank-merge test: ack -> stale re-push with older `pending` -> cloud-side
   `acknowledged` survives (the exact downgrade scenario, pinned as an
   integration test through the real REST functions under RLS).
2. Downgrade rationale carries in the commit message with the invariant
   named.
3. Delivered-backfill + double-ack-no-op semantics pinned in the same test.
The OpenAPI spec documents the whole route. **The Memo lifecycle P1 item is
now functionally complete across the stack**: authoring (desktop, multi-
location), fan-out, delivery, cloud-first tablet/KDS read with local
fallback, upstream ack, monotonic reconciliation, retention sweep, early
stop, revisions. Remaining for the checkbox: nothing functional — flip it
with a summary line when the next journal pass runs (the offline-delivery
sub-item was ruled to ride the outbox and remains future work, recorded
that way).

Still open on this file: RLS closure commit (order step 1), ADR #46
Phase-1 gate (1e UI + concurrency, order step 4), ADR #47 ruling
(order step 5).

## Downgrade detection slice (2026-09-08, DSH) — the missing half of §J

Supervisor Round 1 (2026-09-07) re-triaged "Implement downgrade behavior"
from *blocked* to **startable now**: the centralized-quotas gate it waited
on closed with `73e77c5f` (terminal/warehouse) and `de6d2df2`
(product/KDS-screen). Re-verified against HEAD before writing: the
creation-time half of §J is genuinely already in place — every
globally-countable dimension has a live `enforce_*_quota` gate
(`enforce_location_quota`, `enforce_terminal_quota`,
`enforce_warehouse_quota`, `enforce_staff_quota`,
`enforce_product_quota`) returning `QuotaError::*Limit` →
`SubscriptionLimitExceeded`, and POS registers additionally have the
suspend/restore path (`suspend_surplus_instances`, ADR #5 Phase 3c).
What §J still lacked was the *complementary* question — after a downgrade,
**which already-existing resources are above the new quota, and by how
much** — the detection an owner-facing "archive or upgrade" view needs.
`over_quota` appeared nowhere in code (only in these todo files).

**Delivered:** a migration-free, purely additive detection layer.

- `crates/oz-core/src/downgrade.rs` — pure domain: `QuotaDimension`
  (Locations / PosRegisters / Warehouses / Staff / Products),
  `QuotaCounts`, `QuotaUsage`, `OverQuotaReport`, and `evaluate(tier,
  counts)`. Two thresholds are deliberately distinguished: **over quota**
  (`current > limit`, §J's "above the new quota", needs remediation) vs
  **at the cap** (`current == limit`, compliant but `blocks_creation`).
  Unlimited tiers (`None`) are never over and never block.
- `crates/oz-core/src/db/downgrade.rs` — `Store::assess_downgrade(tier)`,
  a read-only gatherer that feeds `evaluate` the **same** `count_*`
  methods the creation gates use (`count_locations`, `count_terminals`,
  `count_warehouse_locations`, `count_staff_users`, and a new
  `count_products` mirroring `enforce_product_quota`'s inline count).
  That identity is the contract: a dimension reported over quota here is
  exactly one whose next creation the gate rejects — assessment and
  enforcement cannot drift.
- 12 tests (8 pure in `downgrade_tests.rs`, 4 gatherer in
  `db/downgrade_tests.rs`). The gatherer test seeds a deterministic
  tenant and asserts both the wiring (report.current == the count method)
  and the §J semantics (Free downgrade: registers/warehouses/staff over
  by 1, the single default location at-cap-not-over, products under).
  `cargo test -p oz-core --lib downgrade` 15/15; rustfmt clean;
  `cargo check -p oz-core --all-targets` zero warnings.

**Deliberately excluded, and why:** KDS screens and topology nodes are
capped *per location* (`max_kds_screens` vs `count_active_kds_instances
(store_id)`, checked during topology Apply), so they have no honest
tenant-global row here — forcing one would invent a number the gates
never compare. They belong to the workspace/topology path.

**⚠️ Concurrency incident, recorded honestly (this file's own recurring
lesson):** the four files and the two `pub mod downgrade;` wirings landed
in `869de0ce` — a *concurrent agent's* whole-tree commit
(`feat(core): availability verdicts and downgrade report`) that swept my
untracked work in under **their** message, the exact `3b10ea3a` hazard
AGENTS.md warns about. I verified the landed content is byte-identical to
what I wrote (`git diff HEAD` empty on all four) and still green at HEAD,
so nothing was lost or mangled — but the code carries the wrong author
trail. **This journal entry is the durable record of the true authorship
and rationale.** The lesson (flip the checkbox in the landing commit)
could not be followed here because the landing commit was not mine; the
detection layer is a partial step, so the §J box stays unchecked.

**Next slice (not built here, each needs a decision or a hot file):**
the owner-facing remediation surface (IPC command returning
`OverQuotaReport` + a screen listing affected resources with
archive-or-upgrade actions — touches the parity gate + dev-mock + FTL),
and whether to persist a per-resource `over_quota` marker (a migration,
which the rename/ADR agents keep hot).

## Regional configuration — design (2026-09-08, coder-4)

The design for the P1 item **"Implement regional configuration"** (line ~167),
written against HEAD `7a2e472b`. The item sat behind §G Legal Entity; that gate
CLOSED with `20260908_legal_entities.sql` (the `legal_entities` table,
`locations.legal_entity_id`, and scoped IPC on both clients), so the item is
unblocked. This section is design + the slice queue; **only Slice 1 lands with
it** — the P1 box stays unchecked until the whole axis set is delivered.

### The inventory: what already exists per axis

Nine axes are named. Six already exist somewhere; three do not exist at all.
"Exists" is measured against code, not against the todo text.

| Axis | What exists today (verified) | Where it lives | Real gap |
|---|---|---|---|
| **currency** | `locations.currency` column (default `'USD'`); `settings` key `currency.default` + 3 display keys (`currency.format`, `currency.symbol_position`, `currency.decimal_separator`, `currency.thousands_separator`); `currencies` reference table (code/numeric/minor_exponent/symbol); `currency_info` IPC on both clients | location column **and** an org-global KV row | two sources, no stated precedence |
| **timezone** | `locations.timezone` column (default `'UTC'`); consumed by `db/reports.rs::tz_modifier` (REP-03) | location column | **contract conflict, see below** |
| **locale** | `user_preferences` KV (`locale`, per-user); `ui.locale` written by `GeneralSection.tsx:50` via `setSettingScoped` | per-user table + one KV row | **the KV row has no reader anywhere in the repo** — an orphan write |
| **language** | Fluent negotiation in `ui/src/i18n/*` + `LanguageSelector`; persisted only as that same `ui.locale` | UI/localStorage + KV | no org/entity default; user-only |
| **receipt format** | 10 `settings` keys (`receipt.footer`, `receipt.paper_width`, `receipt.show_tax`, `receipt.show_currency`, `receipt.decimal_separator`, `receipt.show_table_number`, 4 margins) + `ReceiptSettingsDto` IPC on both clients + `ReceiptSection.tsx` | org-global KV (the `settings` table has **no scope column**) | not scoped at all |
| **tax regime** | `tax_rates` table (`rate_bps`, `is_default`, `is_inclusive`, `is_active`, `tenant_id`) + `tax.rounding_mode` KV + `TaxConfigurationScreen` | tenant-global | **the adjacent P1 box owns this** — see "Where the two items meet" |
| **fiscalization** | **nothing** — `git grep -i fiscal` over `*.rs` returns zero hits | — | whole axis |
| **numbering** | **nothing** that is a numbering scheme: `sales.receipt_number` is just `sale.id` (`sales_checkout.rs:495`), and `kds_daily_counters` is a KDS ticket display counter | — | whole axis |
| **local payment** | `supports_qris` is a **tier** capability (`entitlements`/caps DTO), not a regional setting; `payment_gateways` table is provider credentials | org KV / tenant table | conflates "which market" with "which plan" |
| **residency** | `docs/security/data-residency-and-retention.md`; no column anywhere | doc only | **explicitly later — §K** |

Two structural facts drive every mapping below:

1. **`settings` is a flat, unscoped KV** (`key TEXT PRIMARY KEY`). It is the
   only config store today, so every "org-global" key is also the only place a
   location could put its own value. Scoping it is a schema change, not a
   naming convention.
2. **The location row is a full-overwrite surface.**
   `update_location_profile_scoped` takes every mutable field, and
   `TopologyScreen.tsx:520` hand-lists them at the call site. Any new column
   that rides that path gets silently reset by every caller that does not know
   about it. That is why the regional axes get their **own** write path instead
   of being appended to the location update.

### The timezone contract conflict (found while inventorying, not invented)

`LocationProfile.timezone` is documented as **IANA** (`"Asia/Jakarta"`), the
IPC tests seed `"Asia/Jakarta"`, and `MultiStoreDashboardScreen` renders the
column raw. But `db/reports.rs:414` (REP-03) documents the *same column* as
holding `'+HH:MM'` / `'-HH:MM'` / `'UTC'` and **deliberately falls back to UTC
on an IANA name** (no tzdata dependency in core). `iana_timezone_names_fall_back_to_utc`
pins that fallback. So the value the UI writes is the value the reports layer
ignores: a Jakarta location buckets its own business dates in UTC. This is a
pre-existing defect this design inherits rather than fixes, and it is why
Slice 1 stores timezone as an **offset** and names the axis honestly — see the
open questions. Do not "fix" it by adding tzdata to core without a ruling.

### Axis → scope map (§H, with §K's rollout order)

§H (todo-global-saas-1.md:222) is the contract; §K (todo-global-saas-3.md:16)
is the rollout order. Mapped:

| Axis | Owning scope | Inherited by | Mechanism |
|---|---|---|---|
| locale | organization → legal entity → location | ↓ | new columns (Slice 1) |
| language | **user** (unchanged) | — | existing `user_preferences` / Fluent; org default joins at Slice 4 |
| timezone | legal entity → location | ↓ | new entity column; existing location column (Slice 1) |
| currency | organization → legal entity → location | ↓ | new entity column; existing location column + `currency.default` (Slice 1) |
| tax regime | legal entity (+ location override) | ↓ | **adjacent P1 box**, not this one |
| fiscalization | legal entity | — | new table (Slice 5) |
| receipt format | statutory content = legal entity; layout = workspace/terminal | ↓ | split, then scoped KV (Slice 3) |
| numbering | legal entity (statutory sequence) | location ticket prefix | new table (Slice 5) |
| local payment | legal entity → location | — | new scoped rows (Slice 6) |
| residency | organization | — | **later slice, §K — explicitly not pulled in** |

`country_code` on `legal_entities` is the **market anchor** the fiscalization,
numbering and payment axes key off. It is NOT residency: residency is where the
data is *stored* (an organization-level deployment decision, §K), market is how
it is *traded*. The two must not collapse into one column, and the naming here
is deliberate so a later reader cannot merge them.

### Rename vs new column vs new table

- **Rename / re-declare (no schema):** `currency.default` and `ui.locale` stay
  where they are and become the **organization level** of the chain rather than
  pretending to be location config. `ui.locale` finally gets a reader.
- **New columns (Slice 1):** `legal_entities.{country_code, locale, timezone,
  currency}` and `locations.locale`. Nullable, `''` = *not set, inherit* — the
  same "empty means unset" convention `legal_entities.legal_name`/`tax_id`
  already use, so no sentinel value is invented.
- **New table (Slice 5):** `fiscal_schemes` / `document_number_sequences` —
  both are multi-row-per-entity (a scheme has parameters; a sequence has a
  prefix + counter + reset period), so neither fits a column. A new
  tenant_id-bearing table must join `RLS_TABLES` in
  `scripts/generate-pg-migration.py` or carry an `RLS_EXEMPT` reason.
- **NOT a new table:** scoped receipt/payment settings ride a
  `regional_settings(scope_type, scope_id, key, value)` KV (Slice 3) rather
  than widening `locations` — widening the location row hits the
  full-overwrite hazard above and forces every DTO on the wire to grow.

### Slice queue (each independently revertible)

1. **Schema + model + resolver (core only) — LANDS WITH THIS DESIGN.**
   Migration adds the five columns; `oz_core::regional` gains `RegionalConfig`
   + `ConfigScope` and `Store::regional_config_for_location(location_id)`
   walking location → legal entity → organization KV → built-in default, with
   per-axis provenance. No IPC, no UI, no wire change → the parity gate, the
   FTL gates and `ui/` typecheck are all untouched, and no hot file is edited.
2. **Read-side IPC.** `get_regional_config_scoped` on both clients
   (`settings:read`), `ui/src/api/regional.ts`, dev-mock entry. Needs
   `verify-ipc-parity.py` (not in pre-commit — run it manually) and
   `verify-scoped-coverage.sh`.
3. **Write-side IPC + UI.** `set_regional_config_scoped` (`settings:edit`,
   transactional, validates ISO-4217/ISO-3166/offset shape at the core
   boundary, not in React) + a Regional card in the Settings hub with its §H
   scope tag. This is the slice that touches `ui/src/locales/shared.ftl` —
   currently a **hot file** — so it needs a coordination window.
4. **Language default.** Org/entity default locale feeds Fluent's negotiation
   order; per-user override keeps winning. UI-only + one read of Slice 1's
   chain.
5. **Fiscalization + numbering** (legal entity). New tables, RLS decision,
   statutory sequence writes inside the sale transaction.
6. **Local payment settings** (entity → location): which rails exist in the
   market, kept separate from `supports_qris`, which stays a tier answer.
7. **Residency** (§K, Phase 3): organization-level, its own ADR. Not here.

### Where the two items meet (and do not)

The adjacent P1 box — *"Separate business tax configuration from application
defaults"* — owns `tax_rates` scoping (it needs a `legal_entity_id`/
`location_id` on the rate rows and an effective-date model), tax-inclusive
behavior, and fiscal requirements. This item owns the **market facts**
(`country_code`, locale, timezone, currency) and the **resolution chain**.
They meet at exactly one seam: `RegionalConfig::tax_regime` will be *derived
from* `country_code` + the tax box's scoped rates, and both items read the same
location → entity → org walk. Deliberately **not** bundled: the tax box changes
money math on every sale, this slice changes none, and a migration that touches
`tax_rates` collides with the tax box's own migration. Slice 1 therefore adds
no tax column at all — the tax box should not have to share a migration with a
locale change.

### Open questions (cannot ask the human from here)

1. **Timezone representation.** Core has no tzdata and REP-03 pins the
   IANA→UTC fallback. Either (a) store `'+07:00'` offsets and accept that DST
   is wrong twice a year, or (b) add a tz dependency and store IANA properly.
   Slice 1 stores what is there and resolves it; it does not pick. Needs a
   ruling before Slice 3 exposes an editor, because the editor's format is the
   answer.
2. **Does `ui.locale` become the organization default**, or is it legacy
   per-user state that should move to `user_preferences` and be deleted from
   `settings`? Slice 1 reads it as the org level (the cheapest honest reading
   of an orphan write); if the ruling is "legacy", Slice 1's fallback is one
   line to remove.
3. **One entity or many for a small customer?** §G seeds exactly one default
   entity per tenant, so the chain degenerates today. The design does not
   assume multi-entity, but Slice 3's UI has to be usable when there is only
   one — do not build a per-entity editor that requires a picker first.
4. **Currency exponent source.** `currencies.minor_exponent` (table) vs
   `foundation::money::Currency::minor_unit_exponent` (compiled table) are two
   answers to the same question *(resolved 2026-09-10: written here, they are
   two COPIES of one answer, and only the compiled table is ever read — see the
   regional-config box's closure note for the writers/readers census)*. Out of
   scope here, but the regional UI must
   not become a third.
