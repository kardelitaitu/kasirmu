/*
last audited 25-07-26 by RSA-Agent (foundation slice A: money deep read)
crate: foundation (money.rs) | status: SAFE | lint: CLEAN
findings: exemplary — checked_* arithmetic everywhere with documented i64::MIN edges; currency mismatch -> None (no silent cross-currency math); deliberate no-Ord with PartialOrd-only rationale documented; format_minor handles i64::MIN via unsigned_abs + explicit sign; exponent table sync documented across migrations/cli/frontend; MONEY-AUDIT-1/2 fixes verified intact; serde-only Default fallback documented and fenced
next: none | perf: checked ops branch-predictable
*/
//! Money and currency primitives.
//!
//! Money is **always** stored as integer minor units (e.g., cents for USD,
//! paise for INR; IDR/JPY/KRW have a 0 exponent so the minor unit IS the
//! Rupiah/Yen/Won). Pair with an ISO-4217 currency code for display.
//! Floating point is forbidden anywhere in the money path.

use serde::{Deserialize, Serialize};
use std::str::FromStr;

/// Sane upper ceiling for ONE money amount entering the system — a unit
/// price, a sale/refund/payment total, a tender leg (MONEY-BOUNDS).
///
/// `1_000_000_000_000` minor units is Rp 1 trillion for IDR (exponent 0),
/// USD 10 billion for USD (exponent 2) and KWD 1 billion for KWD
/// (exponent 3): orders of magnitude above any real point-of-sale
/// transaction, yet far enough below `i64::MAX` that summing millions of
/// ceiling-sized amounts still cannot overflow. It is an INGEST policy,
/// not a property of [`Money`] itself: `Money` stays signed and lossless
/// at the i64 extremes (adjustments, wire round-trips), and lifetime
/// aggregates (a chain's cumulative revenue, a customer's lifetime spend)
/// are NOT capped by it — those paths use checked arithmetic and refuse
/// on overflow instead. Enforce it at ingest boundaries via
/// [`minor_within_ceiling`] / [`Money::within_ceiling`].
pub const MAX_MINOR_UNITS: i64 = 1_000_000_000_000;

/// Whether `minor_units` is within [`MAX_MINOR_UNITS`] in magnitude.
/// `i64::MIN` is refused without ever negating it.
#[must_use]
pub fn minor_within_ceiling(minor_units: i64) -> bool {
    (-MAX_MINOR_UNITS..=MAX_MINOR_UNITS).contains(&minor_units)
}

/// The most minor units one refund may claim against a sale line
/// that booked `booked` over `sold_qty` units, when `refund_qty`
/// units are being refunded and `prior_claimed` was already claimed
/// by earlier refunds of the same line. Two bounds, one ceiling:
///
/// - PER REFUND — the pro-rata share `booked * refund_qty /
///   sold_qty`, plus ONE minor unit of tolerance for a refund UI
///   that derives a unit price by division and multiplies back.
/// - CUMULATIVE — `booked + 1 - prior_claimed`: the tolerance
///   belongs to the whole sequence, not to each split refund.
///   Granting it per refund lets many small refunds book multiples
///   of the booked value (a line booked at 10 over 10 units refunds
///   2 per unit in ten one-unit refunds, booking 20); the final
///   refund absorbs the residual instead.
///
/// A negative booked value (legacy/corrupt row) conserves against
/// zero, and a negative `prior_claimed` (a corrupt SUM over legacy
/// rows) conserves like zero prior claims — it must never expand
/// the cumulative arm, or an over-quantity refund against corrupt
/// rows would mint value above `booked + 1`. The result may be
/// negative when prior claims already exceed the booked value;
/// callers compare against `max(0)` so a zero claim, which
/// worsens nothing, is never refused. Exact in
/// `i128` (an `i64 * i64` product cannot overflow it); no float.
#[must_use]
pub fn refund_line_claim_ceiling(
    booked: i64,
    sold_qty: i64,
    refund_qty: i64,
    prior_claimed: i64,
) -> i128 {
    let booked = i128::from(booked);
    let per_refund = (booked * i128::from(refund_qty) / i128::from(sold_qty).max(1)).max(0) + 1;
    per_refund.min(booked.max(0) + 1 - i128::from(prior_claimed.max(0)))
}

/// A monetary amount in the smallest unit of a currency.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, specta::Type)]
pub struct Money {
    /// Amount in the smallest currency unit (e.g., cents for USD).
    pub minor_units: i64,
    /// ISO-4217 currency code, e.g. "USD", "IDR", "EUR".
    pub currency: Currency,
}

/// `serde`-default fallback only — **never construct business money this
/// way**.
///
/// This impl exists so `#[serde(default)]` fields of type `Money` can
/// deserialize legacy payloads that omit the key. The currency is
/// hard-coded to USD, which is almost certainly NOT the sale's currency —
/// the value is a stand-in, not real money.
///
/// **Exactly three fields rely on it today**, all in
/// `foundation/src/sales.rs`: `SaleLine::tax_amount`, `Sale::subtotal` and
/// `Sale::tax_total`. Re-derive with `git grep -n 'serde(default)'` over
/// every non-test `.rs` and read the next three lines for a `Money` type —
/// deliberately NO LINE NUMBERS here, because the first draft of this very
/// sentence cited :122 and :126 and both were wrong within the same edit. A
/// field NAME survives a refactor; a line number does not. The previous
/// revision of
/// this comment named `modules/sales` `SaleLine::tax_amount` and
/// `Sale::subtotal`, which had been wrong for long enough that neither field
/// existed at that path any more, and it omitted `tax_total` entirely. A
/// doc comment that lists call sites is a claim, and a stale claim about a
/// STAND-IN CURRENCY is worse than no claim: it sends a reader looking in a
/// file that no longer holds the risk.
///
/// The risk this fallback creates is smaller than it looks, and the reason is
/// worth recording: `minor_units` is ZERO, so the stand-in is zero money, and
/// `Money`'s arithmetic refuses to combine currencies. `checked_add` returns
/// `None` on a mismatch, which is how the refund path rejects a mixed-currency
/// line (`crates/kasirmu-bridge/src/refunds.rs:142`). A defaulted
/// `tax_amount` therefore cannot silently corrupt a total; it can only be
/// compared, and the comparison fails closed.
///
/// All production construction goes through [`Money::zero`] or
/// [`Money::from_major`], which take an explicit currency. Do not add new
/// call sites of `Money::default()`; if you need a serde fallback for a
/// new field, use `#[serde(default = "...")]` with a function that builds
/// `Money::zero` in the correct currency.
impl Default for Money {
    fn default() -> Self {
        Self {
            minor_units: 0,
            currency: Currency(*b"USD"),
        }
    }
}

/// Error returned by [`Currency`]'s [`FromStr`] impl when the input is
/// not a valid ISO-4217 alpha-3 code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InvalidCurrencyCode;

impl std::fmt::Display for InvalidCurrencyCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("expected a 3-letter ISO-4217 currency code")
    }
}

impl std::error::Error for InvalidCurrencyCode {}

/// An ISO-4217 alpha-3 currency code stored as 3 raw ASCII bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Currency(pub [u8; 3]);

impl Currency {
    /// The number of decimal places used by this currency.
    ///
    /// ISO-4217 minor-unit exponent: IDR/JPY/KRW/VND/CLP/ISK/HUF = 0,
    /// KWD/OMR/BHD/JOD/TND = 3, everything else = 2. This must stay in
    /// sync with the seeds in `crates/kasirmu-core/migrations/20260813_init.sql`,
    /// `crates/kasirmu-cli` (init-db) and the frontend `MINOR_UNIT_EXPONENT`
    /// (ui/src/types/domain.ts) — all treat IDR as 0 (the Rupiah has no
    /// circulating minor unit).
    pub fn minor_unit_exponent(&self) -> u32 {
        match &self.0 {
            b"IDR" | b"JPY" | b"KRW" | b"VND" | b"CLP" | b"ISK" | b"HUF" => 0,
            b"KWD" | b"OMR" | b"BHD" | b"JOD" | b"TND" => 3,
            _ => 2,
        }
    }
}

/// Render a minor-unit amount as a major-unit decimal string using the
/// currency's ISO-4217 minor-unit exponent — e.g. `1_200` USD minor →
/// `"12.00"`, `4_450_000` IDR minor → `"4450000"`, `12` KWD minor →
/// `"0.012"`. No currency symbol/code is appended; the caller adds
/// context (symbol, "off", etc.).
#[must_use]
pub fn format_minor(minor: i64, currency: Currency) -> String {
    let exp = currency.minor_unit_exponent();
    if exp == 0 {
        minor.to_string()
    } else {
        let div = 10_i64.pow(exp);
        let major = minor / div;
        // `minor % div` keeps the dividend's sign (never overflows); take
        // the unsigned magnitude so `i64::MIN` cannot panic (`abs()` would)
        // or render as a negative fraction.
        let frac = (minor % div).unsigned_abs();
        // Integer division truncates toward zero, so a negative sub-major
        // amount (e.g. -12 cents) would otherwise render as "0.12" and lose
        // its sign — prefix it explicitly.
        let sign = if minor < 0 && major == 0 { "-" } else { "" };
        format!("{sign}{major}.{:0width$}", frac, width = exp as usize)
    }
}

impl std::fmt::Display for Currency {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = std::str::from_utf8(&self.0).unwrap_or("???");
        f.write_str(s)
    }
}

impl FromStr for Currency {
    type Err = InvalidCurrencyCode;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let bytes = s.as_bytes();
        if bytes.len() != 3 || !bytes.iter().all(u8::is_ascii_alphabetic) {
            return Err(InvalidCurrencyCode);
        }
        let mut out = [0u8; 3];
        // Normalise to uppercase so e.g. "jpy" and "JPY" produce the same
        // Currency value and match the same minor_unit_exponent patterns.
        for (i, b) in bytes.iter().enumerate() {
            out[i] = b.to_ascii_uppercase();
        }
        Ok(Self(out))
    }
}

/// Specta shape for `Currency`: the wire is the ISO code string (see the
/// manual `Serialize` below), not the `[u8; 3]` storage — a derive would
/// generate a number tuple and lie about every Money crossing IPC.
impl specta::Type for Currency {
    fn definition(types: &mut specta::Types) -> specta::datatype::DataType {
        String::definition(types)
    }
}

impl Serialize for Currency {
    fn serialize<S: serde::Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        // Canonical-or-refuse, mirroring the producer-side
        // `currency_str` policy in kasirmu-core: the bytes are pub,
        // so a caller can mint `Currency(*b"usd")` — or garbage —
        // bypassing `FromStr`. Emitting the raw bytes verbatim
        // would write money that reads back as a different
        // currency (`usd` -> `USD`) or not at all (`U1D`, NUL
        // bytes: serialise succeeds, deserialise refuses). Emit
        // the canonical code, or refuse here at write time.
        let canonical = std::str::from_utf8(&self.0)
            .ok()
            .and_then(|raw| raw.parse::<Currency>().ok())
            .ok_or_else(|| {
                serde::ser::Error::custom(format!(
                    "invalid currency bytes: {:?} are not an ISO-4217 code",
                    String::from_utf8_lossy(&self.0)
                ))
            })?;
        ser.serialize_str(&canonical.to_string())
    }
}

impl<'de> Deserialize<'de> for Currency {
    fn deserialize<D: serde::Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        let s = String::deserialize(de)?;
        s.parse::<Currency>().map_err(serde::de::Error::custom)
    }
}

/// Named-field map only — deliberately NOT derived. The derive
/// also accepts the positional seq form (`[5,"USD"]`), letting an
/// array minted for another context be read as an amount; the wire
/// shape is the object `Serialize` emits. Unknown fields stay
/// tolerated (forward compatibility), duplicates and missing
/// fields refuse, exactly as the derive behaved on maps.
impl<'de> Deserialize<'de> for Money {
    fn deserialize<D: serde::Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        enum Field {
            MinorUnits,
            Currency,
            Unknown,
        }
        impl<'de> Deserialize<'de> for Field {
            fn deserialize<D: serde::Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
                struct FieldVisitor;
                impl serde::de::Visitor<'_> for FieldVisitor {
                    type Value = Field;
                    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                        f.write_str("`minor_units` or `currency`")
                    }
                    fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Field, E> {
                        Ok(match v {
                            "minor_units" => Field::MinorUnits,
                            "currency" => Field::Currency,
                            _ => Field::Unknown,
                        })
                    }
                }
                de.deserialize_identifier(FieldVisitor)
            }
        }
        struct MoneyVisitor;
        impl<'de> serde::de::Visitor<'de> for MoneyVisitor {
            type Value = Money;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a money object with `minor_units` and `currency`")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut access: A,
            ) -> Result<Money, A::Error> {
                let mut minor_units: Option<i64> = None;
                let mut currency: Option<Currency> = None;
                while let Some(field) = access.next_key::<Field>()? {
                    match field {
                        Field::MinorUnits => {
                            if minor_units.is_some() {
                                return Err(serde::de::Error::duplicate_field("minor_units"));
                            }
                            minor_units = Some(access.next_value()?);
                        }
                        Field::Currency => {
                            if currency.is_some() {
                                return Err(serde::de::Error::duplicate_field("currency"));
                            }
                            currency = Some(access.next_value()?);
                        }
                        Field::Unknown => {
                            let _ = access.next_value::<serde::de::IgnoredAny>()?;
                        }
                    }
                }
                Ok(Money {
                    minor_units: minor_units
                        .ok_or_else(|| serde::de::Error::missing_field("minor_units"))?,
                    currency: currency
                        .ok_or_else(|| serde::de::Error::missing_field("currency"))?,
                })
            }
        }
        de.deserialize_map(MoneyVisitor)
    }
}

impl Money {
    /// Construct a zero amount in the given currency.
    #[must_use]
    pub fn zero(currency: Currency) -> Self {
        Self {
            minor_units: 0,
            currency,
        }
    }

    /// Construct from a major-unit amount (e.g., dollars).
    #[must_use]
    pub fn from_major(major: i64, currency: Currency) -> Option<Self> {
        let exp = currency.minor_unit_exponent();
        major.checked_mul(10_i64.pow(exp)).map(|minor_units| Self {
            minor_units,
            currency,
        })
    }

    /// Add two Money values. Returns `None` if currencies differ or overflow.
    #[must_use]
    pub fn checked_add(self, other: Money) -> Option<Money> {
        if self.currency != other.currency {
            return None;
        }
        self.minor_units
            .checked_add(other.minor_units)
            .map(|v| Self {
                minor_units: v,
                currency: self.currency,
            })
    }

    /// Subtract another Money value. Returns `None` if currencies differ
    /// or underflow.
    #[must_use]
    pub fn checked_sub(self, other: Money) -> Option<Money> {
        if self.currency != other.currency {
            return None;
        }
        self.minor_units
            .checked_sub(other.minor_units)
            .map(|v| Self {
                minor_units: v,
                currency: self.currency,
            })
    }

    /// Return the smaller of two amounts. Same currency.
    ///
    /// Returns `None` when the currencies differ — the same domain-error
    /// rule as [`checked_add`](Self::checked_add), so capping a USD amount
    /// at an EUR bound fails rather than silently comparing minor units.
    ///
    /// `Money` deliberately does not implement [`Ord`] (a total order
    /// across currencies would let `USD 1 < EUR 0` hold), so `Ord::min`
    /// is unavailable; this inherent method is the Ord-free,
    /// same-currency replacement for the raw-i64 cap-and-rewrap pattern.
    /// It cannot overflow, so it needs no `checked_` variant.
    #[must_use]
    pub fn min(self, other: Money) -> Option<Money> {
        if self.currency != other.currency {
            return None;
        }
        Some(if self.minor_units <= other.minor_units {
            self
        } else {
            other
        })
    }

    /// Multiply the minor-units amount by an integer scalar. Keeps the
    /// same currency. Returns `None` on overflow.
    #[must_use]
    pub fn checked_mul(self, scalar: i64) -> Option<Money> {
        self.minor_units.checked_mul(scalar).map(|v| Self {
            minor_units: v,
            currency: self.currency,
        })
    }

    /// Divide the minor-units amount by an integer divisor. Keeps the
    /// same currency. Returns `None` on overflow or division by zero.
    #[must_use]
    pub fn checked_div(self, divisor: i64) -> Option<Money> {
        self.minor_units.checked_div(divisor).map(|v| Self {
            minor_units: v,
            currency: self.currency,
        })
    }

    /// Negate the amount. Same currency. Returns `None` on `i64::MIN`
    /// overflow (where [`negate`](Self::negate) would panic).
    #[must_use]
    pub fn checked_negate(self) -> Option<Money> {
        self.minor_units.checked_neg().map(|v| Self {
            minor_units: v,
            currency: self.currency,
        })
    }

    /// Absolute value of the amount. Same currency. Returns `None` on
    /// `i64::MIN` overflow (where [`abs`](Self::abs) would panic).
    #[must_use]
    pub fn checked_abs(self) -> Option<Money> {
        self.minor_units.checked_abs().map(|v| Self {
            minor_units: v,
            currency: self.currency,
        })
    }

    /// Negate the amount. Positive becomes negative and vice versa.
    /// Same currency.
    ///
    /// ⚠️ **Panics on `i64::MIN` in release builds** (wraps in dev) —
    /// same behaviour as `i64::neg`. Prefer
    /// [`checked_negate`](Self::checked_negate) when the amount could be
    /// `i64::MIN`.
    #[must_use]
    pub fn negate(self) -> Money {
        Money {
            minor_units: -self.minor_units,
            currency: self.currency,
        }
    }

    /// Absolute value of the amount. Same currency.
    ///
    /// ⚠️ **Panics on `i64::MIN` in release builds** (wraps in dev) —
    /// same behaviour as [`i64::abs`]. Prefer
    /// [`checked_abs`](Self::checked_abs) when the amount could be
    /// `i64::MIN`.
    #[must_use]
    pub fn abs(self) -> Money {
        Money {
            minor_units: self.minor_units.abs(),
            currency: self.currency,
        }
    }

    /// Check whether the amount is zero.
    #[must_use]
    pub fn is_zero(&self) -> bool {
        self.minor_units == 0
    }

    /// Whether this amount is within the ingest ceiling
    /// ([`MAX_MINOR_UNITS`]) in magnitude. See the constant for why the
    /// ceiling is an ingest policy rather than a `Money` invariant.
    #[must_use]
    pub fn within_ceiling(&self) -> bool {
        minor_within_ceiling(self.minor_units)
    }

    /// Construct from minor units, refusing magnitudes above the ingest
    /// ceiling ([`MAX_MINOR_UNITS`]). For amounts arriving from outside
    /// the process (IPC, sync, import) where a crafted `i64::MAX` must
    /// become a refusal, not a ledger row. Signed: a negative adjustment
    /// within the ceiling is accepted; sign rules are the caller's.
    #[must_use]
    pub fn try_from_minor(minor_units: i64, currency: Currency) -> Option<Self> {
        minor_within_ceiling(minor_units).then_some(Self {
            minor_units,
            currency,
        })
    }
}

impl PartialOrd for Money {
    /// Compare two amounts. Returns `Some(ordering)` when the currencies
    /// match; returns `None` when they differ — the same domain-error
    /// rule as [`checked_add`](Self::checked_add), so a cross-currency
    /// comparison is incomparable rather than silently ordered.
    ///
    /// `Money` deliberately does **not** implement [`Ord`]: a total order
    /// across currencies (e.g. a derived one) would let `USD 1 < EUR 0`
    /// hold. Callers comparing amounts in different currencies must
    /// convert first.
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        if self.currency != other.currency {
            return None;
        }
        self.minor_units.partial_cmp(&other.minor_units)
    }
}

#[cfg(test)]
#[path = "money_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "money_proptests.rs"]
mod proptests;
