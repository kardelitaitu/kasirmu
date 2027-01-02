<!-- Audit stamp: 2026-12-09 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major) · The crate does not export CSV; the subtitle said it did. See the dated section at the end. -->
<!-- NOTE 2026-09-30 (Budak-Korporat): the module list inside the stamp above is HISTORICAL. `daily_summary.rs` and `metrics.rs` were retired on 2026-09-30 under checklist C29 — `metrics` was gated on a feature no dependent enabled (so it compiled in no production build), and `daily_summary` had zero external callers while duplicating the live `kasirmu_core::db::reports`. The Status list below is current. -->

# kasirmu-reporting

Report engines for kasir.mu — menu engineering, margin and the end-of-day sheet. It does **not** write CSV; see
*Where the CSV export lives* below.

## Status

Implemented — three report engines live in `src/`:

- `menu_engineering.rs` — menu engineering analysis; refund-day netting can make a row negative, and only an all-zero (volume/revenue/margin) row is dropped, so negative rows still feed the medians; a reversed date range (`start_date` after `end_date`) refuses `Validation` on `end_date` instead of reporting zero medians over days that traded; a real calendar day whose store-local edge has no representable UTC instant in the stored `YYYY-MM-DDTHH:MM:SS.sssZ` shape (the half-open end of `9999-12-31` in a UTC store, the start of `0000-01-01` in a +07:00 store) likewise refuses `Validation` naming that bound, instead of surfacing a database error or silently widening the window; currency identity is trim/case-insensitive over the ASCII whitespace set — sale and refund aggregates group on `UPPER(TRIM(currency, char(9, 10, 11, 12, 13, 32)))`, so `usd`/` USD `/tab-or-newline-padded sales merge into one `USD` row and a refund in another spelling nets against it; a blank/garbage stored currency code — on a sale row or a refund row (which would otherwise silently never net) — refuses the report `Validation` on `currency` rather than denominating money in no currency. a legacy sale line with no product snapshot resolves its SKU to the sale tenant's own product first (then any tenant's, deterministically), and the refund aggregate resolves via the refund tenant the same way, so a shared SKU never books another tenant's cost or identity and refunds net against the row the sale resolved. SKU identity is trimmed equality on both aggregates over the ASCII whitespace set (tab, LF, VT, FF, CR, space — `TRIM(sku, char(9, 10, 11, 12, 13, 32))`), so a refund stored under a space/tab/newline-padded SKU spelling still nets against the sale row instead of leaving the unit counted as sold at full revenue and margin. Pinned by `menu_engineering_nets_refund_whose_sku_spelling_is_padded` and `menu_engineering_nets_refund_whose_sku_is_tab_newline_padded`; the product side trims too (exact spelling first within each tenant scope), so a legacy line whose product row carries the padded stored SKU resolves that product in both aggregates and its refund nets, instead of booking cost 0 under the bare SKU identity. Pinned by `menu_engineering_resolves_product_with_padded_stored_sku_and_nets_refund`. Pinned by `menu_engineering_legacy_line_and_refund_prefer_their_own_tenant_product` and `menu_engineering_refuses_stored_garbage_line_currency` and `menu_engineering_refuses_stored_garbage_refund_currency`; a per-unit or total margin that leaves `i64` refuses `Validation` naming `margin_per_unit` or `total_margin_minor` (checked subtraction in Rust, not SQL, where SQLite would turn the overflow into a REAL and surface a database error). Pinned by `menu_engineering_refuses_unit_and_total_margin_overflow_by_field`
- `margin.rs` — margin computation; `margin_percent` reports `0.0` for a non-positive line total (fully discounted or negative stored total), so a loss line can never sign-flip into a positive percent; each margin row carries its line's normalised ISO-4217 `currency` denominating every minor-unit figure on the row, a blank/garbage stored line currency refuses the whole query `Validation` on `currency` instead of projecting unlabelled money, and a lowercase/padded legacy spelling canonicalises. A stored negative cost basis — snapshot `sale_lines.cost_minor` or the legacy product fallback — refuses the whole margin query `Validation` on `cost_minor` naming the sale line instead of reporting a margin above the line total; cost 0 (unset HPP) stays legitimate. Pinned by `margin_query_refuses_stored_negative_cost_the_write_doors_refuse`. A legacy line with no product snapshot resolves its SKU under trimmed SKU identity (ASCII whitespace — tab, LF, VT, FF, CR, space) to the sale tenant's own product first (then any tenant's, deterministically) for its fallback name and cost, so a padded stored spelling still resolves instead of booking cost 0; pinned by `margin_query_legacy_line_resolves_product_under_padded_sku`; the product side trims too (exact spelling first within each tenant scope, tenant scope outranking exactness), so a legacy line whose product row carries the padded stored SKU resolves its cost and name instead of booking cost 0, pinned by `margin_query_legacy_line_resolves_product_with_padded_stored_sku`, so a shared SKU never books another tenant's cost. Pinned by `margin_query_legacy_line_prefers_the_sales_own_tenant_product`, `margin_query_carries_normalised_line_currency` and `margin_query_refuses_stored_garbage_line_currency`
- `eod.rs` — end-of-day sheet types and builder (moved from the bridge
  history module 2026-12-28; the bridge re-exports and delegates); the
  slices rank by total magnitude (`unsigned_abs`, so a −1,000,000 slice outranks +100 and `i64::MIN` stays rankable; currency code breaks ties) and the headline is the first such slice that rang sales with a non-zero total (pinned by `eod_headline_ranks_negative_totals_by_magnitude`) — a zero-total
  sale slice (fully discounted/free) does not headline over receivable
  collections in another currency, a negative-total slice does, and only
  when no slice qualifies does the largest collection currency (or, with
  no collections, the largest slice) headline; stored currency codes are trimmed and uppercased before headline selection, per-currency totals, and void/collection filtering, and the hourly body folds to one row per (hour, currency) with checked sums — spelling variants of one currency never read as a mixed-currency day; a blank/garbage stored currency code on any money door — sales, voids, collections, or the hourly body — refuses the whole report `Validation` on `currency` (`EOD report row carries invalid stored currency code …`) before any fold keys on it, rather than denominating money in no currency, headlining the sheet, flipping `mixed_currency`, or filtering a collection off the receivable block. Pinned by `eod_refuses_stored_garbage_sale_currency`, `eod_refuses_stored_garbage_void_currency`, and `eod_refuses_stored_garbage_collection_currency`; a wholly empty day (nothing traded, voided, or collected) headlines in the store's configured default currency (`currency.default`, canonicalised), falling back to USD only when that setting is unset or unparseable — never a hardcoded USD labelling an IDR store's empty sheet, and never a refusal over the label. Pinned by `eod_empty_day_headlines_the_store_default_currency`
- `history.rs` — sales-history list/detail DTOs and sale mapping (same move); history DTO money canonicalises parseable currency spellings (`idr` → `IDR`, fixing the minor exponent) on totals and line amounts, amounts untouched, while garbage codes pass through verbatim and refuse at serialization

`ReportingError` is defined in `error.rs`.

**Retired 2026-09-30 (checklist C29):** `daily_summary.rs` (zero external Rust callers; it duplicated
`kasirmu_core::db::reports`, which is the live aggregate surface) and `metrics.rs` (gated on a `metrics`
feature that no dependent enabled, so it compiled in no production build — `platform/startup` retired an
identical feature-gated module on 2026-09-12 for the same reason, and that is the precedent followed here).

## Re-verified 2026-12-09

**Repaired (1 major).** The subtitle read "Analytics and CSV export engine for kasir.mu", and no
CSV code exists in this crate: `csv` appears in exactly three places, all of them prose —
`crates/kasirmu-reporting/src/lib.rs:13` and `:16` (the `Analytics` module doc, which repeats the claim), and
`crates/kasirmu-reporting/src/error.rs:23` (a doc comment on the `Io` variant, wrapping `std::io::Error`, saying "A CSV export
could not be written to disk"). Nothing in `src/` opens a file, and the `Io` variant is constructed
only by tests (`ReportingError::Io` at `crates/kasirmu-reporting/src/error_tests.rs:24`, `:99`, and
`crates/kasirmu-reporting/src/lib_tests.rs:19`, all constructing `ReportingError::Io`). A reader who came here for the export engine
found two analysis engines and no export path.

**Where the CSV export lives.** `write_analytics_bundle_csv` at
`crates/kasirmu-export/src/lib.rs:326`, and the report screens' own writer in
`ui/src/features/reports/csv.ts` (`buildCsv` / `downloadCsv`, called from
`ui/src/features/reports/CustomReportScreen.tsx:265`). The crate that owns the analysis is not the
crate that owns the file.

**Also settled: the two engines are live, and this page could not say so before.** The 2026-10-11
stamp recorded "NOT re-measured: … whether any consumer reads the margin report today". They are
both consumed by both shells: `get_menu_engineering_scoped` at
`apps/desktop-tauri/src/commands/reports.rs:45` returns
`kasirmu_reporting::menu_engineering::MenuEngineeringResult`, and `get_sale_line_margins_scoped`
at `apps/desktop-tauri/src/commands/reports.rs:68` returns
`kasirmu_reporting::margin::SaleLineMargin`. Both are registered in the desktop handler list
(`get_menu_engineering_scoped` at `apps/desktop-tauri/src/app_builder.rs:378` and
`get_sale_line_margins_scoped` at `apps/desktop-tauri/src/app_builder.rs:379`), and mirrored in the
tablet shell (`get_menu_engineering_scoped` at `apps/mobile-tauri/src/app_builder.rs:292` and
`get_sale_line_margins_scoped` at `apps/mobile-tauri/src/app_builder.rs:293`).

**Re-verified, unchanged:** `src/` holds `error.rs`, `lib.rs`, `margin.rs`, `menu_engineering.rs`
plus their `*_tests.rs` siblings and `lib_tests.rs`; `lib.rs` declares exactly three `pub mod`s at
`crates/kasirmu-reporting/src/lib.rs:46`, `:47`, `:48`; `ReportingError` is still defined in
`crates/kasirmu-reporting/src/error.rs`. The two retirements the Status section records are still
real in both directions — `daily_summary.rs` and `metrics.rs` are absent from the tree and no
`pub mod` line declares them.

**FLAGGED, not patched (code):** the `Analytics` module doc at `crates/kasirmu-reporting/src/lib.rs:13` and
`:16` repeats the `Analytics` CSV claim, and `crates/kasirmu-reporting/src/error.rs:23` documents the `Io` (`std::io::Error`)
variant as a CSV-export failure. Either the doc comments are wrong or an export path is missing;
that is a code question, not a documentation one.

### Superseded stamps (evidence, not current)

```
Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE — 0 findings · Re-audit; the 2026-08-29 body and the 2026-09-30 NOTE below it are merged as original evidence. RE-DERIVED at HEAD: src/ holds exactly `error.rs`, `lib.rs`, `margin.rs`, `menu_engineering.rs` (plus their `*_tests.rs` siblings), so the two surviving engines the Status section names are the two that exist; `daily_summary.rs` and `metrics.rs` are CONFIRMED GONE in both directions — the files are absent from the tree and no `pub mod` line declares them — so the 2026-09-30 retirement record is accurate rather than aspirational; the crate declares three `pub mod`s (error, margin, menu_engineering, lib.rs:46-48) and `ReportingError` is still defined in error.rs. NOT re-measured: the output of either engine against real data, and whether any consumer reads the margin report today. · Superseded bodies follow as plain quoted text:

Audit stamp: 2026-08-29 · docs-auditor · status: ACCURATE (stale description repaired) · F1: "Scaffold only" -> IMPLEMENTED: src/ contains daily_summary.rs, menu_engineering.rs, metrics.rs, margin.rs (real report engines) plus error.rs/lib.rs; ReportingError still present · verified: error.rs + ReportingError exist, lib.rs declares pub mod daily_summary/margin/menu_engineering/metrics/error
```
> last audited 09-12-26 by docs-auditor

Line margin is computed in Rust with a wider (`i128`) intermediate, not in SQL (SQLite turns an overflowing integer product into a REAL): every margin representable in `i64` is exact past SQL integer overflow, and only a margin that itself leaves `i64` refuses `Validation` on `margin_minor`, naming the sale line. Pinned by `margin_query_computes_exact_margin_past_sql_integer_overflow`.
