//! Sales-history row shapes: the list/detail DTOs and their mapping
//! from `kasirmu_core::Sale`.
//!
//! Extracted from `kasirmu_bridge::history` (bridge ceiling bank slice B,
//! 2026-12-28) with the EOD sheet in [`crate::eod`]: these are report-row
//! shapes over core sale data, not IPC door wiring. The bridge keeps the
//! scoped doors (session, permission, lock order) and re-exports these
//! types so shell imports, Specta registration and wire shapes are
//! unchanged.

use serde::Serialize;

use kasirmu_core::Money;
use kasirmu_core::db::faktur_pajak::FakturPajakInfo;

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

/// Canonicalise a money amount's currency spelling for the DTO.
///
/// `Currency` bytes are public, so a sale can reach this mapping with
/// a non-canonical code (`idr`) that is not equal to the parsed
/// currency and reports the wrong minor-unit exponent (2, not 0) —
/// in-memory formatting of the DTO would misplace the decimal point.
/// The EOD/margin/menu builders normalise stored spellings the same
/// way. Garbage bytes are left untouched on purpose: this mapping is
/// infallible (the bridge doors own refusal), and `Currency`'s
/// serialiser is canonical-or-refuse, so garbage still refuses at
/// the wire instead of being silently defaulted to another currency.
fn canonical_money(money: Money) -> Money {
    let currency = std::str::from_utf8(&money.currency.0)
        .ok()
        .and_then(|raw| raw.parse::<kasirmu_core::Currency>().ok())
        .unwrap_or(money.currency);
    Money { currency, ..money }
}

/// Shared mapping from `kasirmu_core::Sale` to `SaleListItem`.
pub fn map_sale_to_item(
    s: kasirmu_core::Sale,
    display_code: Option<String>,
    faktur_pajak: Option<String>,
) -> SaleListItem {
    SaleListItem {
        id: s.id,
        total: canonical_money(s.total),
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

/// Shared mapping from `kasirmu_core::Sale` to `SaleDetail`.
pub fn map_sale_to_detail(
    s: kasirmu_core::Sale,
    tax_estimate_note: Option<String>,
    display_code: Option<String>,
    faktur_pajak: Option<FakturPajakInfo>,
    statutory_number: Option<String>,
    refunded_qty_by_line: std::collections::BTreeMap<String, i64>,
) -> SaleDetail {
    let mut lines = s.lines;
    for line in &mut lines {
        line.unit_price = canonical_money(line.unit_price);
        line.line_total = canonical_money(line.line_total);
        line.tax_amount = canonical_money(line.tax_amount);
    }
    SaleDetail {
        id: s.id,
        total: canonical_money(s.total),
        subtotal: canonical_money(s.subtotal),
        tax_total: canonical_money(s.tax_total),
        line_count: s.line_count,
        status: format!("{:?}", s.status),
        payment_method: s.payment_method,
        tendered_minor: s.tendered_minor,
        user_id: s.user_id,
        created_at: s.created_at,
        lines,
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

#[cfg(test)]
#[path = "history_tests.rs"]
mod tests;
