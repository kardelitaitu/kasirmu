<!-- Audit stamp: 2026-12-09 · docs-auditor · status: ACCURATE (re-verified, no repair) · Re-derived every load-bearing claim against HEAD; see the dated section at the end. -->
<!-- Audit stamp: 2026-10-11 · docs-auditor · status: ACCURATE AFTER REPAIR (1 major, 2 minor) · Full re-audit; the 2026-10-08 and 2026-08-31 stamps are merged at the bottom as original evidence. · MAJOR: the §Deprecated kasirmu-core Wrappers section claimed the 15 delegating Store methods were still present and marked #[deprecated]. They were DELETED on 2026-09-28 (ADR-61 / C26): crates/kasirmu-core/src/db/settings.rs carries no exchange-rate methods at all (its own header records "the fifteen deprecated currency shims counted here are deleted, and kasirmu-core no longer depends on modules-currency"). The section now says retired and names CurrencyRepository as the public API the notes pointed at. · MINOR 1: the §Error Handling Rust block attributed the taxonomy to this crate; CurrencyError moved to platform-core on the same date and is re-exported here (modules/currency/src/error.rs is a one-line pub use). The block was also missing the Platform variant's actual declaration and cited a From<CurrencyError> for CoreError that reads platform_core::CurrencyError (crates/kasirmu-core/src/error.rs:194), so both were corrected in place. · MINOR 2: the Exchange-Rate Methods list omitted list_exchange_rates_bounded(limit), which list_exchange_rates() delegates to (bounded 500 default, clamped 1–1000, O-M62); added. · VERIFIED UNCHANGED: modules/currency/manifest.json (id/name/version/dependencies/permissions/capabilities), the three lifecycle-stub descriptions against modules/currency/src/lib.rs log strings, CurrencyRepository's struct shape and all 17 listed methods, the settings delegation to platform_core::settings::Settings, and the registration snippet. · Repaired against branch 0.0.41 at ea89612c3. -->
<!-- STAMP MERGED INTO THIS ONE (2026-10-11) — superseded bodies kept verbatim as original evidence:
Audit stamp: 2026-10-08 · docs-auditor · status: ACCURATE AFTER REPAIR (1 finding) · Supersedes the 2026-07-22 marker below, kept verbatim. Repaired: the §Lifecycle section described the three hooks as performing work ("Validates configuration", "Prepares for currency operations", "Cleans up resources"). Verified against modules/currency/src/lib.rs: each hook is a STUB — it logs a message and returns Ok(()) — with "In future phases, this will:" comments naming what is planned. The section now says so, matching the correction modules/sales/README.md already carries. The 2026-07-22 stamp's other claims (manifest, permissions, owned paths) were re-verified and still hold. · Repaired against branch 0.0.41.
Audit stamp: 2026-08-31 · docs-auditor · status: ACCURATE (1 finding repaired) · F1: added CUR-11 exchange-rate methods to the repository list — list_latest_exchange_rates() (bounded latest-per-pair, repository.rs:84) and list_exchange_rates_for_pair() (repository.rs:121) · carried from 2026-07-25: CurrencyModule implements foundation::contracts::Module; CurrencyRepository migrated from kasirmu-core (R2 Phase 1-6); Platform error variant for settings delegation
-->

# Currency/Exchange Module

**Status:** Production (R2 Complete)

## Overview

The Currency/Exchange module manages currencies and exchange rates. It provides the ISO-4217 currency table, default currency configuration, exchange rate CRUD, and currency-format settings (symbol position, decimal/thousands separators) for multi-currency transactions.

## Module Info

| Field        | Value                        |
|--------------|------------------------------|
| ID           | `currency`                   |
| Version      | `1.0.0`                      |
| Dependencies | `[]`                         |
| Permissions  | `currency:view`, `currency:edit` |

## Lifecycle

The module implements `foundation::contracts::Module`. **Its lifecycle hooks are currently stubs** — each logs a message and returns `Ok(())`; none touches the database, cache or event bus yet (`modules/currency/src/lib.rs`):

1. **`on_load`** — logs "validating configuration" (a future phase will validate exchange-rate configuration)
2. **`on_start`** — logs "ready for currency operations" (a future phase will initialize the exchange-rate cache)
3. **`on_stop`** — logs "cleaning up" (a future phase will flush the exchange-rate cache)

## Registration

Registered with the kernel during application setup:

```rust
use modules_currency::CurrencyModule;
use platform_kernel::Kernel;

let mut kernel = Kernel::new();
kernel.register(Box::new(CurrencyModule::new()))?;
kernel.load_all()?;
kernel.start_all()?;
```

## Repository

`CurrencyRepository` provides typed database access for all currency operations:

```rust
pub struct CurrencyRepository<'a> {
    conn: &'a Connection,
}
```

### Exchange-Rate Methods
- `list_exchange_rates()` — Returns all usable exchange rates (see below) (bounded by `DEFAULT_MAX_EXCHANGE_RATES` = 500, O-M62)
- `list_exchange_rates_bounded(limit)` — Same, with an explicit upper bound (clamped 1–1000)
- `list_latest_exchange_rates()` — Latest rate per currency pair (CUR-11 bounded latest-per-pair API)
- `list_exchange_rates_for_pair(from, to)` — Rate rows for a single currency pair
- `get_latest_exchange_rate(from, to, as_of_date)` — Latest rate effective on/before the date (forward fallback)
- `create_exchange_rate()` — Insert a new rate
- `upsert_exchange_rate()` — Insert or update by currency pair
- `delete_exchange_rate()` — Remove by ID

Codes are canonicalized (trimmed, ASCII-uppercased) on write and on pair lookup, so any accepted spelling reads its own row back. Canonicalisation is ASCII-only: a Unicode-expansion spelling such as `"ßp"` or `"ﬀa"` never becomes `SSP`/`FFA` — create/upsert refuse it `Validation` on the currency field, and pair lookups by that spelling match nothing rather than aliasing the real pair. `create_exchange_rate`/`upsert_exchange_rate` refuse a pair that is the same currency after normalization (`Validation` on `to_currency`: "from_currency and to_currency must differ") — the repository is the backstop behind the bridge's verbatim compare — store `source` trimmed, and store `effective_date` in canonical zero-padded `YYYY-MM-DD` form: a non-padded spelling (`2026-8-1`) is accepted and stored padded so lexicographic ordering stays chronological and the `(pair, effective_date)` uniqueness rule cannot be evaded by its twin; an impossible date (`2026-02-30`) is refused `Validation` on `effective_date` at create, upsert, and latest-rate lookup alike. A second `create_exchange_rate` for the same `(from, to, effective_date)` — including a non-padded spelling of the same date — refuses `Validation` on `effective_date` naming the pair and date, leaving the original rate untouched; `upsert_exchange_rate` is the deliberate replace path, and non-unique storage failures stay `Db`. Stored unusable rates read as absent on every read path: writes refuse a non-positive rate, a same-currency pair, and a non-canonical effective date, but the schema carries no CHECK on any of them (the rate column defaults to 0), so a legacy/foreign row can hold one. List (before the bound, so bad rows consume no cap), latest-per-pair, pair, and as-of/forward-fallback reads all skip a row whose `rate_millionths <= 0` or `>= 10,000,000,000,000,000` (garbage magnitude: a real rate at or above 1e10, the rate-sync bound; writes refuse it `Validation` on `rate_millionths` at create and upsert, just below the ceiling stays valid; pinned by `garbage_magnitude_rates_are_refused_and_never_returned_as_usable`), whose stored `from_currency` equals its `to_currency` (a case-variant pair such as `usd`→`USD` is filtered locally too, like the Postgres twin), or whose `effective_date` is not zero-padded `YYYY-MM-DD` with month `01`–`12` and day `01`–`31` (a non-padded, slash-separated, garbage, month-13, or day-99 date would otherwise sort after the real current rate and shadow it as latest), falling back to the newest usable rate; a pair with only unusable rows has no usable rate, and a same-currency pair's identity rate is the caller's, never a stored row. A padded impossible day (`2026-02-30`) still passes the shape check. The latest-per-pair selection matches the winning row by row identity, not by `id`, so in a table rebuilt without the primary key, rows sharing the winner's id — an older usable rate or a corrupt negative twin — never leak beside the current rate: exactly one row per pair. Pinned by `list_latest_exchange_rates_duplicate_id_twins_do_not_leak`. The row is not repaired or deleted by reading. Type-corrupt and non-canonical rows read as absent too: a stored code that is not already canonical uppercase-unpadded (a `usd`→`USD` doubling row or space-padded code no pair lookup can match), a `rate_millionths` not stored as INTEGER, or an `id`/`source`/`created_at`/currency/`effective_date` column not stored as TEXT is skipped — SQLite type ordering let a REAL/TEXT/BLOB rate pass `> 0` and then fail projection as a Db error on every read path instead of falling back. Pinned by `legacy_type_corrupt_and_noncanonical_code_rates_are_never_returned_as_usable`. The codes must also be codes at all — exactly three uppercase ASCII letters, the shape `usable_stored_currency` requires — so a legacy `ZZ`→`EUR`, `USDD`→`EUR`, or empty-code row likewise reads as absent on every read path instead of being offered as a current conversion in a currency that does not exist. Pinned by `legacy_malformed_code_stored_rates_are_never_returned_as_usable`. The denominating currencies must also exist and be usable themselves: a stored rate into (or out of) a currency row `list_currencies` hides, or into no currency row at all, likewise reads as absent on every rate read path — the reads never offer what the write doors refuse to create. Pinned by `legacy_rates_denominated_in_unusable_or_absent_currencies_are_never_returned`. Create/upsert also refuse a rate denominated in a stored currency row `list_currencies` deems unusable (non-canonical code, non-TEXT name/symbol, `minor_exponent` not stored as the INTEGER exponent canonical for its code (0 for IDR/JPY/KRW/VND/CLP/ISK/HUF, 3 for KWD/OMR/BHD/JOD/TND, 2 otherwise)): presence in the table is not enough, so a rate is never persisted for a currency the picker cannot offer. Pinned by `rate_write_doors_refuse_a_currency_list_currencies_deems_unusable` and `legacy_wrong_exponent_currency_rows_are_never_usable`.

Exchange-rate read doors break `(effective_date, created_at)` ties by `rowid DESC` (last writer wins) — possible only in a table rebuilt without the uniqueness rule — so the latest-rate, pair-list, bounded-list, and latest-per-pair doors always name the same winner. Pinned by `exchange_rate_doors_agree_on_tied_latest_row`.

### Currency-List Methods
- `list_currencies()` — Returns all usable ISO-4217 currencies (`Vec<CurrencyDto>`), ordered by code. A stored row that cannot be a real currency reads as absent rather than failing or mis-scaling the list: a code that is not exactly three uppercase ASCII letters stored as TEXT, a `name`/`symbol` not stored as TEXT, or a `minor_exponent` not stored as the INTEGER exponent canonical for its code (0 for IDR/JPY/KRW/VND/CLP/ISK/HUF, 3 for KWD/OMR/BHD/JOD/TND, 2 otherwise — the exponent every converter derives from the code) is skipped, and the valid currencies beside it still list. Pinned by `legacy_corrupt_currency_rows_are_never_listed_as_usable`.

### Currency-Format Settings Methods
- `get_default_currency()` / `set_default_currency(code)` — the code is canonicalised (trimmed, ASCII-uppercased) on write and on read, so a legacy `" idr "` row reads back `IDR`, while a stored Unicode-expansion spelling (e.g. `"ßp"`) is malformed and returns verbatim instead of reading as the invented `SSP`; `set` refuses a value that is not three ASCII letters with `Validation` on `code`, leaving the previous default untouched, and on an autocommit connection the canonical write and legacy-key removal are one transaction — a legacy-cleanup failure errors and rolls the new key back (inside a caller transaction it joins that transaction, so the caller owns rollback), while `get` returns a malformed stored value verbatim rather than substituting a fallback. Shape-only: any three ASCII letters pass, unknown codes included.
- `get_currency_format()` / `set_currency_format(fmt)` — `"symbol"` or `"code"`
- `get_currency_symbol_position()` / `set_currency_symbol_position(pos)` — `"prefix"` or `"suffix"`
- `get_currency_decimal_separator()` / `set_currency_decimal_separator(sep)` — `"dot"` or `"comma"`
- `get_currency_thousands_separator()` / `set_currency_thousands_separator(sep)` — `"comma"`, `"dot"`, `"space"`, or `"none"`

`customer_currency_code(id, raw)` — the kasirpkg import doors' shared customer-currency gate: blank reads `Ok(None)` (the door resolves the store default), a carried code reads back canonical `Some(code)`, and a non-blank invalid code is the door-ready refusal naming the customer; nothing is imported.

Settings methods delegate to `platform_core::settings::Settings` (default-currency get/set and the four format setters canonicalise and validate in this repository first) and convert errors via the `Platform` variant on `CurrencyError`. The format setters refuse a value outside their per-setting vocabulary above with `Validation` naming the field (`currency_format`/`currency_symbol_position`/`currency_decimal_separator`/`currency_thousands_separator`), leaving the previous value untouched — the vocabularies are not shared (`none` is a thousands-separator value only) — while a padded or upper-case spelling of a real value canonicalises (trimmed, ASCII-lowercased) to the form exact-match readers expect. Pinned by `currency_format_setters_refuse_out_of_vocabulary_values_and_keep_previous`. The four format **getters** delegate to the platform-core typed getters, which now refuse a malformed stored value (`Validation` naming the key, exact-match) instead of returning it verbatim — so a legacy padded/upper-case stored spelling errors at read until re-saved through a setter, rather than canonicalising here. The platform decimal-separator vocabulary also admits `none`, which this module's setter refuses; which door owns that value is an open ruling. Pinned by `currency_format_getters_refuse_legacy_noncanonical_stored_values` (raw legacy rows refuse naming the key; re-saving through a setter repairs them). The former canonicalise-on-read helper was removed as unreachable once the platform getters took over refusal.

### Error Handling

The taxonomy lives in `platform-core` (ADR-61 / C26, 2026-09-28) so that `kasirmu-core` can name it without depending on this module; this crate re-exports it, so `modules_currency::CurrencyError` still resolves (`modules/currency/src/error.rs`):

```rust
pub enum CurrencyError {
    Db(#[from] rusqlite::Error),
    Platform(#[from] platform_core::PlatformError),
    Validation { field: &'static str, message: String },
    NotFound { entity: &'static str, id: String },
}
```

Conversion to `CoreError` is provided via `From<platform_core::CurrencyError> for CoreError` (`crates/kasirmu-core/src/error.rs:194`).

### Deprecated kasirmu-core Wrappers

**Retired 2026-09-28 (ADR-61 / C26).** The original delegating `Store` methods in `kasirmu-core` have been deleted — `crates/kasirmu-core/src/db/settings.rs` no longer carries exchange-rate methods, and `kasirmu-core` no longer depends on `modules-currency`. `CurrencyRepository` is the public API those deprecation notes pointed callers at.

## Manifest

```json
{
  "id": "currency",
  "name": "Currency/Exchange",
  "version": "1.0.0",
  "dependencies": [],
  "permissions": ["currency:view", "currency:edit"]
}
```

## Re-verified 2026-12-09

**Re-anchored 2027-01-02:** later read-door guards shifted the anchors below — `DEFAULT_MAX_EXCHANGE_RATES` is now at `modules/currency/src/repository.rs:279`, `list_exchange_rates` at `modules/currency/src/repository.rs:288`, and `list_exchange_rates_bounded` at `modules/currency/src/repository.rs:300`. The dated findings stand as written, with their then-current line numbers shortened to `:NN` form.

Nothing on this page had drifted; every method it lists still exists where it says.

- The bound is real: `DEFAULT_MAX_EXCHANGE_RATES` at
  `:47` is 500, `list_exchange_rates` at
  `:56` delegates to it, and
  `list_exchange_rates_bounded` at `:64` clamps its argument
  to 1–1000 before the `LIMIT`.
- The rest of the method list is present at the same crate: `list_latest_exchange_rates`,
  `list_exchange_rates_for_pair`, `create_exchange_rate`, `upsert_exchange_rate`,
  `delete_exchange_rate`, `list_currencies`, `get_default_currency`.
- The error taxonomy really did move: it is defined in
  `platform/core/src/error.rs:51` and re-exported here, so `modules_currency::CurrencyError`
  still resolves; `From<platform_core::CurrencyError> for CoreError` is at
  `crates/kasirmu-core/src/error.rs:194`.
- The retired wrappers are still retired: `crates/kasirmu-core/src/db/settings.rs` carries no
  exchange-rate methods.

Superseding the earlier observation on this page: the repository format setters now validate the vocabulary themselves (above); only the platform typed setter beneath them (`platform/core/src/settings/typed.rs:888`) still stores verbatim, so a direct platform-layer caller bypasses the gate.

> last audited 09-12-26 by docs-auditor
