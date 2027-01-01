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
//! The settlement outbox
//! (`crates/kasirmu-core/src/db/offline/enqueue.rs::enqueue_sale_outbox_in_tx`,
//! payload built by `Sale::complete_sale_sync_payload` in foundation)
//! emits the ENRICHED shape (ARCH-01 D-A): `sale_id`, `total_minor`,
//! `currency`, `customer_id` (nullable, key always present),
//! `payment_method` (nullable, key always present), the sale's own
//! `created_at`, `line_items[{sku, qty, unit_price_minor, tax_minor,
//! tax_rate_id}]`, plus `market_profile` only when a profile resolves
//! (and JSON `null` if serializing it somehow fails). When the sale's
//! fields prove the money identity it also emits the all-or-none money
//! block `subtotal_minor` / `tax_total_minor` / `discount_minor` /
//! `tip_minor` / `service_minor`. `SaleSyncEnqueuer`
//! (`platform/startup/src/event_handlers.rs`, the legacy lane) and
//! already-queued rows still emit the THIN shape — none of the enriched
//! keys — so every enriched field is optional-on-wire and legacy
//! payloads keep parsing. `refund_sale` and `void_sale` shapes are
//! pinned the same way below.
//!
//! `discount_minor` is the residual reduction
//! `subtotal + tax + tip + service - total`: cart and promotion
//! discounts plus any inclusive tax already embedded in the subtotal
//! (exclusive tax is added on top of the total, inclusive tax is not,
//! and the terminal's `Sale` records no split). It is the only discount
//! figure provable at enqueue time, and defining it as the residual is
//! what makes the enriched identity exact for every real sale instead
//! of refusing inclusive-tax sales at the drain.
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
//! # Enrichment (D-A(ii), ruled ADR-79 2026-12-25 — implemented)
//!
//! Enriched payloads re-derive EXACTLY (`total == subtotal + tax -
//! discount + tip + service`, refuse any mismatch, a partial money
//! block, a negative component, or a `tax_total_minor` that disagrees
//! with the lines); legacy thin payloads keep the range rule below
//! with the reason recorded. The sale's `created_at` rides along
//! because the queue row's `created_at` is restamped for delivery and
//! must never be used as sale time for day-bucketing.

//! # Locations (quota materialize)
//!
//! `location.created` / `location.updated` / `location.deleted` carry a
//! [`LocationPayload`] (the terminal `LocationProfile` shape). The cloud
//! copy exists so the quota detector can count locations per tenant; it
//! is deliberately NOT a faithful replica: the cloud id is namespaced
//! `{tenant_id}:{location_id}` (the schema PK is `id` alone and every
//! tenant's primary is `"default"`), `is_primary` is forced `0` (the
//! primary index is global), and `legal_entity_id` / `index_id` /
//! `ticket_prefix` are omitted (tenant-unique / FK columns whose cloud
//! identity translation is not claimed). `tenant_id` always comes from
//! the authenticated caller — a payload `tenant_id` is an unknown field
//! and is ignored, never trusted. A malformed location payload is a
//! per-item terminal `Rejected` verdict (see `sync_store::push_batch`):
//! it can never become valid on retry, so an `Err` (500, keep pending)
//! would poison the page forever, and storing it would relay a payload
//! no peer can apply.

use foundation::Currency;
use foundation::identity::{classify_identity, trimmed_identity};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Deserializer, Serialize};

/// Deserialize a nullable field whose KEY must be present: `null` is a
/// value the producer sends, a missing key is a malformed payload.
/// (Without this, serde treats a missing `Option` field as `None`.)
fn required_option<'de, D>(deserializer: D) -> Result<Option<String>, D::Error>
where
    D: Deserializer<'de>,
{
    Option::<String>::deserialize(deserializer)
}

/// `complete_sale` queue payload: enriched from the settlement outbox,
/// thin from the legacy lane / already-queued rows (module docs).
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
    /// failed to serialize it. Allowed a default, because the producer
    /// genuinely omits it.
    #[serde(default)]
    pub(crate) market_profile: Option<MarketProfilePayload>,
    /// Enriched money block (ARCH-01 D-A), all-or-none: present together
    /// from the settlement outbox when the sale proves the identity,
    /// absent together on legacy thin payloads. Each is optional-on-wire
    /// for exactly that reason; a partial block is refused by
    /// [`rederive_sale_totals`], never downgraded to the range rule.
    #[serde(default)]
    pub(crate) subtotal_minor: Option<i64>,
    /// Σ line tax as settled; cross-checked against the lines.
    #[serde(default)]
    pub(crate) tax_total_minor: Option<i64>,
    /// Residual reduction (module docs), never negative when emitted.
    #[serde(default)]
    pub(crate) discount_minor: Option<i64>,
    /// Tip collected at checkout.
    #[serde(default)]
    pub(crate) tip_minor: Option<i64>,
    /// Service charge collected at checkout (`service_charge_minor` on
    /// the terminal's `Sale`).
    #[serde(default)]
    pub(crate) service_minor: Option<i64>,
    /// Tender method as stamped on the sale; `null` when unstamped,
    /// absent on legacy thin payloads.
    #[serde(default)]
    pub(crate) payment_method: Option<String>,
    /// The SALE's creation timestamp — the day-bucket source. Absent on
    /// legacy thin payloads, whose queue-row timestamp must not be
    /// substituted for it.
    #[serde(default)]
    pub(crate) created_at: Option<String>,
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
    /// Sale id is empty or bears whitespace/control characters; it
    /// is the idempotency key verbatim, so a padded id would
    /// materialize beside (or miss) the real sale instead of naming
    /// it.
    BlankSaleId,
    /// An identity (`customer_id`, `market_profile.location_id`, a
    /// refund `id` / `processed_by`, or a refund line's `id` /
    /// `sale_line_id`) is
    /// empty or bears whitespace/control characters; each is stored
    /// or matched verbatim, so a padded id would materialize beside
    /// (or miss) the real customer, location, refund, line, or sale
    /// line instead of naming it.
    InvalidIdentity {
        /// Which identity field (e.g. `customer_id`, `lines.id`).
        field: &'static str,
        /// Line index, when the identity is per-line.
        line: Option<usize>,
    },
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
    /// so a total ABOVE gross is unprovable money and refused. Enriched
    /// payloads get exact equality instead ([`Self::TotalMismatch`]).
    TotalExceedsGross {
        /// Payload `total_minor`.
        total_minor: i64,
        /// Re-derived subtotal + tax.
        gross_minor: i64,
    },
    /// Some but not all of the enriched money block is present. The
    /// producer emits it all-or-none, so a partial block is malformed —
    /// refused, never downgraded to the legacy range rule.
    PartialEnrichment,
    /// Enriched exact rule: `total_minor` does not equal
    /// `subtotal + tax - discount + tip + service`.
    TotalMismatch {
        /// Payload `total_minor`.
        total_minor: i64,
        /// The total the enriched block re-derives.
        expected_minor: i64,
    },
    /// Enriched `tax_total_minor` disagrees with Σ line `tax_minor`:
    /// the payload contradicts itself about the tax collected.
    TaxTotalMismatch {
        /// Payload `tax_total_minor`.
        tax_total_minor: i64,
        /// Σ line `tax_minor`.
        lines_tax_minor: i64,
    },
    /// An enriched string field is present but blank (`created_at` /
    /// `payment_method`): a blank day-bucket source or tender name is
    /// malformed, not a value to materialize.
    BlankEnrichedField(&'static str),
    /// A creation stamp does not parse or is out of bounds
    /// (pre-floor / beyond the future skew tolerance). The sale
    /// stamp is the day-bucket source and the refund stamp orders
    /// the netting; a garbage or far-future one materializes the
    /// money into a day that does not exist.
    InvalidTimestamp {
        /// Which stamp field (e.g. `created_at`, `lines.created_at`).
        field: &'static str,
        /// Line index, when the stamp is per-line.
        line: Option<usize>,
    },
}

impl std::fmt::Display for RederiveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidCurrency(code) => write!(f, "invalid currency code {code:?}"),
            Self::BlankSaleId => f.write_str("sale_id must be non-blank without whitespace"),
            Self::InvalidIdentity { field, line } => match line {
                Some(line) => {
                    write!(
                        f,
                        "line {line} {field} must be non-blank without whitespace or control characters"
                    )
                }
                None => write!(
                    f,
                    "{field} must be non-blank without whitespace or control characters"
                ),
            },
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
            Self::PartialEnrichment => f.write_str("partial enriched money block (all-or-none)"),
            Self::TotalMismatch {
                total_minor,
                expected_minor,
            } => write!(
                f,
                "total_minor {total_minor} != subtotal+tax-discount+tip+service {expected_minor}"
            ),
            Self::TaxTotalMismatch {
                tax_total_minor,
                lines_tax_minor,
            } => write!(
                f,
                "tax_total_minor {tax_total_minor} != sum of line tax_minor {lines_tax_minor}"
            ),
            Self::BlankEnrichedField(field) => write!(f, "blank {field}"),
            Self::InvalidTimestamp { field, line } => match line {
                Some(line) => write!(f, "line {line} {field} is not a bounded RFC 3339 timestamp"),
                None => write!(f, "{field} is not a bounded RFC 3339 timestamp"),
            },
        }
    }
}

impl std::error::Error for RederiveError {}

/// The sale identity rule, shared by the complete/refund/void arms:
/// non-blank and free of whitespace and control characters, never
/// trimmed into a sale the payload did not name (same rule as QRIS
/// sale and location identities). The id reaches the materializer
/// verbatim as the idempotency / netting / status-flip key, so
/// `" sale-1 "` would materialize a second sale beside `sale-1`, net
/// a refund against a phantom, or void nothing while reporting
/// success. The classification is the foundation identity seam's;
/// only the error variant is this module's.
fn check_sale_id(sale_id: &str) -> Result<(), RederiveError> {
    classify_identity(sale_id).map_err(|_fault| RederiveError::BlankSaleId)
}

/// The shared identity rule for every non-sale identity the
/// materializer stores or matches verbatim (`customer_id`,
/// `market_profile.location_id`, the refund's own id /
/// `processed_by` and each
/// line's `id` / `sale_line_id`): non-blank and free of whitespace
/// and control characters, never trimmed into an identity the
/// payload did not name. No producer pads or embeds a control in an
/// identity it minted, so such a spelling can never exact-match the
/// row it almost names — a padded customer id links the sale to a
/// phantom customer, a padded profile location buckets it under a
/// location that does not exist, and a padded refund/line id
/// materializes beside (or misses) the real row.
fn check_identity(field: &'static str, line: Option<usize>, id: &str) -> Result<(), RederiveError> {
    // The classification is the foundation identity seam's; only the
    // field/line context is this module's to attach.
    classify_identity(id).map_err(|_fault| RederiveError::InvalidIdentity { field, line })
}

/// Validate a parsed [`RefundSalePayload`] before materialize. Today
/// this is the identity rules ([`check_sale_id`] plus
/// [`check_identity`] over the refund, `processed_by`, and line ids);
/// money/line re-derivation lands with the slice-3 dispatch wiring
/// and belongs here, so no caller can materialize a refund this
/// seat refused.
pub(crate) fn validate_refund_sale_payload(
    payload: &RefundSalePayload,
) -> Result<(), RederiveError> {
    check_sale_id(&payload.sale_id)?;
    check_identity("id", None, &payload.id)?;
    check_identity("processed_by", None, &payload.processed_by)?;
    check_materialize_stamp("created_at", None, &payload.created_at)?;
    for (line, item) in payload.lines.iter().enumerate() {
        check_identity("lines.id", Some(line), &item.id)?;
        check_identity("lines.sale_line_id", Some(line), &item.sale_line_id)?;
        check_materialize_stamp("lines.created_at", Some(line), &item.created_at)?;
    }
    Ok(())
}

/// One materialize stamp, bounded by the shared seam.
fn check_materialize_stamp(
    field: &'static str,
    line: Option<usize>,
    stamp: &str,
) -> Result<(), RederiveError> {
    foundation::timestamp::bounded_stamp(stamp)
        .map_err(|_| RederiveError::InvalidTimestamp { field, line })?;
    Ok(())
}

/// Validate a parsed [`VoidSalePayload`] before materialize: the
/// sale id is the whole effect, so the identity rule is the whole
/// validation.
pub(crate) fn validate_void_sale_payload(payload: &VoidSalePayload) -> Result<(), RederiveError> {
    check_sale_id(&payload.sale_id)
}

/// Re-derive a `complete_sale` payload's totals from its lines and refuse
/// anything unprovable (G1#10).
///
/// Rules: currency must parse as ISO-4217 (canonicalized uppercase);
/// `sale_id` a clean identity ([`check_sale_id`]); a
/// present `customer_id` / `market_profile.location_id` a clean
/// identity ([`check_identity`]; `null` customer and absent/null
/// profile stay legitimate); every
/// qty > 0; no negative money anywhere;
/// checked arithmetic throughout. Then, by shape:
///
/// - Enriched (money block present, ARCH-01 D-A): EXACT re-derivation —
///   `total == subtotal + tax_total - discount + tip + service`, and
///   `tax_total` must equal Σ line tax. The legacy range rule does NOT
///   also apply: tip/service legitimately carry a total above gross,
///   which is the very sale the thin shape could not prove. The
///   enriched `subtotal` is deliberately NOT cross-checked against
///   Σ qty × unit_price: a price-overridden line settles at its
///   overridden total while the payload line carries the list unit
///   price, so the two legitimately differ.
/// - Legacy thin (no money block): the range rule
///   `0 ≤ total_minor ≤ subtotal + tax`. Exact equality cannot be
///   required: discount/tip/service are absent, so a discounted sale
///   legitimately totals below gross, and refusing it would dead-letter
///   real revenue. A total above gross, however, claims money no line
///   accounts for and is refused.
/// - Partial money block: refused outright, never downgraded.
pub(crate) fn rederive_sale_totals(
    payload: &CompleteSalePayload,
) -> Result<DerivedTotals, RederiveError> {
    let currency: Currency = payload
        .currency
        .parse()
        .map_err(|_| RederiveError::InvalidCurrency(payload.currency.clone()))?;
    check_sale_id(&payload.sale_id)?;
    if let Some(customer_id) = &payload.customer_id {
        check_identity("customer_id", None, customer_id)?;
    }
    if let Some(profile) = &payload.market_profile {
        check_identity("market_profile.location_id", None, &profile.location_id)?;
    }
    if payload.total_minor < 0 {
        return Err(RederiveError::NegativeAmount {
            field: "total_minor",
            line: None,
            value: payload.total_minor,
        });
    }
    for (field, value) in [
        ("created_at", &payload.created_at),
        ("payment_method", &payload.payment_method),
    ] {
        if value.as_deref().is_some_and(|v| v.trim().is_empty()) {
            return Err(RederiveError::BlankEnrichedField(field));
        }
    }
    // Present sale stamp must bound: it is the day-bucket source,
    // and the queue row's restamped envelope must never substitute.
    if let Some(created_at) = &payload.created_at {
        check_materialize_stamp("created_at", None, created_at)?;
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

    let money_block = [
        ("subtotal_minor", payload.subtotal_minor),
        ("tax_total_minor", payload.tax_total_minor),
        ("discount_minor", payload.discount_minor),
        ("tip_minor", payload.tip_minor),
        ("service_minor", payload.service_minor),
    ];
    if money_block.iter().any(|(_, v)| v.is_some()) {
        // Enriched: exact re-derivation replaces the range rule.
        let mut values = [0_i64; 5];
        for (slot, (field, value)) in values.iter_mut().zip(money_block) {
            let value = value.ok_or(RederiveError::PartialEnrichment)?;
            if value < 0 {
                return Err(RederiveError::NegativeAmount {
                    field,
                    line: None,
                    value,
                });
            }
            *slot = value;
        }
        let [subtotal, tax_total, discount, tip, service] = values;
        if tax_total != tax_total_minor {
            return Err(RederiveError::TaxTotalMismatch {
                tax_total_minor: tax_total,
                lines_tax_minor: tax_total_minor,
            });
        }
        let expected_minor = subtotal
            .checked_add(tax_total)
            .and_then(|v| v.checked_sub(discount))
            .and_then(|v| v.checked_add(tip))
            .and_then(|v| v.checked_add(service))
            .ok_or(RederiveError::Overflow)?;
        if payload.total_minor != expected_minor {
            return Err(RederiveError::TotalMismatch {
                total_minor: payload.total_minor,
                expected_minor,
            });
        }
    } else if payload.total_minor > gross_minor {
        // Legacy thin: range rule, unchanged.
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

// ── Location payload contract (quota materialize) ────────────────────────

/// `location.created` / `location.updated` queue payload: the terminal
/// `LocationProfile` shape (`id`, `name`, `address`, `tax_id`,
/// `currency`, `timezone`, `is_primary`, `created_at`, `updated_at`).
///
/// Strictness follows the module discipline: `id` (alias `location_id`),
/// `name` and `updated_at` are required — they are the identity, the
/// display value and the monotonic guard, and a payload that lost one
/// must fail rather than materialize a plausible blank. The remaining
/// profile fields are optional-on-wire with schema defaults, because
/// the cloud copy only needs quota-count fidelity plus a recognisable
/// row. Unknown fields (including a spoofed `tenant_id`,
/// `legal_entity_id`, `index_id`, `ticket_prefix`) are tolerated and
/// ignored: additive producer enrichment must not break an older cloud,
/// and tenant identity is never read from the payload.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct LocationPayload {
    /// Terminal location id (`"default"` for the primary). Namespaced
    /// with the authenticated tenant before it reaches the cloud table.
    #[serde(alias = "location_id")]
    pub(crate) id: String,
    /// Display name.
    pub(crate) name: String,
    /// Street address; absent/null materializes as `''`.
    #[serde(default)]
    pub(crate) address: Option<String>,
    /// Tax / VAT registration number; absent/null materializes as `''`.
    #[serde(default)]
    pub(crate) tax_id: Option<String>,
    /// ISO-4217 code; absent/null materializes as the schema default.
    #[serde(default)]
    pub(crate) currency: Option<String>,
    /// IANA timezone; absent/null materializes as the schema default.
    #[serde(default)]
    pub(crate) timezone: Option<String>,
    /// BCP-47 locale; absent/null materializes as `''`.
    #[serde(default)]
    pub(crate) locale: Option<String>,
    /// Producer primary flag. Parsed for contract fidelity, deliberately
    /// NOT materialized: the cloud copy forces `is_primary = 0` because
    /// `idx_locations_primary` is global across tenants.
    #[serde(default, deserialize_with = "bool_or_int_option")]
    pub(crate) is_primary: Option<bool>,
    /// Creation timestamp; absent/null falls back to `updated_at`.
    #[serde(default)]
    pub(crate) created_at: Option<String>,
    /// Last-update timestamp: the monotonic guard. A strictly older
    /// update never regresses the materialized row.
    pub(crate) updated_at: String,
}

/// `location.deleted` queue payload: identity, plus the delete's
/// `updated_at` when the producer stamps one. A stamped delete older
/// than the stored row is stale and does not remove it; an unstamped
/// delete is unconditional (the producer gave no clock to guard with).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct LocationDeletedPayload {
    /// Terminal location id being deleted.
    #[serde(alias = "location_id")]
    pub(crate) id: String,
    /// Delete timestamp, when present.
    #[serde(default)]
    pub(crate) updated_at: Option<String>,
}

/// Accept `true`/`false` and the exact SQLite 0/1 spelling of a
/// boolean flag. Sync ingest refuses any other integer by name
/// (`is_primary`, the one field using this door): a peer sending 2/-1
/// is corrupt or speaking a newer contract, and silently coercing it
/// to true would materialize a primary flag the producer never set.
fn bool_or_int_option<'de, D>(deserializer: D) -> Result<Option<bool>, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum BoolOrInt {
        Bool(bool),
        Int(i64),
    }
    match Option::<BoolOrInt>::deserialize(deserializer)? {
        None => Ok(None),
        Some(BoolOrInt::Bool(b)) => Ok(Some(b)),
        Some(BoolOrInt::Int(0)) => Ok(Some(false)),
        Some(BoolOrInt::Int(1)) => Ok(Some(true)),
        Some(BoolOrInt::Int(n)) => Err(serde::de::Error::custom(format!(
            "is_primary: expected boolean 0 or 1, got {n}"
        ))),
    }
}

/// Why a location payload cannot be materialized. Like
/// [`RederiveError`], every variant is a verdict on the ITEM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LocationPayloadError {
    /// The payload is not the JSON shape the contract requires.
    Malformed(String),
    /// A required string field is present but blank.
    BlankField(&'static str),
    /// The location id is empty or bears whitespace/control
    /// characters: the cloud row id is `{tenant}:{id}` verbatim, so a
    /// padded id would materialize a second row beside the real
    /// location (double-counting quota) and a padded delete would
    /// miss the real row.
    InvalidId,
    /// A timestamp field does not parse as RFC 3339, or is out of
    /// bounds (pre-floor / beyond the future skew tolerance): a
    /// far-future `updated_at` would win the monotonic guard
    /// against every legitimate later write, forever.
    InvalidTimestamp(&'static str),
    /// `created_at` is after `updated_at`: the row contradicts
    /// itself about its own lifetime.
    CreatedAfterUpdated,
    /// `currency` is present but not a 3-letter ISO-4217 code.
    InvalidCurrency(String),
}

impl std::fmt::Display for LocationPayloadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Malformed(e) => write!(f, "malformed location payload: {e}"),
            Self::BlankField(field) => write!(f, "blank location {field}"),
            Self::InvalidId => f.write_str("location id must be non-blank without whitespace"),
            Self::InvalidTimestamp(field) => {
                write!(f, "location {field} is not a bounded RFC 3339 timestamp")
            }
            Self::CreatedAfterUpdated => f.write_str("location created_at is after updated_at"),
            Self::InvalidCurrency(code) => write!(f, "invalid location currency {code:?}"),
        }
    }
}

impl std::error::Error for LocationPayloadError {}

/// Canonical UTC millisecond rendering, so the SQL text comparison in
/// the monotonic guard is a time comparison for every accepted stamp
/// (offsets and fractional precision cannot misorder it).
fn normalize_stamp(stamp: &str) -> String {
    foundation::timestamp::normalize_stamp(stamp).unwrap_or_else(|| stamp.to_owned())
}

fn check_stamp(field: &'static str, stamp: &str) -> Result<(), LocationPayloadError> {
    if stamp.trim().is_empty() {
        return Err(LocationPayloadError::BlankField(field));
    }
    foundation::timestamp::bounded_stamp(stamp)
        .map_err(|_| LocationPayloadError::InvalidTimestamp(field))?;
    Ok(())
}

/// The location identity rule, shared by upsert and delete:
/// non-blank and free of whitespace and control characters, never
/// trimmed into a location the payload did not name (same rule as
/// QRIS sale identities). The classification is the foundation
/// identity seam's; only the error variant is this module's.
fn check_location_id(id: &str) -> Result<(), LocationPayloadError> {
    classify_identity(id).map_err(|_fault| LocationPayloadError::InvalidId)
}

/// Validate a parsed [`LocationPayload`]: clean identity, non-blank
/// name, parseable stamps, and a real currency when claimed. The
/// name/currency presence verdicts are the foundation identity
/// seam's blank-is-absent rule, used as presence tests only: a
/// padded display name is stored verbatim, and a blank currency is
/// the legacy spelling of "unset" (the caller materializes the
/// default), while a claimed currency must still parse.
pub(crate) fn validate_location_payload(
    payload: &LocationPayload,
) -> Result<(), LocationPayloadError> {
    check_location_id(&payload.id)?;
    if trimmed_identity(Some(payload.name.clone())).is_none() {
        return Err(LocationPayloadError::BlankField("name"));
    }
    check_stamp("updated_at", &payload.updated_at)?;
    if let Some(created_at) = &payload.created_at {
        check_stamp("created_at", created_at)?;
        // Both stamps bounded above, so both parse; compare the
        // instants, not the spellings (offsets misorder as text).
        let created = foundation::timestamp::parse_stamp(created_at);
        let updated = foundation::timestamp::parse_stamp(&payload.updated_at);
        if let (Some(created), Some(updated)) = (created, updated)
            && created > updated
        {
            return Err(LocationPayloadError::CreatedAfterUpdated);
        }
    }
    if let Some(currency) = &payload.currency
        && trimmed_identity(payload.currency.clone()).is_some()
    {
        currency
            .parse::<Currency>()
            .map_err(|_| LocationPayloadError::InvalidCurrency(currency.clone()))?;
    }
    Ok(())
}

/// One validated location materialization, ready for either backend's
/// dispatch seat. Carries no tenant: the caller stamps the
/// authenticated tenant, never the payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LocationMaterialize {
    /// Upsert the cloud copy of this location.
    Upsert(LocationPayload),
    /// Delete the cloud copy of this location.
    Delete(LocationDeletedPayload),
}

impl LocationMaterialize {
    /// Terminal location id, before namespacing.
    pub(crate) fn location_id(&self) -> &str {
        match self {
            Self::Upsert(p) => &p.id,
            Self::Delete(p) => &p.id,
        }
    }

    /// Cloud row id: `{tenant_id}:{location_id}`. The schema PK is `id`
    /// alone and every tenant's primary is `"default"`, so the raw id
    /// would collide across tenants; the namespace makes the cloud copy
    /// per-tenant by construction.
    pub(crate) fn cloud_id(&self, tenant_id: &str) -> String {
        format!("{tenant_id}:{}", self.location_id())
    }
}

/// Parse one queue item as a location materialization.
///
/// `None` means the action is not a location action (not this module's
/// business). `Some(Err(_))` is a malformed location payload: a
/// per-item terminal verdict, decided by the caller.
/// One immutable ledger journal and its balanced lines carried through the sync outbox.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct LedgerJournalPayload {
    pub(crate) id: String,
    pub(crate) source_type: String,
    pub(crate) source_id: String,
    pub(crate) description: String,
    pub(crate) currency: String,
    pub(crate) lines: Vec<LedgerJournalLinePayload>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct LedgerJournalLinePayload {
    pub(crate) id: String,
    pub(crate) account_id: String,
    pub(crate) direction: String,
    pub(crate) amount_minor: i64,
    pub(crate) currency: String,
}

/// Parse a ledger journal action; malformed journal payloads are row verdicts.
pub(crate) fn parse_ledger_journal_item(
    action: &str,
    payload: &str,
) -> Option<Result<LedgerJournalPayload, String>> {
    if action != "ledger.journal.upsert" {
        return None;
    }
    Some(serde_json::from_str(payload).map_err(|e| format!("ledger journal payload rejected: {e}")))
}

fn validate_ledger_period(p: &LedgerPeriodPayload) -> Result<String, String> {
    use chrono::NaiveDate;
    let currency = p.currency.trim().to_ascii_uppercase();
    let start = NaiveDate::parse_from_str(p.starts_on.trim(), "%Y-%m-%d")
        .map_err(|_| "invalid ledger period start date")?;
    let end = NaiveDate::parse_from_str(p.ends_on.trim(), "%Y-%m-%d")
        .map_err(|_| "invalid ledger period end date")?;
    if p.id.trim().is_empty() || currency.is_empty() || start > end {
        return Err("invalid ledger period".into());
    }
    if p.closed_at.is_none() && p.closed_by.as_ref().is_some_and(|v| !v.trim().is_empty()) {
        return Err("open ledger period cannot name a closer".into());
    }
    if p.closed_by.as_ref().is_some_and(|v| v.trim().is_empty()) {
        return Err("invalid ledger period closer".into());
    }
    if p.closed_at
        .as_ref()
        .is_some_and(|value| chrono::DateTime::parse_from_rfc3339(value).is_err())
    {
        return Err("invalid ledger period close timestamp".into());
    }
    Ok(currency)
}

fn validate_ledger_journal(journal: &LedgerJournalPayload) -> Result<String, String> {
    if journal.id.trim().is_empty()
        || journal.source_type.trim().is_empty()
        || journal.source_id.trim().is_empty()
        || journal.lines.len() < 2
    {
        return Err("invalid ledger journal identity or line count".into());
    }
    let currency = journal.currency.trim().to_ascii_uppercase();
    if currency.is_empty() {
        return Err("ledger journal currency is required".into());
    }
    let mut debit = 0_i64;
    let mut credit = 0_i64;
    let mut line_ids = std::collections::HashSet::with_capacity(journal.lines.len());
    for line in &journal.lines {
        if !line_ids.insert(line.id.as_str()) {
            return Err("duplicate ledger line id".into());
        }
        if line.id.trim().is_empty()
            || line.account_id.trim().is_empty()
            || line.amount_minor <= 0
            || (line.direction != "debit" && line.direction != "credit")
            || line.currency.trim().to_ascii_uppercase() != currency
        {
            return Err("invalid ledger line".into());
        }
        let total = if line.direction == "debit" {
            &mut debit
        } else {
            &mut credit
        };
        *total = total
            .checked_add(line.amount_minor)
            .ok_or_else(|| "ledger total overflow".to_string())?;
    }
    if debit != credit {
        return Err(format!("unbalanced ledger journal: {debit} != {credit}"));
    }
    Ok(currency)
}

/// Validate and materialize a ledger journal atomically in SQLite.
pub(crate) fn materialize_ledger_journal_sqlite(
    conn: &Connection,
    tenant_id: &str,
    journal: &LedgerJournalPayload,
) -> Result<(), rusqlite::Error> {
    let currency =
        validate_ledger_journal(journal).map_err(rusqlite::Error::InvalidParameterName)?;
    let journal_owner: Option<String> = conn
        .query_row(
            "SELECT tenant_id FROM ledger_journals WHERE id = ?1",
            params![journal.id],
            |r| r.get(0),
        )
        .optional()?;
    if journal_owner.is_some_and(|existing| existing != tenant_id) {
        return Err(rusqlite::Error::InvalidParameterName(
            "ledger journal ID belongs to another tenant".into(),
        ));
    }
    let existing: Option<(String, String, String, String)> = conn.query_row("SELECT source_type, source_id, description, currency FROM ledger_journals WHERE id = ?1 AND tenant_id = ?2", params![journal.id, tenant_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).optional()?;
    if let Some((source_type, source_id, description, existing_currency)) = existing {
        if source_type == journal.source_type
            && source_id == journal.source_id
            && description == journal.description
            && existing_currency == currency
        {
            let existing_lines: Vec<(String, String, String, i64, String)> = conn
                .prepare("SELECT id, account_id, direction, amount_minor, currency FROM ledger_lines WHERE journal_id = ?1 ORDER BY id")?
                .query_map(params![journal.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
                .collect::<Result<_, _>>()?;
            // Lines are a set keyed by id: the stored side is read
            // ORDER BY id, so sort the incoming side the same way or
            // an identical replay whose lines arrive in another order
            // (debit before credit) reads as a payload mismatch.
            let mut incoming_lines: Vec<(String, String, String, i64, String)> = journal
                .lines
                .iter()
                .map(|line| {
                    (
                        line.id.clone(),
                        line.account_id.clone(),
                        line.direction.clone(),
                        line.amount_minor,
                        currency.clone(),
                    )
                })
                .collect();
            incoming_lines.sort();
            if existing_lines == incoming_lines {
                return Ok(());
            }
        }
        return Err(rusqlite::Error::InvalidParameterName(
            "ledger journal payload mismatch".into(),
        ));
    }
    for line in &journal.lines {
        let account_ok: Option<i64> = conn.query_row("SELECT 1 FROM ledger_accounts WHERE id = ?1 AND tenant_id = ?2 AND currency = ?3 AND active = 1", params![line.account_id, tenant_id, currency], |r| r.get(0)).optional()?;
        if account_ok.is_none() {
            return Err(rusqlite::Error::InvalidParameterName(
                "ledger account missing or mismatched".into(),
            ));
        }
    }
    let source_owner: Option<String> = conn.query_row("SELECT id FROM ledger_journals WHERE tenant_id = ?1 AND source_type = ?2 AND source_id = ?3", params![tenant_id, journal.source_type, journal.source_id], |r| r.get(0)).optional()?;
    if source_owner.is_some_and(|existing| existing != journal.id) {
        return Err(rusqlite::Error::InvalidParameterName(
            "ledger journal source already belongs to another ID".into(),
        ));
    }
    conn.execute("INSERT INTO ledger_journals (id, tenant_id, source_type, source_id, description, currency) VALUES (?1, ?2, ?3, ?4, ?5, ?6)", params![journal.id, tenant_id, journal.source_type, journal.source_id, journal.description, currency])?;
    for line in &journal.lines {
        let line_owner: Option<String> = conn.query_row("SELECT j.tenant_id FROM ledger_lines l JOIN ledger_journals j ON j.id = l.journal_id WHERE l.id = ?1", params![line.id], |r| r.get(0)).optional()?;
        if line_owner.is_some_and(|existing| existing != tenant_id) {
            return Err(rusqlite::Error::InvalidParameterName(
                "ledger line ID belongs to another tenant".into(),
            ));
        }
        conn.execute("INSERT INTO ledger_lines (id, journal_id, account_id, direction, amount_minor, currency) VALUES (?1, ?2, ?3, ?4, ?5, ?6)", params![line.id, journal.id, line.account_id, line.direction, line.amount_minor, currency])?;
    }
    Ok(())
}

/// One ledger account carried through the sync outbox.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct LedgerAccountPayload {
    pub(crate) id: String,
    pub(crate) code: String,
    pub(crate) name: String,
    pub(crate) account_type: String,
    pub(crate) currency: String,
    pub(crate) parent_id: Option<String>,
    pub(crate) active: bool,
}

/// One ledger account mapping carried through the sync outbox.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct LedgerMappingPayload {
    pub(crate) id: String,
    pub(crate) currency: String,
    pub(crate) purpose: String,
    pub(crate) method: String,
    pub(crate) account_id: String,
    pub(crate) active: bool,
}

/// One accounting period carried through the sync outbox.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub(crate) struct LedgerPeriodPayload {
    pub(crate) id: String,
    pub(crate) currency: String,
    pub(crate) starts_on: String,
    pub(crate) ends_on: String,
    pub(crate) closed_at: Option<String>,
    pub(crate) closed_by: Option<String>,
}

pub(crate) fn parse_ledger_account_item(
    action: &str,
    payload: &str,
) -> Option<Result<LedgerAccountPayload, String>> {
    if action == "ledger.account.upsert" {
        Some(
            serde_json::from_str(payload)
                .map_err(|e| format!("ledger account payload rejected: {e}")),
        )
    } else {
        None
    }
}
pub(crate) fn parse_ledger_mapping_item(
    action: &str,
    payload: &str,
) -> Option<Result<LedgerMappingPayload, String>> {
    if action == "ledger.mapping.upsert" {
        Some(
            serde_json::from_str(payload)
                .map_err(|e| format!("ledger mapping payload rejected: {e}")),
        )
    } else {
        None
    }
}
pub(crate) fn parse_ledger_period_item(
    action: &str,
    payload: &str,
) -> Option<Result<LedgerPeriodPayload, String>> {
    if action == "ledger.period.upsert" {
        Some(
            serde_json::from_str(payload)
                .map_err(|e| format!("ledger period payload rejected: {e}")),
        )
    } else {
        None
    }
}

fn validate_ledger_mapping(p: &LedgerMappingPayload) -> Result<String, &'static str> {
    if p.id.trim().is_empty()
        || p.currency.trim().is_empty()
        || p.purpose.trim().is_empty()
        || p.account_id.trim().is_empty()
    {
        return Err("invalid ledger mapping");
    }
    let supported = matches!(
        p.purpose.as_str(),
        "revenue"
            | "returns"
            | "tender"
            | "expense"
            | "cash"
            | "receivable"
            | "payable"
            | "cogs"
            | "inventory"
            | "tax"
    );
    if !supported {
        return Err("invalid ledger mapping purpose");
    }
    if p.purpose != "tender" && !p.method.trim().is_empty() {
        return Err("invalid ledger mapping method");
    }
    if p.purpose == "tender" && p.method.trim().is_empty() {
        return Err("invalid ledger mapping method");
    }
    Ok(p.currency.trim().to_ascii_uppercase())
}

fn validate_ledger_account(p: &LedgerAccountPayload) -> Result<String, &'static str> {
    if p.id.trim().is_empty()
        || p.code.trim().is_empty()
        || p.name.trim().is_empty()
        || p.currency.trim().is_empty()
    {
        return Err("invalid ledger account");
    }
    if !matches!(
        p.account_type.as_str(),
        "asset" | "liability" | "equity" | "revenue" | "cost_of_goods_sold" | "expense"
    ) {
        return Err("invalid ledger account type");
    }
    Ok(p.currency.trim().to_ascii_uppercase())
}

pub(crate) fn materialize_ledger_account_sqlite(
    conn: &Connection,
    tenant_id: &str,
    p: &LedgerAccountPayload,
) -> Result<(), rusqlite::Error> {
    let currency =
        validate_ledger_account(p).map_err(|e| rusqlite::Error::InvalidParameterName(e.into()))?;
    let owner: Option<String> = conn
        .query_row(
            "SELECT tenant_id FROM ledger_accounts WHERE id = ?1",
            params![p.id],
            |r| r.get(0),
        )
        .optional()?;
    if owner.is_some_and(|existing| existing != tenant_id) {
        return Err(rusqlite::Error::InvalidParameterName(
            "ledger account ID belongs to another tenant".into(),
        ));
    }
    if p.parent_id.as_deref() == Some(p.id.as_str()) {
        return Err(rusqlite::Error::InvalidParameterName(
            "ledger account cannot parent itself".into(),
        ));
    }
    if let Some(parent_id) = &p.parent_id {
        let parent_ok: Option<i64> = conn
            .query_row(
                "SELECT 1 FROM ledger_accounts WHERE id = ?1 AND tenant_id = ?2 AND currency = ?3",
                params![parent_id, tenant_id, currency],
                |r| r.get(0),
            )
            .optional()?;
        if parent_ok.is_none() {
            return Err(rusqlite::Error::InvalidParameterName(
                "ledger parent missing or mismatched".into(),
            ));
        }
        let cycle: Option<i64> = conn
            .query_row(
                "WITH RECURSIVE ancestors(id) AS (SELECT ?1 UNION ALL SELECT parent_id FROM ledger_accounts JOIN ancestors ON ledger_accounts.id = ancestors.id WHERE ledger_accounts.tenant_id = ?2 AND ledger_accounts.currency = ?3 AND parent_id IS NOT NULL) SELECT 1 FROM ancestors WHERE id = ?4 LIMIT 1",
                params![parent_id, tenant_id, currency, p.id],
                |r| r.get(0),
            )
            .optional()?;
        if cycle.is_some() {
            return Err(rusqlite::Error::InvalidParameterName(
                "ledger account hierarchy cycle".into(),
            ));
        }
    }
    let code_owner: Option<String> = conn
        .query_row(
            "SELECT id FROM ledger_accounts WHERE tenant_id = ?1 AND code = ?2",
            params![tenant_id, p.code],
            |r| r.get(0),
        )
        .optional()?;
    if code_owner.is_some_and(|existing| existing != p.id) {
        return Err(rusqlite::Error::InvalidParameterName(
            "ledger account code already belongs to another ID".into(),
        ));
    }
    conn.execute("INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency, parent_id, active) VALUES (?1,?2,?3,?4,?5,?6,?7,?8) ON CONFLICT(id) DO UPDATE SET code=excluded.code,name=excluded.name,account_type=excluded.account_type,currency=excluded.currency,parent_id=excluded.parent_id,active=excluded.active WHERE ledger_accounts.tenant_id=excluded.tenant_id", params![p.id, tenant_id, p.code, p.name, p.account_type, currency, p.parent_id, p.active as i64])?;
    Ok(())
}

pub(crate) fn materialize_ledger_mapping_sqlite(
    conn: &Connection,
    tenant_id: &str,
    p: &LedgerMappingPayload,
) -> Result<(), rusqlite::Error> {
    let currency =
        validate_ledger_mapping(p).map_err(|e| rusqlite::Error::InvalidParameterName(e.into()))?;
    let mapping_owner: Option<String> = conn
        .query_row(
            "SELECT tenant_id FROM ledger_account_mappings WHERE id = ?1",
            params![p.id],
            |r| r.get(0),
        )
        .optional()?;
    if mapping_owner.is_some_and(|existing| existing != tenant_id) {
        return Err(rusqlite::Error::InvalidParameterName(
            "ledger mapping ID belongs to another tenant".into(),
        ));
    }
    let method = p.method.trim().to_ascii_lowercase();
    let key_owner: Option<String> = conn
        .query_row(
            "SELECT id FROM ledger_account_mappings WHERE tenant_id = ?1 AND currency = ?2 AND purpose = ?3 AND method = ?4",
            params![tenant_id, currency, p.purpose, method],
            |r| r.get(0),
        )
        .optional()?;
    if key_owner.is_some_and(|existing| existing != p.id) {
        return Err(rusqlite::Error::InvalidParameterName(
            "ledger mapping key already belongs to another ID".into(),
        ));
    }
    let account_ok: Option<i64> = conn.query_row("SELECT 1 FROM ledger_accounts WHERE id = ?1 AND tenant_id = ?2 AND currency = ?3 AND active = 1", params![p.account_id, tenant_id, currency], |r| r.get(0)).optional()?;
    if account_ok.is_none() {
        return Err(rusqlite::Error::InvalidParameterName(
            "ledger mapping account missing or mismatched".into(),
        ));
    }
    conn.execute("INSERT INTO ledger_account_mappings (id,tenant_id,currency,purpose,method,account_id,active) VALUES (?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(tenant_id,currency,purpose,method) DO UPDATE SET id=excluded.id,account_id=excluded.account_id,active=excluded.active", params![p.id, tenant_id, currency, p.purpose, method, p.account_id, p.active as i64])?;
    Ok(())
}

pub(crate) fn materialize_ledger_period_sqlite(
    conn: &Connection,
    tenant_id: &str,
    p: &LedgerPeriodPayload,
) -> Result<(), rusqlite::Error> {
    let currency = validate_ledger_period(p).map_err(rusqlite::Error::InvalidParameterName)?;
    let period_owner: Option<String> = conn
        .query_row(
            "SELECT tenant_id FROM ledger_periods WHERE id = ?1",
            params![p.id],
            |r| r.get(0),
        )
        .optional()?;
    if period_owner.is_some_and(|existing| existing != tenant_id) {
        return Err(rusqlite::Error::InvalidParameterName(
            "ledger period ID belongs to another tenant".into(),
        ));
    }
    let window_owner: Option<String> = conn
        .query_row(
            "SELECT id FROM ledger_periods WHERE tenant_id = ?1 AND currency = ?2 AND starts_on = ?3",
            params![tenant_id, currency, p.starts_on],
            |r| r.get(0),
        )
        .optional()?;
    if window_owner.is_some_and(|existing| existing != p.id) {
        return Err(rusqlite::Error::InvalidParameterName(
            "ledger period window already belongs to another ID".into(),
        ));
    }
    conn.execute("INSERT INTO ledger_periods (id,tenant_id,currency,starts_on,ends_on,closed_at,closed_by) VALUES (?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(id) DO UPDATE SET ends_on=excluded.ends_on,closed_at=excluded.closed_at,closed_by=excluded.closed_by WHERE ledger_periods.tenant_id=excluded.tenant_id", params![p.id, tenant_id, currency, p.starts_on, p.ends_on, p.closed_at, p.closed_by])?;
    Ok(())
}

pub(crate) async fn materialize_ledger_account_pg(
    tx: &deadpool_postgres::Transaction<'_>,
    tenant_id: &str,
    p: &LedgerAccountPayload,
) -> Result<(), tokio_postgres::Error> {
    let currency = match validate_ledger_account(p) {
        Ok(currency) => currency,
        Err(message) => {
            return tx
                .execute("SELECT CAST($1::text AS integer)", &[&message])
                .await
                .map(|_| ());
        }
    };
    let owner = tx
        .query_opt(
            "SELECT tenant_id FROM ledger_accounts WHERE id = $1",
            &[&p.id],
        )
        .await?;
    if owner.is_some_and(|row| row.get::<_, String>(0) != tenant_id) {
        return tx
            .execute(
                "SELECT CAST($1::text AS integer)",
                &[&"ledger account ID belongs to another tenant"],
            )
            .await
            .map(|_| ());
    }
    if p.parent_id.as_deref() == Some(p.id.as_str()) {
        return tx
            .execute(
                "SELECT CAST($1::text AS integer)",
                &[&"ledger account cannot parent itself"],
            )
            .await
            .map(|_| ());
    }
    if let Some(parent_id) = &p.parent_id {
        let parent = tx
            .query_opt(
                "SELECT 1 FROM ledger_accounts WHERE id = $1 AND tenant_id = $2 AND currency = $3",
                &[parent_id, &tenant_id, &currency],
            )
            .await?;
        if parent.is_none() {
            return tx
                .execute(
                    "SELECT CAST($1::text AS integer)",
                    &[&"ledger parent missing or mismatched"],
                )
                .await
                .map(|_| ());
        }
        let cycle = tx
            .query_opt(
                "WITH RECURSIVE ancestors(id) AS (SELECT $1::text UNION ALL SELECT parent_id FROM ledger_accounts JOIN ancestors ON ledger_accounts.id = ancestors.id WHERE ledger_accounts.tenant_id = $2 AND ledger_accounts.currency = $3 AND parent_id IS NOT NULL) SELECT 1 FROM ancestors WHERE id = $4 LIMIT 1",
                &[parent_id, &tenant_id, &currency, &p.id],
            )
            .await?;
        if cycle.is_some() {
            return tx
                .execute(
                    "SELECT CAST($1::text AS integer)",
                    &[&"ledger account hierarchy cycle"],
                )
                .await
                .map(|_| ());
        }
    }
    let code_owner = tx
        .query_opt(
            "SELECT id FROM ledger_accounts WHERE tenant_id = $1 AND code = $2",
            &[&tenant_id, &p.code],
        )
        .await?;
    if code_owner.is_some_and(|row| row.get::<_, String>(0) != p.id) {
        return tx
            .execute(
                "SELECT CAST($1::text AS integer)",
                &[&"ledger account code already belongs to another ID"],
            )
            .await
            .map(|_| ());
    }
    tx.execute("INSERT INTO ledger_accounts (id,tenant_id,code,name,account_type,currency,parent_id,active) VALUES ($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT(id) DO UPDATE SET code=EXCLUDED.code,name=EXCLUDED.name,account_type=EXCLUDED.account_type,currency=EXCLUDED.currency,parent_id=EXCLUDED.parent_id,active=EXCLUDED.active WHERE ledger_accounts.tenant_id=EXCLUDED.tenant_id", &[&p.id,&tenant_id,&p.code,&p.name,&p.account_type,&currency,&p.parent_id,&(p.active as i64)]).await.map(|_| ())
}
pub(crate) async fn materialize_ledger_mapping_pg(
    tx: &deadpool_postgres::Transaction<'_>,
    tenant_id: &str,
    p: &LedgerMappingPayload,
) -> Result<(), tokio_postgres::Error> {
    let currency = match validate_ledger_mapping(p) {
        Ok(currency) => currency,
        Err(message) => {
            return tx
                .execute("SELECT CAST($1::text AS integer)", &[&message])
                .await
                .map(|_| ());
        }
    };
    let mapping_owner = tx
        .query_opt(
            "SELECT tenant_id FROM ledger_account_mappings WHERE id = $1",
            &[&p.id],
        )
        .await?;
    if mapping_owner.is_some_and(|row| row.get::<_, String>(0) != tenant_id) {
        return tx
            .execute(
                "SELECT CAST($1::text AS integer)",
                &[&"ledger mapping ID belongs to another tenant"],
            )
            .await
            .map(|_| ());
    }
    let method = p.method.trim().to_ascii_lowercase();
    let key_owner = tx
        .query_opt(
            "SELECT id FROM ledger_account_mappings WHERE tenant_id = $1 AND currency = $2 AND purpose = $3 AND method = $4",
            &[&tenant_id, &currency, &p.purpose, &method],
        )
        .await?;
    if key_owner.is_some_and(|row| row.get::<_, String>(0) != p.id) {
        return tx
            .execute(
                "SELECT CAST($1::text AS integer)",
                &[&"ledger mapping key already belongs to another ID"],
            )
            .await
            .map(|_| ());
    }
    let account = tx.query_opt("SELECT 1 FROM ledger_accounts WHERE id = $1 AND tenant_id = $2 AND currency = $3 AND active = 1", &[&p.account_id, &tenant_id, &currency]).await?;
    if account.is_none() {
        return tx
            .execute(
                "SELECT CAST($1::text AS integer)",
                &[&"ledger mapping account missing or mismatched"],
            )
            .await
            .map(|_| ());
    }
    tx.execute("INSERT INTO ledger_account_mappings (id,tenant_id,currency,purpose,method,account_id,active) VALUES ($1,$2,$3,$4,$5,$6,$7) ON CONFLICT(tenant_id,currency,purpose,method) DO UPDATE SET id=EXCLUDED.id,account_id=EXCLUDED.account_id,active=EXCLUDED.active", &[&p.id,&tenant_id,&currency,&p.purpose,&method,&p.account_id,&(p.active as i64)]).await.map(|_| ())
}
pub(crate) async fn materialize_ledger_period_pg(
    tx: &deadpool_postgres::Transaction<'_>,
    tenant_id: &str,
    p: &LedgerPeriodPayload,
) -> Result<(), tokio_postgres::Error> {
    let currency = match validate_ledger_period(p) {
        Ok(currency) => currency,
        Err(_) => {
            return tx
                .execute(
                    "SELECT CAST($1::text AS integer)",
                    &[&"invalid ledger period"],
                )
                .await
                .map(|_| ());
        }
    };
    let period_owner = tx
        .query_opt(
            "SELECT tenant_id FROM ledger_periods WHERE id = $1",
            &[&p.id],
        )
        .await?;
    if period_owner.is_some_and(|row| row.get::<_, String>(0) != tenant_id) {
        return tx
            .execute(
                "SELECT CAST($1::text AS integer)",
                &[&"ledger period ID belongs to another tenant"],
            )
            .await
            .map(|_| ());
    }
    let window_owner = tx
        .query_opt(
            "SELECT id FROM ledger_periods WHERE tenant_id = $1 AND currency = $2 AND starts_on = $3",
            &[&tenant_id, &currency, &p.starts_on],
        )
        .await?;
    if window_owner.is_some_and(|row| row.get::<_, String>(0) != p.id) {
        return tx
            .execute(
                "SELECT CAST($1::text AS integer)",
                &[&"ledger period window already belongs to another ID"],
            )
            .await
            .map(|_| ());
    }
    tx.execute("INSERT INTO ledger_periods (id,tenant_id,currency,starts_on,ends_on,closed_at,closed_by) VALUES ($1,$2,$3,$4,$5,$6,$7) ON CONFLICT(id) DO UPDATE SET ends_on=EXCLUDED.ends_on,closed_at=EXCLUDED.closed_at,closed_by=EXCLUDED.closed_by WHERE ledger_periods.tenant_id=EXCLUDED.tenant_id", &[&p.id,&tenant_id,&currency,&p.starts_on,&p.ends_on,&p.closed_at,&p.closed_by]).await.map(|_| ())
}

/// Materialize a ledger journal inside a PostgreSQL push transaction.
pub(crate) async fn materialize_ledger_journal_pg(
    tx: &deadpool_postgres::Transaction<'_>,
    tenant_id: &str,
    journal: &LedgerJournalPayload,
) -> Result<(), tokio_postgres::Error> {
    let currency = match validate_ledger_journal(journal) {
        Ok(currency) => currency,
        Err(_) => {
            return tx
                .execute(
                    "SELECT CAST($1::text AS integer)",
                    &[&"invalid ledger journal"],
                )
                .await
                .map(|_| ());
        }
    };
    let journal_owner = tx
        .query_opt(
            "SELECT tenant_id FROM ledger_journals WHERE id = $1",
            &[&journal.id],
        )
        .await?;
    if journal_owner.is_some_and(|row| row.get::<_, String>(0) != tenant_id) {
        return tx
            .execute(
                "SELECT CAST($1::text AS integer)",
                &[&"ledger journal ID belongs to another tenant"],
            )
            .await
            .map(|_| ());
    }
    let existing = tx.query_opt("SELECT source_type, source_id, description, currency FROM ledger_journals WHERE id = $1 AND tenant_id = $2", &[&journal.id, &tenant_id]).await?;
    if let Some(row) = existing {
        let matches = row.get::<_, String>(0) == journal.source_type
            && row.get::<_, String>(1) == journal.source_id
            && row.get::<_, String>(2) == journal.description
            && row.get::<_, String>(3) == currency;
        if matches {
            let existing_lines = tx.query("SELECT id, account_id, direction, amount_minor, currency FROM ledger_lines WHERE journal_id = $1 ORDER BY id", &[&journal.id]).await?;
            // Lines are a set keyed by id (stored side is ORDER BY
            // id): sort the incoming side before comparing, or an
            // identical replay in another line order (debit before
            // credit) reads as a payload mismatch.
            let mut incoming_lines: Vec<(&String, &String, &String, i64)> = journal
                .lines
                .iter()
                .map(|line| {
                    (
                        &line.id,
                        &line.account_id,
                        &line.direction,
                        line.amount_minor,
                    )
                })
                .collect();
            incoming_lines.sort();
            let same_lines = existing_lines.len() == incoming_lines.len()
                && existing_lines.iter().zip(&incoming_lines).all(
                    |(row, (id, account_id, direction, amount_minor))| {
                        row.get::<_, String>(0) == **id
                            && row.get::<_, String>(1) == **account_id
                            && row.get::<_, String>(2) == **direction
                            && row.get::<_, i64>(3) == *amount_minor
                            && row.get::<_, String>(4) == currency
                    },
                );
            if same_lines {
                return Ok(());
            }
        }
        return tx
            .execute(
                "SELECT CAST($1::text AS integer)",
                &[&"ledger journal payload mismatch"],
            )
            .await
            .map(|_| ());
    }
    for line in &journal.lines {
        let row = tx.query_opt("SELECT 1 FROM ledger_accounts WHERE id = $1 AND tenant_id = $2 AND currency = $3 AND active = 1", &[&line.account_id, &tenant_id, &currency]).await?;
        if row.is_none() {
            return tx
                .execute(
                    "SELECT CAST($1::text AS integer)",
                    &[&"ledger account missing or mismatched"],
                )
                .await
                .map(|_| ());
        }
    }
    let source_owner = tx.query_opt("SELECT id FROM ledger_journals WHERE tenant_id = $1 AND source_type = $2 AND source_id = $3", &[&tenant_id, &journal.source_type, &journal.source_id]).await?;
    if source_owner.is_some_and(|row| row.get::<_, String>(0) != journal.id) {
        return tx
            .execute(
                "SELECT CAST($1::text AS integer)",
                &[&"ledger journal source already belongs to another ID"],
            )
            .await
            .map(|_| ());
    }
    tx.execute("INSERT INTO ledger_journals (id, tenant_id, source_type, source_id, description, currency) VALUES ($1,$2,$3,$4,$5,$6)", &[&journal.id, &tenant_id, &journal.source_type, &journal.source_id, &journal.description, &currency]).await?;
    for line in &journal.lines {
        let line_owner = tx.query_opt("SELECT j.tenant_id FROM ledger_lines l JOIN ledger_journals j ON j.id = l.journal_id WHERE l.id = $1", &[&line.id]).await?;
        if line_owner.is_some_and(|row| row.get::<_, String>(0) != tenant_id) {
            return tx
                .execute(
                    "SELECT CAST($1::text AS integer)",
                    &[&"ledger line ID belongs to another tenant"],
                )
                .await
                .map(|_| ());
        }
        tx.execute("INSERT INTO ledger_lines (id, journal_id, account_id, direction, amount_minor, currency) VALUES ($1,$2,$3,$4,$5,$6)", &[&line.id, &journal.id, &line.account_id, &line.direction, &line.amount_minor, &currency]).await?;
    }
    Ok(())
}

pub(crate) fn parse_location_item(
    action: &str,
    payload: &str,
) -> Option<Result<LocationMaterialize, LocationPayloadError>> {
    match action {
        "location.created" | "location.updated" => Some(
            serde_json::from_str::<LocationPayload>(payload)
                .map_err(|e| LocationPayloadError::Malformed(e.to_string()))
                .and_then(|mut p| {
                    validate_location_payload(&p)?;
                    p.updated_at = normalize_stamp(&p.updated_at);
                    p.created_at = p.created_at.as_deref().map(normalize_stamp);
                    // Blank optional profile fields are legacy-row
                    // spellings of "unset": materialize the schema
                    // defaults instead of refusing the relay.
                    if p.currency.as_deref().is_some_and(|v| v.trim().is_empty()) {
                        p.currency = None;
                    }
                    if p.timezone.as_deref().is_some_and(|v| v.trim().is_empty()) {
                        p.timezone = None;
                    }
                    Ok(LocationMaterialize::Upsert(p))
                }),
        ),
        "location.deleted" => Some(
            serde_json::from_str::<LocationDeletedPayload>(payload)
                .map_err(|e| LocationPayloadError::Malformed(e.to_string()))
                .and_then(|p| {
                    check_location_id(&p.id)?;
                    if let Some(updated_at) = &p.updated_at {
                        check_stamp("updated_at", updated_at)?;
                    }
                    let mut p = p;
                    p.updated_at = p.updated_at.as_deref().map(normalize_stamp);
                    Ok(LocationMaterialize::Delete(p))
                }),
        ),
        _ => None,
    }
}

#[cfg(test)]
#[path = "materialize_tests.rs"]
mod tests;
