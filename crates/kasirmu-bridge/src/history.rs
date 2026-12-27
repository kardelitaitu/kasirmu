//! Sales-history command bodies (list, get and export summaries).
//!
//! Wave F: extracted byte-for-byte from
//! `apps/desktop-tauri/src/commands/history.rs`. The only rewrites are the
//! mechanical `state.*` → `ctx.*` receiver swaps and `AppError::` →
//! `BridgeError::`; SQL, gate kind and order, lock order and count and all
//! error strings are unchanged.

use kasirmu_core::db::faktur_pajak::FakturPajakInfo;
use kasirmu_core::db::{DailySummaryRow, SalesByHourRow, Store};
use kasirmu_core::permissions;
use kasirmu_core::subscription::TenantSubscription;

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

// ── Sale list / detail ───────────────────────────────────────────────

// The list/detail DTOs and their sale mapping live in
// `kasirmu_reporting::history` (bridge ceiling bank slice B,
// 2026-12-28); re-exported here so shell imports and wire shapes
// are unchanged. The doors below keep gate and lock order.
pub use kasirmu_reporting::history::{SaleDetail, SaleListItem, SaleListResponse};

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
                kasirmu_reporting::history::map_sale_to_item(s, code, fp)
            })
            .collect(),
        sales_history_capped: capped,
    })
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
        kasirmu_reporting::history::map_sale_to_detail(
            s,
            tax_estimate_note,
            display_code,
            faktur_pajak,
            statutory_number,
            refunded_qty_by_line,
        )
    }))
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

// The EOD sheet types and builder live in `kasirmu_reporting::eod`
// (bridge ceiling bank slice B, 2026-12-28). Re-exported here so shell
// imports, Specta registration and wire shapes are unchanged; the scoped
// door below keeps its gate and lock order.
pub use kasirmu_reporting::eod::{EodCurrencyTotal, EodReport, PaymentBreakdown};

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
/// Delegates to [`kasirmu_reporting::eod::build_eod_report`], mapping its
/// typed error back onto the wire variants this door has always returned:
/// store faults stay `Core` with their discriminator, a fold overflow
/// stays `Invalid("EOD report total overflow")`.
pub fn build_eod_report(db: &rusqlite::Connection) -> Result<EodReport, BridgeError> {
    kasirmu_reporting::eod::build_eod_report(db).map_err(|e| match e {
        kasirmu_reporting::eod::EodError::Core(core) => BridgeError::from(core),
        kasirmu_reporting::eod::EodError::TotalOverflow => {
            BridgeError::Invalid("EOD report total overflow".into())
        }
    })
}

#[cfg(test)]
#[path = "history_tests.rs"]
mod history_tests;
