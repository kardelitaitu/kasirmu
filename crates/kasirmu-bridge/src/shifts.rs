//! Shift command bodies (Wave D / D4a) — the tauri-free half of
//! `apps/desktop-tauri/src/commands/shifts.rs`.
//!
//! Open/close cashier shifts, active-shift lookup, shift listing, cash
//! payouts, and shift reports, each consuming a [`BridgeCtx`](crate::ctx::BridgeCtx). There is no
//! `run_*` `&Connection` helper in the shell file — the store work lives
//! inside the command functions, so the same shape is preserved here.
//!
//! Gate order, store resolution and error paths are verbatim ports of the
//! command bodies: a shim builds the context, calls one function here, and
//! maps [`BridgeError`](crate::error::BridgeError) back to `AppError` so the wire shape never moves.
//! Note the deliberate asymmetry preserved from the shell: `open`/`close`
//! authorize through the scope-aware global-identity gate, but
//! [`get_active_shift_scoped`](crate::shifts::get_active_shift_scoped) names no permission (the session identity
//! itself scopes the row, but the holder is re-read live), and the
//! `get_shift`/`list`/`payout`/`report`
//! family carries the shell's F-017 comments verbatim.

use serde::{Deserialize, Serialize};

use foundation::validate_identity;
use kasirmu_core::db::{ShiftPaymentBreakdown, ShiftReport, ShiftSalesByHour};
use kasirmu_core::permissions;
use kasirmu_core::{CashPayout, Shift, Store};

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

// ── DTOs ──────────────────────────────────────────────────────────────

#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
/// Shiftdto.
pub struct ShiftDto {
    /// Unique identifier.
    pub id: String,
    /// ID of the associated user.
    pub user_id: String,
    /// ID of the associated terminal.
    pub terminal_id: Option<String>,
    /// Opened At.
    pub opened_at: String,
    /// Closed At.
    pub closed_at: Option<String>,
    /// Opening Balance Minor.
    pub opening_balance_minor: i64,
    /// Closing Balance Minor.
    pub closing_balance_minor: Option<i64>,
    /// Expected Cash Minor.
    pub expected_cash_minor: Option<i64>,
    /// Cash Difference Minor.
    pub cash_difference_minor: Option<i64>,
    /// Total Sales Minor.
    pub total_sales_minor: i64,
    /// Total Cash Minor.
    pub total_cash_minor: i64,
    /// Total Card Minor.
    pub total_card_minor: i64,
    /// Total Other Minor.
    pub total_other_minor: i64,
    /// Total Voids Minor.
    pub total_voids_minor: i64,
    /// Total Refunds Minor.
    pub total_refunds_minor: i64,
    /// Total Payouts Minor.
    pub total_payouts_minor: i64,
    /// Notes.
    pub notes: String,
    /// Current status.
    pub status: String,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
    /// ISO-8601 last-update timestamp.
    pub updated_at: String,
}

impl From<Shift> for ShiftDto {
    fn from(s: Shift) -> Self {
        Self {
            id: s.id,
            user_id: s.user_id,
            terminal_id: s.terminal_id,
            opened_at: s.opened_at,
            closed_at: s.closed_at,
            opening_balance_minor: s.opening_balance_minor,
            closing_balance_minor: s.closing_balance_minor,
            expected_cash_minor: s.expected_cash_minor,
            cash_difference_minor: s.cash_difference_minor,
            total_sales_minor: s.total_sales_minor,
            total_cash_minor: s.total_cash_minor,
            total_card_minor: s.total_card_minor,
            total_other_minor: s.total_other_minor,
            total_voids_minor: s.total_voids_minor,
            total_refunds_minor: s.total_refunds_minor,
            total_payouts_minor: s.total_payouts_minor,
            notes: s.notes,
            status: s.status,
            created_at: s.created_at,
            updated_at: s.updated_at,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
/// Openshiftargs.
pub struct OpenShiftArgs {
    /// ID of the associated user.
    pub user_id: String,
    /// ID of the associated terminal.
    pub terminal_id: Option<String>,
    /// Opening Balance Minor.
    pub opening_balance_minor: i64,
}

/// Args for `open_shift_scoped` — without `user_id`.
#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OpenShiftScopedArgs {
    /// Legacy wire field, IGNORED: the shift is attributed to the
    /// session's terminal, never a caller-claimed one (the same rule
    /// sales and inventory shifts already apply). Kept so existing
    /// clients keep deserializing.
    #[serde(default)]
    pub terminal_id: Option<String>,
    /// Opening Balance Minor.
    pub opening_balance_minor: i64,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
/// Closeshiftargs.
pub struct CloseShiftArgs {
    /// ID of the associated user.
    pub user_id: String,
    /// Unique identifier.
    pub id: String,
    /// Closing Balance Minor.
    pub closing_balance_minor: i64,
    /// Notes.
    pub notes: Option<String>,
}

/// Args for `close_shift_scoped` — without `user_id`.
#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CloseShiftScopedArgs {
    /// Unique identifier.
    pub id: String,
    /// Closing Balance Minor.
    pub closing_balance_minor: i64,
    /// Notes.
    pub notes: Option<String>,
}

// ── Commands ──────────────────────────────────────────────────────────

/// Open a shift in the store resolved from a session token. ADR #7.
///
/// # Errors
///
/// [`BridgeError::InvalidSession`],
/// [`BridgeError::PermissionDenied`] without `shifts:open`, and
/// [`BridgeError::Core`] on store errors.
pub async fn open_shift_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: &OpenShiftScopedArgs,
) -> Result<ShiftDto, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    ctx.require_permission_live(&session, permissions::SHIFTS_OPEN)
        .await?;

    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);

    let shift = store.open_shift(
        &session.user_id,
        Some(session.terminal_id.as_str()),
        args.opening_balance_minor,
    )?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    tracing::info!(id = %shift.id, user_id = %shift.user_id, "shift opened (scoped)");
    Ok(ShiftDto::from(shift))
}

/// Close a shift in the store resolved from a session token. ADR #7.
///
/// # Errors
///
/// [`BridgeError::Invalid`] for an empty id,
/// [`BridgeError::InvalidSession`],
/// [`BridgeError::PermissionDenied`] without `shifts:close`, and
/// [`BridgeError::Core`] on store errors.
pub async fn close_shift_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: &CloseShiftScopedArgs,
) -> Result<ShiftDto, BridgeError> {
    validate_identity("id", &args.id).map_err(|e| BridgeError::Invalid(e.to_string()))?;

    let (session, conn) = ctx.resolve_scope(session_token)?;
    ctx.require_permission_live(&session, permissions::SHIFTS_CLOSE)
        .await?;

    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);

    let shift = store.close_shift_with_actor(
        &args.id,
        args.closing_balance_minor,
        args.notes.as_deref(),
        &session.user_id,
    )?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    tracing::info!(id = %shift.id, "shift closed (scoped)");
    Ok(ShiftDto::from(shift))
}

// ── Shift Report DTOs ─────────────────────────────────────────────────

#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
/// Cashpayoutdto.
pub struct CashPayoutDto {
    /// Unique identifier.
    pub id: String,
    /// ID of the associated shift.
    pub shift_id: String,
    /// Amount Minor.
    pub amount_minor: i64,
    /// Reason.
    pub reason: String,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
}

impl From<CashPayout> for CashPayoutDto {
    fn from(p: CashPayout) -> Self {
        Self {
            id: p.id,
            shift_id: p.shift_id,
            amount_minor: p.amount_minor,
            reason: p.reason,
            created_at: p.created_at,
        }
    }
}

/// Shift report DTO for the front-end.
#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ShiftReportDto {
    /// Shift.
    pub shift: ShiftDto,
    /// Payment Breakdown.
    pub payment_breakdown: Vec<ShiftPaymentBreakdownDto>,
    /// Hourly Breakdown.
    pub hourly_breakdown: Vec<ShiftSalesByHourDto>,
    /// Cash Payouts.
    pub cash_payouts: Vec<CashPayoutDto>,
    /// Sale Count.
    pub sale_count: i64,
    /// Void Count.
    pub void_count: i64,
    /// Refund Count.
    pub refund_count: i64,
    /// Cost of goods sold in minor units (core-computed; was dropped here).
    pub cogs_minor: i64,
    /// Gross profit in minor units: completed-sale revenue minus COGS.
    pub gross_profit_minor: i64,
    /// Gross margin as a percentage of revenue; 0.0 when revenue is 0.
    pub gross_margin_percent: f64,
}

impl From<ShiftReport> for ShiftReportDto {
    fn from(r: ShiftReport) -> Self {
        Self {
            shift: ShiftDto::from(r.shift),
            payment_breakdown: r.payment_breakdown.into_iter().map(Into::into).collect(),
            hourly_breakdown: r.hourly_breakdown.into_iter().map(Into::into).collect(),
            cash_payouts: r.cash_payouts.into_iter().map(Into::into).collect(),
            sale_count: r.sale_count,
            void_count: r.void_count,
            refund_count: r.refund_count,
            cogs_minor: r.cogs_minor,
            gross_profit_minor: r.gross_profit_minor,
            gross_margin_percent: r.gross_margin_percent,
        }
    }
}

#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
/// Shiftpaymentbreakdowndto.
pub struct ShiftPaymentBreakdownDto {
    /// Method.
    pub method: String,
    /// Count.
    pub count: i64,
    /// Total amount in minor currency units.
    pub total_minor: i64,
}

impl From<ShiftPaymentBreakdown> for ShiftPaymentBreakdownDto {
    fn from(b: ShiftPaymentBreakdown) -> Self {
        Self {
            method: b.method,
            count: b.count,
            total_minor: b.total_minor,
        }
    }
}

#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
/// Shiftsalesbyhourdto.
pub struct ShiftSalesByHourDto {
    /// Hour.
    pub hour: i64,
    /// Total amount in minor currency units.
    pub total_minor: i64,
    /// Sale Count.
    pub sale_count: i64,
}

impl From<ShiftSalesByHour> for ShiftSalesByHourDto {
    fn from(h: ShiftSalesByHour) -> Self {
        Self {
            hour: h.hour,
            total_minor: h.total_minor,
            sale_count: h.sale_count,
        }
    }
}

/// Arguments for creating a cash payout.
#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct CreateCashPayoutArgs {
    /// ID of the associated shift.
    pub shift_id: String,
    /// Amount Minor.
    pub amount_minor: i64,
    /// Reason.
    pub reason: String,
}

/// Get the active shift for the session user from the store-scoped DB. ADR #7.
///
/// # Errors
///
/// [`BridgeError::InvalidSession`] for a dead holder and
/// [`BridgeError::Core`] on store errors. Deliberately NOT
/// permission-gated (the session identity scopes the row), but the
/// holder is re-read on the live roster: session revalidation is
/// windowed, so a trashed/deactivated holder must refuse directly.
pub async fn get_active_shift_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Option<ShiftDto>, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    ctx.require_holder_live(&session).await?;

    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    let shift = store.get_active_shift(&session.user_id)?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    Ok(shift.map(ShiftDto::from))
}

/// List shifts for the store resolved from a session token. ADR #7.
///
/// # Errors
///
/// [`BridgeError::InvalidSession`],
/// [`BridgeError::PermissionDenied`] without `shifts:view_any`, and
/// [`BridgeError::Core`] on store errors.
pub async fn list_shifts_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<Vec<ShiftDto>, BridgeError> {
    // F-017: cross-shift visibility is manager-tier data.
    let session = ctx.resolve_session(session_token)?;
    ctx.require_permission_live(&session, permissions::SHIFTS_VIEW_ANY)
        .await?;
    let conn = ctx.resolve_store(session_token)?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    let shifts = store.list_shifts()?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    Ok(shifts.into_iter().map(ShiftDto::from).collect())
}

// ── Scoped variants (ADR #7) ────────────────────────────────────

/// Scoped variant of `get_shift` (ADR #7).
///
/// # Errors
///
/// [`BridgeError::Invalid`] for an empty id,
/// [`BridgeError::InvalidSession`],
/// [`BridgeError::PermissionDenied`] without `shifts:view_any`, and
/// [`BridgeError::Core`] on store errors.
pub async fn get_shift_scoped(
    ctx: &BridgeCtx<'_>,
    id: &str,
    session_token: &str,
) -> Result<Option<ShiftDto>, BridgeError> {
    validate_identity("id", id).map_err(|e| BridgeError::Invalid(e.to_string()))?;

    let (session, conn) = ctx.resolve_scope(session_token)?;

    // F-017: enforce per-domain permission on this scoped command.

    ctx.require_permission_live(&session, permissions::SHIFTS_VIEW_ANY)
        .await?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    let shift = store.get_shift(id)?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    Ok(shift.map(ShiftDto::from))
}

/// Scoped variant of `create_cash_payout` (ADR #7).
///
/// # Errors
///
/// [`BridgeError::Invalid`] for an empty shift id or a non-positive
/// amount, [`BridgeError::InvalidSession`],
/// [`BridgeError::PermissionDenied`] without `payments:cash`, and
/// [`BridgeError::Core`] on store errors.
pub async fn create_cash_payout_scoped(
    ctx: &BridgeCtx<'_>,
    args: &CreateCashPayoutArgs,
    session_token: &str,
) -> Result<CashPayoutDto, BridgeError> {
    validate_identity("shift_id", &args.shift_id)
        .map_err(|e| BridgeError::Invalid(e.to_string()))?;
    if args.amount_minor <= 0 {
        return Err(BridgeError::Invalid("amount_minor must be > 0".into()));
    }

    let (session, conn) = ctx.resolve_scope(session_token)?;

    // F-017: enforce per-domain permission on this scoped command.

    ctx.require_permission_live(&session, permissions::PAYMENTS_CASH)
        .await?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    let payout = store.create_cash_payout(&args.shift_id, args.amount_minor, &args.reason)?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    tracing::info!(id = %payout.id, shift_id = %args.shift_id, amount = %args.amount_minor, "cash payout recorded");
    Ok(CashPayoutDto::from(payout))
}

/// Scoped variant of `get_shift_report` (ADR #7).
///
/// # Errors
///
/// [`BridgeError::Invalid`] for an empty shift id,
/// [`BridgeError::InvalidSession`],
/// [`BridgeError::PermissionDenied`] without `shifts:view_any`, and
/// [`BridgeError::Core`] on store errors.
pub async fn get_shift_report_scoped(
    ctx: &BridgeCtx<'_>,
    shift_id: &str,
    session_token: &str,
) -> Result<ShiftReportDto, BridgeError> {
    validate_identity("shift_id", shift_id).map_err(|e| BridgeError::Invalid(e.to_string()))?;

    let (session, conn) = ctx.resolve_scope(session_token)?;

    // F-017: enforce per-domain permission on this scoped command.

    ctx.require_permission_live(&session, permissions::SHIFTS_VIEW_ANY)
        .await?;
    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    let report = store.get_shift_report(shift_id)?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    Ok(ShiftReportDto::from(report))
}

// ── Drawer expectation (close preview) ────────────────────────────────

/// The five terms a close uses for `expected_cash_minor`, and the total they
/// produce — the same code path the close itself runs
/// (`Store::expected_cash_for_shift`), so a screen shows the figure that is about
/// to be recorded rather than re-deriving it from a subset of the terms.
#[derive(Debug, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ShiftExpectedCashDto {
    /// The float the shift opened with.
    pub opening_balance_minor: i64,
    /// Cash tenders rung up during the shift window.
    pub total_cash_minor: i64,
    /// Cash collected against customer receivables (kasbon / piutang).
    pub receivable_cash_minor: i64,
    /// Refunds of cash sales processed by this cashier.
    pub cash_refunds_minor: i64,
    /// Cash payouts (safe drops) recorded against this shift.
    pub total_payouts_minor: i64,
    /// opening + cash + receivable cash − cash refunds − payouts.
    pub expected_cash_minor: i64,
}

impl From<kasirmu_core::db::ShiftExpectedCash> for ShiftExpectedCashDto {
    fn from(v: kasirmu_core::db::ShiftExpectedCash) -> Self {
        Self {
            opening_balance_minor: v.opening_balance_minor,
            total_cash_minor: v.total_cash_minor,
            receivable_cash_minor: v.receivable_cash_minor,
            cash_refunds_minor: v.cash_refunds_minor,
            total_payouts_minor: v.total_payouts_minor,
            expected_cash_minor: v.expected_cash_minor,
        }
    }
}

/// Args for `get_shift_expected_cash_scoped`.
#[derive(Debug, Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct GetShiftExpectedCashArgs {
    /// Shift id.
    pub id: String,
}

/// The drawer expectation a close WOULD store, without closing anything (ADR #7).
///
/// Gated on `shifts:close` rather than `shifts:view_any`: this is the number the
/// operator counts the drawer against and signs the close with, which is the
/// close action itself, not a report read.
///
/// # Errors
///
/// [`BridgeError::Invalid`] for an empty id, [`BridgeError::InvalidSession`],
/// [`BridgeError::PermissionDenied`] without `shifts:close`,
/// [`BridgeError::Core`] on store errors — including a shift that is already
/// closed, whose stored figure is final.
pub async fn get_shift_expected_cash_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: &GetShiftExpectedCashArgs,
) -> Result<ShiftExpectedCashDto, BridgeError> {
    validate_identity("id", &args.id).map_err(|e| BridgeError::Invalid(e.to_string()))?;

    let (session, conn) = ctx.resolve_scope(session_token)?;
    ctx.require_permission_live(&session, permissions::SHIFTS_CLOSE)
        .await?;

    let db = conn
        .lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))?;
    let store = Store::new(&db);
    let expectation = store.expected_cash_for_shift(&args.id)?;
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    Ok(ShiftExpectedCashDto::from(expectation))
}

#[cfg(test)]
#[path = "shifts_tests.rs"]
mod shifts_tests;
