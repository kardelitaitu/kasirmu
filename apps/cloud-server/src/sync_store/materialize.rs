//! ARCH-01 slice 0+1: queued-sale payload contract + pure re-derive validator.
//!
//! Types and validation only — NO dispatch wiring. Nothing in the push path
//! calls this module yet; slice 3 (drain dispatch inside the push
//! transaction) is post-freeze and sequenced after the G3 envelope shape
//! settles. Landing the contract first pins the producer shape so slice 3
//! cannot silently drift from what terminals actually queue.
//!
//! # Producer shape (pinned by the fixture tests)
//!
//! Both `complete_sale` writers — the settlement outbox
//! (`crates/kasirmu-core/src/db/offline/enqueue.rs::enqueue_sale_outbox_in_tx`)
//! and `SaleSyncEnqueuer` (`platform/startup/src/event_handlers.rs`) — emit
//! exactly: `sale_id`, `total_minor`, `currency`, `customer_id` (nullable,
//! key always present), `line_items[{sku, qty, unit_price_minor, tax_minor,
//! tax_rate_id}]`, plus `market_profile` only when a profile resolves (and
//! JSON `null` if serializing it somehow fails). `refund_sale` and
//! `void_sale` shapes are pinned the same way below.
//!
//! The payload is THIN: no subtotal/tax_total, discount, tip/service,
//! payment method, tendered amount, user, or sale `created_at`. That is
//! why [`rederive_sale_totals`] applies a range rule to legacy payloads
//! instead of exact equality (see its docs).
//!
//! # Strictness discipline
//!
//! Producer-always-sent fields are required — no `#[serde(default)]` — the
//! same refusal discipline as the sync appliers: a payload that lost a key
//! is malformed and must fail deserialization, never deserialize into a
//! plausible zero/empty value that materializes as a wrong sale. Unknown
//! fields are deliberately TOLERATED (no `deny_unknown_fields`): additive
//! producer enrichment must not break an older cloud, per the G3 rule that
//! a breaking change gets a new action name. The fixture tests pin the
//! exact current key sets, so drift is caught in CI, not in production.
//!
//! # Enrichment design (D-A(ii), ruled ADR-79 2026-12-25 — NOT yet implemented)
//!
//! Recommended slice-1 completion: enrich the producer payload additively
//! with `subtotal_minor`, `tax_total_minor`, `discount_minor`,
//! `tip_minor`, `service_minor`, `payment_method`, and the sale's
//! `created_at` (the queue row's `created_at` is restamped for delivery
//! and must never be used as sale time for day-bucketing). Enriched
//! payloads then re-derive EXACTLY (`total == subtotal + tax - discount +
//! tip + service`, refuse any mismatch); legacy thin payloads keep the
//! range rule below with the reason recorded. Producer enrichment is one
//! enqueue change but touches core lanes, so it producer enrichment is post-freeze (slices 2–4).

use foundation::Currency;
use serde::{Deserialize, Deserializer};

/// Deserialize a nullable field whose KEY must be present: `null` is a
/// value the producer sends, a missing key is a malformed payload.
/// (Without this, serde treats a missing `Option` field as `None`.)
fn required_option<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    Option::<String>::deserialize(deserializer)
}

/// `complete_sale` queue payload, exactly as both producers emit it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct CompleteSalePayload {
    /// Sale identity; also the materializer's idempotency key (slice 3).
    pub(crate) sale_id: String,
    /// Grand total in minor units, as settled on the terminal.
    pub(crate) total_minor: i64,
    /// ISO-4217 code as emitted; canonicalized by the validator.
    pub(crate) currency: String,
    /// Nullable, but the key is always present — required, no default.
    #[serde(deserialize_with = "required_option")]
    pub(crate) customer_id: Option<String>,
    /// Sale lines; an explicitly empty array is a legitimate zero-line sale.
    pub(crate) line_items: Vec<CompleteSaleLine>,
    /// Present only when a market profile resolves; `null` if the producer
    /// failed to serialize it. The one field allowed a default, because
    /// the producer genuinely omits it.
    #[serde(default)]
    pub(crate) market_profile: Option<MarketProfilePayload>,
}

/// One `complete_sale` line item (five keys, all always sent).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct CompleteSaleLine {
    /// Product SKU at time of sale.
    pub(crate) sku: String,
    /// Quantity sold (≥ 1 in anything the producer emits).
    pub(crate) qty: i64,
    /// Unit price in minor units.
    pub(crate) unit_price_minor: i64,
    /// Line tax in minor units (0 when untaxed; key always present).
    pub(crate) tax_minor: i64,
    /// Nullable, but the key is always present — required, no default.
    #[serde(deserialize_with = "required_option")]
    pub(crate) tax_rate_id: Option<String>,
}

/// The `market_profile` object: `ActiveMarketProfile` serialized verbatim
/// (`crates/kasirmu-core/src/regional.rs`). Unknown keys tolerated so
/// legacy payloads carrying the removed `statutory_rounding` declaration
/// still parse, exactly as the core reader allows.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct MarketProfilePayload {
    /// Location the profile was resolved for.
    pub(crate) location_id: String,
    /// Legal entity owning the location (may be empty when unlinked).
    pub(crate) legal_entity_id: String,
    /// ISO-3166 alpha-2 country code.
    pub(crate) country_code: String,
    /// ISO-4217 currency code.
    pub(crate) currency: String,
    /// BCP-47 locale tag.
    pub(crate) default_locale: String,
    /// IANA timezone — the store-local day-bucket source (slice 4).
    pub(crate) timezone: String,
    /// Tax regime descriptor (e.g. `PB1`, `PPN`, `NONE`).
    pub(crate) tax_regime: String,
    /// Tender `rail_code` whitelist in precedence order.
    pub(crate) enabled_payment_rails: Vec<String>,
}

/// `refund_sale` queue payload, exactly as
/// `enqueue_refund_outbox_in_tx` emits it (rich, unlike `complete_sale`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct RefundSalePayload {
    /// Refund identity; the idempotency key for the refund arm.
    pub(crate) id: String,
    /// Original sale this refund nets against.
    pub(crate) sale_id: String,
    /// Total refunded in minor units.
    pub(crate) total_minor: i64,
    /// ISO-4217 code.
    pub(crate) currency: String,
    /// Refund reason.
    pub(crate) reason: String,
    /// Internal note (may be empty; key always present).
    pub(crate) note: String,
    /// Staff user who processed the refund.
    pub(crate) processed_by: String,
    /// ISO-8601 creation timestamp.
    pub(crate) created_at: String,
    /// Refunded lines.
    pub(crate) lines: Vec<RefundSaleLine>,
}

/// One `refund_sale` line (eight keys, all always sent).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct RefundSaleLine {
    /// Refund line identity.
    pub(crate) id: String,
    /// Original sale line this refunds.
    pub(crate) sale_line_id: String,
    /// Product SKU.
    pub(crate) sku: String,
    /// Quantity refunded.
    pub(crate) qty: i64,
    /// Unit price in minor units.
    pub(crate) unit_minor: i64,
    /// Line total in minor units.
    pub(crate) line_minor: i64,
    /// ISO-4217 code; must match the header currency (checked in slice 3).
    pub(crate) currency: String,
    /// ISO-8601 creation timestamp.
    pub(crate) created_at: String,
}

/// `void_sale` queue payload: the sale id is the whole effect.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct VoidSalePayload {
    /// Sale whose status flips to void.
    pub(crate) sale_id: String,
}

/// Totals re-derived from a `complete_sale` payload's lines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DerivedTotals {
    /// Canonical (uppercase) currency the amounts are denominated in.
    pub(crate) currency: Currency,
    /// Σ qty × unit_price_minor over all lines.
    pub(crate) subtotal_minor: i64,
    /// Σ tax_minor over all lines.
    pub(crate) tax_total_minor: i64,
    /// subtotal + tax: the ceiling a legacy thin payload's total may reach.
    pub(crate) gross_minor: i64,
    /// Per-line qty × unit_price_minor, in payload order.
    pub(crate) line_totals_minor: Vec<i64>,
}

/// Why a `complete_sale` payload cannot be materialized. Every variant is
/// a verdict on the ITEM (reject it alone, siblings unaffected) — never a
/// store failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RederiveError {
    /// Currency is not a 3-letter ISO-4217 code.
    InvalidCurrency(String),
    /// Sale id is empty/blank; it is the idempotency key, so it must exist.
    BlankSaleId,
    /// A line has qty ≤ 0 (producer emits ≥ 1; zero hides a lost key).
    NonPositiveQty {
        /// Index of the offending line.
        line: usize,
        /// The offending quantity.
        qty: i64,
    },
    /// A money field is negative.
    NegativeAmount {
        /// Which field (`total_minor`, `unit_price_minor`, `tax_minor`).
        field: &'static str,
        /// Line index, when the field is per-line.
        line: Option<usize>,
        /// The offending value.
        value: i64,
    },
    /// Checked arithmetic overflowed i64 minor units.
    Overflow,
    /// Legacy range rule: total exceeds subtotal + tax. Discount can only
    /// lower a total and tip/service are unobservable in a thin payload,
    /// so a total ABOVE gross is unprovable money and refused. (Once D-A
    /// enrichment lands, enriched payloads get exact equality instead.)
    TotalExceedsGross {
        /// Payload `total_minor`.
        total_minor: i64,
        /// Re-derived subtotal + tax.
        gross_minor: i64,
    },
}

impl std::fmt::Display for RederiveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidCurrency(code) => write!(f, "invalid currency code {code:?}"),
            Self::BlankSaleId => f.write_str("blank sale_id"),
            Self::NonPositiveQty { line, qty } => {
                write!(f, "line {line} has non-positive qty {qty}")
            }
            Self::NegativeAmount { field, line, value } => match line {
                Some(line) => write!(f, "line {line} {field} is negative ({value})"),
                None => write!(f, "{field} is negative ({value})"),
            },
            Self::Overflow => f.write_str("minor-unit arithmetic overflow"),
            Self::TotalExceedsGross {
                total_minor,
                gross_minor,
            } => write!(
                f,
                "total_minor {total_minor} exceeds re-derived subtotal+tax {gross_minor}"
            ),
        }
    }
}

impl std::error::Error for RederiveError {}

/// Re-derive a `complete_sale` payload's totals from its lines and refuse
/// anything unprovable (G1#10, legacy thin-payload form).
///
/// Rules: currency must parse as ISO-4217 (canonicalized uppercase);
/// `sale_id` non-blank; every qty > 0; no negative money anywhere;
/// checked arithmetic throughout; and the legacy range rule
/// `0 ≤ total_minor ≤ subtotal + tax`. Exact equality is NOT required:
/// discount/tip/service are absent from the thin payload, so a discounted
/// sale legitimately totals below gross, and refusing it would dead-letter
/// real revenue. A total above gross, however, claims money no line
/// accounts for and is refused. D-A enrichment (module docs) upgrades
/// enriched payloads to exact re-derivation.
pub(crate) fn rederive_sale_totals(
    payload: &CompleteSalePayload,
) -> Result<DerivedTotals, RederiveError> {
    let currency: Currency = payload
        .currency
        .parse()
        .map_err(|_| RederiveError::InvalidCurrency(payload.currency.clone()))?;
    if payload.sale_id.trim().is_empty() {
        return Err(RederiveError::BlankSaleId);
    }
    if payload.total_minor < 0 {
        return Err(RederiveError::NegativeAmount {
            field: "total_minor",
            line: None,
            value: payload.total_minor,
        });
    }

    let mut subtotal_minor: i64 = 0;
    let mut tax_total_minor: i64 = 0;
    let mut line_totals_minor = Vec::with_capacity(payload.line_items.len());
    for (line, item) in payload.line_items.iter().enumerate() {
        if item.qty <= 0 {
            return Err(RederiveError::NonPositiveQty {
                line,
                qty: item.qty,
            });
        }
        if item.unit_price_minor < 0 {
            return Err(RederiveError::NegativeAmount {
                field: "unit_price_minor",
                line: Some(line),
                value: item.unit_price_minor,
            });
        }
        if item.tax_minor < 0 {
            return Err(RederiveError::NegativeAmount {
                field: "tax_minor",
                line: Some(line),
                value: item.tax_minor,
            });
        }
        let line_total = item
            .qty
            .checked_mul(item.unit_price_minor)
            .ok_or(RederiveError::Overflow)?;
        subtotal_minor = subtotal_minor
            .checked_add(line_total)
            .ok_or(RederiveError::Overflow)?;
        tax_total_minor = tax_total_minor
            .checked_add(item.tax_minor)
            .ok_or(RederiveError::Overflow)?;
        line_totals_minor.push(line_total);
    }

    let gross_minor = subtotal_minor
        .checked_add(tax_total_minor)
        .ok_or(RederiveError::Overflow)?;
    if payload.total_minor > gross_minor {
        return Err(RederiveError::TotalExceedsGross {
            total_minor: payload.total_minor,
            gross_minor,
        });
    }

    Ok(DerivedTotals {
        currency,
        subtotal_minor,
        tax_total_minor,
        gross_minor,
        line_totals_minor,
    })
}

#[cfg(test)]
#[path = "materialize_tests.rs"]
mod tests;
