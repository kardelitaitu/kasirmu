<!-- Audited — full stamp history: docs/records/audits/architecture-CRITICAL_PATH_INVARIANTS-audit-stamps.md -->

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
> `adjust_stock_tx` were REMOVED on 2026-09-29 (`modules/inventory/src/repository.rs:556`)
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
>    (`adjust.rs:303-311`), then a recomputed-SUM upsert on the legacy `inventory`
>    table (`adjust.rs:336-345`), which ADR-18 §2a keeps as a deferred
>    composite-PK rebuild. A raw `qty = qty + ?1` string has zero hits in
>    production Rust.
> 2. The Database layer below was described as an unconditional `CHECK (qty >= 0)`
>    on `inventory`. That constraint **does exist** in the schema
>    (`20260813_init.sql:171`), but it is deliberately **not a backstop**: when
>    `allow_negative` is set, the writer catches that `ConstraintViolation` and
>    downgrades it to a `tracing::warn!` (`adjust.rs:324-358`), so it cannot refuse
>    the opt-in path. Its own docstring states plainly that
>    "no `CHECK (qty >= 0)` exists" on `stock_summary` (`adjust.rs:173-187`).
>    The real Layer 2 is a **conditional trigger pair** on `stock_summary`.
>    Describing the floor as defended unconditionally was a false assurance.

**Coordinate refresh (2026-12-31).** The 2026-10-19 paragraph above is a dated record; its coordinates now read: canonical writer `adjust.rs:189`, `stock_summary` INSERT `adjust.rs:362-369`, legacy `inventory` upsert `adjust.rs:424-436`, `ConstraintViolation` downgrade `adjust.rs:437-449`, docstring `adjust.rs:172-186`. With the floored aggregate (below) the negative-SUM CHECK failure that downgrade describes can no longer occur on that path, so the swallow is now defence-in-depth. The "57 call sites" figure in that paragraph was not re-measured in this refresh.

**Current aggregate behaviour (2026-12-31).** The legacy `inventory` aggregate write floors at zero — `MAX(COALESCE((SELECT SUM(ss.qty) FROM stock_summary ss WHERE ss.item_id = ?1), ?3), 0)` (`crates/kasirmu-core/src/db/products_stock_adjust/adjust.rs:425-436`), the same floor the ledger rebuild applies — because `inventory.qty` carries an unconditional `CHECK (qty >= 0)`. An opted-in location oversold below the strict locations' holdings therefore cannot make the cross-location SUM negative, leave the aggregate stale, or refuse a later adjustment at a strict location with a CHECK failure; the per-location `stock_summary` row and the ledger keep the true negative, only this derived aggregate floors. Pinned by `negative_opt_in_location_does_not_block_strict_location_adjustments` (`crates/kasirmu-core/src/db/products_stock_adjust_tests.rs:1449`).

Where it is enforced — **two independent layers**, and the second is
**conditional on the location binding**, which is the same conditionality as the
invariant itself:

| Layer | Where | What it does |
|---|---|---|
| Rust guard | `crates/kasirmu-core/src/db/products_stock_adjust/adjust.rs:319-334` | `checked_add` then `if sum < 0` → `CoreError::InsufficientStockAtLocation` inside `adjust_stock_at_location_with_reason` (overflow is a separate `Validation{field:"qty"}` refusal). The deprecated location-less doors (`products_stock_query.rs:448`, `products_stock_adjust/batch.rs:161`) still run — production callers remain: apps/mobile-tauri/src/commands/products.rs line 81, crates/kasirmu-api/src/routes/products.rs line 489, platform/sync/src/queue/appliers_stock.rs line 120 (`adjust_stock_in_tx`, no-location/no-summary arm), and the CLI (crates/kasirmu-cli/src/commands/catalog.rs line 229, via `adjust_stock_with_reason`) — but since 2026-12-28 they dispatch to this canonical writer at the canonical default location whenever the product has any `stock_summary` row, so the floor holds on those paths too; only no-summary-row legacy products take the old stamp. The PostgreSQL twin (`crates/kasirmu-api/src/pg/products.rs` `adjust_stock`) now dispatches the same way: the delta moves only the canonical-default row, `previous_qty`/`new_qty` report the cross-location total, and a draw beyond the default row refuses even when the total covers it — but with no `allow_negative_stock` opt-in, the PG arm always floors the default row at zero, so the arms are not identical; the HTTP 422 body stays the fixed negative-stock string on both arms, overflow included. |
| **Database (conditional)** | trigger pair `stock_summary_qty_nonnegative_{insert,update}` (`crates/kasirmu-core/migrations/20261012_stock_summary_qty_nonnegative.sql`) | rejects the `stock_summary` upsert — but **only when that location's binding has NOT opted into `allow_negative_stock`**, so it never fights the opt-in path. `rusqlite::ErrorCode::ConstraintViolation` (primary code 19) is mapped to the same error variant, which also covers a CHECK's 787 (`adjust.rs:370-379`) |

**Measured, not assumed:** relaxing the Rust guard to `v >= i64::MIN` still fails,
on the conditional trigger, for a location that has not opted in. That was found
while writing the adversarial tests below, and no single-layer test would have
shown it. The claim that this survives for an **opted-in** location is false by
construction — that path is meant to succeed.

**Enforced by:**
- `foundation/src/inventory_tests.rs:307` — `inventory_new_rejects_negative_qty`
- `foundation/src/inventory_proptests.rs:167` — `inventory_rejects_negative_qty_at_construction` (property: any `qty` in `i64::MIN..0` panics)
- `platform/sync/tests/adversarial_paths.rs` — `two_locations_overselling_the_same_stock_contain_the_overspend` (two partitioned devices sell 30 of 50 each; the pair converges at 20, having REFUSED the other's duplicate deduction)
- `crates/kasirmu-core/src/db/products_tests.rs:3109` — `negative_stock_event_fires_when_allow_negative_enabled` (pins the OPT-IN path, so the conditional clause above is tested rather than merely documented)

---

## 2. A sale's total equals the sum of its line totals

**Enforced by construction** rather than by a runtime check: `Sale::from_cart`
derives the header from the lines, so the two cannot disagree unless a caller
mutates a `Sale` directly — which the negative-value guards then catch. Currency is guarded the same way: a line whose unit or overridden price currency differs from the cart's (or whose overridden currency differs from its unit currency) — reachable only past the add-line door, via serde or direct mutation — makes `CartLine::total`, `Cart::total`, and `Cart::discount_amount` return `None` in every profile, never a debug panic and never a total laundered through an override in the cart currency. At persistence, `insert_sale_line` (`crates/kasirmu-core/src/db/sales.rs:259`) files every line under the header sale id and ignores the caller-claimed `line.sale_id`, so a foreign line claim can neither strip the own header of its lines (void/refund bounds) nor mint quantity under another sale.

**Enforced by:**
- `foundation/src/cart_tests.rs:859` — `cart_with_multiple_lines_total`
- `foundation/src/cart_tests.rs:326` — `cart_line_total_calculated`
- `foundation/src/cart_tests.rs:97` — `total_overflow_returns_none` (the sum is checked, not wrapping)
- `foundation/src/cart_tests.rs:389` — `cart_line_total_fails_closed_on_negative_price_from_serde`
- `foundation/src/cart_tests.rs:431` — `cart_total_and_discount_fail_closed_on_negative_price_line`
- `foundation/src/cart_tests.rs:442` — `cart_totals_fail_closed_on_currency_mismatch_from_serde`
- `foundation/src/cart_tests.rs:677` — `cart_total_fails_closed_on_line_currency_mismatch`
- `foundation/src/cart_tests.rs:698` — `cart_discount_amount_fails_closed_on_line_currency_mismatch`
- `foundation/src/cart_tests.rs:474` — `zero_price_is_a_legitimate_comped_line`
- `crates/kasirmu-core/src/db/sales_tests.rs:340` — `create_sale_rejects_negative_line_total`
- `crates/kasirmu-core/src/db/sales_tests.rs:351` — `create_sale_rejects_negative_total`
- `crates/kasirmu-core/src/db/sales_tests.rs:7086` — `sale_line_filed_under_a_foreign_sale_is_stamped_with_its_own_header`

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
| Cumulative MONEY (cash/debt split) | `crates/kasirmu-core/src/db/refunds.rs:298` (guard) / `:305` (message) | `refund total X would pay out Y in cash, but sale Z collected ...; kasbon can only be cancelled` |
| Cumulative QUANTITY | `crates/kasirmu-core/src/db/refunds.rs:439` (guard) / `:443` (message) | `refund qty X exceeds refundable quantity Y for line L` |
| Per-line MONEY (cumulative across split refunds) | `crates/kasirmu-core/src/db/refunds.rs:539` (guard) / `:543` (message) | `refund line total X exceeds the Y minor units refundable for line L … (… Z already claimed)` |

The quantity bound exists because the money bound bounds VALUE, never UNITS: a
cheap enough refund can be repeated for units forever while the running money
total stays under the sale.

**Fails CLOSED** (COR-25): the cumulative SUM read propagates errors rather than
defaulting to `0`, so an unreadable ledger refuses the refund instead of
admitting an unbounded one.

The quantity bound also depends on filing: `create_refund` stores every line
under the header `refund.id` (`crates/kasirmu-core/src/db/refunds.rs:601`),
never the caller-claimed `line.refund_id`, because the cumulative-qty SUM
reaches lines only through the header join — a line filed under a foreign
refund would be invisible to it and repeat refunds could exceed sold quantity.

The per-line money bound is cumulative, not per refund: `refund_line_claim_ceiling` (`foundation/src/money.rs:65`) caps one refund's claimed line value at the lesser of the pro-rata share of the booked line value (`booked × refund_qty / sold_qty`, floored at zero, plus one minor unit of division tolerance) and `max(booked, 0) + 1 − max(prior_claimed, 0)`, where `prior_claimed` is the value already claimed against that sale line by earlier refunds in the same currency (stored currency spelling trimmed and case-folded, `qty > 0` lines only, the refund under construction excluded). A negative booked value conserves against zero, and a negative `prior_claimed` (a corrupt SUM over legacy rows) conserves like zero prior claims — it must never expand the cumulative arm above `booked + 1`. The one-unit tolerance therefore belongs to the whole split-refund sequence, not to each split — ten one-unit refunds of a line booked at 10 over 10 units cannot book 20 — and the final refund absorbs the residual. A zero claim is never refused by this bound, even when prior claims already exceed the booked value. The prior-claimed read fails closed like the quantity read.

**Enforced by:**
- `crates/kasirmu-core/src/db/refunds_tests.rs:4582` — `split_refunds_conserve_cumulative_line_value`
- `crates/kasirmu-core/src/db/refunds_tests.rs:4629` — `cumulative_line_tolerance_is_granted_once_and_residual_is_claimable`
- `foundation/src/money_proptests.rs:398` — `refund_claim_sequence_conserves_booked_value`
- `crates/kasirmu-core/src/db/refunds_tests.rs:194` — `create_refund_rejects_over_refund`
- `crates/kasirmu-core/src/db/refunds_tests.rs:481` — `over_refund_guard_fails_closed_when_cumulative_sum_unreadable`
- `crates/kasirmu-core/src/db/refunds_tests.rs:688` — `refund_qty_exceeds_original_deduction_fails`
- `crates/kasirmu-core/src/db/refunds_tests.rs:4482` — `refund_line_filed_under_a_foreign_refund_still_counts_against_the_qty_bound`
- `platform/sync/tests/adversarial_paths.rs` — `two_locations_cannot_refund_more_than_was_sold`
- `platform/sync/src/queue_tests.rs:6139` — `split_remote_refunds_cannot_harvest_the_line_tolerance_per_split`

**Scope note.** `platform/sync` re-derives all three bounds when replaying a refund whose sale and sale line are present locally (`apply_refund_with_sale_in_tx`, `platform/sync/src/queue/appliers_refund.rs`), using the same shared `refund_line_claim_ceiling` helper, so a split-refund sequence is refused at the same split on every terminal. A refund whose sale line is absent locally is not verifiable per-line and remains bounded by the cumulative header money cap alone.

**PG filing.** Cloud materialization stamps every line with its own header id — `sale_lines.sale_id` from the sale header (`crates/kasirmu-api/src/pg/sales.rs:344`), `refund_lines.refund_id` from the refund header (`crates/kasirmu-api/src/pg/sales.rs:488`) — and ignores the caller-claimed `line.sale_id` / `line.refund_id` rather than refusing. A line filed under a foreign header would evade its own refund bounds and mint foreign refundable quantity; re-stamping keeps every line inside the bounds above, the cloud twin of the core filing rule.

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
- `platform/sync/src/crdt/version_vector_proptests.rs` — zero counters are absent from the representation: deserialisation normalises explicit `{"a":0}` entries away and `record(terminal, 0)` is a no-op for a well-formed terminal identity (a malformed identity — empty, whitespace-bearing, or control-bearing — panics at `tick`/`record` and at the `LamportClock` constructors, and a malformed `PgTransport::with_terminal_id` degrades to no self-origin filter), so causally identical vectors are equal, serialise identically, and present the same terminal-key set to the cloud LWW tie-break; a no-event entry cannot flip the winner; a blank, whitespace-bearing (padded or interior), or control-bearing terminal key refuses deserialisation whole (any counter including 0, checked before zero-normalisation), so a stamped `_vector` carrying one fails the whole-vector parse instead of dropping that entry — pinned by `blank_terminal_identity_is_rejected`
- `platform/sync/src/crdt/push_stamp.rs` — the push-stamp door honours the same zero-is-absent rule: `stamp_payload` emits no zero entries (stamping at counter 0 mints no entry for this terminal, and zero/malformed peer entries — malformed terminal keys included — are dropped while positive siblings survive pointwise-max); a malformed own terminal identity leaves the payload unstamped rather than minting a stamp no peer can match; and `is_stamped` requires at least one positive counter under well-formed terminal keys only, so an all-zero or malformed-key `_vector` is never reported as a usable stamp
- `platform/sync/src/crdt/lamport.rs` — `LamportClock` deserialisation refuses a blank, whitespace-bearing, or control-bearing `terminal_id` whole (pinned by `blank_whitespace_and_control_terminal_ids_fail_closed`); `lamport_tests.rs:50` — `tie_break_is_deterministic_across_argument_order`, and `:62` — `ordering_is_transitive_over_a_scrambled_set` (the two order-independence properties; no test named "commutativity" exists)

**Two ways this is NOT stronger than it reads**, stated so nobody over-trusts it:
the convergence test calls `rebuild_stock_summary` before comparing, because
`inventory.qty` legitimately lags a location-routed delta; and each device's own
items are never delivered back to it, since they are already local.

---

## 5. Minted identities are never trimmed into another identity

`foundation::identity` owns three deliberately different disciplines. Tolerant stored/operator values trim and treat blank as absent. Strict-control device values trim, but blank/control candidates are absent so a fallback can win. Producer-minted exact-match identities refuse blank, whitespace-bearing, or control-bearing spellings and are never trimmed into a different identity. Composite-key identities may keep interior whitespace, but blank/control still refuse and padded branch scope refuses. Doors that match identities verbatim must use the exact discipline and refuse before writes.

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
