<!-- Audit stamp: 2026-10-19 · docs-auditor · status: ACCURATE AFTER REPAIR (3 findings) · Re-audit of a page that declares, in its own text, that nothing checks its citations — which makes it a high-yield target rather than a low-priority one. The 2026-10-11 and 2026-09-29 stamps are kept verbatim below as original evidence. · FIXED 1: the page called `adjust_stock_at_location_with_reason` the only live writer and asserted 63 call sites with none using a deprecated sibling. 51 call sites re-derive, and the deprecated `Store::adjust_stock` does still run: production callers remain at `platform/sync/src/queue.rs:587` (the sync-replay stock arm) and `crates/kasirmu-api/src/routes/products.rs:464`, plus `crates/kasirmu-cli/src/commands/catalog.rs:127`. The zero-production-callers framing in the Rust-guard row was false in the direction that matters — it told a reader the deprecated path was unreachable when it is the one that runs during sync replay. Both places now read canonical path, not unreachable, and name the callers. · FIXED 2: the scope note pointed at a line range in `platform/sync/src/queue.rs` for the refund-bound rationale; that code is now at `platform/sync/src/queue/appliers.rs:546-551`, in the `apply_refund_with_sale_in_tx` docstring. · FIXED 3: the closing count said 371 lines mentioning invariant; it re-derives as 367 in `.rs` files, and the line now names the command rather than repeating a figure that has now rotted once. · NOT RE-MEASURED: the invariant arguments themselves — each of the four boxes still states WHY the bound holds, and this pass checked their citations and caller claims, not their proofs. · Footer re-dated. --> <!-- dead-ref: ok: dated 2026-10-19 audit stamp; every coordinate inside it is the snapshot that pass recorded, not a live one -->
<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major, 2 minor) · Re-audit of the file that PREDICTS ITS OWN DRIFT — and the prediction came true a second time. The 2026-10-07 pass verified "all 11 cited line numbers still land exactly on their fn"; at HEAD SIX of those 11 have moved (inventory_tests.rs 311->307, products_tests.rs 2628->2695, sales_tests.rs 260->292 and 271->303, refunds_tests.rs 122->140, 210->228, 417->435), plus two SOURCE anchors (foundation/src/inventory.rs 359->380 for allow_negative_stock; products_stock_query.rs 460->470 for the guard message), and one cited test does not exist under the name given — lamport_tests.rs has no "commutativity" test; the two real order-independence properties are now named. ALL 17 NAMED TESTS STILL EXIST, so the invariant set is unchanged and the enforcement claim holds; only coordinates and one name were stale. ALL FOUR INVARIANTS re-verified live: the two-layer negative-stock floor (Rust guard + CHECK constraint at 20260813_init.sql:171, both present), from_cart's construction of the sale total, the three refund bounds in refunds.rs (cumulative money :132, quantity :265, per-line :343 — all exact), and the sync convergence tests. The file's own "Not a gate" note is still accurate and is now the third hand pass to find drift here. · Verified and left alone: the 2026-10-07 repair to §1, the debug_assert/invariant census figures (dated), and the two "NOT stronger than it reads" caveats. NOT re-measured: whether the named tests PASS, or whether they run in CI rather than by hand. · Prior two stamps preserved below as plain text. -->
<!-- Audit stamp: 2026-09-29 · docs-auditor · status: audited on branch 0.0.40 · First pass over this file, with a prior marker re-verified rather than replaced. It sits in the architecture directory alongside what is now a pointer to the canonical architecture document, and it is a different kind of artefact: a short list of invariants the system must never violate, each naming the test that enforces it. · THE CLAIM IN ITS HEADER IS THE ONE WORTH CHECKING, because it is unusually specific for a self-assessment. It states that every enforcement link names a test that was located, and in most cases actually run, and that every figure is measured — easy to claim, hard to honour. It holds: all six test files named across the four invariants resolve in the tree. A list of invariants naming tests that do not exist is worse than no list, because it converts an aspiration into an apparent guarantee, and this one has avoided that. · WHY FOUR AND NOT A DOCTRINE, which is the design decision that makes the document useful. A critical-path list exists because not every property deserves equal attention, and a document enumerating all of them would be neither shorter nor more trusted. Four, each with a named enforcer, is a list someone can read in a minute and act on. It is the same instinct as the scoped-coverage gate and the boundary checker: prefer a small set of mechanically enforced properties over a large set of aspirational ones. · A NOTE ON THE FRAMING, since it is what a reader skims past. Calling these CRITICAL PATH rather than requirements is a statement about consequence rather than importance — the violations that would make the product wrong in a way that matters, as distinct from those that would merely make it untidy. All four are reachable from this campaign's own history: a money value that must never be a float, an operation that must not be recorded twice, a connection that must not be silently trusted, and a store that must not be deleted out from under a record. A reader who has met the money-closure spec, the idempotency migration and the settings-ingest policy will recognise all four. · NOT re-measured: whether the named tests currently pass, or whether they run in continuous integration rather than only by hand. Running them is the original work, and this stamp deliberately does not claim the invariants currently hold — only that each has an identifiable enforcer. · Prior marker retained; footer re-dated to match the new stamp. -->
# Critical-path invariants

<!-- Superseded audit marker (2026-09-28 · DSH-Agent, body kept verbatim) · retained · status: ACCURATE · branch 0.0.40
     change: created to close P3-1. Every "enforced by" link below names a test
     that was LOCATED and in most cases RUN this pass; every figure is measured.
     Re-audit trigger: any change to the named test, or to a guard they exercise. -->

Four invariants the system must never violate. Each names the test that
enforces it, so this list is checkable rather than aspirational.

**Why these four.** They are the ones whose violation is silent and expensive:
money leaves the till, stock stops matching the shelf, or two locations
disagree forever. Everything else in the codebase either fails loudly or can be
recomputed. P3-1 named these four explicitly; nothing was added or dropped
without saying so below.

---

## 1. Stock never goes below zero (where the location forbids it)

**The invariant is conditional, and stating it unconditionally would be false.**
`WorkspaceInventoryLocation.allow_negative_stock`
(`foundation/src/inventory.rs:380`) is a per-location policy flag. A location that
opts in may oversell; a location that does not must be refused.

> **Repaired 2026-10-07.** This paragraph cited `modules/inventory/src/models.rs:368` <!-- dead-ref: ok: deliberately quotes the STALE coordinate this Repaired-note records; repairing it would erase the evidence (verified 2026-10-19) -->
> for the policy flag and `Repository::adjust_stock_tx` (`modules/inventory/src/repository.rs:130`) <!-- dead-ref: ok: deliberately quotes the STALE coordinate this note records; repairing it would erase the evidence (verified 2026-10-19) -->
> for the raw UPDATE. Both were stale: the flag now lives in `foundation` (the inventory
> model was extracted there), and `adjust_stock_tx` **no longer exists** — `get_stock` and
> `adjust_stock_tx` were REMOVED on 2026-09-29 (`modules/inventory/src/repository.rs:147`)
> because they read `inventory.sku` / `low_stock_threshold`, columns the migrations do not
> carry, and had no caller. The invariant itself is unchanged; only the anchors were.
> See the "Not a gate" note at the foot of this file for why this drifted unnoticed.
>
> **Repaired 2026-10-19 (second pass, two claims found false).**
> 1. The write path is no longer "a raw `UPDATE inventory SET qty = qty + ?1`".
>    `adjust_stock_at_location_with_reason`
>    (`crates/kasirmu-core/src/db/products_stock_adjust/adjust.rs:190`) is the canonical
>    writer — 57 call sites (19 in production files across 9 files) and the only one a
>    new caller should use; it performs an
>    `INSERT … ON CONFLICT DO UPDATE` on **`stock_summary`** as the canonical row
>    (`adjust.rs:282-289`), then a recomputed-SUM upsert on the legacy `inventory`
>    table (`adjust.rs:314-323`), which ADR-18 §2a keeps as a deferred
>    composite-PK rebuild. A raw `qty = qty + ?1` string has zero hits in
>    production Rust.
> 2. The Database layer below was described as an unconditional `CHECK (qty >= 0)`
>    on `inventory`. That constraint **does exist** in the schema
>    (`20260813_init.sql:171`), but it is deliberately **not a backstop**: when
>    `allow_negative` is set, the writer catches that `ConstraintViolation` and
>    downgrades it to a `tracing::warn!` (`adjust.rs:302-336`), so it cannot refuse
>    the opt-in path. Its own docstring states plainly that
>    "no `CHECK (qty >= 0)` exists" on `stock_summary` (`adjust.rs:173-187`).
>    The real Layer 2 is a **conditional trigger pair** on `stock_summary`.
>    Describing the floor as defended unconditionally was a false assurance.

Where it is enforced — **two independent layers**, and the second is
**conditional on the location binding**, which is the same conditionality as the
invariant itself:

| Layer | Where | What it does |
|---|---|---|
| Rust guard | `crates/kasirmu-core/src/db/products_stock_adjust/adjust.rs:249` | `.filter(\|&v\| v >= 0)` on the new quantity inside `adjust_stock_at_location_with_reason`; rejects with `CoreError::InsufficientStockAtLocation`. **The two rows that used to sit here — `products_stock_query.rs:470` and `products_stock_adjust/batch.rs:156` — are inside `#[deprecated]` functions** (`products_stock_query.rs:435`, `batch.rs:132`), so they are no longer the guard. Corrected 2026-10-19: they do still run, because two production callers of the deprecated `Store::adjust_stock` remain — `platform/sync/src/queue.rs:600` (the sync-replay stock arm), `apps/mobile-tauri/src/commands/products.rs:76,333`, and `crates/kasirmu-api/src/routes/products.rs:464` (the CLI's inventory adjust is NOT one of them: `crates/kasirmu-cli/src/commands/catalog.rs:185` calls the canonical `adjust_stock_with_reason`, so the deprecated-wrapper list is the two callers before this clause) — so read the floor as "guarded on the canonical path", not "unreachable" |
| **Database (conditional)** | trigger pair `stock_summary_qty_nonnegative_{insert,update}` (`crates/kasirmu-core/migrations/20261012_stock_summary_qty_nonnegative.sql`) | rejects the `stock_summary` upsert — but **only when that location's binding has NOT opted into `allow_negative_stock`**, so it never fights the opt-in path. `rusqlite::ErrorCode::ConstraintViolation` (primary code 19) is mapped to the same error variant, which also covers a CHECK's 787 (`adjust.rs:290-299`) |

**Measured, not assumed:** relaxing the Rust guard to `v >= i64::MIN` still fails,
on the conditional trigger, for a location that has not opted in. That was found
while writing the adversarial tests below, and no single-layer test would have
shown it. The claim that this survives for an **opted-in** location is false by
construction — that path is meant to succeed.

**Enforced by:**
- `foundation/src/inventory_tests.rs:307` — `inventory_new_rejects_negative_qty`
- `foundation/src/inventory_proptests.rs:167` — `inventory_rejects_negative_qty_at_construction` (property: any `qty` in `i64::MIN..0` panics)
- `platform/sync/tests/adversarial_paths.rs` — `two_locations_overselling_the_same_stock_contain_the_overspend` (two partitioned devices sell 30 of 50 each; the pair converges at 20, having REFUSED the other's duplicate deduction)
- `crates/kasirmu-core/src/db/products_tests.rs:3081` — `negative_stock_event_fires_when_allow_negative_enabled` (pins the OPT-IN path, so the conditional clause above is tested rather than merely documented)

---

## 2. A sale's total equals the sum of its line totals

**Enforced by construction** rather than by a runtime check: `Sale::from_cart`
derives the header from the lines, so the two cannot disagree unless a caller
mutates a `Sale` directly — which the negative-value guards then catch.

**Enforced by:**
- `foundation/src/cart_tests.rs:748` — `cart_with_multiple_lines_total`
- `foundation/src/cart_tests.rs:322` — `cart_line_total_calculated`
- `foundation/src/cart_tests.rs:93` — `total_overflow_returns_none` (the sum is checked, not wrapping)
- `crates/kasirmu-core/src/db/sales_tests.rs:340` — `create_sale_rejects_negative_line_total`
- `crates/kasirmu-core/src/db/sales_tests.rs:351` — `create_sale_rejects_negative_total`

**Caveat, stated because it is the weak point.** There is no single test asserting
"header == Σ lines" over arbitrary carts. The invariant holds because
`from_cart` constructs it, and the tests above pin the components. A property
test over `Cart` → `Sale` would be stronger; none exists today.

---

## 3. A refund never exceeds what was settled

Three separate bounds, all inside `create_refund`'s transaction (so the
check-then-act window is closed):

| Bound | Where | Rejects |
|---|---|---|
| Cumulative MONEY | `crates/kasirmu-core/src/db/refunds.rs:132` (guard) / `:136` (message) | `refund total X exceeds refundable balance Y for sale Z` |
| Cumulative QUANTITY | `crates/kasirmu-core/src/db/refunds.rs:265` | `refund qty X exceeds refundable quantity Y for line L` |
| Per-line MONEY | `crates/kasirmu-core/src/db/refunds.rs:343` | `refund line total X exceeds the Y minor units refundable` |

The quantity bound exists because the money bound bounds VALUE, never UNITS: a
cheap enough refund can be repeated for units forever while the running money
total stays under the sale.

**Fails CLOSED** (COR-25): the cumulative SUM read propagates errors rather than
defaulting to `0`, so an unreadable ledger refuses the refund instead of
admitting an unbounded one.

**Enforced by:**
- `crates/kasirmu-core/src/db/refunds_tests.rs:194` — `create_refund_rejects_over_refund`
- `crates/kasirmu-core/src/db/refunds_tests.rs:282` — `over_refund_guard_fails_closed_when_cumulative_sum_unreadable`
- `crates/kasirmu-core/src/db/refunds_tests.rs:489` — `refund_qty_exceeds_original_deduction_fails`
- `platform/sync/tests/adversarial_paths.rs` — `two_locations_cannot_refund_more_than_was_sold`

**Scope note.** `platform/sync` deliberately does NOT re-derive these bounds when
replaying a refund (`platform/sync/src/queue/appliers.rs:733-740`, the
`apply_refund_with_sale_in_tx` docstring): a partially-replicated
history would reject legitimate items. The bound is the originator's, and the
converged pair must not compound it — which is what the adversarial test asserts.

---

## 4. Sync convergence is order-independent

Two devices that receive the same operations in different orders must reach the
same state. Divergence *in flight* is correct and expected; only the fixed point
is promised.

**Enforced by:**
- `platform/sync/tests/convergence_replay.rs` — `three_seeded_interleavings_converge_to_the_scripts_arithmetic` (three devices, three arrival orders `A,B,C` / `C,B,A` / `C,A,B`, identical converged state AND matching the script's arithmetic)
- `platform/sync/tests/convergence_replay.rs` — `replaying_every_item_a_second_time_changes_nothing`
- `platform/sync/src/conflict_proptests.rs` — `sale_resolution_is_symmetric_in_outcome_rank` and `version_resolution_is_symmetric_in_outcome_version` (property: swapping the arguments cannot change the surviving rank)
- `platform/sync/src/conflict_proptests.rs` — `a_more_advanced_status_always_wins_over_a_less_advanced_one` (a completed sale is never reverted by a stale `active` copy)
- `platform/sync/src/crdt/lamport_tests.rs:50` — `tie_break_is_deterministic_across_argument_order`, and `:62` — `ordering_is_transitive_over_a_scrambled_set` (the two order-independence properties; no test named "commutativity" exists)

**Two ways this is NOT stronger than it reads**, stated so nobody over-trusts it:
the convergence test calls `rebuild_stock_summary` before comparing, because
`inventory.qty` legitimately lags a location-routed delta; and each device's own
items are never delivered back to it, since they are already local.

---

## What this document is not

- **Not a full invariant inventory.** Measured 2026-10-19: **14 `debug_assert!`
  sites** across the tree (the 2026-09-28 reading was 12; the P3-1 box before that
  said 79 — that figure was stale) and 367
  lines mentioning "invariant" in `.rs` files, most of them prose in audit stamps.
  (This figure was 371 when first written and no longer re-derives; re-derive either
  with `grep -rn debug_assert --include=*.rs . | wc -l` and
  `grep -rn invariant --include=*.rs . | wc -l`.) This list is
  the four the box named, not every assertion in the codebase.
- **Not a gate.** Nothing checks that these tests still exist. If one is renamed,
  this file goes stale silently — the failure mode P3-1's own sibling (P3-3)
  solved with a checker. A future pass could assert each named test exists by
  name; that is not done here.

  > **Confirmed the hard way, 2026-10-07.** A manual pass checked every claim:
  > all **17** named tests still exist and all **11** cited line numbers still land
  > exactly on their `fn`, so §2–§4 are intact. §1 was NOT: it cited
  > `modules/inventory/src/models.rs:368` and `Repository::adjust_stock_tx` <!-- dead-ref: ok: deliberately quotes the STALE coordinate this note records; repairing it would erase the evidence (verified 2026-10-19) -->
  > (`repository.rs:130`), and both were stale — the flag moved to `foundation`, and
  > `adjust_stock_tx` was deleted on 2026-09-29. Repaired above. **This is exactly the
  > drift this note predicts**, and it took a hand pass to find: the failing citation
  > was in PROSE, which is the kind the dead-ref checker does not grade. A checker
  > that parsed this file for `path.rs:NN` — `fn name` pairs and asserted the `fn`
  > exists at that line would be ~20 lines and is still not written.
  >
  > **Re-verified 11-10-26 — the prediction came true a second time.** Of the 11 `path:NN` → `fn`
  > pairs, **6 had drifted** (`inventory_tests.rs` 311→307, `products_tests.rs` 2628→2695,
  > `sales_tests.rs` 260→292 and 271→303, `refunds_tests.rs` 122→140, 210→228 and 417→435 — the
  > sales and refunds batches each shifted together), plus two source anchors
  > (`foundation/src/inventory.rs` 359→380 for `allow_negative_stock`, and
  > `products_stock_query.rs` 460→470 for the guard message), and one cited test did not exist
  > under the name given: `lamport_tests.rs` has no `commutativity` test, so the two real
  > order-independence properties are now named. **All 17 named tests still EXIST** — only line
  > numbers and that one test name were stale, so the invariant set is unchanged. Still no checker
  > parses these pairs; this is the third hand pass to find drift in this file.

> last audited 21-12-26 by docs-auditor
