//! Sales-history command bodies (list, get and export summaries).
//!
//! Wave F: extracted byte-for-byte from
//! `apps/desktop-tauri/src/commands/history.rs`. The only rewrites are the
//! mechanical `state.*` → `ctx.*` receiver swaps and `AppError::` →
//! `BridgeError::`; SQL, gate kind and order, lock order and count and all
//! error strings are unchanged.

use serde::Serialize;

use kasirmu_core::Money;
use kasirmu_core::db::faktur_pajak::FakturPajakInfo;
use kasirmu_core::db::sales::EodReceivableCollectionRow;
use kasirmu_core::db::{DailySummaryRow, SalesByHourRow, Store};
use kasirmu_core::permissions;
use kasirmu_core::subscription::TenantSubscription;

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

// ── Sale list / detail ───────────────────────────────────────────────

#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
/// Salelistitem.
pub struct SaleListItem {
    /// Unique identifier.
    pub id: String,
    /// Total amount in minor currency units.
    pub total: Money,
    /// Line Count.
    pub line_count: i64,
    /// Current status.
    pub status: String,
    /// Payment Method.
    pub payment_method: Option<String>,
    /// ID of the associated user.
    pub user_id: Option<String>,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
    /// Frozen 22-char receipt hierarchy code (`location-terminal-YYMMDD-staff-seq`),
    /// or `None` for sales predating the code / sales with no known terminal.
    /// Surfaced read-only; the code is immutable once issued (plan §4.5).
    #[serde(default)]
    pub display_code: Option<String>,
    /// Phase 6: 17-digit DJP Faktur Pajak string (`{kode_transaksi}{status}{nsfp}`)
    /// when the sale has been approved and stamped with an NSFP, or `None`.
    #[serde(default)]
    pub faktur_pajak: Option<String>,
}

/// Response for the sale-list commands (C1.2).
#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
/// The sales plus whether the tier's history window was applied.
pub struct SaleListResponse {
    /// The sales — already capped to the tier's history window.
    pub sales: Vec<SaleListItem>,
    /// C1.2: true when the tier's history window (Free = 3 months, Plus = 1
    /// year, Pro = 5 years) was applied, so the UI can show the upgrade teaser.
    pub sales_history_capped: bool,
}

/// List all sales for the store resolved from a session token.
///
/// ADR #7: Scoped variant of `list_sales`. The backend resolves the
/// opaque `session_token` to a `SessionContext`, opens the store-scoped
/// database, and returns only that store's completed sales.
pub async fn list_sales_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<SaleListResponse, BridgeError> {
    list_sales_scoped_bounded(ctx, session_token, None, None).await
}

/// List sales for the store resolved from a session token, bounded by optional
/// `limit` and `offset` pushed down to the SQLite query (Phase 3 unbounded query protection).
pub async fn list_sales_scoped_bounded(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    limit: Option<u64>,
    offset: Option<u64>,
) -> Result<SaleListResponse, BridgeError> {
    // F-017: enforce per-domain permission on this scoped command.
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::SALES_VIEW)
        .await?;
    // C1.2: the tier's history window lives on the tenant subscription in the
    // global identity DB; the sales themselves come from the store DB.
    let days = {
        let db = ctx.lock_global().await;
        let sub = TenantSubscription::load(&db, "default")?
            .ok_or_else(|| BridgeError::Internal("default tenant subscription not found".into()))?;
        sub.verify_signature()?;
        // MSL-36: ledger-aware. The history window is a capability, and this
        // path has no clock-rollback guard — the wall-clock reader would grant
        // the paid window to a lapsed subscription after a clock rollback.
        sub.effective_tier_for_connection(&db).sales_history_days()
    };
    let conn = ctx.resolve_store(session_token)?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    let (sales, capped) = store.list_sales_with_history_cap_bounded(days, limit, offset)?;
    // Phase 4: attach the frozen receipt hierarchy code to each list row in a
    // single batch read (no per-row N+1). The list is capped to the tier's
    // history window, so the IN-set is small.
    let ids: Vec<String> = sales.iter().map(|s| s.id.clone()).collect();
    let code_map: std::collections::HashMap<String, Option<String>> =
        store.sale_display_codes(&ids)?.into_iter().collect();
    // Phase 6: batch read of 17-digit DJP e-Faktur string for approved sales.
    let fp_map = store.get_faktur_pajak_map(&ids)?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    Ok(SaleListResponse {
        sales: sales
            .into_iter()
            .map(|s| {
                let code = code_map.get(&s.id).cloned().flatten();
                let fp = fp_map.get(&s.id).map(|f| f.formatted.clone());
                map_sale_to_item(s, code, fp)
            })
            .collect(),
        sales_history_capped: capped,
    })
}

/// Shared mapping from `kasirmu_core::Sale` to `SaleListItem`.
fn map_sale_to_item(
    s: kasirmu_core::Sale,
    display_code: Option<String>,
    faktur_pajak: Option<String>,
) -> SaleListItem {
    SaleListItem {
        id: s.id,
        total: s.total,
        line_count: s.line_count,
        status: format!("{:?}", s.status),
        payment_method: s.payment_method,
        user_id: s.user_id,
        created_at: s.created_at,
        display_code,
        faktur_pajak,
    }
}

#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
/// Saledetail.
pub struct SaleDetail {
    /// Unique identifier.
    pub id: String,
    /// Total amount in minor currency units.
    pub total: Money,
    /// Subtotal.
    pub subtotal: Money,
    /// Tax Total.
    pub tax_total: Money,
    /// Line Count.
    pub line_count: i64,
    /// Current status.
    pub status: String,
    /// Payment Method.
    pub payment_method: Option<String>,
    /// Tendered Minor.
    pub tendered_minor: Option<i64>,
    /// ID of the associated user.
    pub user_id: Option<String>,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
    /// Lines.
    pub lines: Vec<kasirmu_core::SaleLine>,
    /// Frozen 22-char receipt hierarchy code (`location-terminal-YYMMDD-staff-seq`),
    /// or `None` for sales predating the code / sales with no known terminal.
    /// Surfaced read-only; the code is immutable once issued (plan §4.5).
    #[serde(default)]
    pub display_code: Option<String>,
    /// F2-7: the core-authored tax-estimate stamp (F2-5) when the checkout
    /// claimed an estimate; `None` = unstamped (absence is never a claim).
    /// Wire-verified: the struct-wide `rename_all` above IS the drift fix —
    /// ui + dev-mock both read camelCase; the backend was the wrong side.
    pub tax_estimate_note: Option<String>,
    /// Phase 6: e-Faktur Pajak compliance metadata (DJP Coretax PER-11/PJ/2025).
    #[serde(default)]
    pub faktur_pajak: Option<FakturPajakInfo>,
    /// Statutory document number (e.g. formal Tax Invoice or Receipt sequence number).
    #[serde(default)]
    pub statutory_number: Option<String>,
    /// Discount percentage applied (0-100). 0 means no discount.
    #[serde(default)]
    pub discount_percent: i64,
    /// Human-readable discount label (e.g. "Senior 10%").
    #[serde(default)]
    pub discount_label: Option<String>,
    /// Tip amount in minor units collected at checkout (default 0).
    #[serde(default)]
    pub tip_minor: i64,
    /// Service-charge amount in minor units collected at checkout (default 0).
    #[serde(default)]
    pub service_charge_minor: i64,
    /// Units already refunded, keyed by sale-line id.
    ///
    /// REFUND-MODAL-NO-CUMULATIVE-CAP-01: the refund dialog derived its ceiling
    /// from the sold quantity alone, so a partly refunded line looked fully
    /// refundable and the operator met the real limit only as a server refusal.
    #[serde(default)]
    pub refunded_qty_by_line: std::collections::BTreeMap<String, i64>,
}

/// Fetch a single sale by ID from the store resolved from a session token.
///
/// ADR #7: Scoped variant of `get_sale`. The backend resolves the
/// session token to open the store-scoped database and looks up the
/// sale within that store only.
pub async fn get_sale_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    id: &str,
) -> Result<Option<SaleDetail>, BridgeError> {
    // F-017: enforce per-domain permission on this scoped command.
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::SALES_VIEW)
        .await?;
    let conn = ctx.resolve_store(session_token)?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    let sale = store.get_sale(id)?;
    // F2-7: the note is a single-row getter on the detail door only — the
    // list deliberately stays unpopulated (no per-row N+1).
    let tax_estimate_note = match &sale {
        Some(s) => store.sale_tax_estimate_note(&s.id)?,
        None => None,
    };
    // Phase 4: the frozen receipt hierarchy code rides the detail door (one
    // extra row read, same as the tax-estimate note).
    let display_code = match &sale {
        Some(s) => store.sale_display_code(&s.id)?,
        None => None,
    };
    // Phase 6: e-Faktur compliance metadata (NSFP, kode transaksi, status).
    let faktur_pajak = match &sale {
        Some(s) => store.get_faktur_pajak(&s.id)?,
        None => None,
    };
    let statutory_number = match &sale {
        Some(s) => store.sale_statutory_number(&s.id)?,
        None => None,
    };
    let refunded_qty_by_line = match &sale {
        Some(s) => store.refunded_qty_by_sale_line(&s.id)?,
        None => std::collections::BTreeMap::new(),
    };
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    Ok(sale.map(|s| {
        map_sale_to_detail(
            s,
            tax_estimate_note,
            display_code,
            faktur_pajak,
            statutory_number,
            refunded_qty_by_line,
        )
    }))
}

/// Shared mapping from `kasirmu_core::Sale` to `SaleDetail`.
fn map_sale_to_detail(
    s: kasirmu_core::Sale,
    tax_estimate_note: Option<String>,
    display_code: Option<String>,
    faktur_pajak: Option<FakturPajakInfo>,
    statutory_number: Option<String>,
    refunded_qty_by_line: std::collections::BTreeMap<String, i64>,
) -> SaleDetail {
    SaleDetail {
        id: s.id,
        total: s.total,
        subtotal: s.subtotal,
        tax_total: s.tax_total,
        line_count: s.line_count,
        status: format!("{:?}", s.status),
        payment_method: s.payment_method,
        tendered_minor: s.tendered_minor,
        user_id: s.user_id,
        created_at: s.created_at,
        lines: s.lines,
        tax_estimate_note,
        display_code,
        faktur_pajak,
        statutory_number,
        discount_percent: s.discount_percent,
        discount_label: s.discount_label,
        tip_minor: s.tip_minor,
        service_charge_minor: s.service_charge_minor,
        refunded_qty_by_line,
    }
}

// ── e-Faktur Compliance (DJP Coretax / PER-11/PJ/2025) ────────────────

/// Arguments for stamping an approved DJP e-Faktur NSFP onto a completed sale.
#[derive(Debug, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct StampFakturPajakArgs {
    /// ID of the sale to stamp.
    pub sale_id: String,
    /// 13-digit NSFP issued by DJP (e.g. `"2600000000123"`).
    pub nsfp: String,
    /// 2-digit transaction code (`"01"`..`"10"`, default `"01"`).
    pub kode_transaksi: Option<String>,
}

/// Stamp a DJP-approved NSFP onto a completed sale.
pub async fn stamp_faktur_pajak_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: StampFakturPajakArgs,
) -> Result<FakturPajakInfo, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::SALES_PROCESS)
        .await?;
    let conn = ctx.resolve_store(session_token)?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    let info =
        store.stamp_faktur_pajak(&args.sale_id, &args.nsfp, args.kode_transaksi.as_deref())?;
    Ok(info)
}

/// Create a Faktur Pengganti for an existing e-Faktur on a completed sale.
pub async fn create_faktur_pengganti_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    sale_id: &str,
) -> Result<FakturPajakInfo, BridgeError> {
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::SALES_PROCESS)
        .await?;
    let conn = ctx.resolve_store(session_token)?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    let info = store.create_faktur_pengganti(sale_id)?;
    Ok(info)
}

// ── Dashboard / Export ───────────────────────────────────────────────

/// Fetch the daily sales summary for the store resolved from a session token.
///
/// ADR #7: Scoped variant of `export_daily_summary`.
pub async fn export_daily_summary_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Vec<DailySummaryRow>, BridgeError> {
    // F-017: enforce per-domain permission on this scoped command.
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::REPORTS_EXPORT)
        .await?;
    let conn = ctx.resolve_store(session_token)?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    let rows = store.export_daily_summary()?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    Ok(rows)
}

/// Fetch sales-by-hour breakdown for the store resolved from a session token.
///
/// ADR #7: Scoped variant of `export_sales_by_hour`.
pub async fn export_sales_by_hour_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Vec<SalesByHourRow>, BridgeError> {
    // F-017: enforce per-domain permission on this scoped command.
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::REPORTS_EXPORT)
        .await?;
    let conn = ctx.resolve_store(session_token)?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    let rows = store.export_sales_by_hour()?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    Ok(rows)
}

// ── EOD (End-of-Day) Report ──────────────────────────────────────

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
    /// One slice per currency traded on the business day, largest first.
    ///
    /// `total_sales`, `total_revenue`, `payment_breakdown` and both discount
    /// figures describe [`Self::currency`] ONLY — the slice that carries the
    /// day's largest amount. A store that traded in two currencies that day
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

/// Fetch the full EOD report for the store resolved from a session token.
///
/// ADR #7: Scoped variant of `export_eod_report`. Opens the store-scoped
/// database and builds the report from that store's data only.
pub async fn export_eod_report_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<EodReport, BridgeError> {
    // F-017: enforce per-domain permission on this scoped command.
    let session = ctx.resolve_session(session_token)?;
    ctx.require_session_permission(&session, permissions::REPORTS_EXPORT)
        .await?;
    let conn = ctx.resolve_store(session_token)?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    build_eod_report(&db)
}

/// Shared business logic for building an EOD report from a connection.
///
/// `pub` since the 2026-12-23 shell-parity repair: the tablet's unscoped
/// `export_eod_report` used to carry its own copy of this builder, and the copy
/// drifted (it summed currencies until round 89). One builder, two shells.
pub fn build_eod_report(db: &rusqlite::Connection) -> Result<EodReport, BridgeError> {
    let store = Store::new(db);

    // C5: every money figure below comes from a `Store` query that shares ONE
    // day definition with `export_sales_by_hour` — the store-local business
    // date (REP-03), completed sales only. They used to be built here from bare
    // `date(created_at) = date('now')` clauses, which is the UTC day even for a
    // +07:00 store, so the header and the body of one sheet could describe two
    // different days.
    let hourly = store.export_sales_by_hour()?;
    let breakdown = store.export_eod_breakdown()?;
    let voids = store.export_eod_voids()?;
    let collections = store.export_eod_receivable_collections()?;

    // EOD-MIXED-CURRENCY-SUM-01: the breakdown rows are one per (method,
    // currency), so the day's currencies are visible here. Fold them into one
    // slice per currency and let the largest slice be the headline; the
    // figures stay inside a single currency and the rest are reported beside
    // them, never summed with them.
    // MONEY-BOUNDS: checked folds throughout this builder — per-method
    // SQL sums can each fit i64 while the per-currency slice does not;
    // refuse rather than wrap the day's takings negative.
    let add = |acc: i64, v: i64| -> Result<i64, BridgeError> {
        acc.checked_add(v)
            .ok_or_else(|| BridgeError::Invalid("EOD report total overflow".into()))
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
    // Largest takings first; the code breaks ties so two runs on the same day
    // always pick the same headline.
    slices.sort_by(|a, b| {
        b.total_minor
            .cmp(&a.total_minor)
            .then_with(|| a.currency.cmp(&b.currency))
    });
    // A day can settle piutang without ringing a single sale. The headline is
    // the currency carrying the day's money, and on a sales-free day that is
    // the collections' currency — otherwise the fallback would pick USD and
    // then filter the very collections the sheet exists to show. A void-only
    // slice does not carry the day's money either: it headlines only when
    // there are no collections, or when it shares their currency, so a
    // voided USD sale cannot filter an IDR collection off the sheet.
    let collection_currency = collections
        .iter()
        .max_by_key(|c| c.total_minor)
        .map(|c| c.currency.clone());
    let headline = slices
        .iter()
        .find(|s| s.sale_count > 0)
        .cloned()
        .or_else(|| match &collection_currency {
            Some(currency) => slices.iter().find(|s| &s.currency == currency).cloned(),
            None => slices.first().cloned(),
        });
    let currency = match &headline {
        Some(slice) => slice.currency.clone(),
        None => collection_currency.clone().unwrap_or_else(|| "USD".into()),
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
    let payment_rows: Vec<PaymentBreakdown> = breakdown
        .iter()
        .filter(|r| r.currency == currency)
        .map(|r| PaymentBreakdown {
            method: r.payment_method.clone(),
            count: r.sale_count,
            total: r.total_minor,
        })
        .collect();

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
    let receivable_breakdown: Vec<PaymentBreakdown> = receivable_rows
        .iter()
        .map(|r| PaymentBreakdown {
            method: r.method.clone(),
            count: r.collection_count,
            total: r.total_minor,
        })
        .collect();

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

#[cfg(test)]
#[path = "history_tests.rs"]
mod history_tests;
