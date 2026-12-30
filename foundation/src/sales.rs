//! Sales, refund and held-cart domain types — shared by the sales module and the core facade.
//!
//! Moved here from `modules-sales` (ADR-61 / C26, 2026-09-28) so `kasirmu-core` can re-export them
//! without depending on a business module. Every impl moved with its type — inherent ones because
//! Rust requires that (E0116), trait ones because the types are local here.
//!
//! The held-cart and reporting row types (`HeldCartRow`, `HeldCartFull`, `DailySummaryRow`,
//! `SalesByHourRow`) came along although no facade re-exports them: they are shapes this file
//! already defined, and leaving them behind would split one file's types across two tiers.
//!
//! The pure sale validators (`validate_sale_money`, `validate_sale_charges`,
//! `validate_tender_currency_metadata`) also live here, moved down from
//! kasirmu-core's `db::sales_crud` (core db-ceiling extraction): they judge a
//! `Sale` value and touch no SQL, so the foundation tier is their home. They
//! return [`ValidationError`]; kasirmu-core's existing
//! `From<ValidationError> for CoreError` preserves the field/message pair
//! exactly at every `?` call site, and its `validate_sale_charges` wrapper
//! keeps the public `CoreError` signature.

use crate::{Cart, Currency, InvalidTransition, Money, SaleStatus, ValidationError};
use serde::{Deserialize, Serialize};

/// Default version generator for optimistic concurrency.
pub fn default_version() -> i64 {
    1
}

/// A single line item within a sale.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct SaleLine {
    /// Internal row id (UUID v4).
    pub id: String,

    /// FK to `sales.id`.
    pub sale_id: String,

    /// The product SKU at time of sale.
    pub sku: String,

    /// Quantity sold (≥ 1).
    pub qty: i64,

    /// Unit price at time of sale (in minor units).
    pub unit_price: Money,

    /// Line total: `unit_price * qty` (in minor units).
    pub line_total: Money,

    /// Ordinal position of this line within the sale (1-indexed).
    pub line_position: i64,

    /// Tax amount for this line (same currency as the sale).
    #[serde(default)]
    pub tax_amount: Money,

    /// Tax rate ID applied to this line (first applicable rate only).
    #[serde(default)]
    pub tax_rate_id: Option<String>,

    /// Full per-rate tax breakdown as a JSON array string (TAX-02 auditability).
    ///
    /// Each element: `{ "rate_id": "…" | null, "rate_bps": int,
    /// "is_inclusive": bool, "tax_minor": int }`. `rate_id` is null for
    /// Lua-override lines. `None` when no tax applies or for legacy rows
    /// (pre-migration 110).
    #[serde(default)]
    pub tax_breakdown_json: Option<String>,

    /// Serial number captured at checkout for this line item.
    #[serde(default)]
    pub serial_number: Option<String>,

    /// Course assignment (e.g. "appetizer", "main", "dessert").
    /// `None` for non-restaurant sales or legacy records.
    #[serde(default)]
    pub course: Option<String>,

    /// Modifier choices as JSON array string.
    /// Each element: `{ "name": "Temperature", "choice": "Medium Rare", "price_minor": 0 }`.
    /// `None` or empty string when no modifiers.
    #[serde(default)]
    pub modifiers_json: Option<String>,
}

/// A point-of-sale transaction with line items and a state machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, specta::Type)]
pub struct Sale {
    /// Internal row id (UUID v4).
    pub id: String,

    /// Current state of the sale.
    pub status: SaleStatus,

    /// Grand total, computed from lines.
    pub total: Money,

    /// Number of line items.
    pub line_count: i64,

    /// Currency for all monetary values in this sale.
    pub currency: Currency,

    /// Payment method used ("cash", "card", "other", or `None`).
    pub payment_method: Option<String>,

    /// Amount tendered by the customer in minor units (for cash).
    pub tendered_minor: Option<i64>,

    /// User ID of the cashier who processed this sale.
    #[serde(default)]
    pub user_id: Option<String>,

    /// ISO-8601 creation timestamp.
    pub created_at: String,

    /// ISO-8601 timestamp of the last state transition.
    pub updated_at: String,

    /// Line items in positional order.
    pub lines: Vec<SaleLine>,

    /// Discount percentage applied (0-100). 0 means no discount.
    #[serde(default)]
    pub discount_percent: i64,

    /// Human-readable discount label (e.g. "Senior 10%").
    #[serde(default)]
    pub discount_label: Option<String>,

    /// Subtotal before discount (sum of line totals).
    #[serde(default)]
    pub subtotal: Money,

    /// Total tax amount across all line items.
    #[serde(default)]
    pub tax_total: Money,

    /// Customer ID linked to this sale for loyalty tracking.
    #[serde(default)]
    pub customer_id: Option<String>,

    /// CUR-02: original sale currency before multi-currency conversion.
    /// `None` for single-currency sales (the common case). When set, the
    /// sale was charged in a different tender currency and these fields
    /// record the base amount and the rate used, so refunds/reconciliation
    /// can reconstruct the original amount.
    #[serde(default)]
    pub base_currency: Option<String>,
    /// Original sale total in `base_currency` minor units (before
    /// conversion). `None` for single-currency sales.
    #[serde(default)]
    pub base_total_minor: Option<i64>,
    /// Fixed-point exchange rate (millionths) used for the conversion,
    /// in the direction `base_currency → sale.currency`. `None` for
    /// single-currency sales.
    #[serde(default)]
    pub tender_rate_millionths: Option<i64>,

    /// Tip amount in minor units collected at checkout (default 0).
    /// Persisted so the recorded total reflects what the customer paid.
    #[serde(default)]
    pub tip_minor: i64,
    /// Service-charge amount in minor units collected at checkout
    /// (default 0).
    #[serde(default)]
    pub service_charge_minor: i64,

    /// Optimistic concurrency version.
    #[serde(default = "default_version")]
    pub version: i64,
}

impl Sale {
    /// Create a new sale from a [`Cart`].
    pub fn from_cart(cart: &Cart) -> Option<Self> {
        Self::from_cart_with_user(cart, None)
    }

    /// Create a new sale from a [`Cart`], with an optional user_id.
    pub fn from_cart_with_user(cart: &Cart, user_id: Option<String>) -> Option<Self> {
        let id = uuid::Uuid::now_v7().to_string();
        let total = cart.total()?;
        let currency = cart.currency();
        // `try_from` rather than `as i64`: this function's whole contract is
        // `Option`-returning, so an out-of-range conversion is one more reason
        // to yield `None` rather than a wrapped `line_count` in a persisted
        // sale row. `?` on the `Option` matches the `cart.total()?` above.
        let line_count = i64::try_from(cart.line_count()).ok()?;
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

        let lines: Vec<SaleLine> = cart
            .lines()
            .iter()
            .enumerate()
            .map(|(i, cl)| {
                let line_total = cl.total()?;
                Some(SaleLine {
                    id: uuid::Uuid::now_v7().to_string(),
                    sale_id: id.clone(),
                    sku: cl.sku.as_str().to_owned(),
                    qty: cl.qty,
                    unit_price: cl.unit_price,
                    line_total,
                    line_position: i64::try_from(i).ok()? + 1,
                    tax_amount: Money::zero(currency),
                    tax_rate_id: None,
                    tax_breakdown_json: None,
                    serial_number: None,
                    // Restaurant coursing & modifiers: carried from the cart line (assigned
                    // via `set_line_course_scoped` or at add time).
                    course: cl.course.clone(),
                    modifiers_json: cl.modifiers_json.clone(),
                })
            })
            .collect::<Option<Vec<_>>>()?;

        Some(Self {
            id,
            status: SaleStatus::Pending,
            total,
            line_count,
            currency,
            payment_method: None,
            tendered_minor: None,
            user_id,
            customer_id: None,
            base_currency: None,
            base_total_minor: None,
            tender_rate_millionths: None,
            tip_minor: 0,
            service_charge_minor: 0,
            created_at: now.clone(),
            updated_at: now,
            lines,
            discount_percent: cart.discount_percent(),
            discount_label: cart.discount_label().map(String::from),
            subtotal: Money::zero(currency),
            tax_total: Money::zero(currency),
            version: 1,
        })
    }

    /// Transition to a new state.
    ///
    /// Delegates to `SaleStatus::can_transition_to`, the single
    /// authority for the sale DAG: the DB writers guard on that
    /// function directly, so this method must never carry a second
    /// copy of the matrix that could drift from theirs.
    pub fn transition_to(&mut self, to: SaleStatus) -> Result<(), InvalidTransition> {
        let from = self.status;
        let valid = SaleStatus::can_transition_to(from, to);

        if valid {
            self.status = to;
            Ok(())
        } else {
            Err(InvalidTransition { from, to })
        }
    }

    /// True when the sale cannot be modified further.
    pub fn is_terminal(&self) -> bool {
        self.status.is_terminal()
    }

    /// The `complete_sale` sync-queue payload for this sale (ARCH-01 D-A).
    ///
    /// Lives with the type, not in core's outbox writer: the payload is a
    /// pure function of the sale, and core's production-line ceiling is
    /// exact-zero headroom — extraction is that ratchet's intended
    /// pressure. The caller adds `market_profile` when one resolves; it
    /// is the one key this builder cannot know.
    ///
    /// Enriched additively over the legacy thin shape (`sale_id` /
    /// `total_minor` / `currency` / `customer_id` / `line_items`):
    /// `payment_method` (nullable, key always present) and the sale's
    /// own `created_at` always ride along — the queue row's timestamp is
    /// restamped for delivery and must never bucket revenue by day.
    /// The money block (`subtotal_minor` / `tax_total_minor` /
    /// `discount_minor` / `tip_minor` / `service_minor`, the last from
    /// `service_charge_minor`) is all-or-none and only emitted when the
    /// identity `total == subtotal + tax - discount + tip + service`
    /// re-derives exactly with a non-negative discount. `discount_minor`
    /// is that residual reduction — cart and promotion discounts plus
    /// any inclusive tax already embedded in `subtotal` (exclusive tax
    /// is added on top of the total, inclusive tax is not, and the
    /// `Sale` struct records no split) — because it is the only
    /// discount figure provable at enqueue time: promotion applications
    /// persist after the outbox row, in the same transaction. A sale
    /// whose fields cannot prove the identity (tax never computed, so
    /// `subtotal` is still zero; a negative charge; overflow) emits the
    /// thin money shape instead of a negative or wrapped discount, and
    /// the cloud keeps it on the legacy range rule rather than
    /// dead-lettering real revenue.
    #[must_use]
    pub fn complete_sale_sync_payload(&self, currency: &str) -> serde_json::Value {
        let line_items: Vec<serde_json::Value> = self
            .lines
            .iter()
            .map(|l| {
                serde_json::json!({
                    "sku": l.sku,
                    "qty": l.qty,
                    "unit_price_minor": l.unit_price.minor_units,
                    "tax_minor": l.tax_amount.minor_units,
                    "tax_rate_id": l.tax_rate_id,
                })
            })
            .collect();
        let mut payload = serde_json::json!({
            "sale_id": self.id,
            "total_minor": self.total.minor_units,
            "currency": currency,
            "customer_id": self.customer_id,
            "payment_method": self.payment_method,
            "created_at": self.created_at,
            "line_items": line_items,
        });
        if let Some(discount_minor) = self.sync_discount_minor() {
            payload["subtotal_minor"] = self.subtotal.minor_units.into();
            payload["tax_total_minor"] = self.tax_total.minor_units.into();
            payload["discount_minor"] = discount_minor.into();
            payload["tip_minor"] = self.tip_minor.into();
            payload["service_minor"] = self.service_charge_minor.into();
        }
        payload
    }

    /// The residual `discount_minor` for
    /// [`Self::complete_sale_sync_payload`], or `None` when this sale's
    /// fields cannot prove the money identity (see its docs).
    fn sync_discount_minor(&self) -> Option<i64> {
        // Header subtotal/tax must agree with the lines: an enriched
        // payload whose `tax_total_minor` contradicts its lines is
        // refused by the cloud, so emitting it would poison a sale the
        // thin shape proves.
        let line_subtotal = self
            .lines
            .iter()
            .try_fold(0_i64, |acc, l| acc.checked_add(l.line_total.minor_units))?;
        let line_tax = self
            .lines
            .iter()
            .try_fold(0_i64, |acc, l| acc.checked_add(l.tax_amount.minor_units))?;
        if line_subtotal != self.subtotal.minor_units || line_tax != self.tax_total.minor_units {
            return None;
        }
        let parts = [
            self.subtotal.minor_units,
            self.tax_total.minor_units,
            self.tip_minor,
            self.service_charge_minor,
        ];
        if self.total.minor_units < 0 || parts.iter().any(|v| *v < 0) {
            return None;
        }
        parts
            .into_iter()
            .try_fold(0_i64, i64::checked_add)?
            .checked_sub(self.total.minor_units)
            .filter(|discount| *discount >= 0)
    }
}

/// A refund against a completed sale.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct Refund {
    /// Internal row id (UUID v4).
    pub id: String,
    /// FK to the original sale.
    pub sale_id: String,
    /// Total refund amount in minor units.
    pub total: Money,
    /// Reason for the refund.
    pub reason: String,
    /// Internal note about the refund.
    pub note: String,
    /// User ID of the staff member who processed the refund.
    pub processed_by: String,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
    /// Line items being refunded.
    pub lines: Vec<RefundLine>,
}

/// A single line item within a refund.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, specta::Type)]
pub struct RefundLine {
    /// Internal row id (UUID v4).
    pub id: String,
    /// FK to the refund.
    pub refund_id: String,
    /// FK to the original sale line.
    pub sale_line_id: String,
    /// SKU of the refunded product.
    pub sku: String,
    /// Quantity refunded.
    pub qty: i64,
    /// Unit price at time of refund.
    pub unit_price: Money,
    /// Line total (unit_price * qty).
    pub line_total: Money,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
}

impl RefundLine {
    /// Create a new refund line item.
    pub fn new(
        sale_line_id: impl Into<String>,
        sku: impl Into<String>,
        qty: i64,
        unit_price: Money,
        line_total: Money,
    ) -> Self {
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        Self {
            id: uuid::Uuid::now_v7().to_string(),
            refund_id: String::default(),
            sale_line_id: sale_line_id.into(),
            sku: sku.into(),
            qty,
            unit_price,
            line_total,
            created_at: now,
        }
    }
}

impl Refund {
    /// Create a new refund for the given sale.
    pub fn new(
        sale_id: impl Into<String>,
        total: Money,
        reason: impl Into<String>,
        note: impl Into<String>,
        processed_by: impl Into<String>,
        lines: Vec<RefundLine>,
    ) -> Self {
        let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let id = uuid::Uuid::now_v7().to_string();
        let mut lines = lines;
        for line in &mut lines {
            line.refund_id.clone_from(&id);
        }
        Self {
            id,
            sale_id: sale_id.into(),
            total,
            reason: reason.into(),
            note: note.into(),
            processed_by: processed_by.into(),
            created_at: now,
            lines,
        }
    }
}

/// Lightweight header row representing a held cart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldCartRow {
    /// Unique held cart ID.
    pub id: String,
    /// Optional customer / tab reference.
    pub customer_ref: Option<String>,
    /// Cart summary note.
    pub note: Option<String>,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
    /// Number of line items.
    pub line_count: i64,
    /// Total minor units.
    pub total_minor: i64,
    /// Currency code (e.g. "USD").
    pub currency: String,
}

/// Full held cart representation including line items.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldCartFull {
    /// Header metadata.
    pub header: HeldCartRow,
    /// Embedded cart JSON.
    pub cart_json: String,
}

/// Daily sales summary aggregation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DailySummaryRow {
    /// Total number of sales recorded.
    pub total_sales: i64,
    /// Total revenue in minor units.
    pub total_revenue_minor: i64,
    /// Total voided sales.
    pub total_voids: i64,
    /// Currency code.
    pub currency: String,
}

/// Sales aggregated by hour of the day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SalesByHourRow {
    /// Hour of the day (0-23).
    pub hour: u32,
    /// Number of sales in this hour.
    pub sale_count: i64,
    /// Total revenue in minor units in this hour.
    pub total_revenue_minor: i64,
}

// ── Sale validation (pure; moved from kasirmu-core db::sales_crud) ──

/// Validate the non-negative money/qty class guarded by MONEY-06/MONEY-07
/// (shared by kasirmu-core's `create_sale` and `create_sale_in_tx` doors).
///
/// Only the quantity rule lives here. Every amount sign (header, line,
/// tender, surcharge) is checked by `validate_sale_charges` below, which
/// this function calls last and every settlement door calls directly.
/// The amount signs used to be checked here as well, and that second copy
/// is exactly how the settlement doors drifted: they insert the sale row
/// directly, never pass through this function, and so settled a sale with
/// a positive qty/total but a negative subtotal or line total verbatim
/// (measured 2026-12-30) while this door refused the same shape.
pub fn validate_sale_money(sale: &Sale) -> Result<(), ValidationError> {
    for line in &sale.lines {
        if line.qty <= 0 {
            return Err(ValidationError {
                field: "qty",
                message: format!("sale line quantity must be positive, got {}", line.qty),
            });
        }
    }
    validate_sale_charges(sale)
}

/// NEGATIVE-CHARGE-UNDERCHARGE-01: the surcharge fields are ADDED to the sale
/// total on the way in (`compute_sale_tax_for_location`: `total + tip + service`),
/// so a negative value is not a quirk — it is a discount the cashier never
/// granted, applied to the amount the customer is asked to pay. Measured
/// before this guard: a USD 10.00 cart with `tip_minor = -500` and
/// `service_charge_minor = -300` settled at a stored total of 200. Both fields
/// are non-negative by definition, and `discount_percent` is documented 0-100;
/// the range check keeps a wrapped or hand-edited percentage out of reporting.
///
/// Shared by every settlement door: the legacy deduction door and the
/// shortfall-resolution door insert the sale row directly and never pass
/// through `validate_sale_money`, so each calls this at its entry. That is
/// why the whole amount-sign class lives here and not only in
/// `validate_sale_money`: a negative total/subtotal/tax/line amount is a
/// ledger row no till could produce, whichever door it arrives through,
/// and the cloud materializer already refuses the same shape. (A negative
/// total alone was also refused late by the payment-coverage check, as a
/// `payments` overage; the header/line amounts beside a positive total
/// were not refused at all.)
pub fn validate_sale_charges(sale: &Sale) -> Result<(), ValidationError> {
    // MONEY-BOUNDS: sane upper ceiling on every amount a crafted sale can
    // carry in (IPC/sync/import). Sign checks alone accepted i64::MAX,
    // which then poisoned every aggregate that summed the row (SQL SUM
    // overflow, wrapped Rust folds). This function is the one choke point
    // every settlement door and `validate_sale_money` share, so the
    // ceiling is enforced here once rather than per door. Refusal, never
    // saturation: a clamped total is a wrong ledger row that looks right.
    let ceiling = crate::money::MAX_MINOR_UNITS;
    let over = |field: &'static str, minor: i64| -> Result<(), ValidationError> {
        if crate::money::minor_within_ceiling(minor) {
            Ok(())
        } else {
            Err(ValidationError {
                field,
                message: format!(
                    "{field} amount {minor} exceeds the maximum of {ceiling} minor units"
                ),
            })
        }
    };
    // Amount signs, header first: a negative-qty hand-built sale carries
    // negative totals too, and the settlement doors run this before their
    // per-line quantity loop, so the refusal names the total.
    let non_negative = |field: &'static str, label: &str, minor: i64| {
        if minor < 0 {
            Err(ValidationError {
                field,
                message: format!("{label} must be non-negative, got {minor}"),
            })
        } else {
            Ok(())
        }
    };
    over("total", sale.total.minor_units)?;
    non_negative("total", "sale total", sale.total.minor_units)?;
    over("subtotal", sale.subtotal.minor_units)?;
    non_negative("subtotal", "sale subtotal", sale.subtotal.minor_units)?;
    over("tax_total", sale.tax_total.minor_units)?;
    non_negative("tax_total", "sale tax total", sale.tax_total.minor_units)?;
    over("tip_minor", sale.tip_minor)?;
    over("service_charge_minor", sale.service_charge_minor)?;
    if let Some(tendered) = sale.tendered_minor {
        over("tendered_minor", tendered)?;
    }
    if let Some(base_total) = sale.base_total_minor {
        over("base_total_minor", base_total)?;
        // The conversion check below tolerates one minor unit of rounding,
        // so a base total of -1 beside a zero total would pass it; the sign
        // is not rounding.
        non_negative("base_total_minor", "base total", base_total)?;
    }
    for line in &sale.lines {
        // A negative unit price under a positive line_total is not a
        // discount; only the +/- ceiling checked it, so the import door
        // stored it verbatim. Guarded here, where every door passes.
        let unit_price = line.unit_price.minor_units;
        if unit_price < 0 {
            return Err(ValidationError {
                field: "unit_price",
                message: format!("unit price must be non-negative, got {unit_price}"),
            });
        }
        over("unit_price", unit_price)?;
        over("line_total", line.line_total.minor_units)?;
        non_negative("line_total", "sale line total", line.line_total.minor_units)?;
        over("tax_amount", line.tax_amount.minor_units)?;
        non_negative("tax_amount", "sale line tax", line.tax_amount.minor_units)?;
    }
    if sale.tip_minor < 0 {
        return Err(ValidationError {
            field: "tip_minor",
            message: format!("tip must be non-negative, got {}", sale.tip_minor),
        });
    }
    if sale.service_charge_minor < 0 {
        return Err(ValidationError {
            field: "service_charge_minor",
            message: format!(
                "service charge must be non-negative, got {}",
                sale.service_charge_minor
            ),
        });
    }
    if !(0..=100).contains(&sale.discount_percent) {
        return Err(ValidationError {
            field: "discount_percent",
            message: format!(
                "discount percent must be between 0 and 100, got {}",
                sale.discount_percent
            ),
        });
    }
    // TENDER-NEGATIVE-01: `validate_sale_money` has refused a negative tender
    // since it was written, but the two SETTLEMENT doors deliberately call only
    // this function (their own comments say so), and `sales.tendered_minor` has
    // no CHECK — so a negative tender was persisted verbatim and read back by the
    // receipt and the sale history as if it were an observation. The tender is a
    // charge-side quantity like tip and service, so its guard belongs here, where
    // every settlement door passes.
    if let Some(tendered) = sale.tendered_minor
        && tendered < 0
    {
        return Err(ValidationError {
            field: "tendered_minor",
            message: format!("tendered amount must be non-negative, got {tendered}"),
        });
    }
    validate_tender_currency_metadata(sale)?;
    Ok(())
}

/// CUR-02 consistency gate for the tender-currency metadata.
///
/// `base_currency`, `base_total_minor` and `tender_rate_millionths` are
/// CALLER-SUPPLIED (the shells pass the UI's conversion result through), and
/// until 2026-12-23 a COMPLETE triple was written verbatim: a sale could record
/// a base total its own rate does not produce, and base-currency reporting reads
/// that column — the stored base amount is what month-end sums, so such a row is
/// a wrong number nobody can audit later.
///
/// Deliberately narrow, so it does not relitigate the documented stances next to
/// it: a triple that claims to be a conversion must BE one, to within ONE base
/// minor unit — the shells' last digit rounds differently and that is not a
/// defect — and the loyalty spend fallback still bounds whatever value reaches
/// it (`a_negative_client_base_total_cannot_reduce_lifetime_spend`).
///
/// TENDER-CONVERSION-PARTIAL-01: a PARTIAL triple is refused outright. It is not
/// "no conversion"; it is a conversion claim whose proof is missing, and the
/// loyalty award reads `base_total_minor` on its own
/// (`sales_lifecycle.rs`: `earn_total = base_total_minor when > 0`), so an
/// unproven base total mints redeemable points. The shipped payment screen
/// always sends all three, and the sync appliers never replay these columns, so
/// refusing changes no working path.
///
/// Exponents matter: minor units are per-currency, so a USD base (exp 2) and an
/// IDR sale (exp 0) differ by 10^2. `rate` is millionths of sale units per base
/// unit, so `base = sale * 10^(exp_base - exp_sale) * 1e6 / rate`.
pub fn validate_tender_currency_metadata(sale: &Sale) -> Result<(), ValidationError> {
    let present = u8::from(sale.base_currency.is_some())
        + u8::from(sale.base_total_minor.is_some())
        + u8::from(sale.tender_rate_millionths.is_some());
    if present != 0 && present != 3 {
        return Err(ValidationError {
            field: "tender_rate_millionths",
            message: "a base-currency conversion must carry all three of base_currency, \
                      base_total_minor and tender_rate_millionths"
                .into(),
        });
    }
    let (Some(base_currency), Some(base_total), Some(rate)) = (
        sale.base_currency.as_deref(),
        sale.base_total_minor,
        sale.tender_rate_millionths,
    ) else {
        return Ok(());
    };

    let base: Currency = base_currency.parse().map_err(|e| ValidationError {
        field: "base_currency",
        message: format!("not an ISO-4217 code: {e}"),
    })?;
    if rate <= 0 {
        return Err(ValidationError {
            field: "tender_rate_millionths",
            message: format!("rate must be strictly positive, got {rate}"),
        });
    }

    // Scale by the exponent gap in i128: a 10^3 gap times a 1e6 rate times a
    // large total would overflow i64 long before it overflowed i128.
    let exponent_gap =
        i64::from(base.minor_unit_exponent()) - i64::from(sale.currency.minor_unit_exponent());
    let mut numerator = i128::from(sale.total.minor_units) * 1_000_000;
    if exponent_gap >= 0 {
        numerator *= 10_i128.pow(u32::try_from(exponent_gap).unwrap_or(0));
    } else {
        numerator /= 10_i128.pow(u32::try_from(-exponent_gap).unwrap_or(0));
    }
    let denominator = i128::from(rate);
    let expected = (numerator + denominator / 2) / denominator;
    let diff = (i128::from(base_total) - expected).abs();
    if diff > 1 {
        return Err(ValidationError {
            field: "base_total_minor",
            message: format!(
                "base total {base_total} does not match sale total {} minor in {} at rate {rate} (expected {expected})",
                sale.total.minor_units, sale.currency
            ),
        });
    }
    Ok(())
}

#[cfg(test)]
#[path = "sales_tests.rs"]
mod tests;
