# kasirmu-export

Analytics export cluster: the `AnalyticsBundle` types and report row
shapes, the CSV bundle writer, SMTP configuration with keep-on-blank
merge and at-rest sealing, the report email builder, cadence/timezone
scheduling with the per-recipient delivery ledger, and the BigQuery /
Snowflake cloud warehouse destinations.

- **Package:** `kasirmu-export` · **Tier:** `crates/` · **Source of truth:** `src/lib.rs` module doc
- **Depends on:** `foundation` (money formatting) and `kasirmu-crypto`
  (at-rest sealing) — both leaves; `kasirmu-core` re-exports this crate
  as `kasirmu_core::export` so call sites are unchanged.

## Purpose

Extracted from `kasirmu-core` on 2026-12-25 under core-ceiling policy E
(the export cluster was a named non-db extraction, following the licence
cluster). Pure + HTTP + SMTP code lives here; the SQLite-bound halves
stay in core: bundle assembly from the report queries, the
custom-report SQL builder, and the `Store` inherent methods.

## Public surface

| Item | What it does |
|---|---|
| `AnalyticsBundle` / `ExportConfig` / `ReportScheduleConfig` | Bundle and configuration types; row shapes in `rows`. |
| `write_analytics_bundle_csv` | One CSV per report type plus `metadata.json`. |
| `email_report` | `SmtpConfig`, keep-on-blank merge, `ReportEmailBuilder` (HTML + text; renders every non-empty schedule-filtered bundle section — daily, weekly, and monthly revenue, top products, category breakdown, low-stock alerts, active stock alerts, hourly activity — with the `low_stock_alerts` report type governing both alert sections, so a section the schedule filter kept never silently vanishes from the email; category popularity/forecast are CSV/cloud-only and are not emailed). The emailed peak hour sums sale counts across currency rows within each (day, hour) cell — a multi-currency cell is one cell, not its largest row — with ties resolving to the earliest day, then hour; HTML and text bodies name the same peak. Delivery-ledger recipient identity is case-insensitive, including rows recorded before canonicalisation, so a case-variant re-poll never re-sends a delivered period. |
| `email_sender` | Cadence/timezone scheduling, delivery ledger, SMTP transport, send pipeline. |
| `cloud_destination` | BigQuery / Snowflake exporters; credential sealing pair. |
| `SettingsStore` / `AnalyticsBundleSource` / `OffsetResolver` | The seams core implements: settings persistence, bundle assembly, timezone table. |
| `ExportError` | `#[non_exhaustive]`; Display wire-identical to the former `CoreError` variants. |

## Invariants

- Report-email HTML escapes every user-controlled cell, including the
  currency label inside amount cells: currency columns are unconstrained
  TEXT that import/sync can fill with an unparseable value, so a hostile
  label must render as text in the HTML body, never as live markup. The
  plain-text twin carries the label verbatim — it is not HTML.

- `write_analytics_bundle_csv` stages the complete bundle in a temporary
  sibling directory and swaps it into place by rename, `metadata.json` last
  as the completeness marker: a failed write leaves the previous bundle
  untouched, a re-export removes stale CSVs for now-empty sections,
  unrelated files in the destination survive, and a destination that is a
  file — holds a directory on a bundle file name, or holds a case
  variant of one (`Metadata.json`, including trailing-dot/space
  spellings Windows conflates and the Unicode case-fold variants
  `metadata.jſon` (U+017F) and `low_stocK_alerts.csv` (U+212A) —
  the only non-ASCII characters that fold onto bundle-name letters;
  other lookalikes, e.g. U+0131, are unrelated files and survive) — is refused before anything is
  touched, on every filesystem, so a bundle directory stays safe to
  copy onto a case-insensitive one; a destination that cannot be
  listed refuses too. Pinned by
  `bundle_csv_refuses_case_variant_of_bundle_file_name`,
  `bundle_csv_symlinked_destination_refuses_case_variant`,
  `bundle_csv_refuses_unicode_case_fold_variant_of_bundle_file_name`,
  `bundle_csv_symlinked_destination_refuses_unicode_case_fold_variant`,
  and `bundle_csv_preserves_non_colliding_unicode_lookalike`. The destination is judged again immediately before installing, not only before staging: one that became a file, gained a squatting section directory or a case variant, or (on the swap path) turned into a symlink while the bundle staged refuses the same way, staging cleaned up and the previous bundle — marker included — left intact. Pinned by `swap_refuses_destination_that_became_a_file_after_preflight`, `swap_refuses_section_directory_that_appeared_after_preflight`, `in_place_install_refuses_case_variant_that_appeared_after_preflight`, and `in_place_install_refuses_section_directory_and_keeps_old_marker`. A symlinked or `.` destination (or a writable
  destination under an unwritable parent) installs file by file instead,
  marker last. Staged files (each CSV and `metadata.json`) are created exclusively (`create_new`, `write_bundle_into`, `src/lib.rs:730`): staging is a fresh empty directory, so a bundle name already present there — a planted symlink above all — refuses as `Internal` naming the file instead of being truncated or followed, and the export never writes through a link to a target outside staging. Pinned by `bundle_staging_write_refuses_planted_symlink_instead_of_clobbering_target`. A blank or whitespace-only destination refuses `Validation` on `dir` before anything is touched — blank never means the working directory; an explicit `.` still installs in place, and a padded real path is not trimmed. No fsync is performed.

- Custom-report money columns are denominated: sales `total_minor`,
  inventory `price_minor`, and customers `total_spent_minor` each carry an
  adjacent selectable `currency` column, since rows are per-currency and
  the minor amount alone mixes denominations.
- Custom-report date ranges refuse inverted bounds: on the date-filtered datasets (`sales`, `customers`, `shifts`), when both bounds are present and individually valid, `start_date` after `end_date` refuses `Validation` on `start_date` before any query runs, instead of returning an empty report that reads as "no rows in range". Equal bounds are a single-day report and a one-sided bound is open-ended; `inventory`, `staff`, and `tax_rates` have no date filter, so any supplied `start_date`/`end_date` on them refuses `Validation` naming that bound (`start_date` when both are supplied) before any query runs, instead of returning the whole table under a date-scoped request. An empty column selection still returns an empty report without reaching either date check.
- Bundle CSV sections carry every money field their rows hold, appended
  after the established columns: revenue sections include COGS, gross
  profit/margin, refunds and net revenue (so a refund-heavy period does
  not export as gross takings only), top products include product id and
  COGS/gross/margin, low-stock alerts include currency/price/cost, and
  category breakdown / stock alerts include their ids and acknowledgement
  fields.
- SMTP and cloud-export secrets are sealed at rest via `kasirmu-crypto`;
  a supplied secret is never stored in the clear and an encrypt failure
  fails closed (F-029).
- `SmtpConfig::validate` refuses, naming the field, what could never
  send: a host (judged trimmed, so padding is fine) containing interior
  whitespace, control characters, `@`, or `/` (`smtp_host`); control
  characters in the from-address (`smtp_from` — display-name spaces stay
  allowed); and both credential halves supplied over plaintext
  (`smtp_credentials`, COR-34: set `use_tls=true` or use the implicit-TLS
  port 465). A half credential pair deliberately passes `validate` — it
  also runs on the pre-merge save blob where a masked password is
  legitimately absent (keep-on-blank) — and `build_smtp_transport`, the
  shared choke point every sender reaches, refuses it on the merged
  config.
- `build_smtp_transport` picks the TLS mode from port + `use_tls`: port 465
  is implicit TLS whatever `use_tls` says, `use_tls` on any other port is
  required STARTTLS (the 587 submission shape), and neither is the plaintext
  local relay — credentialed plaintext refuses (COR-34, above).
- Warehouse identifiers are allow-listed before interpolation; values
  travel as bind variables / JSON, never SQL text (COR-35).
- Every warehouse HTTP client is timeout-bounded, proxy-refusing, and redirect-refusing through the one
  `http_client()` constructor (COR-31).
- `sync-http` feature mirrors core's: the cloud destinations need
  reqwest.
- Cloud export honours the report selection before any warehouse
  login, for both destinations: `include_all_reports` sends every
  report and `report_types` is then inert; otherwise `report_types`
  must name at least one of the ten report types (`daily_revenue`,
  `weekly_revenue`, `monthly_revenue`, `top_products`,
  `hourly_heatmap`, `category_breakdown`, `low_stock_alerts`,
  `active_stock_alerts`, `category_popularity`, `category_forecast`,
  exact case-sensitive names) and only those sections are sent, in
  bundle order, duplicates collapsed. An empty selection or any
  unknown name refuses the whole export as a `report_types`
  validation error; a selection whose reports are all empty is a
  successful no-op that never contacts the warehouse.
- The email schedule filter clears every bundle section it does not
  select — all ten, including `category_popularity`/`category_forecast`,
  which have no email checkbox and are not rendered: a filtered bundle
  never carries unselected data into a future renderer or another
  consumer. Naming either section in `report_types` keeps it in the
  bundle (cloud-selection vocabulary) but does not email it.
- Snowflake INSERT batches are bounded by both 50 rows and an estimated 9,000,000 statement-body bytes (JSON-escaped bind values plus 64 bytes per binding, `report_data` re-escaping charged), mirroring the BigQuery bound; a single row over the byte budget travels alone.
- Snowflake completion is HTTP 200 only: a 202 (statement still
  executing), any other non-200, or a post-dispatch transport error
  stops at the first non-completing batch and returns a failed result
  whose `rows_exported` is the confirmed prefix from earlier batches
  (never 0-discarded, never counted as exported). The outcome of the
  stopped batch is unknown — check the warehouse/statement before
  retrying, or the retry duplicates the confirmed prefix. Auth-step
  transport errors remain errors, since nothing was inserted.
- BigQuery sends selected rows in sequential `insertAll` chunks of at most 500 rows and an estimated 9,000,000 payload bytes each (Google rejects insertAll payloads over 10 MB; the estimate charges each row its serialized size plus 128 bytes for its `insertId` and envelope), stopping at the first chunk that does not fully land — a non-2xx, a partial `insertErrors` chunk, or a post-dispatch transport error, whose outcome is unknown for that chunk's rows. Later chunks are never sent past an outcome the operator has not seen. A stopped export returns a failed result whose `rows_exported` is the confirmed prefix (earlier chunks plus any rows the failed chunk itself confirmed), with the message naming how many rows earlier batches already exported, never a bare error or a zero an operator reads as "nothing was exported" and retries into duplicates; check the warehouse before retrying. A single row over the byte budget still travels alone — BigQuery classifies it — rather than being dropped or blocking every later row, and an empty selection succeeds with zero rows and sends no request. Every row carries a deterministic `insertId` (hash of the row's canonical JSON plus its global position in the bundle, kept global across chunks so identical rows in different chunks stay distinct), so retrying the same bundle deduplicates instead of landing rows twice; a regenerated bundle is a new snapshot with new ids. Auth-step transport errors remain errors, since nothing was inserted.

## How to test

```bash
cargo test -p kasirmu-export --all-features
```

## Related

- `crates/kasirmu-core/src/export.rs` — the core shim (SQLite halves +
  `CoreError`-surface wrappers).
- ADR-67 (core-size ratchet).
