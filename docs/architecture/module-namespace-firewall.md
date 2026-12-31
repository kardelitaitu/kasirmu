<!-- Audited — full stamp history: docs/records/audits/architecture-module-namespace-firewall-audit-stamps.md -->

# Module namespace firewall — completion criteria

<!-- Audit stamp: 2026-10-08 · docs-auditor · status: ACCURATE AFTER REPAIR (1 finding) · Repaired: the Tickets line cited `docs/architecture/phase4-implementation-tickets.md`, which is not in `docs/architecture/` — the target is `docs/records/superseded/phase4-implementation-tickets.md` (verified present). The completion-criteria claims were re-measured and hold: `scripts/verify/verify-namespace-governance.py --strict` is a live `check.sh` step (`:509`) and its `--check-ownership`/`--check-capabilities` legs are at `:521` and `:532`. · Repaired against branch `0.0.41` at `134aaed1b`. -->


Status: **Phase 4 (firewall) — mechanically enforced except for one named runtime gap.**
Last updated 2026-10-03. This page is the single place that states what the module
namespace firewall now *mechanically* guarantees, and — in the last section — what it
does not yet. Every claim below names the file, line, or gate id that makes it true.

Source plan: `todo-modular-scaffolding.md` §10 (boundary rules) and §13 (acceptance
criteria). Tickets: `docs/records/superseded/phase4-implementation-tickets.md`.

## 1. One table, one owner

`modules/ownership.json` is the single source of the table→module map (15 modules, 32
tables). `scripts/dev/generate-ownership-map.mjs` renders it into
`crates/kasirmu-core/src/db/ownership.rs` (`pub const TABLE_OWNERS` at :12 and
`pub fn owner_of` at :49 of that file, fail-closed: an unknown table is `None`,
not a default). A hand-edit of the generated file is caught by the required gate
`ownership-map-parity` (`scripts/gates.json`), which runs `generate-ownership-map.mjs
--check` from `scripts/check.sh`.

## 2. Every module statement is checked at runtime

`NamespacedStore<'a>` (`crates/kasirmu-core/src/db/namespaced.rs:25`) borrows the shared
connection and validates every statement against the ownership map before it runs.
`check_statement` (`crates/kasirmu-core/src/db/namespaced.rs:222`) is the core wrapper:
it supplies this crate's generated ownership map to the pure check
`check_statement_with_owner` (`platform/core/src/database/namespaced.rs:236`), which
names the tables a statement touches and refuses a table outside the module’s own
namespace unless a `Grants` entry permits it. `Posture`
(`platform/core/src/database/namespaced.rs:217`) separates `ReadWrite` (own namespace)
from `ReadOnly` (foreign namespace); `Grants`
(`platform/core/src/database/namespaced.rs:52`) has **no write field by construction**, so
there is no cross-namespace write path to open.

Evidence that this is load-bearing, not decorative:

- `NamespacedStore::raw()` — the one escape hatch that returned SQL unchecked for an own
  table — was **deleted** (Phase 4 P4.3, commit `45c991d94`). No caller remained.
- All eight wrapped verticals carry a boundary test in
  `modules/<id>/src/repository_tests.rs` asserting a foreign read is refused with
  `NamespaceError::Foreign { table, owner, self_owner }` (the error names the table AND
  its owner, `platform/core/src/database/namespaced.rs:148-157`).

## 3. Reporting reads go through a typed facade

`trait ReportingFacade` (`crates/kasirmu-core/src/db/facade.rs:36`) fixes the reporting
read path at exactly four method families — `daily_revenue`, `hourly_heatmap`,
`top_products`, `low_stock_alerts_at_location`. `impl ReportingFacade for Store<'_>`
(`crates/kasirmu-core/src/db/facade.rs:91`) delegates to the inherent methods, and the
live bridge consumer surface routes its four families through the trait explicitly
(`crates/kasirmu-bridge/src/reports.rs`). `facade_tests.rs` binds all four through the
trait and pins the count at four, so a fifth family is a deliberate edit. The one
sanctioned write (`acknowledge_stock_alert`, an `UPDATE` on `stock_alert_events`) is
deliberately **not** on the trait: the trait is a READ contract (amended ADR-62 D5,
`docs/decisions/2026-09-30-adr62-module-seam-taxonomy.md`).

## 4. The static namespace gate is strict

`scripts/verify/verify-namespace-governance.py` scans every module source file for SQL literals
and fails when a file touches a table owned by another module without a declared
dependency and a grant marker (`// namespace: cross-vertical read <table> granted
(<reason>)`). Phase 4 P4.5 (commit `ec280cde9`) flipped the gate to `--strict`: an
`undeclared-dependency` finding is now a blocking verdict, not a note. The gate runs from
`scripts/check.sh` as gate id `namespace-governance` (`scripts/gates.json`). At flip time
the population was clean: 0 undeclared edges and 1 frozen cross-vertical edge, which is
baselined (`scripts/namespace-governance-baseline.json`) and grant-marked.

## 5. The capability vocabulary is closed and gated

A module manifest’s `capabilities` array uses the `namespace:action` vocabulary parsed
by `Capability::parse` (`platform/kernel/src/capability.rs:29`). `CapabilityRegistry`
(`platform/kernel/src/capability.rs:164`) `verify_all`
(`platform/kernel/src/capability.rs:164`) returns `KernelError::MissingCapability` for the
first module (in id order) with an ungranted requirement, and `Kernel::load_all` calls it
**before** any `on_load` runs (`platform/kernel/src/kernel/lifecycle.rs:279`), so a
half-loaded system never exists. The required gate `capability-parity`
(`scripts/gates.json`) fails when a manifest’s declared capabilities drift from what
`modules/ownership.json` + its `dependencies` justify.

`Grants::from_capabilities` (`crates/kasirmu-core/src/db/namespaced.rs`) derives a
namespace grant set from a manifest capability list, and the boot-boundary proof
(`platform/startup/tests/boot_capability.rs`) derives the `reporting` grant set through it
from the real `modules/reporting/manifest.json`.

A module also declares the foreign namespaces its stores intend to read through
`Module::namespace_grants()` (`foundation/src/contracts.rs`), and the kernel rejects a
grant that names a module the module does not depend on: `Kernel::verify_namespace_grants`
(`platform/kernel/src/kernel/lifecycle.rs`) runs inside `verify_capabilities`, before any
`on_load`, and returns `KernelError::UndeclaredNamespaceGrant { module, granted }`. The one
real implementer today is `LoyaltyModule` (it reads `gift_cards` via its `giftcards`
dependency), and `the_real_loyalty_grant_names_a_declared_dependency` pins the invariant.

## 6. Core-ceiling policy E — the extraction has a number

`scripts/verify/verify-core-size.py` enforces a ceiling on `crates/kasirmu-core` production lines
(`scripts/core-size-baseline.json`). The required gate `core-size-ratchet`
(`scripts/gates.json`) fails when core grows above the recorded ceiling without a
deliberate `--emit-baseline` commit. The current ceiling and its db/non-db
split live in `scripts/core-size-baseline.json` — read them there, not here. Core-ceiling policy E: non-db raises only extraction-paired
(topology → foundation and licence → kasirmu-license ratcheted it 13358 → 11859);
db raises only with named attribution (30102 → 30323, +221 attributed in the
baseline); the total, db, and non-db ceilings are independent budgets whose sum need not equal the total (`verify-core-size.py` enforces each separately — read all three in the baseline). A uniform migration-registry entry that cannot be extracted is a named-attribution exception to extraction-pairing, recorded in the baseline description (for example the 2026-12-29 non-db raise for the ADR-87 D1 registry entry). Shell/bridge ceilings live in
`scripts/shell-size-baseline.json` (read the bridge/desktop/mobile figures there);
a shell raise must pair with a bridge extraction. **Buffer policy (2026-12-28, delegated decision):** ceilings are banked with a small buffer above measured — core +150 lines, bridge/desktop/mobile at the same ratio (about 0.37%) — not measured-exact with zero headroom, which turned the next landed slice into a red gate and forced a re-bank decision per PR. The buffer absorbs ordinary drift between PRs only. Growth beyond the buffer is extraction-first: extract cheap logic into `foundation/` or `modules/reporting` (or, for a shell, into the bridge) before any raise; a raise beyond the buffer still needs named attribution for db lines, an extraction at least equal to the raise for non-db core lines, and the shell/bridge pairing rules above. When an extraction banks lines, lower the ceiling back toward measured-plus-buffer so headroom does not silently accumulate into slack. Current figures live in the two baseline files, as always — quote the checker, not this paragraph. (Recurrence #6 of this page's
own "prose ceiling has no gate" lesson — quote the baseline, not this number.) QUOTE THE CHECKER, NOT THE NUMBER: this paragraph's own
history (raised 2026-12-22 — 41603 → 41631, +28 attributable to round 20's CRDT writer
(db/offline/crdt.rs +27, db/offline.rs +1); before that 41439 → 41603, +164 attributable to four
0.0.43 bug fixes: db/tables.rs +97, db/roles.rs +41, db/kds_orders.rs +15,
sync_pull.rs +12, with −1 in db/products_stock_adjust/adjust.rs; raised
2026-10-24 — 40597 → 40616, +19 attributable to
`PaymentSplitArg::effective_gateway_status` in `payment.rs`, the ADR-64 tender
lifecycle state machine, with eight other files of incidental churn offset by −7 of
cleanup; see the baseline `description`. 40597 before that on 2026-10-23, 40417 on
2026-10-22, 39069 on 2026-10-19, 39068 before that, 38703 from `341ba7227` on
2026-10-14, 37176 before that.) is the fourth time the pinned figure drifted, which is why
the live reading above is the checker's, not a transcription.

> **CORRECTED 2026-10-24 — and this is the FOURTH recurrence of the pattern this
> section already records.** This page said "39069 lines across 178 files" while the
> tree measured **40616 across 181**; three raises (39069 → 40417 → 40597 → 40616,
> +1547 lines) had happened since the 2026-10-19 pass and the page never followed. The
> paragraph below calls 2026-10-19 "the third recurrence of the same pattern"; a
> fourth is now on the record, and the shape is identical — committed growth merged, the
> ceiling was re-emitted correctly each time, and the *narrative page* was not updated.
> **The lesson is that a prose ceiling has no gate.** `verify-core-size.py` polices
> `core-size-baseline.json` and nothing reads this paragraph, so the number rots
> silently between doc passes. Re-derive with
> `python3 scripts/verify/verify-core-size.py --json` rather than quoting either figure,
> including the ones above.
>
> **FIFTH recurrence, measured 2026-12-08.** The paragraph above carried 40616/181 while
> `scripts/core-size-baseline.json` and `python3 scripts/verify/verify-core-size.py` both read
> **40900 across 178 files**. Nothing about the lesson changed — it is now five for five,
> a prose ceiling has no gate — and the live figure above is the checker's reading, with
> this history kept as the record of the pattern.

> **Measured 2026-10-19: the gate is GREEN, and how it got there is the part worth reading.**
> It was RED at HEAD at 39068 vs a 38703 ceiling (+365), the third recurrence of the same
> pattern — committed growth merged without the ceiling edit. The deliberate re-emit this
> callout originally demanded **had happened** (37176 → 38703), so the mechanism works; what
> recurs is that nobody re-emits *as part of* the change that grows core. That raise's
> analysis — **15 distinct files** carried net production growth, the largest single
> contributor being `db/assignments.rs` at 97 lines (27% of the delta) with the top three at
> 54%, so there is no misplaced module to extract — is recorded verbatim in the baseline
> `description`, and it explains the **38703 → 39068** step. It does NOT explain the current
> ceiling: a later `+1` (39068 → 39069) was forced by `clippy::type_complexity` on the
> six-field sample-item tuple in `db/provisioning.rs`, with every other file under
> `crates/kasirmu-core/src` unchanged since that raise. Now 39069 vs 39069, headroom 0,
> `verify-core-size.py` exit 0.
>
> **The standing caution, kept from the earlier reading:** a ceiling that is only ever moved
> after the fact is a changelog, not a ratchet. Moving it is meant to be part of a change that
> says why, in the same commit. Note also that `--emit-baseline` rewrites the baseline's
> `description` to a one-line default, discarding the raise history — restore it from git and
> re-append when you use it.

That figure was re-emitted to the true measured count, not because core was allowed to drift, but
because the ceiling had been left behind by committed work — the payment-gateway and cloud-export
additions, together with the COR-32/COR-37 correctness fixes — so the `core-size-ratchet` gate was
**red** while the plan still claimed CI enforced it. The ratchet exists to make growth a conscious,
reviewed act: a gate that is permanently red trains people to ignore it, and a red gate proves
nothing. This records growth that was already reviewed and merged; the ratchet counts down from here.

## 7. What is NOT yet true

The Phase 4 work closed the named gaps, and the Phase 5 core extraction closed the sale-settlement path's foreign reach. What remains is the general, structural caveat:

- `NamespacedStore` is enforced *where a module routes its SQL through it*; nothing
  forces a module to stop taking a bare `&Connection`. The governance gate catches new
  foreign tables in literal SQL, and `Namespace::raw()` (the escape hatch) was deleted in
  P4.3, but a future module could still take `&Connection` and reach a table the static
  gate sees only if the SQL is a literal.
- The Phase 5 core extraction closed the sale-settlement path's cross-vertical
  reach. `crates/kasirmu-core/src/db/sales_lifecycle.rs` now performs no ungoverned
  foreign read or write: P5.1 declared the path's foreign writes
  machine-checkably; P5.4 assigned `payments` to `sales` in `modules/ownership.json`,
  so the settlement INSERT is an own-table write; P5.3 made
  `crates/kasirmu-core/src/db/customers.rs` the single writer of `customers`; and P5.2
  moved the `products` / `stock_summary` / `workspace_inventory_locations` reads into
  the core-owned seam `crates/kasirmu-core/src/db/inventory_seam.rs`. The inventory
  *write* side (`adjust_stock_batch`) already lived behind
  `products_stock_adjust`. Both seams are core-owned because core cannot depend on
  the vertical modules without inverting the layering; each is guarded by mutation
  tests that fail if a statement is re-inlined. The remaining gap is the general one
  above, not a named sale-path hole.

Everything the firewall was built to enforce is now mechanical:

- Each wrapped repository derives its grant set from its own embedded manifest
  (`Grants::from_manifest_json(OWNER, include_str!("../manifest.json"))`), so a
  hardcoded grant cannot drift from the declaration.
- The kernel rejects a grant with no dependency basis at boot (`Module::namespace_grants()`
  + `Kernel::verify_namespace_grants`).
- The `capability-parity` gate keeps each manifest's `capabilities` equal to
  `{read:<own>, write:<own>} ∪ {read:<dep>}`.
## 8. Gate index

| Gate id | What it enforces |
| --- | --- |
| `namespace-governance` | No module source touches a foreign table without a declared dependency + grant marker (strict). |
| `capability-parity` | Manifest `capabilities` match ownership + dependencies. |
| `ownership-map-parity` | `ownership.rs` matches `modules/ownership.json`. |
| `core-size-ratchet` | `crates/kasirmu-core` does not grow past its ceiling (policy E). |
| `shell-size-ratchet` | Bridge/desktop/mobile command trees do not grow past `scripts/shell-size-baseline.json`; shell raises extraction-paired. |

All five are `status: required` in `scripts/gates.json` and run from `scripts/check.sh`
(checkers under `scripts/`); the static-gates CI job is `dev-ci.yml` / `static-gates`.

---

> last audited 08-12-26 by docs-auditor
