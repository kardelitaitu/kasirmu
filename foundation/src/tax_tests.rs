//! Sibling unit tests for `tax.rs` (AGENTS.md: no tests in production files).
//!
//! Moved here with the types from `modules/tax/src/models_tests.rs`; the assertions are unchanged,
//! and `foundation::` paths became `crate::` because a crate cannot name itself by path.

use super::*;

use proptest::prelude::*;

// ── RoundingMode::divide ────────────────────────────────────────

#[test]
fn halfup_exact_division() {
    assert_eq!(RoundingMode::HalfUp.divide(10, 2).unwrap(), 5);
}

#[test]
fn halfup_rounds_half_away_from_zero() {
    // 5 / 2 = 2.5 → rounds to 3 (half away from zero)
    assert_eq!(RoundingMode::HalfUp.divide(5, 2).unwrap(), 3);
}

#[test]
fn halfup_rounds_exactly_half_to_upper() {
    // 15 / 10 = 1.5 → rounds to 2
    assert_eq!(RoundingMode::HalfUp.divide(15, 10).unwrap(), 2);
}

#[test]
fn halfup_truncates_when_below_half() {
    // 14 / 10 = 1.4 → rounds to 1
    assert_eq!(RoundingMode::HalfUp.divide(14, 10).unwrap(), 1);
}

#[test]
fn halfup_zero_numerator() {
    assert_eq!(RoundingMode::HalfUp.divide(0, 7).unwrap(), 0);
}

#[test]
fn halfup_numerator_less_than_divisor() {
    // 3 / 10 = 0.3 → rounds to 0
    assert_eq!(RoundingMode::HalfUp.divide(3, 10).unwrap(), 0);
}

#[test]
fn halfup_large_values() {
    // Typical tax scenario: 33333 / 3 (e.g. 333.33 minor units / 3 items)
    assert_eq!(RoundingMode::HalfUp.divide(33333, 3).unwrap(), 11111);
}

#[test]
fn halfup_overflow_returns_none() {
    // i64::MAX / 2 would overflow when adding divisor/2
    let result = RoundingMode::HalfUp.divide(i64::MAX, 2);
    assert!(result.is_none());
}

#[test]
fn halfup_negative_exact_division_does_not_shift() {
    // Regression: (n + d/2) / d with truncating division gives
    // wrong result for exact negative division (e.g. -4/2 returns
    // -1, not -2). The exact-division guard fixes this.
    assert_eq!(RoundingMode::HalfUp.divide(-4, 2).unwrap(), -2);
    assert_eq!(RoundingMode::HalfUp.divide(-6, 2).unwrap(), -3);
    assert_eq!(RoundingMode::HalfUp.divide(4, 2).unwrap(), 2);
}

#[test]
fn halfup_negative_rounds_correctly() {
    // -5/2 = -2.5 → round half up (toward +∞) → -2
    assert_eq!(RoundingMode::HalfUp.divide(-5, 2).unwrap(), -2);
    // -3/2 = -1.5 → -1
    assert_eq!(RoundingMode::HalfUp.divide(-3, 2).unwrap(), -1);
    // -7/10 = -0.7 → -1 (nearest; the truncating formula returned 0)
    assert_eq!(RoundingMode::HalfUp.divide(-7, 10).unwrap(), -1);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// HalfUp is nearest, ties toward positive infinity, for every sign:
    /// `divide(n, d) == floor(n / d + 1/2)`. The oracle is computed in
    /// `i128` (`div_euclid` is floor division for a positive divisor), so
    /// it shares no arithmetic with the implementation. A tax quotient
    /// that drifts toward zero on a negative base (refund reversal,
    /// credit-note netting) would understate the reversed tax by a minor
    /// unit whenever the fraction exceeds one half.
    #[test]
    fn halfup_divide_is_nearest_ties_toward_positive_infinity(
        q in -1_000_000_000i64..=1_000_000_000i64,
        d in 1i64..=100_000i64,
        r_raw in any::<u32>(),
    ) {
        // Build the numerator from a quotient and a remainder chosen to
        // hit the boundaries random numerators almost never reach: exact
        // (0), the tie (d / 2), just under the next integer (d - 1), and
        // an arbitrary remainder. Without the tie arm, flipping the
        // implementation's `>=` to `>` survives this property.
        let r = match r_raw % 4 {
            0 => 0,
            1 => d / 2,
            2 => d - 1,
            _ => i64::from(r_raw) % d,
        };
        let n = q * d + r;
        let expected = (2 * i128::from(n) + i128::from(d)).div_euclid(2 * i128::from(d));
        let got = RoundingMode::HalfUp
            .divide(n, d)
            .expect("bounded inputs cannot overflow the checked add");
        prop_assert_eq!(
            i128::from(got),
            expected,
            "HalfUp divide({}, {}) must be nearest, ties toward +inf",
            n,
            d
        );
    }
}

#[test]
fn truncate_exact_division() {
    assert_eq!(RoundingMode::Truncate.divide(10, 2).unwrap(), 5);
}

#[test]
fn truncate_rounds_down() {
    // 5 / 2 = 2.5 → truncates to 2
    assert_eq!(RoundingMode::Truncate.divide(5, 2).unwrap(), 2);
}

#[test]
fn truncate_rounds_toward_zero() {
    // 15 / 10 = 1.5 → truncates to 1
    assert_eq!(RoundingMode::Truncate.divide(15, 10).unwrap(), 1);
}

#[test]
fn truncate_zero_numerator() {
    assert_eq!(RoundingMode::Truncate.divide(0, 7).unwrap(), 0);
}

// ── RoundingMode::wire_name ─────────────────────────────────────

#[test]
fn wire_name_matches_serde_representation() {
    assert_eq!(RoundingMode::HalfUp.wire_name(), "half_up");
    assert_eq!(RoundingMode::Truncate.wire_name(), "truncate");
}

#[test]
fn parse_wire_roundtrips_wire_name_and_rejects_unknown() {
    for mode in [RoundingMode::HalfUp, RoundingMode::Truncate] {
        assert_eq!(RoundingMode::parse_wire(mode.wire_name()), Some(mode));
    }
    assert_eq!(RoundingMode::parse_wire("bankers"), None);
    assert_eq!(RoundingMode::parse_wire(""), None);
    assert_eq!(RoundingMode::parse_wire("HALF_UP"), None);
}

#[test]
fn from_wire_or_default_falls_back_to_half_up() {
    assert_eq!(
        RoundingMode::from_wire_or_default("truncate"),
        RoundingMode::Truncate
    );
    assert_eq!(
        RoundingMode::from_wire_or_default("half_up"),
        RoundingMode::HalfUp
    );
    assert_eq!(
        RoundingMode::from_wire_or_default("legacy-garbage"),
        RoundingMode::HalfUp
    );
}

// ── RoundingMode serde roundtrip ────────────────────────────────

#[test]
fn rounding_mode_serde_roundtrip() {
    for mode in [RoundingMode::HalfUp, RoundingMode::Truncate] {
        let json = serde_json::to_string(&mode).unwrap();
        let back: RoundingMode = serde_json::from_str(&json).unwrap();
        assert_eq!(back, mode);
    }
}

#[test]
fn rounding_mode_default_is_halfup() {
    assert_eq!(RoundingMode::default(), RoundingMode::HalfUp);
}

// ── TaxRate ─────────────────────────────────────────────────────

#[test]
fn tax_rate_new_sets_fields() {
    let rate = TaxRate::new("VAT", 2100); // 21%
    assert_eq!(rate.name, "VAT");
    assert_eq!(rate.rate_bps, 2100);
    assert!(!rate.is_default);
    assert!(!rate.is_inclusive);
}

#[test]
fn tax_rate_new_trims_name() {
    let rate = TaxRate::new("  Sales Tax  ", 825);
    assert_eq!(rate.name, "Sales Tax");
}

#[test]
#[should_panic(expected = "tax rate name must not be empty")]
fn tax_rate_new_rejects_empty_name() {
    TaxRate::new("  ", 100);
}

#[test]
#[should_panic(expected = "rate_bps must be non-negative")]
fn tax_rate_new_rejects_negative_rate() {
    TaxRate::new("Bad", -1);
}

#[test]
fn tax_rate_new_allows_zero_rate() {
    let rate = TaxRate::new("Zero", 0);
    assert_eq!(rate.rate_bps, 0);
}

#[test]
fn tax_rate_with_default() {
    let rate = TaxRate::new("VAT", 2100).with_default();
    assert!(rate.is_default);
    // Default and inclusive are independent flags: marking a rate the
    // store default must not also switch it to tax-inclusive pricing,
    // which would change how tax is extracted at checkout.
    assert!(!rate.is_inclusive);
}

#[test]
fn tax_rate_with_inclusive() {
    let rate = TaxRate::new("VAT", 2100).with_inclusive();
    assert!(rate.is_inclusive);
    assert!(!rate.is_default);
}

#[test]
fn tax_rate_new_generates_unique_id() {
    let a = TaxRate::new("A", 100);
    let b = TaxRate::new("B", 200);
    assert_ne!(a.id, b.id);
}

// ── TaxRate::display_rate ───────────────────────────────────────

#[test]
fn display_rate_whole_percent() {
    let rate = TaxRate::new("VAT", 2100); // 21.00%
    assert_eq!(rate.display_rate(), "21%");
}

#[test]
fn display_rate_fractional_percent() {
    let rate = TaxRate::new("Tax", 825); // 8.25%
    assert_eq!(rate.display_rate(), "8.25%");
}

#[test]
fn display_rate_small_fraction() {
    let rate = TaxRate::new("Tax", 150); // 1.50%
    assert_eq!(rate.display_rate(), "1.50%");
}

#[test]
fn display_rate_zero_percent() {
    let rate = TaxRate::new("Zero", 0);
    assert_eq!(rate.display_rate(), "0%");
}

#[test]
fn display_rate_one_percent() {
    let rate = TaxRate::new("One", 100);
    assert_eq!(rate.display_rate(), "1%");
}

// ── TaxRate serde roundtrip ─────────────────────────────────────

#[test]
fn tax_rate_serde_roundtrip() {
    let rate = TaxRate::new("VAT", 2100).with_default().with_inclusive();
    let json = serde_json::to_string(&rate).unwrap();
    let back: TaxRate = serde_json::from_str(&json).unwrap();
    assert_eq!(back.name, "VAT");
    assert_eq!(back.rate_bps, 2100);
    assert!(back.is_default);
    assert!(back.is_inclusive);
}

// ── TaxRateScope classify / scope_columns ───────────────────────

#[test]
fn tax_rate_scope_classify_maps_each_column_pair() {
    assert_eq!(
        TaxRateScope::classify(None, None),
        Some(TaxRateScope::Global)
    );
    assert_eq!(
        TaxRateScope::classify(Some("ent-1"), None),
        Some(TaxRateScope::LegalEntity("ent-1".into()))
    );
    assert_eq!(
        TaxRateScope::classify(None, Some("loc-1")),
        Some(TaxRateScope::Location("loc-1".into()))
    );
    // Both set is the ambiguous row the enum refuses to name.
    assert_eq!(TaxRateScope::classify(Some("ent-1"), Some("loc-1")), None);
}

#[test]
fn tax_rate_scope_columns_round_trip_through_classify() {
    for scope in [
        TaxRateScope::Global,
        TaxRateScope::LegalEntity("ent-1".into()),
        TaxRateScope::Location("loc-1".into()),
    ] {
        let (entity, location) = scope.scope_columns();
        assert_eq!(TaxRateScope::classify(entity, location), Some(scope));
    }
    assert!(TaxRateScope::Global.is_global());
    assert!(!TaxRateScope::Location("loc-1".into()).is_global());
    // An entity-scoped rate is not tenant-global either: treating it as
    // global would apply one entity's rate to every location.
    assert!(!TaxRateScope::LegalEntity("ent-1".into()).is_global());
}

#[test]
fn halfup_exact_division_at_overflow_boundary() {
    // Exact division must not trip the overflow refusal: MAX / MAX is 1
    // even though MAX + MAX / 2 would overflow. A near-MAX tax base
    // divided by a near-MAX divisor (inclusive extraction divides by
    // 10000 + rate_bps) must not refuse when the quotient is exact.
    assert_eq!(RoundingMode::HalfUp.divide(i64::MAX, i64::MAX).unwrap(), 1);
    assert_eq!(
        RoundingMode::HalfUp.divide(-i64::MAX, i64::MAX).unwrap(),
        -1
    );
}

#[test]
fn truncate_negative_rounds_toward_zero() {
    // Truncate is toward zero, not floor: on a negative tax base
    // (refund reversal, credit-note netting) flooring would overstate
    // the magnitude of the reversed tax by a minor unit.
    assert_eq!(RoundingMode::Truncate.divide(-5, 2).unwrap(), -2);
    assert_eq!(RoundingMode::Truncate.divide(-15, 10).unwrap(), -1);
    assert_eq!(RoundingMode::Truncate.divide(-7, 10).unwrap(), 0);
}

#[test]
fn display_rate_pads_single_digit_fraction() {
    // The fractional part is hundredths of a percent: 105 bps is
    // 1.05%, not 1.5% — an unpadded fraction misstates the rate
    // tenfold in its fractional part on receipts and settings screens.
    assert_eq!(TaxRate::new("Tax", 105).display_rate(), "1.05%");
    assert_eq!(TaxRate::new("Tax", 101).display_rate(), "1.01%");
    assert_eq!(TaxRate::new("Tax", 5).display_rate(), "0.05%");
}

#[test]
fn halfup_overflow_refusal_threshold_is_exactly_divisor_half() {
    // The historical fail-closed boundary refuses exactly when
    // `numerator + divisor / 2` would overflow — no earlier. With the
    // inclusive-extraction divisor shape (10000 + rate_bps, here 10000),
    // a base at MAX - divisor/2 still divides, and one minor unit past
    // it refuses. Widening the guard to `+ divisor` would refuse the
    // first case too, rejecting a computable near-MAX tax base.
    assert_eq!(
        RoundingMode::HalfUp.divide(i64::MAX - 5_000, 10_000),
        Some(922_337_203_685_477)
    );
    assert_eq!(RoundingMode::HalfUp.divide(i64::MAX - 4_999, 10_000), None);
}

#[test]
fn parse_wire_refuses_whitespace_padded_names() {
    // The wire name is exact: a padded stored value is garbage the
    // settings door must reject, not a spelling to silently accept.
    // Accepting it would persist a rounding mode the operator never
    // cleanly chose; the fallback reader likewise treats it as unknown.
    assert_eq!(RoundingMode::parse_wire(" truncate"), None);
    assert_eq!(RoundingMode::parse_wire("half_up "), None);
    assert_eq!(
        RoundingMode::from_wire_or_default(" truncate "),
        RoundingMode::HalfUp
    );
}

#[test]
fn rounding_mode_serde_names_match_wire_names() {
    // A serde roundtrip cannot catch the serialized name drifting from
    // the storage wire name (both directions drift together), yet the
    // two must agree: a mode written through serde and read back
    // through `parse_wire` (or vice versa) must not change meaning.
    for mode in [RoundingMode::HalfUp, RoundingMode::Truncate] {
        let json = serde_json::to_string(&mode).unwrap();
        assert_eq!(json, format!("\"{}\"", mode.wire_name()));
        assert_eq!(RoundingMode::parse_wire(json.trim_matches('"')), Some(mode));
    }
}

#[test]
fn tax_rate_new_leaves_timestamps_unset_and_mints_uuid_id() {
    // `new` is an unsaved rate: the persistence layer stamps
    // created_at/updated_at, so a pre-filled timestamp here would be
    // recorded as if the row already existed. The id is a real UUID,
    // not merely a non-empty string other rows could collide with.
    let rate = TaxRate::new("VAT", 2100);
    assert_eq!(rate.created_at, "");
    assert_eq!(rate.updated_at, "");
    assert!(uuid::Uuid::parse_str(&rate.id).is_ok());
}

#[test]
fn tax_rate_scope_classify_refuses_blank_identity() {
    // NULL means unscoped; a present-but-blank scope id names no entity
    // or location. Classifying it as a real tier lets a corrupt stored
    // row claim that tier in the sale resolver (a blank-location sale
    // would match Location("") and price on this rate instead of the
    // tenant-global fallback) and presents it as a legitimate scope in
    // the authoring DTO. Blank must refuse like the ambiguous pair:
    // no tier may claim the row.
    assert_eq!(TaxRateScope::classify(Some(""), None), None);
    assert_eq!(TaxRateScope::classify(None, Some("")), None);
    assert_eq!(TaxRateScope::classify(Some("   "), None), None);
    assert_eq!(TaxRateScope::classify(None, Some(" \t")), None);
}

#[test]
fn display_rate_negative_bps_formats_with_sign() {
    // `new` refuses a negative rate, but the fields are pub and the
    // type deserializes, so a corrupt stored/wire row can carry one
    // into the DTO. The display must state that rate truthfully with
    // its sign (the currency twin formats negatives signed), not
    // garble it into "0.-5%" / "-1.-50%", which misstates the rate an
    // operator is being shown for a row that would price sales.
    let rate: TaxRate = serde_json::from_str(
        r#"{"id":"r1","name":"Corrupt","rate_bps":-150,"is_default":false,"is_inclusive":false,"created_at":"","updated_at":""}"#,
    )
    .unwrap();
    assert_eq!(rate.display_rate(), "-1.50%");
    let mut small = TaxRate::new("Corrupt", 0);
    small.rate_bps = -5;
    assert_eq!(small.display_rate(), "-0.05%");
    small.rate_bps = -100;
    assert_eq!(small.display_rate(), "-1%");
}

#[test]
fn display_rate_at_i64_min_bps_does_not_overflow() {
    // A corrupt stored/wire row can carry any i64 in rate_bps (the
    // fields are pub and the type deserializes). Formatting it must
    // state the value, not panic: `i64::MIN.abs()` overflows, so the
    // magnitude has to come from `unsigned_abs`. A panic here would
    // take down whatever settings/receipt surface renders the row.
    let mut rate = TaxRate::new("Corrupt", 0);
    rate.rate_bps = i64::MIN;
    assert_eq!(rate.display_rate(), "-92233720368547758.08%");
}

#[test]
fn display_rate_above_one_hundred_percent_keeps_major_digits() {
    // The major part is whole percents with no two-digit cap: a rate
    // over 100% (10000 bps) must display in full, not wrap modulo
    // 100 into a plausible-looking smaller rate an operator would
    // trust while sales price on the real one.
    assert_eq!(TaxRate::new("Tax", 10_000).display_rate(), "100%");
    assert_eq!(TaxRate::new("Tax", 12_345).display_rate(), "123.45%");
}

#[test]
fn tax_rate_scope_classify_preserves_padded_identity_verbatim() {
    // A padded stored scope id is never trimmed into the real tier:
    // the resolver walk fetches candidates by exact SQL equality, so
    // trimming here would let the assigned-rate path apply a row the
    // walk can never fetch — the two paths would price differently.
    // Preserved verbatim, the padded id exact-matches nothing and the
    // row falls back to the tenant-global rate on every path.
    assert_eq!(
        TaxRateScope::classify(Some(" ent-1 "), None),
        Some(TaxRateScope::LegalEntity(" ent-1 ".into()))
    );
    assert_eq!(
        TaxRateScope::classify(None, Some(" loc-1 ")),
        Some(TaxRateScope::Location(" loc-1 ".into()))
    );
    // A blank column beside a set one is still the ambiguous pair:
    // the set column must not win by default and claim its tier.
    assert_eq!(TaxRateScope::classify(Some(""), Some("loc-1")), None);
    assert_eq!(TaxRateScope::classify(Some("ent-1"), Some("  ")), None);
}

#[test]
fn tax_rate_serde_refuses_missing_money_fields() {
    // No field may silently default on deserialize: a wire/stored row
    // missing is_inclusive defaulting to false would flip tax from
    // extracted-out-of-price to added-on-top at checkout, and a
    // missing rate_bps or is_default invents the rate itself. The
    // roundtrip test cannot catch a `#[serde(default)]` appearing.
    for json in [
        r#"{"id":"r1","name":"VAT","rate_bps":1100,"is_default":true,"created_at":"","updated_at":""}"#,
        r#"{"id":"r1","name":"VAT","is_default":true,"is_inclusive":false,"created_at":"","updated_at":""}"#,
        r#"{"id":"r1","name":"VAT","rate_bps":1100,"is_inclusive":false,"created_at":"","updated_at":""}"#,
    ] {
        assert!(
            serde_json::from_str::<TaxRate>(json).is_err(),
            "missing-field row must refuse: {json}"
        );
    }
}

#[test]
fn rounding_mode_serde_refuses_unknown_variant() {
    // An unknown serialized mode must refuse, not deserialize as a
    // default: silently reading a future/corrupt mode as HalfUp
    // would round tax differently from what was recorded. (The
    // settings reader's explicit fallback is from_wire_or_default;
    // serde is not that door.)
    assert!(serde_json::from_str::<RoundingMode>(r#""bankers""#).is_err());
    assert!(serde_json::from_str::<RoundingMode>(r#""half-up""#).is_err());
}

#[test]
fn truncate_divide_never_refuses_near_i64_max() {
    // The overflow refusal is HalfUp-only (its historical
    // numerator + divisor/2 boundary). Truncate is plain division
    // and must answer at the top of the range: legacy recorded
    // sales recomputed under Truncate must not start refusing.
    assert_eq!(
        RoundingMode::Truncate.divide(i64::MAX, 2),
        Some(4_611_686_018_427_387_903)
    );
    assert_eq!(RoundingMode::Truncate.divide(i64::MAX, i64::MAX), Some(1));
    assert_eq!(
        RoundingMode::Truncate.divide(i64::MIN, 2),
        Some(-4_611_686_018_427_387_904)
    );
}

#[test]
fn tax_rate_default_and_inclusive_compose_in_either_order() {
    // The two flags are independent: marking a rate the store default
    // must not clear tax-inclusive pricing, and marking it inclusive
    // must not clear the default. Clearing inclusive here would flip
    // checkout from extracting tax out of the displayed price to
    // adding it on top, overstating every total priced on the rate.
    // The existing single-flag tests start from both-false, so a
    // builder that resets the other flag survives them; only the
    // composed orders expose it.
    let inclusive_first = TaxRate::new("VAT", 1100).with_inclusive().with_default();
    assert!(inclusive_first.is_default);
    assert!(inclusive_first.is_inclusive);
    assert_eq!(inclusive_first.rate_bps, 1100);

    let default_first = TaxRate::new("VAT", 1100).with_default().with_inclusive();
    assert!(default_first.is_default);
    assert!(default_first.is_inclusive);
    assert_eq!(default_first.rate_bps, 1100);
}

#[test]
fn snapshot_tax_window_applicability() {
    // Open and half-open windows apply; a real ordered window applies.
    assert!(snapshot_tax_window_is_applicable(None, None));
    assert!(snapshot_tax_window_is_applicable(Some("2026-01-01"), None));
    assert!(snapshot_tax_window_is_applicable(None, Some("2027-01-01")));
    assert!(snapshot_tax_window_is_applicable(
        Some("2026-01-01"),
        Some("2027-01-01")
    ));
    // Inverted, empty, malformed and impossible windows refuse: the
    // resolver reads them as "does not cover", so importing one would
    // silently disable the rate.
    assert!(!snapshot_tax_window_is_applicable(
        Some("2027-01-01"),
        Some("2026-01-01")
    ));
    assert!(!snapshot_tax_window_is_applicable(
        Some("2026-01-01"),
        Some("2026-01-01")
    ));
    assert!(!snapshot_tax_window_is_applicable(Some("2026/01/01"), None));
    assert!(!snapshot_tax_window_is_applicable(Some("2026-02-30"), None));
    assert!(!snapshot_tax_window_is_applicable(None, Some("")));
    // Overlong bounds refuse too: the shape is exactly YYYY-MM-DD, so
    // a trailing digit must not be silently dropped and the bound
    // honoured as its first ten characters (mutation pin: relaxing
    // the length check to `>= 10` accepted "2026-01-011" as
    // 2026-01-01, importing a corrupt window over a good row).
    assert!(!snapshot_tax_window_is_applicable(
        Some("2026-01-011"),
        None
    ));
    assert!(!snapshot_tax_window_is_applicable(
        None,
        Some("2027-01-011")
    ));
}

#[test]
fn snapshot_tax_window_refuses_misseparated_or_signed_bounds() {
    // Each separator and each digit run is load-bearing on its own.
    // The malformed-window pin above uses "2026/01/01", which stays
    // refused if either single separator check is dropped, because
    // the other slash still fails. And the component parses accept a
    // leading sign ("+202" parses as year 202, "+1" as month/day 1),
    // so without the digit checks a signed bound would be honoured as
    // a real date in year 202 instead of refusing. Either regression
    // imports a corrupt snapshot window over a good local rate; the
    // resolver then reads the window as not covering and silently
    // disables the rate. Both bounds share the strict shape.
    for bad in [
        "2026/01-01",
        "2026-01/01",
        "+202-01-01",
        "2026-+1-01",
        "2026-01-+1",
    ] {
        assert!(
            !snapshot_tax_window_is_applicable(Some(bad), None),
            "misseparated/signed effective_from must refuse: {bad}"
        );
        assert!(
            !snapshot_tax_window_is_applicable(None, Some(bad)),
            "misseparated/signed effective_to must refuse: {bad}"
        );
    }
}

#[test]
fn divide_by_one_is_identity_at_range_ends() {
    // Divisor 1 is inside the strictly-positive contract: every
    // numerator divides exactly, including the range ends a tax base
    // could carry after a checked multiplication. A guard tightened
    // to `divisor > 1` would refuse (debug-panic on) this legitimate
    // shape instead of returning the numerator unchanged.
    for mode in [RoundingMode::HalfUp, RoundingMode::Truncate] {
        assert_eq!(mode.divide(i64::MAX, 1), Some(i64::MAX));
        assert_eq!(mode.divide(i64::MIN, 1), Some(i64::MIN));
        assert_eq!(mode.divide(-5, 1), Some(-5));
        assert_eq!(mode.divide(0, 1), Some(0));
    }
}

#[test]
fn halfup_odd_divisor_overflow_guard_uses_floor_half() {
    // The historical refusal boundary is `numerator + divisor / 2`
    // with truncating (floor, for a positive divisor) division. The
    // even-divisor threshold pin cannot distinguish floor from ceil:
    // with divisor 9999 the guard adds 4999, so MAX - 4999 still
    // divides and one minor unit past it refuses. A ceil-half guard
    // would refuse the first case too, rejecting a computable
    // near-MAX tax base one unit earlier than the recorded boundary.
    assert_eq!(
        RoundingMode::HalfUp.divide(i64::MAX - 4_999, 9_999),
        Some(922_429_446_630_140)
    );
    assert_eq!(RoundingMode::HalfUp.divide(i64::MAX - 4_998, 9_999), None);
}

#[test]
fn halfup_huge_divisor_negative_numerator_rounds_without_doubling() {
    // With a near-MAX divisor and a negative numerator the Euclidean
    // remainder is itself near MAX, so the round-up check must not
    // double it (`remainder * 2` overflows: panic in debug, wrap in
    // release, either way a wrong or crashed tax quotient on a
    // credit-note-scale reversal). The implementation compares
    // `remainder >= divisor - remainder` instead; these quotients
    // are all just past -1 or just short of it, so nearest is -1.
    assert_eq!(RoundingMode::HalfUp.divide(i64::MIN, i64::MAX), Some(-1));
    assert_eq!(
        RoundingMode::HalfUp.divide(-i64::MAX, i64::MAX - 1),
        Some(-1)
    );
    assert_eq!(
        RoundingMode::HalfUp.divide(-(i64::MAX - 1), i64::MAX),
        Some(-1)
    );
    // Truncate on the same shapes stays toward zero, not floor.
    assert_eq!(RoundingMode::Truncate.divide(i64::MIN, i64::MAX), Some(-1));
    assert_eq!(
        RoundingMode::Truncate.divide(-(i64::MAX - 1), i64::MAX),
        Some(0)
    );
}

#[test]
fn divide_refuses_nonpositive_divisor_at_range_ends() {
    // A divisor is a tax denominator (10_000, or 10_000 + bps for an
    // inclusive rate): zero or negative can only be a corrupt rate
    // reaching this seam. The `Option` contract already refuses an
    // overflowing quotient as `None`; a non-positive divisor must
    // refuse the same way instead of panicking on division by zero
    // (or, for a negative divisor, returning a HalfUp quotient that
    // is not the nearest integer). `i64::MIN / -1` is the overflow
    // shape hiding inside the negative arm.
    for mode in [RoundingMode::HalfUp, RoundingMode::Truncate] {
        for numerator in [i64::MIN, -5, 0, 5, i64::MAX] {
            for divisor in [i64::MIN, -10_000, -2, -1, 0] {
                assert_eq!(
                    mode.divide(numerator, divisor),
                    None,
                    "{mode:?} divide({numerator}, {divisor}) must refuse"
                );
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Full-domain rounding invariant: for ANY numerator and ANY
    /// divisor, `divide` either refuses (`None`) or returns the
    /// exact rounded quotient computed independently in `i128`.
    /// Refusal is allowed in exactly two shapes: a non-positive
    /// divisor (a corrupt tax denominator — never a panic, never a
    /// plausible quotient), and the historical HalfUp overflow
    /// boundary (a non-exact numerator past `MAX - divisor / 2`).
    /// Truncate never refuses a positive divisor, and HalfUp is
    /// nearest with ties toward positive infinity, so a per-line
    /// tax allocation can neither invent nor lose more than the
    /// documented half-unit rounding on any line.
    #[test]
    fn divide_full_domain_matches_i128_oracle_or_refuses_exactly(
        numerator in prop_oneof![
            3 => any::<i64>(),
            1 => (i64::MAX - 20_000)..=i64::MAX,
            1 => i64::MIN..=(i64::MIN + 20_000),
        ],
        divisor in prop_oneof![
            2 => -20_000_i64..=20_000,
            1 => any::<i64>(),
            1 => 1_i64..=20_000,
        ],
    ) {
        if divisor <= 0 {
            prop_assert_eq!(RoundingMode::HalfUp.divide(numerator, divisor), None);
            prop_assert_eq!(RoundingMode::Truncate.divide(numerator, divisor), None);
            return Ok(());
        }
        let n = i128::from(numerator);
        let d = i128::from(divisor);
        prop_assert_eq!(
            RoundingMode::Truncate.divide(numerator, divisor).map(i128::from),
            Some(n / d),
            "Truncate divide({}, {})",
            numerator,
            divisor
        );
        let half_up = RoundingMode::HalfUp.divide(numerator, divisor);
        if numerator % divisor != 0 && numerator > i64::MAX - divisor / 2 {
            prop_assert_eq!(
                half_up, None,
                "HalfUp overflow boundary divide({}, {})",
                numerator,
                divisor
            );
        } else {
            prop_assert_eq!(
                half_up.map(i128::from),
                Some((2 * n + d).div_euclid(2 * d)),
                "HalfUp divide({}, {})",
                numerator,
                divisor
            );
        }
    }
}
