//! Tax domain types — shared by the tax module and the core facade.
//!
//! [`TaxRateScope`] moved here from `kasirmu-core`'s `db::tax::scopes`
//! (core-ceiling extraction, lane A): it is a pure vocabulary enum, and
//! `crate::regional::RegionalConfig::tax_regime` composes it, so it cannot
//! stay above the foundation tier. kasirmu-core re-exports it at its old path.
//!
//! Moved here from `modules-tax` (ADR-61 / C26, 2026-09-28) so `kasirmu-core` can re-export the
//! types without depending on a business module. Both inherent impls moved with their types, which
//! Rust requires (E0116: an inherent impl must live in the defining crate), and neither type carries
//! a database dependency — the only imports are serde and uuid.

use serde::{Deserialize, Serialize};

/// Rounding policy applied to fractional tax amounts.
///
/// TAX-05: tax is computed in integer minor units, so a per-line/rate
/// result like `333.5` must be reduced to a whole minor unit. The legacy
/// behavior silently truncated toward zero (understating tax); [`HalfUp`](Self::HalfUp)
/// is the recommended, jurisdiction-defensible default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, specta::Type)]
#[serde(rename_all = "snake_case")]
pub enum RoundingMode {
    /// Truncate toward zero — legacy behavior, kept for backward
    /// compatibility with previously recorded sales.
    Truncate,
    /// Round halves toward positive infinity: `2.5` → `3`, `-2.5` → `-2`
    /// (the mode's name, read literally) — recommended default.
    ///
    /// The doc here said "half away from zero" until 2026-12-24, which is a
    /// different rule for a negative numerator (`-2.5` → `-3`). The code and
    /// `halfup_negative_rounds_correctly` have always pinned toward +∞, and
    /// the only domain tax math produces is non-negative (base and rate are
    /// both ≥ 0), where the two readings agree — so the prose was corrected
    /// rather than the behaviour. See `MISC-TAXDIV-NEGATIVE`.
    #[default]
    HalfUp,
}

impl RoundingMode {
    /// Stable wire/storage name (matches the `serde` `snake_case` form
    /// declared by `#[serde(rename_all = "snake_case")]` on this enum —
    /// keep the two in sync if the rename changes).
    #[must_use]
    pub fn wire_name(self) -> &'static str {
        match self {
            Self::Truncate => "truncate",
            Self::HalfUp => "half_up",
        }
    }

    /// Parse the persisted wire/storage name (the inverse of
    /// [`wire_name`](Self::wire_name)). Unknown values are `None` so a
    /// caller that must reject garbage (the settings DTO door) can do
    /// so explicitly instead of silently persisting a default.
    #[must_use]
    pub fn parse_wire(val: &str) -> Option<Self> {
        match val {
            "half_up" => Some(Self::HalfUp),
            "truncate" => Some(Self::Truncate),
            _ => None,
        }
    }

    /// Parse a stored wire value, falling back to [`HalfUp`](Self::HalfUp)
    /// for unknown/legacy values (the TAX-05 default the settings reader
    /// has always applied).
    #[must_use]
    pub fn from_wire_or_default(val: &str) -> Self {
        Self::parse_wire(val).unwrap_or_default()
    }

    /// Divide `numerator / divisor` and round per this mode using
    /// integer-only arithmetic (no floats).
    ///
    /// `HalfUp` rounds to nearest, ties toward positive infinity
    /// (`floor(numerator / divisor + 1/2)`), for every sign of numerator.
    /// It decomposes with Euclidean division (`div_euclid`/`rem_euclid`,
    /// remainder always in `0..divisor`) and rounds the quotient up when
    /// the remainder reaches half the divisor; the plainer
    /// `(numerator + divisor/2) / divisor` truncates toward zero, which
    /// understates a negative quotient by one whenever its fraction
    /// exceeds one half (`-7 / 10` gave `0`, not `-1`).
    ///
    /// Returns `None` for a non-positive `divisor` — a tax denominator
    /// (`10_000`, or `10_000 + bps` inclusive) can only be zero or
    /// negative through a corrupt rate, and that must refuse like the
    /// overflow below rather than panic on division by zero or return
    /// a quotient that is not the rounded value — and if the
    /// intermediate `numerator + divisor/2` would overflow `i64` (the
    /// historical fail-closed boundary, kept so a near-`i64::MAX` tax
    /// base still refuses rather than succeeding).
    #[must_use]
    pub fn divide(self, numerator: i64, divisor: i64) -> Option<i64> {
        if divisor <= 0 {
            return None;
        }
        match self {
            Self::Truncate => Some(numerator / divisor),
            Self::HalfUp => {
                if numerator % divisor == 0 {
                    // Exact division needs no rounding (and must not trip
                    // the overflow refusal below: MAX / MAX is 1).
                    return Some(numerator / divisor);
                }
                // Preserve the historical overflow refusal (see doc).
                numerator.checked_add(divisor / 2)?;
                let quotient = numerator.div_euclid(divisor);
                let remainder = numerator.rem_euclid(divisor);
                // Round up iff remainder >= divisor / 2, written without
                // doubling so a huge divisor cannot overflow the check.
                if remainder >= divisor - remainder {
                    quotient.checked_add(1)
                } else {
                    Some(quotient)
                }
            }
        }
    }
}

/// A named tax rate, stored in basis points.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaxRate {
    /// Internal row id (UUID v4).
    pub id: String,
    /// Display name (e.g. "Sales Tax", "VAT 20%").
    pub name: String,
    /// Rate in basis points — 1 bps = 0.01 %.
    pub rate_bps: i64,
    /// Whether this is the default tax rate for the store.
    pub is_default: bool,
    /// Whether tax is included in the displayed price (true) or added at checkout (false).
    pub is_inclusive: bool,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
    /// ISO-8601 last-update timestamp.
    pub updated_at: String,
}

impl TaxRate {
    /// Create a new tax rate.
    pub fn new(name: impl Into<String>, rate_bps: i64) -> Self {
        let name = name.into().trim().to_owned();
        assert!(!name.is_empty(), "tax rate name must not be empty");
        assert!(rate_bps >= 0, "rate_bps must be non-negative");

        Self {
            id: uuid::Uuid::now_v7().to_string(),
            name,
            rate_bps,
            is_default: false,
            is_inclusive: false,
            created_at: String::default(),
            updated_at: String::default(),
        }
    }

    /// Mark this rate as the store default.
    #[must_use]
    pub fn with_default(mut self) -> Self {
        self.is_default = true;
        self
    }

    /// Mark this rate as inclusive.
    #[must_use]
    pub fn with_inclusive(mut self) -> Self {
        self.is_inclusive = true;
        self
    }

    /// Get display percentage string.
    ///
    /// Sign-aware: `new` refuses a negative rate, but the pub fields
    /// and `Deserialize` let a corrupt stored/wire row carry one, and
    /// the DTO must state it truthfully ("-1.50%") rather than garble
    /// it through signed division/remainder ("-1.-50%").
    pub fn display_rate(&self) -> String {
        let sign = if self.rate_bps < 0 { "-" } else { "" };
        let abs = self.rate_bps.unsigned_abs();
        let major = abs / 100;
        let frac = abs % 100;
        if frac == 0 {
            format!("{sign}{major}%")
        } else {
            format!("{sign}{major}.{frac:02}%")
        }
    }
}

/// Which applicability level a tax-rate row belongs to.
///
/// The point of this enum is what it CANNOT hold: a row scoped to both a legal
/// entity and a location is not a third, narrower scope — it is an ambiguous
/// one, and there is no variant for it. SQLite cannot add a CHECK constraint by
/// `ALTER TABLE`, so this type is where the one-or-the-other-or-neither rule
/// lives until the write-side slice can put a guard on the only path able to
/// create such a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaxRateScope {
    /// Both scope columns NULL — the tenant-global legacy default, which is
    /// what every row in this table is today.
    Global,
    /// Applies to every location under this legal entity.
    LegalEntity(String),
    /// Applies to this location only; outranks the entity row above it.
    Location(String),
}

impl TaxRateScope {
    /// Classify a stored scope pair, or return `None` when the pair is
    /// ambiguous (both set) or names nothing (a present-but-blank id:
    /// NULL already means unscoped, so a blank tier is corrupt data no
    /// tier may claim — the resolver skips such a row and falls back
    /// to the tenant-global rate rather than pricing a blank-location
    /// sale on it).
    #[must_use]
    pub fn classify(legal_entity_id: Option<&str>, location_id: Option<&str>) -> Option<Self> {
        match (legal_entity_id, location_id) {
            (None, None) => Some(Self::Global),
            (Some(e), None) if crate::identity::trimmed_identity_ref(Some(e)).is_some() => {
                Some(Self::LegalEntity(e.to_owned()))
            }
            (None, Some(l)) if crate::identity::trimmed_identity_ref(Some(l)).is_some() => {
                Some(Self::Location(l.to_owned()))
            }
            _ => None,
        }
    }

    /// Whether this is the tenant-global legacy row.
    #[must_use]
    pub fn is_global(&self) -> bool {
        matches!(self, Self::Global)
    }
    /// The `(legal_entity_id, location_id)` pair this scope stores as.
    ///
    /// The inverse of [`Self::classify`], and total: every variant produces a
    /// pair `classify` accepts, so a scoped write cannot mint the ambiguous row
    /// the enum cannot name — and, since migration
    /// 20260926_tax_rate_scoped_authoring, neither can anything else.
    #[must_use]
    pub fn scope_columns(&self) -> (Option<&str>, Option<&str>) {
        match self {
            Self::Global => (None, None),
            Self::LegalEntity(id) => (Some(id.as_str()), None),
            Self::Location(id) => (None, Some(id.as_str())),
        }
    }
}

/// Whether a snapshot tax rate's validity window can be honoured.
///
/// The one shared copy of the rule both snapshot appliers enforce
/// (kasirmu-core `sync_pull`, platform-sync `import_snapshot`): a
/// present bound must be a real business date `YYYY-MM-DD`, and the
/// exclusive end must fall after the start. The resolver treats an
/// unparseable window as "does not cover", so importing one over a
/// good local row would silently disable the rate; the import arms
/// therefore skip the row (warned), the same convention as their
/// scope/ceiling/rounding refusals.
#[must_use]
pub fn snapshot_tax_window_is_applicable(
    effective_from: Option<&str>,
    effective_to: Option<&str>,
) -> bool {
    fn parse(value: &str) -> Option<chrono::NaiveDate> {
        let b = value.as_bytes();
        let shape_ok = b.len() == 10
            && b[..4].iter().all(u8::is_ascii_digit)
            && b[4] == b'-'
            && b[5..7].iter().all(u8::is_ascii_digit)
            && b[7] == b'-'
            && b[8..].iter().all(u8::is_ascii_digit);
        if !shape_ok {
            return None;
        }
        chrono::NaiveDate::from_ymd_opt(
            value.get(0..4)?.parse().ok()?,
            value.get(5..7)?.parse().ok()?,
            value.get(8..10)?.parse().ok()?,
        )
    }
    let from = match effective_from {
        None => None,
        Some(v) => match parse(v) {
            Some(d) => Some(d),
            None => return false,
        },
    };
    let to = match effective_to {
        None => None,
        Some(v) => match parse(v) {
            Some(d) => Some(d),
            None => return false,
        },
    };
    match (from, to) {
        (Some(from), Some(to)) => from < to,
        _ => true,
    }
}

#[cfg(test)]
#[path = "tax_tests.rs"]
mod tests;
