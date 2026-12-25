# Open-findings decision queue — 11 rulings (refreshed 2026-12-25)

Written 2026-12-22 (round 60) from the OPEN census of
`docs/records/findings/audit-open-findings.md` (10 headings; `REPORT-MIXED-CURRENCY-SUMS-01`
was closed in the same round because every listed surface had already been fixed).
**Refresh 2026-12-25:** #4 statutory CLOSED (declaration removed), #7 settings
CLOSED (G3.3), #11 bundle-A CLOSED interim, #10 reprint PARTIAL (ADR-74 D2),
#1 TOP-PIN PARTIAL (ADR-75 enforcement half), #9 CLI-category FIXED in register.
Live rulings remaining: #2 TENANT-UNIQUE, #5 cloud-sale re-derive/tender parity,
#6 report day-bucket zone. Register census now H2 15 open/13 partial/5 unmarked (re-derived 2026-12-25 post-merge; LOCATIONS-QUOTA closed, GI-7 surfaced by normalization).

Each entry below is **measured in the tree**, not re-derived from memory. Freeze rule in force
until 2026-12-31: critical bug fixes + test hardening only — so entries that need a product or
money-path ruling are parked for the owner, not guessed.

| # | Finding | Reachable by | Blast | Needs | Cost |
|---|---|---|---|---|---|
| 1 | `TOP-PIN-01` | anyone with a bearer token | **high** — any token can publish a signed topology revision; the PIN is a blankness test (`crates/kasirmu-api/src/routes/topology.rs:636-652`) | stored-credential decision | route + core + tests |
| 2 | `TENANT-UNIQUE-01` | two tenants sharing an email / barcode | **high** — cross-tenant unique indexes (`migrations/20260813_init.pg.sql:2204,2206,2208,2573`) | email-identity policy | PG index change + regenerated `init.pg.sql` |
| 3 | `RECEIPT-UNVERIFIED-PAYMENTS-01` | caller bug only | paper lies (under-total tender prints paid-looking) | **done round 62** (`BALANCE DUE:` line end to end) | — |
| 4 | `STATUTORY-ROUNDING-DECLARED-NOT-APPLIED-01` | regulatory markets | money shown ≠ rule declared | apply vs declare | money path |
| 5 | `CLOUD-SALE-VALIDATION-GAP-01` | direct cloud API client | server stores what local refuses | **charge half done round 67** (`validate_sale_charges` shared); re-derive policy + tender parity remain | policy call |
| 6 | `REPORT-DAY-BUCKET-DIVERGENCE-01` | any +07:00 store | one day's total differs by a whole sale | which zone | SQL both engines |
| 7 | `SETTINGS-CONCURRENT-WRITE-DIVERGES-01` | two tills offline | both keep a different value; newer edit never wins | ordering rule | ingest guard (envelope `created_at` is already on the wire) |
| 8 | `WIDGET-IDR-INTL-LABEL-01` | every widget user | wrong-looking money label, correct amount | **done round 61** (`ca8309879`) | — |
| 9 | `CLI-CATEGORY-EMPTY-ID-01` | CLI | unreferenceable row | — | **in flight** in another lane's working tree |
| 11 | `BUNDLE-CHECKOUT-REFUSED-BY-PRICE-GUARD-01` | every cashier scanning a bundle since `0630cd906` | **high** — checkout refuses ordinary work; bundle adds priced proportionally are below catalog by construction | role-policy call (A) vs bundle command (B) | A: one role-grant row; B: command + UI switch |
| 10 | `REPRINT-FABRICATES-TENDER-01` | anyone who reprints a split/credit sale | paper states a tender the customer never made | expose recorded tenders (feature, post-freeze) | bridge read path + reprint rebuild + tests |

## Recommended defaults

1. **TOP-PIN-01** — verify against a stored credential (user PIN hash or a step-up nonce earned by
   re-auth) and make a missing PIN a 401, not a pass. Highest severity here.
2. **TENANT-UNIQUE-01** — add `tenant_id` to the four indexes and keep login email unique *per tenant*.
   Needs the owner's word that two tenants may share an email.
3. ~~**RECEIPT-UNVERIFIED-PAYMENTS-01**~~ — DONE round 62: `BALANCE DUE:` is computed in the UI builder, carried
   as `balance_due`/`balanceDue` through the bridge and printed by the HAL; credit sales keep their own block.
4. **STATUTORY-ROUNDING** — decide whether the market profile overrides `settings.tax_rounding_mode`.
   Applying it changes totals in regulatory markets; declaring it unimplemented is documentation.
5. **CLOUD-SALE-VALIDATION-GAP-01** — mirror `validate_sale_charges` in the PG writer (one rule, two
   callers) and answer 4xx; re-deriving totals is the larger change.
6. **REPORT-DAY-BUCKET-DIVERGENCE-01** — store-local is the only zone a cashier recognises; the cloud
   twin needs the store's offset, which means sending it with the report request.
7. **SETTINGS-CONCURRENT-WRITE-DIVERGES-01** — order by the envelope's `created_at` at ingest (reject an
   item older than the applied stamp); no schema change.
8. ~~**WIDGET-IDR-INTL-LABEL-01**~~ — DONE round 61 (`ca8309879`): widgets now call the shared
   `fmtWidgetMoney` over `formatMoney`, so the locale-source question is moot.
9. **CLI-CATEGORY-EMPTY-ID-01** — leave to the lane already holding the edit; register is accurate at HEAD.

## Counting

Census after round 60: **165 sections — 103 CLOSED, 38 FIXED, 9 OPEN, 4 VERIFIED, 1 PINNED, 10
unmarked/observation**. Two of the nine (1 and 2) are security-shaped; the rest are money/label
decisions. Nothing here is blocked on missing information — only on a ruling.
10. **REPRINT-FABRICATES-TENDER-01** — add a read path for `payments` (core fn already exists at
   `crates/kasirmu-core/src/db/payments.rs:136-150`), put the tenders on `SaleDetail` or a new
   `list_sale_payments` command, and rebuild every reprint site from them. Frozen only because it is a
   surface addition, not a decision — the data is already stored correctly.
