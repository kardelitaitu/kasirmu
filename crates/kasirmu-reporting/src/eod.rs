//! End-of-day (EOD) report: the sheet types and their builder.
//!
//! Extracted from `kasirmu_bridge::history` (bridge ceiling bank slice B,
//! 2026-12-28): the aggregation is reporting logic over the store
//! connection, not IPC door wiring, so it lives with the other report
//! engines. The bridge keeps the scoped door, re-exports these types so
//! shell imports and wire shapes are unchanged, and maps [`EodError`]
//! back onto `BridgeError` variant-for-variant.

use serde::Serialize;

use kasirmu_core::CoreError;
use kasirmu_core::db::sales::EodReceivableCollectionRow;
use kasirmu_core::db::{SalesByHourRow, Store};

/// Errors that can originate while building an EOD report.
///
/// Deliberately exhaustive (no `#[non_exhaustive]`): the bridge maps each
/// variant onto exactly one `BridgeError` wire variant, and a new variant
/// here must fail that match until its wire mapping is decided.
#[derive(Debug, thiserror::Error)]
pub enum EodError {
    /// A store query failed; carried typed so the bridge keeps the
    /// `CoreErrorKind` discriminator on the wire.
    #[error(transparent)]
    Core(#[from] CoreError),

    /// A checked fold of per-method/per-currency sums overflowed `i64`;
    /// the sheet refuses rather than wrapping the day's takings.
    #[error("EOD report total overflow")]
    TotalOverflow,
}

#[derive(Debug, Serialize, specta::Type)]
/// Eodreport.
pub struct EodReport {
    /// Total Sales.
    pub total_sales: i64,
    /// Total Revenue.
    pub total_revenue: i64,
    /// ISO-4217 currency code.
    pub currency: String,
    /// Payment Breakdown.
    pub payment_breakdown: Vec<PaymentBreakdown>,
    /// Void Count — for [`Self::currency`] only (see `totals_by_currency`).
    pub void_count: i64,
    /// Void Total — for [`Self::currency`] only.
    pub void_total: i64,
    /// Discount Count.
    pub discount_count: i64,
    /// Discount Total.
    pub discount_total: i64,
    /// Hourly Breakdown.
    pub hourly_breakdown: Vec<SalesByHourRow>,
    /// Number of customer receivable collections (piutang payments) settled today.
    #[serde(default)]
    pub receivable_collections_count: i64,
    /// Sum of customer receivable collections (piutang payments) in minor units settled today.
    #[serde(default)]
    pub receivable_collections_total: i64,
    /// Breakdown of receivable collections by tender method (e.g. cash, bank_transfer).
    #[serde(default)]
    pub receivable_breakdown: Vec<PaymentBreakdown>,
    /// One slice per currency traded on the business day, largest
    /// amount first (by magnitude; a negative total carries money).
    ///
    /// `total_sales`, `total_revenue`, `payment_breakdown` and both discount
    /// figures describe [`Self::currency`] ONLY — the slice that carries the
    /// day's largest amount by magnitude. A store that traded in two currencies that day
    /// finds the other slices here; the figures are never added together,
    /// because a sum of different currencies is a number true in none of them
    /// (EOD-MIXED-CURRENCY-SUM-01). `void_count`/`void_total` stay store-wide:
    /// a void is a cancelled sale, not a currency's takings, and it is shown
    /// separately either way.
    #[serde(default)]
    pub totals_by_currency: Vec<EodCurrencyTotal>,
    /// True when the business day's money (completed sales, voids or
    /// receivable collections) spanned more than one currency, so a
    /// consumer can say so instead of presenting the headline slice as
    /// the whole day.
    #[serde(default)]
    pub mixed_currency: bool,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
/// One currency's slice of an end-of-day report.
pub struct EodCurrencyTotal {
    /// ISO-4217 currency code.
    pub currency: String,
    /// Completed sales in this currency.
    pub sale_count: i64,
    /// Their summed `total_minor`, in this currency's minor units.
    pub total_minor: i64,
    /// Completed sales in this currency that carried a discount.
    pub discount_count: i64,
    /// Discounted minor units in this currency, a slice of `total_minor`.
    pub discount_total_minor: i64,
    /// Voided sales in this currency (a void keeps its `total_minor`).
    #[serde(default)]
    pub void_count: i64,
    /// Their summed totals, in this currency's minor units.
    #[serde(default)]
    pub void_total_minor: i64,
}

#[derive(Debug, Serialize, specta::Type)]
/// Paymentbreakdown.
pub struct PaymentBreakdown {
    /// Method.
    pub method: String,
    /// Count.
    pub count: i64,
    /// Total amount in minor currency units.
    pub total: i64,
}

/// Shared business logic for building an EOD report from a connection.
///
/// `pub` since the 2026-12-23 shell-parity repair: the tablet's unscoped
/// `export_eod_report` used to carry its own copy of this builder, and the copy
/// drifted (it summed currencies until round 89). One builder, two shells.
/// Moved here from `kasirmu_bridge::history` (bridge ceiling bank slice B,
/// 2026-12-28); the bridge re-exports the types and delegates, mapping
/// [`EodError`] back onto its wire error variants unchanged.
pub fn build_eod_report(db: &rusqlite::Connection) -> Result<EodReport, EodError> {
    let store = Store::new(db);

    // C5: every money figure below comes from a `Store` query that shares ONE
    // day definition with `export_sales_by_hour` — the store-local business
    // date (REP-03), completed sales only. They used to be built here from bare
    // `date(created_at) = date('now')` clauses, which is the UTC day even for a
    // +07:00 store, so the header and the body of one sheet could describe two
    // different days.
    let mut hourly = store.export_sales_by_hour()?;
    let mut breakdown = store.export_eod_breakdown()?;
    let mut voids = store.export_eod_voids()?;
    let mut collections = store.export_eod_receivable_collections()?;

    // Currency identity is case/trim-insensitive everywhere else in the
    // system (`Currency::from_str` normalises to uppercase; sync compares
    // via trim + ASCII-uppercase), so a stored `usd` row is the same money
    // as a `USD` row. Normalise every row's code before any fold or filter
    // keys on it, or one currency spelled two ways reads as a
    // mixed-currency day: the headline keeps only the largest spelling
    // and void/collection lines in other spellings are filtered off the
    // sheet. The hourly body folds to one row per (hour, currency) for
    // the same reason, with checked sums like every other fold here.
    // Normalising is not validating: a blank or garbage stored code
    // (`""`, `US1`) would become its own slice — headlining the sheet
    // when largest, flipping `mixed_currency`, or filtering a
    // collection off the receivable block — money denominated in no
    // currency. Refuse it by field name, the menu-engineering/margin
    // stored-currency classification, on every money door (sales,
    // voids, collections, hourly) before any fold keys on it.
    let normalise = |code: &mut String| -> Result<(), EodError> {
        let trimmed = code.trim();
        trimmed.parse::<kasirmu_core::Currency>().map_err(|_| {
            EodError::Core(CoreError::Validation {
                field: "currency",
                message: format!("EOD report row carries invalid stored currency code {code:?}"),
            })
        })?;
        *code = trimmed.to_ascii_uppercase();
        Ok(())
    };
    for row in &mut breakdown {
        normalise(&mut row.currency)?;
    }
    for row in &mut voids {
        normalise(&mut row.currency)?;
    }
    for row in &mut collections {
        normalise(&mut row.currency)?;
    }
    let mut folded_hourly: Vec<SalesByHourRow> = Vec::new();
    for mut row in hourly {
        normalise(&mut row.currency)?;
        match folded_hourly
            .iter_mut()
            .find(|h| h.hour == row.hour && h.currency == row.currency)
        {
            Some(existing) => {
                existing.total_minor = existing
                    .total_minor
                    .checked_add(row.total_minor)
                    .ok_or(EodError::TotalOverflow)?;
                existing.sale_count = existing
                    .sale_count
                    .checked_add(row.sale_count)
                    .ok_or(EodError::TotalOverflow)?;
            }
            None => folded_hourly.push(row),
        }
    }
    folded_hourly.sort_by(|a, b| {
        a.hour
            .cmp(&b.hour)
            .then_with(|| a.currency.cmp(&b.currency))
    });
    hourly = folded_hourly;

    // EOD-MIXED-CURRENCY-SUM-01: the breakdown rows are one per (method,
    // currency), so the day's currencies are visible here. Fold them into one
    // slice per currency and let the largest slice be the headline; the
    // figures stay inside a single currency and the rest are reported beside
    // them, never summed with them.
    // MONEY-BOUNDS: checked folds throughout this builder — per-method
    // SQL sums can each fit i64 while the per-currency slice does not;
    // refuse rather than wrap the day's takings negative.
    let add = |acc: i64, v: i64| -> Result<i64, EodError> {
        acc.checked_add(v).ok_or(EodError::TotalOverflow)
    };
    let mut slices: Vec<EodCurrencyTotal> = Vec::new();
    for row in &breakdown {
        match slices.iter_mut().find(|s| s.currency == row.currency) {
            Some(slice) => {
                slice.sale_count = add(slice.sale_count, row.sale_count)?;
                slice.total_minor = add(slice.total_minor, row.total_minor)?;
                slice.discount_count = add(slice.discount_count, row.discount_count)?;
                slice.discount_total_minor =
                    add(slice.discount_total_minor, row.discount_total_minor)?;
            }
            None => slices.push(EodCurrencyTotal {
                currency: row.currency.clone(),
                sale_count: row.sale_count,
                total_minor: row.total_minor,
                discount_count: row.discount_count,
                discount_total_minor: row.discount_total_minor,
                void_count: 0,
                void_total_minor: 0,
            }),
        }
    }
    // Voids belong to a currency too: a voided USD sale and a voided IDR sale
    // cannot be added, so each slice carries its own void line. A currency that
    // was only ever voided still gets a slice, so the money stays on the sheet.
    for v in &voids {
        match slices.iter_mut().find(|s| s.currency == v.currency) {
            Some(slice) => {
                slice.void_count = add(slice.void_count, v.void_count)?;
                slice.void_total_minor = add(slice.void_total_minor, v.void_total_minor)?;
            }
            None => slices.push(EodCurrencyTotal {
                currency: v.currency.clone(),
                sale_count: 0,
                total_minor: 0,
                discount_count: 0,
                discount_total_minor: 0,
                void_count: v.void_count,
                void_total_minor: v.void_total_minor,
            }),
        }
    }
    // Largest amount first, by magnitude: a negative total carries
    // money too, so ranking by signed total would headline a +100
    // slice over a -1_000_000 one (and -100 over -1_000_000 on an
    // all-negative day), denominating the sheet in the currency
    // with the least money moving and filtering the payment and
    // receivable blocks to it. `unsigned_abs` keeps `i64::MIN`
    // rankable. The code breaks ties so two runs on the same day
    // always pick the same headline.
    slices.sort_by(|a, b| {
        b.total_minor
            .unsigned_abs()
            .cmp(&a.total_minor.unsigned_abs())
            .then_with(|| a.currency.cmp(&b.currency))
    });
    // A day can settle piutang without ringing a single sale. The headline is
    // the currency carrying the day's money, and on a sales-free day that is
    // the collections' currency — otherwise the fallback would pick
    // the store default and then filter the very collections the sheet exists to show. A void-only
    // slice does not carry the day's money either: it headlines only when
    // there are no collections, or when it shares their currency, so a
    // voided USD sale cannot filter an IDR collection off the sheet.
    // Collections arrive one row per (method, currency), so the
    // currency carrying the day's collection money is the largest
    // per-currency TOTAL, folded like the sales slices above — the
    // largest single row would headline a 60 000 USD collection over
    // 80 000 IDR split across two methods and filter the larger
    // total off the receivable block. The code breaks ties, the
    // same rule the slices use.
    let mut collection_totals: Vec<(String, i64)> = Vec::new();
    for c in &collections {
        match collection_totals
            .iter_mut()
            .find(|(currency, _)| currency == &c.currency)
        {
            Some((_, total)) => *total = add(*total, c.total_minor)?,
            None => collection_totals.push((c.currency.clone(), c.total_minor)),
        }
    }
    let collection_currency = collection_totals
        .into_iter()
        .reduce(|best, next| {
            if next.1 > best.1 || (next.1 == best.1 && next.0 < best.0) {
                next
            } else {
                best
            }
        })
        .map(|(currency, _)| currency);
    // A zero-total sale slice (fully discounted / free items) carries
    // no money either, so it does not headline over collections; a
    // negative total does carry money and keeps the headline.
    let headline = slices
        .iter()
        .find(|s| s.sale_count > 0 && s.total_minor != 0)
        .cloned()
        .or_else(|| match &collection_currency {
            Some(currency) => slices.iter().find(|s| &s.currency == currency).cloned(),
            None => slices.first().cloned(),
        });
    let currency = match &headline {
        Some(slice) => slice.currency.clone(),
        None => match collection_currency.clone() {
            Some(currency) => currency,
            // Nothing traded, voided or collected: the sheet still
            // names a currency and consumers format the zero figures
            // (and pick the minor-unit exponent) from it, so it must
            // be the store's own default, not a hardcoded USD that
            // labels an IDR store's empty sheet in a currency it does
            // not trade in.
            None => store_default_currency(db)?,
        },
    };
    // The sheet is mixed when the day's money — takings, voids or
    // collections — spans more than one currency, so a consumer never
    // presents the headline slice as the whole day.
    let mixed_currency = {
        let mut currencies: Vec<&str> = slices.iter().map(|s| s.currency.as_str()).collect();
        currencies.extend(collections.iter().map(|c| c.currency.as_str()));
        currencies.sort_unstable();
        currencies.dedup();
        currencies.len() > 1
    };

    // Payment breakdown — the same rows the totals are summed from, narrowed
    // to the headline currency so a two-currency day cannot print two `cash`
    // rows that look like one method in one currency.
    let payment_rows: Vec<PaymentBreakdown> = fold_method_rows(
        breakdown
            .iter()
            .filter(|r| r.currency == currency)
            .map(|r| PaymentBreakdown {
                method: r.payment_method.clone(),
                count: r.sale_count,
                total: r.total_minor,
            })
            .collect(),
        "other",
    )?;

    let total_sales = headline.as_ref().map_or(0, |s| s.sale_count);
    let total_revenue = headline.as_ref().map_or(0, |s| s.total_minor);
    let discount_count = headline.as_ref().map_or(0, |s| s.discount_count);
    let discount_total = headline.as_ref().map_or(0, |s| s.discount_total_minor);

    // The same rule as the sales figures above, for the same reason: the
    // receivable block is denominated in `currency`, so a collection in another
    // currency must not be added to it (measured: an IDR 60 000 collection plus
    // a USD 999 collection used to report 60 999 "IDR"). `receivable_payments`
    // is grouped by `(method, currency)`, so the filter is exact.
    let receivable_rows: Vec<&EodReceivableCollectionRow> = collections
        .iter()
        .filter(|r| r.currency == currency)
        .collect();
    let receivable_breakdown: Vec<PaymentBreakdown> = fold_method_rows(
        receivable_rows
            .iter()
            .map(|r| PaymentBreakdown {
                method: r.method.clone(),
                count: r.collection_count,
                total: r.total_minor,
            })
            .collect(),
        "cash",
    )?;

    let receivable_collections_count: i64 = receivable_rows
        .iter()
        .try_fold(0_i64, |acc, c| add(acc, c.collection_count))?;
    let receivable_collections_total: i64 = receivable_rows
        .iter()
        .try_fold(0_i64, |acc, c| add(acc, c.total_minor))?;

    Ok(EodReport {
        total_sales,
        total_revenue,
        currency,
        payment_breakdown: payment_rows,
        // Voids are reported for the headline currency only, the same rule the
        // sales totals follow; every currency's own void line is in
        // `totals_by_currency`.
        void_count: headline.as_ref().map_or(0, |s| s.void_count),
        void_total: headline.as_ref().map_or(0, |s| s.void_total_minor),
        discount_count,
        discount_total,
        hourly_breakdown: hourly,
        receivable_collections_count,
        receivable_collections_total,
        receivable_breakdown,
        totals_by_currency: slices,
        mixed_currency,
    })
}

/// The currency an empty day's sheet is denominated in: the store's
/// configured default (`currency.default`), canonicalised, with the
/// historical USD when the setting is unset or unparseable — the
/// same resolution customer creation uses
/// (CLI-CUSTOMER-CURRENCY-DEFAULT-01), so a garbage stored default
/// denominates the sheet in a real currency instead of none, and an
/// empty day is not refused over a label.
fn store_default_currency(db: &rusqlite::Connection) -> Result<String, EodError> {
    Ok(match kasirmu_core::Settings::get_default_currency(db)? {
        Some(code) => code
            .trim()
            .parse::<kasirmu_core::Currency>()
            .map(|parsed| parsed.to_string())
            .unwrap_or_else(|_| "USD".to_owned()),
        None => "USD".to_owned(),
    })
}

/// Fold duplicate method rows to one row per tender.
///
/// The core breakdown queries COALESCE a NULL method for display
/// (`other` for sales, `cash` for collections) but GROUP BY the raw
/// column, so a NULL-method row and a literal `other`/`cash` row would
/// reach the sheet as two rows with the same method; blank and
/// case/trim variants split further. Normalize by trimming and ASCII-lowercasing,
/// file blank under `blank`, and sum with checked arithmetic so an
/// overflow refuses as [`EodError::TotalOverflow`] rather than wrapping.
/// Largest total first, method name breaks ties, so the sheet order is
/// deterministic.
fn fold_method_rows(
    rows: Vec<PaymentBreakdown>,
    blank: &str,
) -> Result<Vec<PaymentBreakdown>, EodError> {
    let mut map = std::collections::BTreeMap::new();
    for r in rows {
        let m = r.method.trim().to_ascii_lowercase();
        let e = map
            .entry(if m.is_empty() { blank.into() } else { m })
            .or_insert((0_i64, 0_i64));
        e.0 = e.0.checked_add(r.count).ok_or(EodError::TotalOverflow)?;
        e.1 = e.1.checked_add(r.total).ok_or(EodError::TotalOverflow)?;
    }
    let mut out: Vec<_> = map
        .into_iter()
        .map(|(method, (count, total))| PaymentBreakdown {
            method,
            count,
            total,
        })
        .collect();
    out.sort_by(|a, b| b.total.cmp(&a.total).then_with(|| a.method.cmp(&b.method)));
    Ok(out)
}

#[cfg(test)]
#[path = "eod_tests.rs"]
mod tests;
