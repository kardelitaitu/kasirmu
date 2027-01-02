//! Pure POS helpers behind the bridge's session-scoped POS doors.
//!
//! Moved from `kasirmu-bridge` (`pos.rs`, `pos/cart.rs`,
//! `pos/checkout.rs`, `pos/preview.rs`, `pos/hold_orders.rs`) in the
//! bridge ceiling bank, following the tax/history precedent: the
//! bridge keeps the session-scoped doors, gate/lock order, the
//! Specta DTOs and thin wrappers/re-exports preserving every public
//! path, while the session-free bodies live here over `kasirmu-core`
//! and `foundation` types only. Failures are [`PosHelperError`],
//! which the bridge maps arm-for-arm onto the exact `BridgeError`
//! variant and message each body produced before the move.

use serde_json::Value;

use kasirmu_core::db::Store;
use kasirmu_core::{Cart, CartId, Currency, LineId, Money, PaymentSplitArg, Sku};

/// Failure of a pure POS helper, shaped for the bridge's arm-for-arm
/// mapping: caller-named refusals stay `Invalid`, corrupt stored
/// payloads stay `Internal`, and core failures keep their typed
/// discriminator through `Core`.
#[derive(Debug, thiserror::Error)]
pub enum PosHelperError {
    /// Invalid request/argument (the bridge's `Invalid` arm).
    #[error("{0}")]
    Invalid(String),
    /// Catch-all internal fault (the bridge's `Internal` arm).
    #[error("{0}")]
    Internal(String),
    /// A core failure, carried typed so its discriminator survives.
    #[error("{0}")]
    Core(#[from] kasirmu_core::CoreError),
}

/// The settings key under which the workspace topology runtime plan is stored.
///
/// The bridge's `pos` module re-exports this one constant so its own
/// readers, the desktop topology commands and the sibling kds module
/// keep resolving the same path unchanged, and the
/// "oz-pos/topology-runtime" string keeps exactly one definition.
pub const TOPOLOGY_RUNTIME_SETTING_KEY: &str = "oz-pos/topology-runtime";

/// The tax scope for a sale rung up at `location_id` right now.
///
/// `as_of` is the STORE-LOCAL business date (ADR #48 Decision 3), resolved by
/// applying the location's IANA zone to the current instant — not the raw UTC
/// date. It matters because `effective_to` is exclusive, so a boundary day must
/// have exactly one answer: a 00:30 WIB sale is that local day, and resolving it
/// in UTC would look up yesterday's rate while the receipt shows today's date.
///
/// A missing or corrupt `locations.timezone` falls back to UTC inside
/// [`kasirmu_core::timezone::business_date_in_zone`], which is the old behaviour
/// and never resolves a wrong day rather than guessing an offset.
pub fn tax_scope_now(store: &Store, location_id: &str) -> kasirmu_core::TaxSaleScope {
    tax_scope_at(store, location_id, chrono::Utc::now())
}

/// [`tax_scope_now`] at a named instant, so the business-date boundary
/// is testable without waiting for midnight in the store's zone.
pub(crate) fn tax_scope_at(
    store: &Store,
    location_id: &str,
    instant: chrono::DateTime<chrono::Utc>,
) -> kasirmu_core::TaxSaleScope {
    // ADR #48 (Decision 3): as_of is the location business date, so resolve it in
    // the store's IANA zone, not raw UTC: only the zone applied before
    // formatting changes, never the instant itself. A missing/corrupt timezone falls
    // back to UTC, which is the old behaviour and never resolves a wrong day.
    let timezone = store
        .get_location_profile(location_id)
        .ok()
        .flatten()
        .map(|p| p.timezone)
        .unwrap_or_else(|| "UTC".to_string());
    kasirmu_core::TaxSaleScope {
        location_id: location_id.to_string(),
        as_of: kasirmu_core::timezone::business_date_in_zone(instant, &timezone),
    }
}

/// Select every distinct warehouse target from validated POS stock routes.
///
/// Runtime-plan order is the allocation priority: the first route is the
/// preferred warehouse, and later routes fill the remaining quantity.
pub fn runtime_stock_target_instances(plan: &Value, source_instance_id: &str) -> Vec<String> {
    let mut targets = Vec::new();
    if let Some(routes) = plan.get("routes").and_then(Value::as_array) {
        for route in routes {
            let is_stock_route = route.get("source_instance_id").and_then(Value::as_str)
                == Some(source_instance_id)
                && route.get("from_port_id").and_then(Value::as_str) == Some("stock-out")
                && route.get("to_port_id").and_then(Value::as_str) == Some("stock-in")
                && route.get("relationship_type").and_then(Value::as_str) == Some("stock-routing");
            // A Retail POS → Warehouse Operation edge is the warehouse's
            // one primary input. The compiler annotates its target kind so
            // it can also serve as the stock-deduction target without
            // confusing Restaurant POS → KDS operation feeds with stock.
            let is_retail_operation_route = route.get("source_instance_id").and_then(Value::as_str)
                == Some(source_instance_id)
                && route.get("from_port_id").and_then(Value::as_str) == Some("operation-out")
                && route.get("to_port_id").and_then(Value::as_str) == Some("operation-in")
                && route.get("relationship_type").and_then(Value::as_str) == Some("generic")
                && route.get("target_node_kind").and_then(Value::as_str) == Some("warehouse");
            let Some(target) = (is_stock_route || is_retail_operation_route)
                .then(|| route.get("target_instance_id").and_then(Value::as_str))
                .flatten()
            else {
                continue;
            };
            // A blank, padded, interior-whitespace or control-bearing
            // target names no warehouse, like an absent or non-string
            // one: instance ids are matched verbatim downstream, where
            // an unknown id faults the whole checkout, so pushing such
            // a target shadows later real routes instead of deducting
            // from them. The kitchen runtime-plan seats apply the same
            // `classify_identity` gate to their targets.
            if foundation::identity::classify_identity(target).is_ok()
                && !targets.iter().any(|existing| existing == target)
            {
                targets.push(target.to_owned());
            }
        }
    }
    targets
}

/// All warehouse target instances for a source POS instance, in runtime-plan
/// (allocation-priority) order. An empty plan means no topology routing is set.
///
/// # Errors
///
/// Returns [`PosHelperError::Invalid`] when `store_id` or
/// `source_instance_id` is blank or padded — either names nothing, so
/// the lookup or the verbatim route match would miss and the empty
/// target list would read as the legacy no-routing path, deducting
/// stock locally instead of from the routed warehouse (the kitchen
/// runtime-plan seat refuses the same garbled `store_id` for the
/// same reason) — [`PosHelperError::Core`] when the settings read
/// fails, and [`PosHelperError::Internal`] when a stored plan does
/// not parse — a corrupt plan is never silently the legacy
/// no-routing path either.
pub fn resolve_runtime_stock_targets(
    conn: &rusqlite::Connection,
    store_id: &str,
    source_instance_id: &str,
) -> Result<Vec<String>, PosHelperError> {
    foundation::identity::validate_identity("store_id", store_id)
        .map_err(|e| PosHelperError::Invalid(e.message))?;
    foundation::identity::validate_identity("source_instance_id", source_instance_id)
        .map_err(|e| PosHelperError::Invalid(e.message))?;
    let key = format!("{TOPOLOGY_RUNTIME_SETTING_KEY}/{store_id}");
    let Some(json) = kasirmu_core::Settings::get(conn, &key)? else {
        return Ok(Vec::new());
    };
    let plan: Value = serde_json::from_str(&json)
        .map_err(|e| PosHelperError::Internal(format!("parse topology runtime plan: {e}")))?;
    Ok(runtime_stock_target_instances(&plan, source_instance_id))
}

/// The preferred warehouse target for a source POS instance, if any.
///
/// # Errors
///
/// Propagates [`resolve_runtime_stock_targets`]'s failures unchanged.
pub fn resolve_runtime_stock_target(
    conn: &rusqlite::Connection,
    store_id: &str,
    source_instance_id: &str,
) -> Result<Option<String>, PosHelperError> {
    Ok(
        resolve_runtime_stock_targets(conn, store_id, source_instance_id)?
            .into_iter()
            .next(),
    )
}

/// Discriminator for checkout payment state.
///
/// ADR #20 (payment-capture ordering) stores the canonical marker string
/// [`PaymentKind::SPLIT_MARKER`] in the `sales.payment_method` column
/// whenever the sale is settled via multiple tenders. This enum wraps the
/// marker so the code path no longer references a bare string literal (L-1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaymentKind {
    /// Sale settled via a single payment method (cash, card, QRIS, etc.).
    /// The wire value is the user-supplied `payment_method` argument.
    Single,
    /// Sale settled via multiple payment methods (split-tender).
    /// The wire value is the canonical marker [`PaymentKind::SPLIT_MARKER`].
    Split,
}

impl PaymentKind {
    /// Canonical wire-format string for split-tender sales. Persisted
    /// in `sales.payment_method` and roundtripped through the IPC DTO.
    pub const SPLIT_MARKER: &'static str = "split";

    /// Resolve this payment kind to the wire-format string stored in
    /// `sales.payment_method`. Both variants earn their place: `Single`
    /// returns the user-supplied method verbatim; `Split` returns the
    /// canonical ADR #20 marker.
    ///
    /// Instance method (not associated function) so the type system
    /// forces callers to construct a `PaymentKind` value — keeps the
    /// enum's variants from going orphan.
    pub fn wire_method(&self, single_method: &str) -> String {
        match self {
            Self::Single => single_method.to_string(),
            Self::Split => Self::SPLIT_MARKER.to_string(),
        }
    }

    /// The `sales.payment_method` stamp for one checkout submission
    /// (ADR-73 D1): the [`Self::SPLIT_MARKER`] whenever the caller supplied
    /// a non-empty `payment_splits`, the header rail (trimmed and lowercased,
    /// the canonical spelling every reader matches) otherwise. ONE
    /// definition for all four checkout doors — bridge and tablet, main and shortfall-retry —
    /// because the tablet stamping the raw header while the bridge stamped
    /// the marker is the divergence ADR-73 exists to close. An explicit
    /// one-leg split still stamps the marker: the splits were supplied, so
    /// they are the per-rail truth. `None`/empty splits are a single tender
    /// whose synthesized leg the caller builds from the header.
    pub fn stamped_method<T>(header_method: &str, payment_splits: Option<&[T]>) -> String {
        let kind = if payment_splits.is_some_and(|splits| !splits.is_empty()) {
            Self::Split
        } else {
            Self::Single
        };
        kind.wire_method(&header_method.trim().to_ascii_lowercase())
    }
}

/// Stamp one idempotency key per split from a checkout attempt id.
///
/// The index is required, not cosmetic: a split tender whose rows all carried
/// the same key would collide with itself on the second row and reject a
/// legitimate first sale. `{attempt}:{n}` is deterministic, so replaying an
/// attempt reproduces exactly the same set of keys and the UNIQUE index on
/// `payments.idempotency_key` closes the race.
///
/// No attempt id means no guard, which keeps legacy callers and CLI imports
/// working unchanged.
pub fn stamp_attempt_split_keys(attempt_id: Option<&str>, splits: &mut [PaymentSplitArg]) {
    if let Some(attempt) = attempt_id {
        for (i, split) in splits.iter_mut().enumerate() {
            split.idempotency_key = Some(format!("{attempt}:{i}"));
        }
    }
}

/// Stamp ADR-64 tender states onto checkout splits when not explicitly supplied.
///
/// Under ADR-64 D4:
/// - Cash is the only method written `settled` at record time.
/// - Any uncorroborated electronic tender recorded without gateway confirmation is `unconfirmed`.
/// - Deferred methods (e.g. `open_bill`, `pay_later`, `credit`) default to `pending`.
///
/// A blank optional tender field is absent, not explicit: the
/// `payments.gateway_status` CHECK admits only the ADR-64 vocabulary
/// or NULL, so preserving a wire `""` as an explicit state rolls the
/// whole settlement transaction back at the payment INSERT, and a
/// blank gateway reference/response is no corroboration -- counting
/// one records an uncorroborated electronic tender `confirmed`. A
/// non-blank explicit state keeps its meaning, including one the
/// CHECK will refuse: re-deriving it could launder a `failed` tender
/// into `settled`. Its spelling is canonicalized like the method's
/// (trimmed, lowercased), because the CHECK admits only the bare
/// ADR-64 vocabulary -- a wire `" Settled "` preserved verbatim
/// rolled the whole settlement back at the payment INSERT, the
/// blank-status failure one padding step later.
pub fn stamp_tender_states(splits: &mut [PaymentSplitArg]) {
    for split in splits.iter_mut() {
        // The method name is canonicalized with the state: every
        // downstream reader matches it against the bare vocabulary
        // (the deferred filter that raises the kasbon receivable,
        // `effective_gateway_status`, the refund ceiling SQL),
        // lowercasing but never trimming, so a padded wire method
        // (" pay_later ") settled as an unconfirmed electronic tender
        // and raised no receivable. Twin seats (ledger mapping, the
        // gift-card filter, the split-marker check) already read the
        // method trimmed and case-insensitively; this stamp is the one
        // seat both checkout doors pass through before settlement, so
        // the stored row and every later match see that spelling.
        split.method = split.method.trim().to_ascii_lowercase();
        for field in [
            &mut split.gateway_status,
            &mut split.gateway_reference,
            &mut split.gateway_response,
        ] {
            if field.as_deref().is_some_and(|v| v.trim().is_empty()) {
                *field = None;
            }
        }
        if let Some(status) = &mut split.gateway_status {
            *status = status.trim().to_ascii_lowercase();
        }
        // The reference is trimmed for the same verbatim-match
        // reason, without the lowercasing: it is an identity, not
        // vocabulary. For a credit tender it carries the customer
        // name and the credit-ceiling check sums outstanding debt
        // by exact reference equality, so a padded name
        // matched no stored row and bypassed the ceiling; the
        // gift-card number rides the same field and is trimmed at
        // redemption, so the stored row carries that spelling.
        if let Some(reference) = &mut split.gateway_reference {
            *reference = reference.trim().to_owned();
        }
        if split.gateway_status.is_none() {
            split.gateway_status = Some(split.effective_gateway_status());
        }
    }
}

/// The cart total handed to plugin hooks, refusing an unpriceable cart.
///
/// `Cart::total()` is `Option` on purpose: it is `None` when a persisted line has
/// `qty <= 0`, when `unit_price * qty` overflows, or when the lines disagree on
/// currency — every case where the cart cannot be priced. The hook calls used
/// `unwrap_or(0)`, which turned that fail-closed answer into a ZERO total, so a
/// plugin's `validate_order` (age gates and house rules keyed on the amount) and
/// `before_complete` were shown a sale of 0.00 for a cart the till refuses to
/// price. The preview had the same shape, and a preview that predicts a sale the
/// checkout rejects is the defect PREVIEW-SKIPS-ORDER-VALIDATION-01 was about.
///
/// # Errors
///
/// Returns [`PosHelperError::Invalid`] naming the unpriceable cart.
pub fn cart_total_minor_for_plugins(cart: &Cart) -> Result<i64, PosHelperError> {
    cart.total().map(|m| m.minor_units).ok_or_else(|| {
        PosHelperError::Invalid(
            "cart cannot be priced (a line has quantity <= 0, its total overflows, or the lines disagree on currency); plugin hooks are not run with a zero total"
                .into(),
        )
    })
}

/// Resolve a wire unit price against its fallback currency (FRONTEND-03).
///
/// The line's own currency crosses the IPC boundary so a cross-currency
/// line is rejected by `Cart::add_line` instead of being silently re-stamped
/// to the fallback currency. `None` preserves the legacy fallback.
///
/// The money ceiling is refused here, at the one resolver both wire
/// doors share: the add-line and shortfall callers sign-check only, so
/// an over-ceiling price persisted into the active cart (free-text
/// SKU) or rebuilt a basket settlement must refuse, exactly the
/// poisoning [`refuse_over_ceiling_unit_price`] already guards at the
/// override, preview and catalog seats.
fn wire_unit_price(
    unit_price_minor: i64,
    unit_price_currency: Option<&str>,
    fallback_currency: Currency,
) -> Result<Money, PosHelperError> {
    refuse_over_ceiling_unit_price(unit_price_minor)?;
    let currency = match unit_price_currency {
        Some(s) => s
            .parse::<Currency>()
            .map_err(|_| PosHelperError::Invalid(format!("invalid unit price currency: {s}")))?,
        None => fallback_currency,
    };
    Ok(Money {
        minor_units: unit_price_minor,
        currency,
    })
}

/// Refuse a unit price above the money ceiling (MONEY-BOUNDS).
///
/// The sign guards at the price doors below are only half the bound
/// every product write door and settlement door enforces
/// (`validate_sale_charges` caps `unit_price`/`line_total` at
/// `MAX_MINOR_UNITS`): an over-ceiling price sign-checks clean, then
/// poisons the persisted cart, previews a basket checkout must
/// refuse, or reads back as catalog truth a caller price can match
/// without the override privilege. The ceiling itself stays
/// legitimate, as at those doors.
fn refuse_over_ceiling_unit_price(unit_price_minor: i64) -> Result<(), PosHelperError> {
    if unit_price_minor > foundation::money::MAX_MINOR_UNITS {
        return Err(PosHelperError::Invalid(format!(
            "unit price {unit_price_minor} exceeds the maximum of {} minor units",
            foundation::money::MAX_MINOR_UNITS
        )));
    }
    Ok(())
}

/// Resolve the unit price for an `add_line` request (FRONTEND-03), from
/// the primitive fields of the bridge's `AddLineArgs` DTO.
///
/// # Errors
///
/// Returns [`PosHelperError::Invalid`] on an unparseable wire currency
/// or a unit price above the money ceiling.
pub fn line_unit_price(
    unit_price_minor: i64,
    unit_price_currency: Option<&str>,
    cart_currency: Currency,
) -> Result<Money, PosHelperError> {
    wire_unit_price(unit_price_minor, unit_price_currency, cart_currency)
}

/// Resolve the unit price for a reconstructed shortfall line
/// (FRONTEND-03 follow-up), from the primitive fields of the bridge's
/// `CartLineData` DTO. Mirrors [`line_unit_price`]: the line's own
/// currency crosses the IPC boundary so a mismatch is rejected instead of
/// silently re-stamped to the sale currency.
///
/// # Errors
///
/// Returns [`PosHelperError::Invalid`] on an unparseable wire currency
/// or a unit price above the money ceiling.
pub fn shortfall_line_unit_price(
    unit_price_minor: i64,
    unit_price_currency: Option<&str>,
    sale_currency: Currency,
) -> Result<Money, PosHelperError> {
    wire_unit_price(unit_price_minor, unit_price_currency, sale_currency)
}

/// The catalog price a SKU is supposed to be sold at: its variant price when the SKU
/// is a variant, otherwise the product price. `None` when the catalog does not know
/// the SKU (free-text/service lines), which keeps the legacy behaviour for those.
///
/// # Errors
///
/// Returns [`PosHelperError::Core`] when a catalog read fails, and
/// [`PosHelperError::Invalid`] when the SKU is blank or
/// control-bearing or the stored price is over the money ceiling.
pub fn catalog_unit_price(store: &Store<'_>, sku: &str) -> Result<Option<Money>, PosHelperError> {
    // Resolve the identity the cart line will carry, not the raw
    // wire spelling: the shortfall reconstruction passes the
    // caller's SKU string here to decide the override privilege,
    // then builds the line through `Sku::new`, which trims. Looking
    // the padded spelling up verbatim missed the catalog, read as
    // free-text exempt from that privilege, and still sold the
    // catalog item under its canonical SKU at the caller's price.
    // A blank or control-bearing SKU names no line (`Sku::new`
    // panics on it), so it refuses here instead of reading as
    // free-text.
    let sku = Sku::try_new(sku).ok_or_else(|| {
        PosHelperError::Invalid("sku must not be empty or contain control characters".into())
    })?;
    let sku = sku.as_str();
    let price = if let Some(variant) = store.get_product_variant(sku)? {
        if let Some(price) = variant.price {
            Some(price)
        } else {
            // An unpriced variant sells at the parent price
            // (a NULL variant price means "use parent price").
            // Looking the variant SKU up as a product found nothing, so the
            // line read as free-text and any price passed without the
            // override privilege. The stored `parent_sku` resolves
            // through the same trimmed identity as the wire SKU
            // above: a padded stored spelling (restored/imported
            // row) missed the exact-match parent lookup and read
            // as free-text the same way, and a blank or
            // control-bearing one names no product, so it refuses
            // here instead of exempting the line.
            let parent_sku = Sku::try_new(variant.parent_sku.as_str()).ok_or_else(|| {
                PosHelperError::Invalid(
                    "variant parent_sku must not be empty or contain control characters".into(),
                )
            })?;
            store
                .get_product(parent_sku.as_str())?
                .map(|product| product.product.price)
        }
    } else {
        store.get_product(sku)?.map(|product| product.product.price)
    };
    // A stored price above the money ceiling (restored/imported row;
    // the column CHECK is only `price_minor >= 0`) must not read back
    // as the sellable truth a caller price can match without the
    // override privilege, only for settlement to refuse it.
    if let Some(price) = price {
        refuse_over_ceiling_unit_price(price.minor_units)?;
    }
    Ok(price)
}

/// Load an active cart or refuse naming it. Shared by every cart door
/// that loads one, including `add_line`'s second load — the cart the
/// first phase just read can only vanish by racing it, so that copy of
/// the refusal was unreachable without the sharing.
///
/// # Errors
///
/// Returns [`PosHelperError::Invalid`] when no active cart carries the
/// id, and [`PosHelperError::Core`] when the read itself fails.
pub fn load_cart_or_refuse(store: &Store<'_>, cart_id: &CartId) -> Result<Cart, PosHelperError> {
    store
        .load_active_cart(cart_id)?
        .ok_or_else(|| PosHelperError::Invalid(format!("cart not found: {cart_id}")))
}

/// The cart/line mutation behind the bridge's override-line-price door,
/// with no permission check of its own (the gate runs in the caller,
/// verbatim order).
///
/// # Errors
///
/// Returns [`PosHelperError::Invalid`] for a negative or
/// over-ceiling price, a missing
/// cart or line, or a refused override, and [`PosHelperError::Core`]
/// when a store read or write fails.
pub fn run_override_line_price_unchecked(
    db: &rusqlite::Connection,
    cart_id: &CartId,
    line_id: &LineId,
    new_price_minor: i64,
) -> Result<(), PosHelperError> {
    // The cart model never allows a negative price: `add_line`
    // refuses one at creation and the tax door refuses one in a preview,
    // so an override must not be the one door that mints a negative-priced
    // line. Zero stays legitimate (a comped line), as at add time.
    if new_price_minor < 0 {
        return Err(PosHelperError::Invalid(format!(
            "new price must be >= 0, got {new_price_minor}"
        )));
    }
    refuse_over_ceiling_unit_price(new_price_minor)?;
    let store = Store::new(db);
    let mut cart = load_cart_or_refuse(&store, cart_id)?;

    let currency = cart.currency();
    let new_price = Money {
        minor_units: new_price_minor,
        currency,
    };

    let line = cart
        .lines_mut()
        .iter_mut()
        .find(|l| l.id == *line_id)
        .ok_or_else(|| PosHelperError::Invalid(format!("line not found: {line_id}")))?;

    line.set_overridden_price(new_price)
        .map_err(|e| PosHelperError::Invalid(e.to_string()))?;

    store.save_active_cart(&cart, None)?;

    tracing::info!(%cart_id, %line_id, new_price_minor, "line price overridden");
    Ok(())
}

/// The cart/line mutation behind the bridge's set-line-course door,
/// with no permission check of its own (the gate runs in the caller,
/// verbatim order).
///
/// # Errors
///
/// Returns [`PosHelperError::Invalid`] for a missing cart or line, and
/// [`PosHelperError::Core`] when a store read or write fails.
pub fn run_set_line_course_unchecked(
    db: &rusqlite::Connection,
    cart_id: &CartId,
    line_id: &LineId,
    course: Option<&str>,
    coursing_status: Option<&str>,
) -> Result<(), PosHelperError> {
    let store = Store::new(db);
    let mut cart = load_cart_or_refuse(&store, cart_id)?;

    let (assigned_course, assigned_status) = {
        let line = cart
            .lines_mut()
            .iter_mut()
            .find(|l| l.id == *line_id)
            .ok_or_else(|| PosHelperError::Invalid(format!("line not found: {line_id}")))?;
        line.set_course(course);
        if line.course.is_none() {
            // Clearing the course clears the status even when a status is
            // sent alongside: a fired status must not outlive its course.
            line.set_coursing_status(None);
        } else if let Some(status) = coursing_status {
            line.set_coursing_status(Some(status));
        } else if line.coursing_status.is_none() {
            line.set_coursing_status(Some("hold"));
        }
        (line.course.clone(), line.coursing_status.clone())
    };

    store.save_active_cart(&cart, None)?;

    tracing::info!(%cart_id, %line_id, course = ?assigned_course, coursing_status = ?assigned_status, "line course assigned");
    Ok(())
}

/// Narrow a wire `discount_percent` (`i64`) to the `Percentage` the cart takes.
///
/// The ONE place this narrowing happens, because the two doors that need it
/// disagreed and the disagreement moved money. `as u8` TRUNCATES rather than
/// clamps — 300 becomes 44, 256 becomes 0 — and `Percentage::new` then accepts
/// the truncated value, so an out-of-range request became a valid-but-wrong
/// discount instead of a refusal. The preview door had always clamped with
/// `.min(100)`; the shortfall checkout door had not, so a cart previewed at
/// 100% was charged at 44%.
///
/// Clamping is the right resolution of the two candidate behaviours: the
/// preview door's `.min(100)` is the one already shipped and already tested,
/// and `Percentage`'s own ceiling is 100, so "everything above the maximum
/// means the maximum" is the reading the type already commits to.
#[must_use]
pub fn checkout_discount_percent(discount_percent: i64) -> i64 {
    discount_percent.clamp(0, 100)
}

/// One cart line for the lines-based promotion preview, in the primitive
/// shape the bridge's `PreviewLineArgs` DTO adapts into.
#[derive(Debug, Clone)]
pub struct PreviewCartLine {
    /// Product SKU.
    pub sku: String,
    /// Quantity.
    pub qty: i64,
    /// Unit price in minor units.
    pub unit_price_minor: i64,
    /// ISO-4217 code of the unit price currency.
    pub unit_price_currency: String,
}

/// Build an in-memory cart mirroring the client's displayed cart for the
/// lines-based promotion preview (no persistence, no cart id needed).
///
/// # Errors
///
/// Returns [`PosHelperError::Invalid`] for an empty line set, a blank
/// or control-bearing SKU, a negative or over-ceiling unit price,
/// a non-positive
/// quantity, an unparseable currency, or a line the cart refuses.
pub fn build_preview_cart(
    lines: &[PreviewCartLine],
    discount_percent: i64,
) -> Result<Cart, PosHelperError> {
    let first = lines
        .first()
        .ok_or_else(|| PosHelperError::Invalid("cannot preview an empty cart".into()))?;
    let parse_currency = |code: &str| -> Result<Currency, PosHelperError> {
        code.parse()
            .map_err(|_| PosHelperError::Invalid(format!("invalid currency code: {code}")))
    };
    let mut cart = Cart::new(parse_currency(&first.unit_price_currency)?);
    for l in lines {
        // The same caller-line guards the shortfall checkout
        // reconstruction applies: a blank SKU must refuse here
        // instead of panicking in `Sku::new` below (the F08 shape),
        // and a negative unit price must refuse as Invalid at the
        // door instead of previewing a payable below the goods. An
        // interior control character is the other shape `Sku::new`
        // asserts on, so the SKU is built through `try_new` and
        // refused the same way rather than crashing the preview.
        if l.sku.trim().is_empty() {
            return Err(PosHelperError::Invalid("sku must not be empty".into()));
        }
        let sku = Sku::try_new(l.sku.clone()).ok_or_else(|| {
            PosHelperError::Invalid("sku must not contain control characters".into())
        })?;
        if l.unit_price_minor < 0 {
            return Err(PosHelperError::Invalid(format!(
                "unit price must be >= 0, got {}",
                l.unit_price_minor
            )));
        }
        refuse_over_ceiling_unit_price(l.unit_price_minor)?;
        // F08 (round 109): qty is the caller's, and `CartLine::new` asserts it.
        if l.qty <= 0 {
            return Err(PosHelperError::Invalid(format!(
                "qty must be positive, got {}",
                l.qty
            )));
        }
        cart.add_line(kasirmu_core::CartLine::new(
            sku,
            l.qty,
            Money {
                minor_units: l.unit_price_minor,
                currency: parse_currency(&l.unit_price_currency)?,
            },
        ))
        .map_err(|e| PosHelperError::Invalid(format!("cart line rejected: {e}")))?;
    }
    if discount_percent > 0
        && let Some(pct) =
            foundation::Percentage::new(checkout_discount_percent(discount_percent) as u8)
    {
        cart.set_discount(pct, None);
    }
    Ok(cart)
}

/// The `bill_type` value marking a held cart as an open bill.
pub const BILL_TYPE_OPEN_BILL: &str = "open_bill";

/// True when the session is bound to the Restaurant POS workspace vertical.
///
/// The vertical is read from `session.type_key` — validated by `create_session`
/// against the licence's `allowed_types` and fixed for the session's lifetime —
/// which is what makes it a sound basis for an authorization decision, unlike
/// the request's `bill_type`, which arrives afresh on every call and was
/// previously trusted exactly as sent.
///
/// Named `…_workspace`, not `is_restaurant_pos`, to keep it distinct from
/// `SessionContext::restaurant_pos_id`: that field is a **terminal id** (the
/// ADR #40 peer-terminal binding used to resolve the effective store), not a
/// vertical. The two are unrelated and only the name distinguishes them.
///
/// An open bill is a Restaurant POS concept: its only reader, the
/// bridge's list-open-bills door, is reached from the restaurant terminal
/// alone, and the shared `PaymentModal` offers it as the "Open Bill"
/// tender. Every other vertical — [`kasirmu_core::workspace_type::STORE_POS`],
/// `kds`, `warehouse`, `admin` — is refused.
pub fn is_restaurant_pos_workspace(session: &kasirmu_core::session::SessionContext) -> bool {
    kasirmu_core::workspace_type::is_restaurant_pos_type(&session.type_key)
}

/// Serde default for the held-cart `bill_type`: a plain hold, not an open bill.
pub fn default_bill_type() -> String {
    "hold".to_string()
}

#[cfg(test)]
#[path = "pos_helpers_tests.rs"]
mod tests;
