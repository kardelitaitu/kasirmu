<!-- Audit stamp: 2026-12-09 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major, 2 minor) ·
     Re-audit of the crate README's two counted claims, by running the commands the page publishes
     rather than trusting its own arithmetic.
     · MAJOR: the module table was one row short. `receivable` is a public module
     (`crates/kasirmu-core/src/lib.rs:343` `pub use foundation::receivable;`) holding the whole Piutang /
     Kasbon sell-now-pay-later domain — `Receivable` `:91`, `ReceivablePayment` `:152`,
     `ReceivableStatus` `:24`, `NewReceivable` `:175`, `ReceivableAgingReport` `receivable.rs:243` — and it had
     no row, while its mirror `payable` did. The page's own two-count paragraph could not catch
     this: it reconciles ROWS against `pub mod` lines and reported a clean +2, which stayed true
     only because both sides had drifted together. A self-consistent identity is not a correct
     one — 72 mods / 74 rows and 73 mods / 75 rows both "balance".
     · MINOR: the heading count, now 73 (`grep -c '^pub mod ' crates/kasirmu-core/src/lib.rs`), and
     the row count, now 75 (`grep -cE '^\| [^A-Z]' crates/kasirmu-core/README.md`). The paragraph's
     `#[cfg` citation moved `lib.rs:289` → `lib.rs:400` (the attribute sits on `cache-redis`; historical stamp coordinate, re-derived 2026-12-26 at `lib.rs:418`) dead-ref: ok: dated stamp evidence, live paragraph below carries the current line; its
     reasoning is unchanged and re-verified: 0 `#[cfg` lines precede a `pub mod`, 2 `^mod sync_`
     and 2 `^pub use sync_` lines in `sync_client.rs` at `:41`/`:46` and `:43`/`:48`, so the
     surplus rows are still the privately-declared `sync_auth`/`sync_pull`.
     · MINOR: the §Testing integration count, 25 → **26** (`grep -c '^mod ' crates/kasirmu-core/tests/integration/main.rs`
     → 26; `ls tests/integration/*.rs | wc -l` → 27). The 26th is `query_plan_probe`, added by
     `f49038c50` — a plan-assertion suite that fails when a large table is scanned rather than when
     a value is wrong, so it is worth naming rather than counting.
     · VERIFIED AND LEFT ALONE: every other row's module still exists; the `timezone` and
     `kasirpkg`/`ozpkg` corrections from prior passes still hold; the crate description.
     · NOT re-measured: the crate's runtime behaviour, and whether the 75 row descriptions match
     their module headers beyond the rows touched here. -->

<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (1 minor) · Re-audit; the 2026-10-08 stamp and the 2026-09-08 marker below are merged at the bottom as original evidence. MINOR, in the §Testing section: it said the integration suite has "24 submodules". Re-derived with the section's own basis — `grep -c '^mod ' crates/kasirmu-core/tests/integration/main.rs` → **25** (one file per module, plus `main.rs` itself; 26 `.rs` files on disk including main). The command is now published beside the number. RE-VERIFIED AND STILL ACCURATE, rather than inherited: the §Public modules two-count explanation reproduces exactly — `grep -c '^pub mod ' src/lib.rs` = 72, the table has 74 data rows, `grep -c '^mod sync_' src/sync_client.rs` = 2 with 2 `pub use sync_` lines, and lib.rs carries exactly 1 `#[cfg` (gating a `pub use`, not a module) — so the 2-row gap is still the privately-declared-and-re-exported `sync_auth`/`sync_pull`, not cfg-gating, as the paragraph argues. The `timezone` row and the `kasirpkg`/`ozpkg` correction from 2026-10-08 still hold. NOT re-measured: the crate's runtime behaviour and whether the 74 listed modules' descriptions each match their module headers beyond the seven spot-checked in the prior pass. · Superseded stamp bodies follow as plain quoted text:

Audit stamp: 2026-10-08 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major finding) · Supersedes the 2026-09-08 marker below, kept verbatim. Repaired: the §Public modules heading and its two-count note were six behind the crate. Measured with the section's own commands — `grep -c '^pub mod ' crates/kasirmu-core/src/lib.rs` = **72** (was stated 66) and `grep -cE '^\| [^A-Z]' crates/kasirmu-core/README.md` = **74** rows (was 68). Seven modules existed with no row and were added: `attestation`, `build_fingerprint`, `desktop_link`, `kasirpkg`, `server_origin`, `stock_variance`, `workspace_type`; each row's description is taken from that module's own `//!` header. The row named `ozpkg` was corrected to `kasirpkg` — the module was renamed and the table had kept the retired spelling. The two-count explanation's own citations were also stale and are fixed (`sync_client.rs:41/43/46/48`, `lib.rs:254`); its reasoning — that the 2-row gap is the privately-declared-and-re-exported `sync_auth`/`sync_pull`, not cfg-gating — was re-verified and still holds. · Repaired against branch 0.0.41. -->
# kasirmu-core

<!-- Audit stamp: 2026-09-08 · DSH · status: ACCURATE after repair (12 findings) · SUPERSEDES the 2026-08-31 stamp, whose fix is carried forward: it added the missing promotion_engine row (PROMO-3 discount engine, compute_discount / compute_discount_unscoped). · RECONCILED the module table against src/*.rs: 67 rows, 0 dead, 2 modules deliberately unlisted (lib, features_proptests). Repaired: store_profile -> location_profile (the store→location rename, 10260a035 + c9d0ec95f on 2026-09-06), and 10 modules that exist and were absent from the crate's own README — availability, downgrade, entitlements, legal_entity, memo, payable, regional, service_health, sync_auth, sync_pull. Two of those absences matter more than a missing row: entitlements.rs is now the single read model where tier, quota, add-on grant and the dev Free→Premium upgrade resolve (the consolidation landed 2026-09-08 in 1b3e71798), and downgrade.rs holds the QuotaDimension enum that docs/guides/user/subscription-tiers.md documents enforcement for. A reader learning the crate from its README would not find either. -->

Domain models, SQLite persistence, and migrations for kasir.mu. Every other crate builds on types defined here.

## Public modules (57 — `grep -c '^pub mod ' crates/kasirmu-core/src/lib.rs`, measured 2027-01-01)

| Module | Key types |
|--------|-----------|
| `attestation` | Server-origin attestation (ADR #55) |
| `audit` | `AuditEntry` — structured audit log |
| `auth` | `StaffSession`, token generation |
| `availability` | Feature-availability verdicts — *why* a feature is unavailable, not just whether |
| `build_fingerprint` | Deployed-build fingerprint verdict (ADR #57 §2.1/§2.2) |
| `cache` | In-memory cache helpers |
| `cart` | `Cart`, `CartLine` — in-memory sale state machine |
| `cash_payout` | Cash payout types |
| `category` | `Category` — product categories |
| `config_validator` | Config validation helpers |
| `crypto` | Cryptographic helpers |
| `customer` | `Customer` — customer records |
| `db` | `Store` — all CRUD methods (products, sales, customers, staff, tax_rates, audit, features, currencies, exchange_rates, held_carts, barcode lookup) |
| `desktop_link` | Desktop device-link client (ADR #54 §2.5), re-exported from `kasirmu-license` |
| `downgrade` | Downgrade assessment — which existing resources exceed a lower tier’s quota |
| `entitlements` | Entitlements read model — the single place tier, quota, add-on grant and the dev Free→Premium upgrade resolve (see docs/guides/user/subscription-tiers.md) |
| `error` | `CoreError` — `thiserror`-based, `#[non_exhaustive]` |
| `events` | Domain event types |
| `export` | Export helpers |
| `features` | Feature flag types |
| `gift_card` | Gift card types |
| `inventory` | Stock adjustment types |
| `inventory_transaction` | Inventory transaction types |
| `kds` | Kitchen Display System types |
| `ledger` | General-ledger contracts — `Account`/`AccountType` (normal balances), `Journal`/`JournalLine` double-entry validation, balanced `reversal`, explicit tender-mapped `sale_journal`/`SaleJournalParams`/`SaleTender`, `sale_journal_with_adjustments`/`JournalCost`/`JournalTax`, `refund_journal`/`RefundJournalParams`, `refund_journal_with_cost`, `receivable_payment_journal`, `payable_payment_journal` and `payout_journal` |
| `ledger_mapping` | Persisted ledger account mappings — `LedgerMappingKey::{Revenue,Returns,Tender,PayoutExpense,PayoutCash,ReceivableAccount,PayableAccount,Cogs,Inventory,TaxPayable}`, `upsert_ledger_account_mapping` and its caller-transaction form `upsert_ledger_account_mapping_in_tx` (referenced account must be active, same tenant/currency; currency trimmed+uppercased, tender method trimmed+lowercased, tenant spelling exact), `resolve_ledger_account_mapping` (active mapping and active account; tenant trimmed then exact, currency trimmed+uppercased, tender method trimmed+lowercased), `list_ledger_account_mappings` (every mapping incl. inactive for one tenant/currency; tenant trimmed, currency trimmed+uppercased, blank scope refuses `EmptyField`, stable purpose/method/id order, corrupt purpose/method/active rows refuse as `Database`), `set_ledger_account_mapping_active` (same scope normalisation, tender method trimmed+lowercased, `false` when no such mapping exists, does not validate the referenced account — the resolver still requires an active mapping and account) |
| `ledger_journals` | Journal inspection and reversal — `journal_detail`/`JournalDetail`/`JournalLineDetail` (header plus account-resolved lines in posting order, resolved by journal id only, unknown id `Ok(None)`), `reverse_journal` (mirrored `reversal:{id}` journal, original immutable, reversal-of-reversal refused, exact retry `AlreadyPosted`, retry with a different reason `JournalPayloadMismatch`) |
| `ledger_history` | Posted account history — `account_ledger`, `account_statement`, `account_statement_with_opening_balance` (re-exported through `ledger_store`) |
| `ledger_reports` | Financial statements from posted journals — `trial_balance`, signed `account_balances`, `income_statement`, `balance_sheet`, `cash_flow` (re-exported through `ledger_store`) |
| `ledger_periods` | Accounting-period close/reopen — `close_period`/`reopen_period`/`list_periods`/`ensure_period_open`, migration `20261233_ledger_periods.sql`; posting dated inside a closed window refuses `PeriodClosed`, invalid/reversed ranges refuse `InvalidPeriodRange`, re-closing the same start updates the window, reopening returns `false` when already open/absent |
| `ledger_seed` | Standard chart-of-accounts seeding — `STANDARD_CHART` (16 accounts, 1000 Cash on Hand … 6100 Cash Payouts), `seed_chart_of_accounts` (tenant trimmed, currency trimmed+upper-cased, blank scope refused; idempotent and non-destructive — an existing code is left exactly as configured, repeat call creates 0; deterministic `coa:<tenant>:<currency>:<code>` ids; `seed_chart_of_accounts_in_tx` is the caller-transaction form provisioning step 5d runs, seeding the chart plus six active tender mappings (cash/card/qris/bank_transfer/credit/open_bill) on first provisioning only — no backfill for existing installs, and no other purpose is auto-mapped, so posting stays opt-in; a code already held in another currency refuses `ConflictingAccountCurrency` and the whole seed rolls back) |
| `ledger_store` | Atomic SQLite ledger persistence — `create_account`, `set_account_active`, `set_account_parent`, `post_journal` (immutable journal identity, idempotent source keys), `post_journal_in_tx` (caller-owned transaction), `post_sale_journal_in_tx`, `post_sale_journal_from_payments_in_tx`, `post_sale_journal_from_mappings_in_tx` (resolves revenue + each distinct persisted payment method from `ledger_mapping` inside the caller transaction; a missing/inactive mapping fails before any journal row), `post_refund_journal_in_tx`, `post_refund_journal_from_mappings_in_tx`, `load_journal`, `post_reversal`, `reverse_journal`, `journal_detail`, `list_accounts`/`list_journals`, `account_ledger`, `account_statement`, `account_statement_with_opening_balance`, `trial_balance`, signed `account_balances`, `income_statement`, `balance_sheet`, `cash_flow`, `post_sale_journal_if_configured_in_tx` (opt-in sale posting: no active revenue mapping or a non-positive total posts nothing and the sale completes as before; once a revenue mapping is active, a missing/inactive tender mapping fails closed and rolls the sale back), `post_payout_journal_if_configured_in_tx` (opt-in pair: both `expense` and `cash` mappings must resolve active or nothing posts and the payout completes; a posting failure rolls the payout back), `post_receivable_payment_journal_if_configured_in_tx`/`post_payable_payment_journal_if_configured_in_tx` (the `receivable`/`payable` control mapping is the enable switch; once active, a missing/inactive tender mapping fails closed and rolls the settlement back; raising or writing off a receivable/payable does not post) |
| `legal_entity` | Legal Entity domain type for the Organization/Tenant hierarchy |
| `license_verification` | License verification types |
| `location_resolver` | Location resolution |
| `loyalty` | Loyalty points types |
| `memo` | Memo domain model — schema-independent logic behind the Memo feature |
| `migrations` | `run(&mut Connection)` — applies pending SQL from `migrations/` (date-prefixed, consolidated from 131 sequential migrations 2026-08-14) |
| `money` | `Money(i64, Currency)`, `Currency` (ISO-4217 newtype) |
| `offline` | Offline queue types |
| `kasirpkg` | Encrypted kasir.mu data export/import format (`.kasirpkg`) |
| `payable` | Accounts Payable (Hutang / Beli Tempo) domain model |
| `payment` | Payment transaction types |
| `popularity` | Product popularity index |
| `product` | `Product`, `ProductDto` — SKU, price, barcode, stock, tax links |
| `product_bundle` | Product bundle types |
| `product_variant` | Product variant types |
| `promotion` | Promotion types |
| `promotion_engine` | PROMO-3 discount engine — `compute_discount`, `compute_discount_unscoped` |
| `purchase_order` | Purchase order types |
| `rate_limiter` | Rate limiter |
| `receivable` | `Receivable`, `ReceivablePayment`, `ReceivableStatus`, `ReceivableAgingReport` — the Piutang / Kasbon sell-now-pay-later domain, mirroring `payable` |
| `recipe` | Recipe types |
| `refund` | Refund types |
| `regional` | Regional configuration — the market facts a Location trades under |
| `sale` | `Sale`, `SaleLine`, `SaleStatus`, `SaleSummary` |
| `sale_deduction` | Sale deduction logic |
| `server_origin` | Server-origin resolution for the unified auth+sync deployment (ADR #55) |
| `service_health` | Service health contracts — what a status means and what differs from healthy |
| `session` | Session types |
| `settings` | Key-value settings accessors (receipt config, store info, currency) |
| `shift` | Staff shift types |
| `sku` | `Sku` newtype — validated stock-keeping unit |
| `stock_count` | Stock count types |
| `stock_transfer` | Stock transfer types |
| `stock_variance` | Read-only `stock_summary` vs `stock_movements` reconciliation report (C12) — `#[path]`-declared at `db/stock_variance.rs` |
| `location_profile` | Location-profile domain type (was `store_profile` before the store→location rename) |
| `subscription` | Subscription types |
| `supplier` | Supplier types |
| `sync` | Sync types |
| `sync_auth` | Cloud sync auth surface — token requests and tenant plan lookups |
| `sync_client` | Sync client types |
| `sync_pull` | Cloud sync pull — snapshot fetch and local upsert |
| `table` | Restaurant table types |
| `tax_rate` | `TaxRate` — name, rate in basis points, is_default |
| `terminal` | POS terminal registration types |
| `terminal_override` | Terminal feature override types |
| `terminal_profile` | Terminal profile types |
| `timezone` | Business-date resolution in a location's IANA timezone — `business_date_in_zone()`; unknown or empty zone falls back to UTC (ADR #48 Decision 3) |
| `topology` | Topology types |
| `user` | `User`, `Role` — staff identity and permissions |
| `user_preferences` | User preference types |
| `workspace_type` | Workspace type keys — the vertical a workspace instance is licensed for |

**Sale posting is wired into checkout, gated per mapping (seeded active at first-run provisioning; existing installs opt in by enabling mappings — see below); refund posting remains a library boundary — explicit accounts or persisted mappings — not wired into the refund UI.** `finalize_sale_with_ledger` posts persisted payments atomically with the pending-to-completed transition (a non-pending or missing sale is an `Ok` no-op posting nothing, so replay never duplicates); `create_refund_with_ledger` posts a caller-allocated tender reversal (debit returns, credit tenders; the allocation must sum to the refund total and partial refunds state their own) atomically with the refund. Ledger failures surface as `Validation` on `ledger` and roll the whole mutation back. Neither door has a production caller yet. `sale_journal` debits each tender to its mapped account and credits the revenue account once for the sale total, refusing empty/non-positive tenders, unmapped methods (blank mapping = unmapped; mapping keys must already be the trimmed lowercase method spelling), and tender sums differing from the sale total; `post_sale_journal_from_payments_in_tx` loads the sale and its payments in the caller's transaction and refuses a payment currency differing from the sale currency. A caller either supplies revenue/tender accounts to the explicit doors, or pre-configures persisted mappings (`ledger_mapping`, migrations `20261230_ledger_account_mappings.sql`, `20261231_ledger_payout_mappings.sql` and `20261231_ledger_settlement_mappings.sql` and `20261232_ledger_cogs_mappings.sql`: tenant+currency scoped, ten purposes (`revenue`, `returns`, `tender`, `expense`, `cash`, `receivable`, `payable`, `cogs`, `inventory`, `tax`), tender requires a non-blank method, every non-tender purpose requires `method=''`, unique per tenant/currency/purpose/method) and calls `finalize_sale_with_mapped_ledger`, which couples the pending-to-completed transition, mapped journal, and customer stats atomically — a missing mapping refuses as `Validation` on `ledger` with full rollback (sale stays pending, no journal), and a non-pending/missing sale is an `Ok` no-op. `create_refund_with_mapped_ledger` is the refund twin: the caller still allocates the tenders (refunds have no persisted payment-method row, and the allocation must sum to the refund total), and the `Returns` plus per-tender accounts resolve from persisted mappings inside the refund transaction — a missing/inactive mapping or account refuses as `Validation` on `ledger` and rolls back the refund, stock, outbox, and journal writes together. Neither mapped door has a production caller yet (`post_sale_journal_from_mappings_in_tx` is called only by the mapped finalize door). What does post automatically, each opt-in by mapping and in the caller's transaction: completed sales (`post_sale_journal_if_configured_in_tx`, active revenue mapping enables, tender fail-closed), cash payouts (both `expense` and `cash` mappings active, otherwise the payout proceeds unposted), and receivable/payable settlements (active control mapping enables, tender then fail-closed; origination and write-off do not post). Refunds and voids do not post automatically yet. On the mapped sale path, an active `tax` mapping splits recorded tax out of the revenue credit (revenue is credited total − tax, tax payable credited the tax; without it revenue is credited gross), and the `cogs`+`inventory` pair is opt-in together: both active with positive cost posts debit COGS / credit inventory (cost from line snapshots, falling back to product cost by SKU), neither posts no cost lines, and exactly one active refuses the whole sale journal — checked before cost is computed, so even a zero-cost sale refuses; an inactive optional mapping counts as unconfigured, so deactivating one side creates the refusing half-pair. The mapped refund door posts the returned-cost pair back (debit inventory, credit COGS) under the same half-pair refusal, but tax is not reversed on refund: returns is debited gross and the sale's tax-payable credit stays. `reverse_journal` posts a mirrored reversal under the `reversal:{id}` identity with the original untouched; reversing a reversal refuses, an unknown id is a database error (no not-found variant), an exact retry is `AlreadyPosted` while a retry with a different reason refuses `JournalPayloadMismatch`, and a fresh reversal requires every line account still active in the journal tenant/currency. `journal_detail` resolves by journal id only, with no tenant or currency scoping. **Ledger identity and refusal contract.** Account ids and journal ids are global identities, not per-tenant: reusing an account id refuses with `ConflictingAccountTenant`, and an account code already used in the tenant refuses with `ConflictingAccountCode`. `set_account_parent` reparents or clears (`None`) an account's parent within its tenant: an absent account returns `false`, a parent outside the account's tenant/currency refuses with `MissingAccount`, and a parent that is the account itself or one of its descendants (or reaches a pre-existing cycle) refuses with `AccountHierarchyCycle`; there is no depth limit and no account-class restriction, and parent links do not roll child balances into reports — each account reports only its own lines. A parent named at `create_account` must likewise exist in the same tenant/currency (`MissingAccount`), and self-parenting at creation refuses as `InvalidJournal(LedgerError::SelfParent)`. `post_journal` returns `AlreadyPosted` only for an exact retry (same tenant, source key, description, currency, and lines in order); reuse under another tenant or source, or with a changed payload, refuses with `ConflictingJournalTenant`/`ConflictingJournal`/`JournalPayloadMismatch`, while a different journal id under an existing tenant source key refuses with `ConflictingSource`. `load_journal` (and therefore `post_reversal`) re-validates persisted journals and refuses line accounts outside the journal tenant/currency (`JournalAccountMismatch`) or a header currency differing from the lines (`JournalCurrencyMismatch`). Report and activity reads do not refuse such persisted rows: `trial_balance` and `account_ledger`, like the other report queries, count only lines whose account, journal, and line currencies all match the requested tenant/currency, so a cross-currency account line is excluded rather than reported under the wrong currency. `account_balances` returns exactly one signed row per account in the tenant/currency, zero-activity and inactive accounts included. `account_statement` is half-open `[from, to)`, ordered by posting time, journal, and line, signs rows by the account's normal direction, and its running balance covers only the requested period (no opening balance); `account_statement_with_opening_balance` returns `AccountStatement { opening_balance_minor, rows }`, where the opening balance is the same normal-direction balance over all postings before `from` (0 when there are none) and each row's running balance includes it, over the same half-open period. An unknown account or tenant/currency mismatch returns an empty statement (opening balance 0 for the opening-balance form). Journal debit/credit totals refuse overflow as `LedgerError::AmountOverflow`; statement running balances refuse as `BalanceOverflow`, and per-account balances and totals in account balances, trial balance, income statement, balance sheet, and cash flow refuse as `ReportOverflow` naming the report and field (for example `account_balances`/`balance_minor` and `balance_sheet`/`account_balance_minor`) rather than saturating or wrapping. The opening-balance statement likewise refuses as `BalanceOverflow` when the pre-period balance, or a row balance including the opening amount, overflows. `list_accounts` reads the stored `active` flag exactly: a value other than 0 or 1 refuses as a database error naming `active` rather than reading as active.

**How to read the two counts (live, 2027-01-01).** The heading counts top-level `pub mod` declarations in `src/lib.rs`, which is what its command reproduces (**57**, including the inline `license_verification` module). The table above has **83** rows — `grep -cE '^\| [^A-Z]' crates/kasirmu-core/README.md` = 83 (data rows only; the `| Module | Key types |` header and the `|---|` rule do not match it). The 26-row gap is not cfg-gating: the file's single `#[cfg` (`lib.rs:459`) gates a `pub use`, not a module. Twenty-seven rows have no `pub mod` line: twenty-five are `pub use` re-exports from `foundation`/`kasirmu-license` (`attestation`, `audit`, `build_fingerprint`, `config_validator`, `desktop_link`, `downgrade`, `inventory_transaction`, `kds`, `ledger`, `memo`, `offline`, `payable`, `popularity`, `promotion`, `purchase_order`, `rate_limiter`, `receivable`, `server_origin`, `service_health`, `session`, `shift`, `stock_count`, `timezone`, `topology`, `workspace_type`), kept because the `kasirmu_core::<name>` paths are public, and two are privately declared in `sync_client.rs` and glob-re-exported (`sync_auth` at `sync_client.rs:47`, `sync_pull` at `:52`). Offsetting that, one `pub mod` has no row yet: `license_cache` (`lib.rs:169`); the `webp` re-export likewise has no row. 57 + 27 - 1 = 83.

The reverse gap was real and is fixed here: `timezone` was a `pub mod` that had **no** row until 2026-09-14 (it is now re-exported from `foundation` at `lib.rs:413`); its row is described from that module's own `//!` header. The retired heading value, 57, agreed with neither side — not with the crate as it stood then (66) and not with this page's own table (67 rows before the `timezone` row). The 2026-09-08 audit stamp above records "67 rows, 0 dead" and is left exactly as written: it is a point-in-time record, superseded by the live counts in these two paragraphs rather than rewritten by them.

## Money

```rust
use kasirmu_core::{Money, Currency};

let usd = Currency::from_str("USD").unwrap();
let price = Money::from_major(12, usd);
let total = price.checked_add(Money::from_major(5, usd)).unwrap();
assert_eq!(total.minor_units, 1700);
```

## Store (SQLite)

All DB access goes through `Store` methods under `src/db/` (one file per domain — there is no
single `db.rs`; `src/db/mod.rs` declares them and holds the first `impl Store` blocks). Every
write runs inside a `rusqlite` transaction.

Key methods: `create_product`, `list_products`, `update_product`, `delete_product`, `lookup_product_with_details_by_barcode`, `list_sales`, `get_sale`, `create_sale`, `complete_sale_deduction`, `complete_sale_with_resolved_shortfalls`, `hold_cart`, `list_held_carts`, `get_held_cart`, `delete_held_cart`, `export_daily_summary`, `export_sales_by_hour`, staff CRUD, customer CRUD, category CRUD, tax rate CRUD, feature flags, audit log. Currencies and exchange rates are **not** here — they live in `modules/currency` (`CurrencyRepository`), as the retirement note above records.

## Testing

- **Unit tests:** Sibling `*_tests.rs` wired into modules via `#[cfg(test)] mod tests;`. Run with `cargo test -p kasirmu-core --lib`.
- **Integration tests:** Consolidated in `tests/integration/main.rs` with 26 submodules (`tests/integration/*.rs`; re-derive: `grep -c '^mod ' crates/kasirmu-core/tests/integration/main.rs` → 26, one file per module plus `main.rs` itself; `ls tests/integration/*.rs | wc -l` → 27). The 26th is `query_plan_probe`, added by `f49038c50`: it asserts a query plan, so it fails when a large table is scanned rather than when a value is wrong. Run the full integration suite with `cargo test -p kasirmu-core --test integration`, or target a specific subsystem module with `cargo test -p kasirmu-core --test integration <module>::` (e.g. `cargo test -p kasirmu-core --test integration audit::`).

## Conventions

- Money is always `i64` minor units — never `f32`/`f64`.
- `#![deny(unsafe_code)]` in `lib.rs`; `missing_docs` is warned via
  `[lints] workspace = true`, inherited from the root `[workspace.lints]`.
- All public items have `///` docs.

> last audited 09-12-26 by docs-auditor
