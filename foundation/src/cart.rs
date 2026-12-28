/*
findings: exemplary — MONEY-AUDIT-3 fixes verified intact (CartLine::total fails closed on serde-bypassed qty<=0; discount_amount never masks with .or(Some(zero))); fixed discount capped at the payable floored at zero; negative persisted fixed discount reads as none in both total and discount_amount; debug_assert currency guards for direct-field mutation.
next: none | perf: discount folds lines once
*/
//! Cart and CartLine — the in-memory sale pipeline.
//!
//! A `Cart` is created with a [`Currency`], lines are added via
//! [`Cart::add_line`], and the total is computed by summing line totals
//! in checked arithmetic.

use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

use crate::money::{Currency, Money};
use crate::percentage::Percentage;
use crate::sku::{LineId, Sku};

/// Unique identifier for a cart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CartId(pub Uuid);

/// Specta shape for `CartId`: serde writes the UUID string; `Uuid` has
/// no specta impl, so delegate to `String` rather than enabling a
/// feature flag for one newtype.
impl specta::Type for CartId {
    fn definition(types: &mut specta::Types) -> specta::datatype::DataType {
        String::definition(types)
    }
}

impl CartId {
    /// Create a new cart identifier backed by a UUID v7.
    #[must_use]
    pub fn new() -> Self {
        Self(Uuid::now_v7())
    }
}

impl Default for CartId {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Display for CartId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

/// Normalize a restaurant course identifier to the canonical KDS vocabulary
/// (`appetizer | main | side | dessert | beverage`).
///
/// The legacy POS value `"drinks"` maps to `"beverage"`; an empty or
/// whitespace-only value maps to `None` (opt-in coursing — unassigned lines
/// stay `None` and the KDS sorts them last under "other").
#[must_use]
pub fn normalize_course(course: Option<&str>) -> Option<String> {
    match course.map(str::trim) {
        None | Some("") => None,
        Some("drinks") => Some("beverage".to_owned()),
        Some(c) => Some(c.to_owned()),
    }
}

/// A single line in a cart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CartLine {
    /// Unique line identifier.
    pub id: LineId,
    /// The product SKU.
    pub sku: Sku,
    /// Quantity ordered (must be > 0).
    pub qty: i64,
    /// Base unit price (before per-line override).
    pub unit_price: Money,
    /// Optional per-line price override.
    pub overridden_price: Option<Money>,
    /// Restaurant course assignment (e.g. "appetizer", "main").
    /// `None` for non-restaurant lines or unassigned lines. `#[serde(default)]`
    /// so carts persisted before this field existed still deserialize.
    #[serde(default)]
    pub course: Option<String>,
    /// Restaurant coursing status (e.g. "hold", "fired"). (ADR-68)
    /// `None` for non-coursed or unassigned lines. `#[serde(default)]`
    /// so carts persisted before this field existed still deserialize cleanly.
    #[serde(default)]
    pub coursing_status: Option<String>,
    /// Modifier choices serialized as a JSON string array of KdsModifier / ModifierSelection objects.
    /// `None` or empty string when no modifiers.
    #[serde(default)]
    pub modifiers_json: Option<String>,
    /// Optional custom customer/kitchen note for this line item (e.g. "less ice", "allergies: peanuts").
    #[serde(default)]
    pub note: Option<String>,
}

/// Refusals from the fallible [`CartLine`] constructors.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CartLineError {
    /// A cart line's quantity must be a positive integer.
    #[error("cart line quantity must be positive, got {0}")]
    NonPositiveQty(i64),
}

impl CartLine {
    /// Construct a new line. `qty` is asserted > 0.
    ///
    /// # Panics
    /// Panics if `qty <= 0`. Use [`CartLine::try_new`] for quantities that arrive
    /// from outside the process (IPC payloads, sync apply), where a bad value must
    /// become an error rather than a panic.
    pub fn new(sku: Sku, qty: i64, unit_price: Money) -> Self {
        assert!(qty > 0, "qty must be > 0, got {qty}");
        Self::build(sku, qty, unit_price)
    }

    /// Fallible constructor: refuses `qty <= 0` instead of asserting.
    ///
    /// # Errors
    /// Returns [`CartLineError::NonPositiveQty`] when `qty <= 0`.
    pub fn try_new(sku: Sku, qty: i64, unit_price: Money) -> Result<Self, CartLineError> {
        if qty <= 0 {
            return Err(CartLineError::NonPositiveQty(qty));
        }
        Ok(Self::build(sku, qty, unit_price))
    }

    /// Shared body of both constructors; each enforces its own quantity contract.
    fn build(sku: Sku, qty: i64, unit_price: Money) -> Self {
        Self {
            id: LineId::new(),
            sku,
            qty,
            unit_price,
            overridden_price: None,
            course: None,
            coursing_status: None,
            modifiers_json: None,
            note: None,
        }
    }

    /// Total for this line: `unit_price * qty`, in minor units.
    /// If [`overridden_price`](Self::overridden_price) is set, uses that instead.
    ///
    /// # Panics (debug only)
    ///
    /// In debug builds, panics if `overridden_price` is set but its currency
    /// does not match `unit_price.currency`. This guards against direct field
    /// mutation bypassing [`set_overridden_price`](Self::set_overridden_price).
    ///
    /// # Errors
    ///
    /// Returns `None` on `i64` overflow, when `qty <= 0`, or when the
    /// unit or overridden price is negative. Neither can occur through
    /// the doors (the constructor asserts `qty > 0`; add-line and
    /// price-override refuse a negative price, zero staying a
    /// legitimate comped line), but both CAN occur through `serde`
    /// deserialization of a persisted cart (the fields are public and
    /// `Deserialize` runs no door). Returning `None` makes a corrupt
    /// persisted line fail closed instead of silently computing a
    /// zero or negative total -- a negative price under a percentage
    /// discount would otherwise raise the payable toward zero and
    /// report a negative discount amount.
    #[must_use]
    pub fn total(&self) -> Option<Money> {
        if self.qty <= 0
            || self.unit_price.minor_units < 0
            || self
                .overridden_price
                .is_some_and(|price| price.minor_units < 0)
        {
            return None;
        }
        let price = self.overridden_price.unwrap_or(self.unit_price);
        debug_assert!(
            price.currency == self.unit_price.currency,
            "CartLine::total: overridden_price currency ({}) does not match unit_price currency ({})",
            price.currency,
            self.unit_price.currency
        );
        price.checked_mul(self.qty)
    }

    /// Override the unit price for this line.
    ///
    /// Returns `Err(CartError::CurrencyMismatch)` if `price.currency`
    /// does not match `self.unit_price.currency`.
    pub fn set_overridden_price(&mut self, price: Money) -> Result<(), CartError> {
        if price.currency != self.unit_price.currency {
            return Err(CartError::CurrencyMismatch {
                cart: self.unit_price.currency.to_string(),
                line: price.currency.to_string(),
            });
        }
        self.overridden_price = Some(price);
        Ok(())
    }

    /// Assign (or clear) the restaurant course for this line.
    ///
    /// The value is normalized through [`normalize_course`]: legacy `"drinks"`
    /// becomes `"beverage"`, and an empty value clears the assignment.
    pub fn set_course(&mut self, course: Option<&str>) {
        self.course = normalize_course(course);
    }

    /// Read the coursing status for this line (ADR-68).
    #[must_use]
    pub fn coursing_status(&self) -> Option<&str> {
        self.coursing_status.as_deref()
    }

    /// Set (or clear) the coursing status for this line (ADR-68).
    ///
    /// Values are trimmed and converted to lowercase (e.g. `"hold"`, `"fired"`).
    /// Empty string or None clears the status.
    pub fn set_coursing_status(&mut self, status: Option<&str>) {
        self.coursing_status = match status.map(str::trim) {
            Some(s) if !s.is_empty() => Some(s.to_ascii_lowercase()),
            _ => None,
        };
    }

    /// Set (or clear) modifiers serialized as JSON for this line.
    pub fn set_modifiers(&mut self, modifiers_json: Option<String>) {
        self.modifiers_json = match modifiers_json {
            Some(s) if !s.trim().is_empty() => Some(s),
            _ => None,
        };
    }

    /// Set (or clear) the custom note for this line.
    pub fn set_note(&mut self, note: Option<String>) {
        self.note = match note {
            Some(s) if !s.trim().is_empty() => Some(s),
            _ => None,
        };
    }
}

/// Failure modes for cart mutations.
#[derive(Debug, Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum CartError {
    /// Line currency does not match the cart currency.
    #[error("currency mismatch: cart is {cart}, line is {line}")]
    CurrencyMismatch {
        /// Cart currency code.
        cart: String,
        /// Line currency code.
        line: String,
    },
    /// Attempted to remove a SKU that is not in the cart.
    #[error("sku not in cart: {0}")]
    SkuNotInCart(String),
}

/// An open cart scoped to a single currency.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cart {
    id: CartId,
    currency: Currency,
    lines: Vec<CartLine>,
    #[serde(default)]
    discount_percent: Percentage,
    #[serde(default)]
    discount_label: Option<String>,
    /// Fixed discount in minor currency units, applied after any percentage discount.
    #[serde(default)]
    fixed_discount_minor: i64,
}

impl Cart {
    /// Create a new empty cart in the given currency.
    #[must_use]
    pub fn new(currency: Currency) -> Self {
        Self {
            id: CartId::new(),
            currency,
            lines: Vec::new(),
            discount_percent: Percentage::zero(),
            discount_label: None,
            fixed_discount_minor: 0,
        }
    }

    /// Return the cart's unique identifier.
    #[must_use]
    pub fn id(&self) -> CartId {
        self.id
    }
    /// Return the currency scoped to this cart.
    #[must_use]
    pub fn currency(&self) -> Currency {
        self.currency
    }
    /// Return a shared reference to the line items.
    #[must_use]
    pub fn lines(&self) -> &[CartLine] {
        &self.lines
    }
    /// Return a mutable reference to the line items.
    pub fn lines_mut(&mut self) -> &mut [CartLine] {
        &mut self.lines
    }
    /// Return the number of line items.
    #[must_use]
    pub fn line_count(&self) -> usize {
        self.lines.len()
    }
    /// Return the discount percentage as an integer (0–100).
    #[must_use]
    pub fn discount_percent(&self) -> i64 {
        i64::from(self.discount_percent.get())
    }
    /// Return an optional label for the current discount.
    #[must_use]
    pub fn discount_label(&self) -> Option<&str> {
        self.discount_label.as_deref()
    }

    /// Get the discount as a [`Percentage`] value.
    #[must_use]
    pub fn discount_percentage(&self) -> Percentage {
        self.discount_percent
    }

    /// Set a cart-level percentage discount and clear any fixed discount.
    pub fn set_discount(&mut self, percent: Percentage, label: Option<String>) {
        self.discount_percent = percent;
        self.fixed_discount_minor = 0;
        self.discount_label = if percent.get() == 0 { None } else { label };
    }

    /// Set a fixed cart discount in minor currency units.
    ///
    /// The amount is capped at the cart's payable total when the total is
    /// calculated, so a discount can safely be applied before all lines exist.
    pub fn set_fixed_discount(&mut self, minor_units: i64, label: Option<String>) {
        self.fixed_discount_minor = minor_units.max(0);
        self.discount_label = if self.fixed_discount_minor == 0 {
            None
        } else {
            label
        };
    }

    /// Return the fixed discount in minor currency units.
    #[must_use]
    pub fn fixed_discount_minor(&self) -> i64 {
        self.fixed_discount_minor
    }

    /// Append a line. Returns `Err` on currency mismatch.
    pub fn add_line(&mut self, line: CartLine) -> Result<LineId, CartError> {
        if line.unit_price.currency != self.currency {
            return Err(CartError::CurrencyMismatch {
                cart: currency_summary(self.currency),
                line: currency_summary(line.unit_price.currency),
            });
        }
        let id = line.id;
        self.lines.push(line);
        Ok(id)
    }

    /// Remove every line with the given SKU.
    pub fn remove_sku(&mut self, sku: &str) -> Result<usize, CartError> {
        let before = self.lines.len();
        self.lines.retain(|l| l.sku.as_str() != sku);
        let removed = before - self.lines.len();
        if removed == 0 {
            Err(CartError::SkuNotInCart(sku.to_owned()))
        } else {
            Ok(removed)
        }
    }

    /// Sum of all line totals, minus any discount.
    ///
    /// # Panics (debug only)
    ///
    /// In debug builds, panics if any line's effective currency (unit_price
    /// or overridden_price) does not match the cart's currency.
    ///
    /// Returns `None` on overflow or currency mismatch (both are
    /// caught by [`Money::checked_add`] in every profile).
    #[must_use]
    pub fn total(&self) -> Option<Money> {
        let mut acc = Money::zero(self.currency);
        for line in &self.lines {
            debug_assert!(
                line.unit_price.currency == self.currency,
                "Cart::total: line unit_price currency ({}) does not match cart currency ({})",
                line.unit_price.currency,
                self.currency
            );
            let t = line.total()?;
            acc = acc.checked_add(t)?;
        }
        if self.discount_percent.get() > 0 {
            acc = self.discount_percent.complement_apply_to(acc)?;
        }
        if self.fixed_discount_minor > 0 {
            // Cap the fixed discount at the payable total, floored at
            // zero: the cap must never raise a (corrupt, negative)
            // payable back toward zero, only lower a positive one.
            let capped = self.fixed_discount_minor.min(acc.minor_units.max(0));
            acc = acc.checked_sub(Money {
                minor_units: capped,
                currency: self.currency,
            })?;
        }
        Some(acc)
    }

    /// The discount amount in minor units, or 0 if no discount.
    ///
    /// # Panics (debug only)
    ///
    /// In debug builds, panics if any line's effective currency does not
    /// match the cart's currency.
    ///
    /// Returns `None` on overflow, currency mismatch, or a corrupt line
    /// (`qty <= 0` deserialized from a persisted cart) — the same
    /// fail-closed contract as [`Cart::total`](Self::total).
    #[must_use]
    pub fn discount_amount(&self) -> Option<Money> {
        let mut subtotal = Money::zero(self.currency);
        for line in &self.lines {
            debug_assert!(
                line.unit_price.currency == self.currency,
                "Cart::discount_amount: line unit_price currency ({}) does not match cart currency ({})",
                line.unit_price.currency,
                self.currency
            );
            let t = line.total()?;
            subtotal = subtotal.checked_add(t)?;
        }
        // A negative fixed discount reads as no fixed discount, the
        // same reading `total` gives it: `set_fixed_discount` clamps
        // to zero, but a persisted cart deserializes past the setter,
        // and reporting the raw negative here broke the identity
        // `subtotal == total + discount_amount` (a negative discount
        // on a cart whose payable never moved).
        let fixed_minor = self.fixed_discount_minor.max(0);
        if self.discount_percent.get() == 0 && fixed_minor == 0 {
            return Some(Money::zero(self.currency));
        }
        let discounted = if self.discount_percent.get() > 0 {
            self.discount_percent.complement_apply_to(subtotal)?
        } else {
            subtotal
        };
        // Cap as `total` caps — at the discounted payable, floored at
        // zero — so the subtraction cannot underflow. `?` propagates
        // any overflow as `None` — we deliberately do NOT fall back to
        // a zero discount here, because a failure means the discount
        // amount is unknown, not zero.
        let capped = Money {
            minor_units: fixed_minor.min(discounted.minor_units.max(0)),
            currency: self.currency,
        };
        let total_after_discount = discounted.checked_sub(capped)?;
        subtotal.checked_sub(total_after_discount)
    }
}

fn currency_summary(c: Currency) -> String {
    std::str::from_utf8(&c.0).unwrap_or("???").to_owned()
}

#[cfg(test)]
#[path = "cart_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "cart_proptests.rs"]
mod proptests;
