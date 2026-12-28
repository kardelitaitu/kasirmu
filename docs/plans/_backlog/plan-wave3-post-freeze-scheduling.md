# Plan: Wave 3 — post-freeze scheduling (loyalty, totals, classification, PIN, tenancy, bundle, reprint)

<!-- Status: BACKLOG (queued 2026-12-25; starts after the freeze window ends 2026-12-31)
     · Owner: team-leader lane (sequencing); each slice names its implementing lane below
     · Target: 2027-01-04 → 2027-02-12. This file schedules rulings and findings that already
     exist; it decides nothing new. Where an ADR below is still PROPOSED, the owner's ruling
     is an entry criterion for its slice, not something this plan grants. -->
<!-- Created: 2026-12-25 · Recorded against: branch 0.0.43 -->
<!-- Governing records: docs/decisions/2026-12-24-adr76-a-loyalty-point-is-store-currency.md,
     docs/decisions/2026-12-24-adr77-a-total-names-one-currency.md,
     docs/decisions/2026-10-02-adr64-tender-vocabulary-and-offline-tender-state.md,
     docs/decisions/2026-12-24-adr74-reprint-prints-the-tenders-it-recorded.md (D3),
     docs/plans/_active/plan-freeze-window-0.0.42.md §3.6/§4,
     docs/records/findings/audit-open-findings.md (TOP-PIN-01, TENANT-UNIQUE-01,
     BUNDLE-CHECKOUT-REFUSED-BY-PRICE-GUARD-01, ADD-LINE-PRICE-BYPASSES-OVERRIDE-01,
     REPRINT-FABRICATES-TENDER-01) -->

**Acceptance Command (wave exit, 2027-02-12):** every slice's pin below green in its crate/UI
suite, the findings register flipped for each closed item in the same commit that closes it,
and `bash scripts/check.sh` green at a quiet tree. A slice is not done because its week ended;
it is done when its pin passes and its register entry says so.

## Why this order

Three constraints set the sequence, in this priority:

1. **Schema slices are serial, never parallel.** TENANT-UNIQUE-01 (PG index rebuild),
   ADR-76 (`loyalty_accounts.currency`) and ADR-64 (`method_kind`/`method_mode`) each touch
   migrations and the generated PG init. Two migration slices in flight on a shared checkout
   regenerate each other's output. They run one per week, in that order, after every
   no-schema slice has cleared.
2. **No-schema, already-ruled work goes first.** The reprint D3 read path and the ADR-77
   drawer grouping need no migration and close live honesty defects (a reprint that omits
   tenders it could print; a drawer total that adds USD to IDR). They are also the smallest
   blast radius, which is the right re-entry after a freeze.
3. **A temporary grant is revoked only by its replacement, in the same slice.** The Staff
   `SALES_OVERRIDE_PRICE` grant (bundle interim A, `0d462a74e`) stays until the server-side
   bundle command is proven and the UI is switched to it; the revoke is the last commit of
   that slice, never a separate cleanup that can be forgotten or landed early.

## Wave entry criteria (all must hold before slice 1 starts, target 2027-01-04)

- Freeze closed by maintainer ruling effective 2026-12-26 (superseded ahead of
  its nominal 2026-12-31 close; successor
  `docs/plans/_active/plan-january-2027-successor.md` §1) and its §5 close
  criteria recorded — met, carried into successor §6, or each unmet item named
  as an exception. Wave 3 does not silently absorb freeze debt.
- A quiet-tree `bash scripts/check.sh` baseline recorded, so a red gate during Wave 3 is
  attributable to the slice that introduced it.
- Owner rulings on file for ADR-76 and ADR-77 — **met 2026-12-25**: both
  ACCEPTED (ADR-76 Option A with truncate rounding; ADR-77 Option A, group by
  currency), status lines flipped in the ADR files and the records index. The
  plan still does not start a money-path slice on a recommendation; these two
  are no longer recommendations.
- Each migration slice has its own ask-first approval (`AGENTS.md` §E6) before its week
  begins; approval for one migration is not approval for the next.

## Schedule

| Slice | Dates (2027) | Item | Owner lane | Schema? |
|---|---|---|---|---|
| 1a | Jan 4–8 | Reprint D3 read path (ADR-74 D3) | receipts/UI lane | no |
| 1b | Jan 4–8 | Totals-by-currency: shift drawer (ADR-77 D2) | reports lane | no |
| 2a | Jan 11–15 | Totals-by-currency: staff analytics DTO + card (ADR-77 D3) | reports lane | no (DTO) |
| 2b | Jan 11–15 | TOP-PIN-01 enforcement (ADR-66 D5, Option A) | API/cloud lane | no |
| 3 | Jan 18–22 | Bundle command + UI switch + grant revoke | bridge/POS lane | no |
| 4 | Jan 25–29 | TENANT-UNIQUE-01 per-index rebuild | cloud/PG lane | PG indexes |
| 5 | Feb 1–5 | Loyalty denomination (ADR-76 D1–D4) | loyalty lane | additive column |
| 6 | Feb 8–12 | ADR-64 classification axis + D4 state rules | payments lane | additive columns |

Slices sharing a week are parallel only because they touch disjoint surfaces (paper/UI vs
reports SQL; reports DTO vs API auth). If either lane slips, its pair does not absorb the
slipped work — the week slides.

## Slice detail

### 1a — Reprint D3 read path (Jan 4–8, receipts/UI lane)

Expose the recorded tenders: `payments` (method + amount per row) and the outstanding
balance on `SaleDetail`, sourced from `Store::list_payments_for_sale`; rebuild every reprint
call site through one helper so the copies cannot diverge again. Read-only; no migration.
This closes the remainder of `REPRINT-FABRICATES-TENDER-01` (D2's honest interim landed
2026-12-25, `c0c14c6f8`).

- **Entry:** ADR-74 accepted (status flip recorded 2026-12-25); D2 interim in tree.
- **Pin:** a split sale and a `pay_later` sale reprint with exactly the recorded tender rows
  and open balance; no reprinted row's amount equals the sale total unless exactly one
  tender was recorded. The D2 "tenders unavailable" line disappears only where D3 data
  proves the breakdown.

### 1b + 2a — Totals by currency (Jan 4–15, reports lane)

ADR-77: a total names one currency. Slice 1b groups the shift drawer by `(method, currency)`
(`ShiftPaymentBreakdown` gains `currency`; `close_shift`'s expected drawer becomes a
per-currency set — the `payments` rows already carry currency, so no migration). Slice 2a
returns per-currency staff analytics totals and renders one line per currency on the card.
Mixed-currency shifts stay allowed and visible (D4); filtering to a guessed currency is the
rejected option, not a shortcut.

- **Entry:** ADR-77 ACCEPTED 2026-12-25 (Option A); no migration. The
  defer-and-promote-TOP-PIN fallback recorded at scheduling time is retired.
- **Pins (ADR-77 D5):** one two-currency shift pins the per-currency drawer rows and their
  sum-of-rows property; one mixed-currency cashier pins per-currency staff totals and asserts
  no field equals the cross-currency sums the defect produced (505000 / 512000).
  `SHIFT-DRAWER-CURRENCY-MIX-01` and `ANALYTICS-STAFF-MIXED-CURRENCY-SUM-01` close together.

### 2b — TOP-PIN-01 (Jan 11–15, API/cloud lane)

Enforce ADR-66 D5 as ruled 2026-12-22 (Option A): the cloud dashboard session carries the
real `users.id`, `POST /api/v1/topology/publish` verifies `step_up_pin` against
`users.pin_hash` via the existing `verify_pin` primitive, the audit `actor` follows the real
user id, and the EXTENDING row is corrected in the same slice. The ADR-75 enforcement half
already landed (2026-12-25, `af73d25e2`); what remains is the blankness-only PIN check.
Note the freeze plan §3.6 recommendation (drop the PIN, gate on `TOPOLOGY_WRITE`) is
**superseded by the 2026-12-22 ruling** — this slice implements the ruling, not the
recommendation. No schema change; `pin_hash` already exists in PG.

- **Entry:** dashboard session can carry `users.id` (the identity plumbing is the slice's
  first commit, pinned before the PIN check depends on it).
- **Pin:** publish with a wrong or missing PIN returns 401 and writes no revision; publish
  with the correct PIN succeeds; a token without topology write scope is refused regardless
  of PIN. `TOP-PIN-01` flips from PARTIAL to CLOSED on that evidence.

### 3 — Bundle command + grant revoke (Jan 18–22, bridge/POS lane)

The clean repair (option B) for `BUNDLE-CHECKOUT-REFUSED-BY-PRICE-GUARD-01` /
`ADD-LINE-PRICE-BYPASSES-OVERRIDE-01`: a server-side bundle command that prices the bundle
from `product_bundles.bundle_price_minor` and expands it in the bridge, the UI switched from
client-side proportional expansion to that command, and only then the interim Staff
`SALES_OVERRIDE_PRICE` grant revoked (restoring the RBAC preset expectation the interim
rewrote). Order inside the slice is load-bearing: command → UI switch → revoke. Revoking
first re-breaks bundle checkout for ordinary cashiers; revoking never leaves a standing
price-override bypass.

- **Entry:** bundle pricing fixtures agreed with the reports lane (bundle lines must not
  disturb ADR-77's per-currency rows); IPC parity map updated for the new command in the
  same commit that adds it.
- **Pins:** a Staff session sells a bundle end-to-end with no override permission; a Staff
  session still cannot add a line below catalog price outside a bundle; the preset test once
  again pins Staff denied `SALES_OVERRIDE_PRICE`.

### 4 — TENANT-UNIQUE-01 (Jan 25–29, cloud/PG lane)

Per-index ruling of 2026-12-22: `idx_users_email`, `idx_users_national_id`,
`idx_users_national_id_hash`, `uq_products_barcode`, `idx_locations_primary` and
`uq_product_variants_barcode` become `(tenant_id, col)` uniqueness, following
`20260831_per_tenant_unique_rebuild.sql` as the template and regenerating the PG half with
`python3 scripts/generate-pg-migration.py`. `idx_suppliers_code`,
`idx_purchase_orders_po_number`, `idx_stock_thresholds_global` and
`idx_payments_idempotency_key` stay global and are documented as deliberately global in the
same slice. Coordinate with ADR-79 G6.1: while the pilot cloud schema is declared frozen,
this rebuild does not ship to the pilot cohort — it lands in tree and waits for the
incremental PG migration series, or the owner explicitly lifts the pilot freeze for it.

- **Entry:** §E6 migration approval; the acceptance test already in tree
  (`pg_unique_indexes_follow_the_tenant_scoping_ruling`, currently `#[ignore]`d) is the
  slice's definition of done — un-ignoring it is part of landing, not a follow-up.
- **Pins:** the un-ignored index test green; a PG test puts two tenants on the same barcode
  and the same email and observes both succeed (closing the existence-oracle half, not just
  the index shape).

### 5 — Loyalty denomination, ADR-76 (Feb 1–5, loyalty lane)

D1–D4: a point is a store-currency minor unit; earning converts the sale total into the
store currency at the checkout rate (missing/inverted rate refuses with a named error);
redemption converts at the redemption-time rate and fails closed with no rate; the ledger
note keeps printing in the sale's currency (keeping
`redeem_points_note_uses_sale_currency_exponent` true). Additive migration:
`loyalty_accounts.currency TEXT NOT NULL DEFAULT <store currency>`, existing balances
backfilled as store-currency balances; a multi-currency install's reconciliation is logged
by the migration, never guessed.

- **Entry:** ADR-76 ACCEPTED 2026-12-25 (Option A, truncate rounding on
  conversion); §E6 migration approval still required for this slice; slice 4
  landed or explicitly deferred (schema slices stay serial — if slice 4 slips
  into this week, loyalty slides, it does not stack).
- **Pin:** cross-currency earn→redeem produces the converted value, never 1:1; redemption
  with no rate refuses naming the missing pair. `LOYALTY-POINTS-CROSS-CURRENCY-01` closes
  on that evidence.

### 6 — ADR-64 classification axis (Feb 8–12, payments lane)

The unbuilt half of ADR-64: D1's `method_kind`/`method_mode` classification columns (0 hits
tree-wide at last measure) and D4's RULES 1–4 (who may write `settled`, what sets
`settled_at`/`settled_by`), which nothing enforces today. The vocabulary halves shipped
(migrations `20261017`/`20261018`); this slice builds the classification axis and the state
machine, and updates ADR-64's status line to say which halves now stand. Sequenced last
because it touches the tender write path that slices 1a/3 read from — classification lands
on a settled surface, not a moving one.

- **Entry:** classification values re-confirmed against the shipped twelve-value `method`
  set before columns are written (the 2026-10-02 taxonomy predates the shipped vocabulary);
  §E6 migration approval.
- **Pins:** every shipped `method` value classifies into exactly one kind/mode pair
  (exhaustive test, not a sample); only `cash` may be written `settled` at record time, and
  an electronic tender reaching `settled` without its rule's evidence is refused.

## Exit criteria (2027-02-12)

- All eight slice pins green; register entries flipped in their closing commits
  (`REPRINT-FABRICATES-TENDER-01`, `SHIFT-DRAWER-CURRENCY-MIX-01`,
  `ANALYTICS-STAFF-MIXED-CURRENCY-SUM-01`, `TOP-PIN-01`, `TENANT-UNIQUE-01`,
  `LOYALTY-POINTS-CROSS-CURRENCY-01`, `ADD-LINE-PRICE-BYPASSES-OVERRIDE-01`).
- The interim Staff grant is gone and its preset pin restored — or the bundle slice is
  named as slipped with the grant's continued existence stated, never silent.
- ADR-64/76/77 status lines match the tree (accepted-and-landed, or still proposed with the
  deferral recorded here).
- This plan moves to `_done/` renamed `done-plan-wave3-post-freeze-scheduling.md` only when
  the acceptance command above has run and passed; a slipped slice keeps it in `_active/`
  with a dated status line, per `docs/plans/README.md`.

## Out of scope

- ARCH-01 slices 2–4 and the day-bucket/re-derive work (cloud/sync lane's own plan,
  `docs/plans/_backlog/plan-arch01-cloud-drain.md`) — Wave 3 shares the calendar with it,
  not the slices; the one coordination point is slice 4 vs the ADR-79 G6.1 pilot schema
  freeze, named above.
- Any ruling this plan lists as an entry criterion. Scheduling a decision is not making it.
- Pushing. Each slice commits pathspec-only on the shared checkout; pushes stay on the
  owner's explicit order.
