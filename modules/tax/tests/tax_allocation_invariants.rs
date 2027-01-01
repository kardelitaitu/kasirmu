//! Property/invariant tests for tax allocation (Coding Agent #3, method 2).
//!
//! `modules-tax` owns the tax vertical contract; the arithmetic itself
//! runs in `kasirmu_core::Store::compute_sale_tax` / `compute_cart_tax`
//! over `foundation::tax::RoundingMode::divide`. These tests drive those
//! public doors from the module boundary (the same stance as
//! `boundary_contract.rs`) and assert conservation invariants over wide
//! seeded input ranges, with an independent `i128` oracle for the exact
//! per-line amount:
//!
//! 1. **Conservation** — sum of line `tax_amount` == sale `tax_total`;
//!    sum of per-rate breakdown `tax_minor` == the line tax; subtotal ==
//!    sum of line totals. No minor unit is created or destroyed between
//!    the breakdown, the lines, and the header.
//! 2. **Collectible identity** — `total == discounted_total +
//!    exclusive_tax + tip + service`; inclusive tax is extracted for
//!    reporting and never added on top, exclusive tax always is.
//! 3. **Exact oracle** — every line/rate contribution equals
//!    `round(base * bps / 10_000)` (exclusive) or
//!    `round(base * bps / (10_000 + bps))` (inclusive) under the mode.
//! 4. **Per-line vs per-invoice bound** — rounding is per line (the
//!    breakdown must sum to the header), so the total may differ from
//!    invoice-level rounding, but only within the rounding-error bound.
//! 5. **Inclusive extraction** — `net + tax == gross` exactly, tax never
//!    exceeds the gross, and re-taxing the net exclusively reproduces
//!    the extracted tax within rounding error.
//! 6. **Preview parity** — `compute_cart_tax` (live preview) agrees with
//!    `compute_sale_tax` (receipt) on the same lines, so the customer is
//!    never quoted one tax and charged another.
//! 7. **Breakdown stamps + Lua overrides** — each breakdown row stamps
//!    the rate that actually produced it (`rate_id`, `rate_bps`,
//!    `is_inclusive`, rounding provenance) and `tax_rate_id` keeps the
//!    FIRST rate; a Lua override line conserves exactly like a DB line
//!    (exclusive override tax joins the collectible total, inclusive
//!    override tax never does). Added after a mutation sweep
//!    (2026-12-29) found the Lua arm's line-tax, exclusive-tracking and
//!    breakdown `tax_minor`, plus the DB arm's `rate_bps` stamp and
//!    first-rate `tax_rate_id`, unpinned by this suite.
//!
//! 8. **Refusal atomicity** — a refused computation (overflow folds,
//!    mixed-currency line) leaves `sale.total` unchanged, so correcting
//!    the cause and retrying the same sale folds exclusive tax and
//!    charges exactly once, never twice.
//!
//! 9. **Statutory directive allocation** — a rate row's statutory
//!    rounding directive (E1) rounds ONLY its own contribution: in a
//!    stacked line each rate's amount equals the oracle under its
//!    effective mode (directive where authored, store preference
//!    elsewhere), the breakdown stamps that mode and its source per
//!    row, conservation and preview parity survive the mixture, a Lua
//!    override on the line is rounded by the WINNING rate's directive,
//!    and clearing a directive returns that rate to the preference.
//!    The sweeps count the cases where directive and preference
//!    actually disagree, so the pin cannot pass vacuously on inputs
//!    where both modes coincide.
//!
//! 10. **qty x unit_price line taxes** — a qty x unit_price line taxes on its
//!     line total, never per unit and never on the unit price alone,
//!     in preview and receipt alike (every earlier sweep is qty = 1).
//!
//! Deterministic seeded loops instead of proptest: `modules-tax` has no
//! proptest dev-dependency, and a fixed seed keeps failures reproducible
//! without adding a dependency for one test file.

use foundation::{Currency, Money, Sale, SaleLine, SaleStatus};
use kasirmu_core::db::{CartLineTaxInput, Store};
use kasirmu_core::migrations::fresh_db;
use modules_tax::RoundingMode;
use std::str::FromStr;

// ── Seeded RNG (xorshift64*) ─────────────────────────────────────────

struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// Uniform in `0..bound` (bound > 0); modulo bias is irrelevant here.
    fn below(&mut self, bound: u64) -> u64 {
        self.next_u64() % bound
    }

    fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len() as u64) as usize]
    }
}

// ── Independent oracle ───────────────────────────────────────────────

/// Exact per-line/rate tax in `i128`, sharing no arithmetic with the
/// implementation: exclusive `base*bps/10_000`, inclusive
/// `base*bps/(10_000+bps)`, reduced per `mode` (HalfUp = nearest, ties
/// toward +inf; Truncate = toward zero). Inputs are the non-negative
/// domain sale tax produces.
fn oracle_tax(base: i64, bps: i64, inclusive: bool, mode: RoundingMode) -> i128 {
    let numerator = i128::from(base) * i128::from(bps);
    let divisor = 10_000i128 + if inclusive { i128::from(bps) } else { 0 };
    match mode {
        RoundingMode::Truncate => numerator / divisor,
        RoundingMode::HalfUp => (2 * numerator + divisor).div_euclid(2 * divisor),
    }
}

fn idr() -> Currency {
    Currency::from_str("IDR").unwrap()
}

fn money(minor: i64) -> Money {
    Money {
        minor_units: minor,
        currency: idr(),
    }
}

/// A sale whose lines carry `bases` (gross line totals, the documented
/// tax basis) and whose `total` starts at `initial_total` (the
/// post-discount, pre-tax collectible amount `Sale::from_cart` leaves).
fn make_sale(skus_and_bases: &[(&str, i64)], initial_total: i64, tip: i64, service: i64) -> Sale {
    let lines = skus_and_bases
        .iter()
        .enumerate()
        .map(|(i, (sku, base))| SaleLine {
            id: format!("line-{i}"),
            sale_id: "sale-1".into(),
            sku: (*sku).into(),
            qty: 1,
            unit_price: money(*base),
            line_total: money(*base),
            line_position: i64::try_from(i).unwrap() + 1,
            tax_amount: money(0),
            tax_rate_id: None,
            tax_breakdown_json: None,
            serial_number: None,
            course: None,
            modifiers_json: None,
        })
        .collect::<Vec<_>>();
    Sale {
        id: "sale-1".into(),
        status: SaleStatus::Pending,
        total: money(initial_total),
        line_count: i64::try_from(lines.len()).unwrap(),
        currency: idr(),
        payment_method: None,
        tendered_minor: None,
        user_id: None,
        created_at: String::default(),
        updated_at: String::default(),
        lines,
        discount_percent: 0,
        discount_label: None,
        subtotal: money(0),
        tax_total: money(0),
        customer_id: None,
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: tip,
        service_charge_minor: service,
        version: 1,
    }
}

/// `(exclusive_tax, inclusive_tax)` summed from the persisted breakdown
/// JSON — the audit trail must itself conserve, not just the header.
fn breakdown_sums(sale: &Sale) -> (i128, i128) {
    let (mut exclusive, mut inclusive) = (0i128, 0i128);
    for line in &sale.lines {
        let mut line_sum = 0i128;
        if let Some(json) = &line.tax_breakdown_json {
            let rows: Vec<serde_json::Value> = serde_json::from_str(json).unwrap();
            for row in &rows {
                let tax = i128::from(row["tax_minor"].as_i64().unwrap());
                assert!(tax >= 0, "breakdown tax must never be negative: {row}");
                line_sum += tax;
                if row["is_inclusive"].as_bool().unwrap() {
                    inclusive += tax;
                } else {
                    exclusive += tax;
                }
            }
        }
        assert_eq!(
            line_sum,
            i128::from(line.tax_amount.minor_units),
            "breakdown rows must sum to the line tax"
        );
    }
    (exclusive, inclusive)
}

/// Every breakdown row must stamp the rate that produced it, in order,
/// with the exact oracle amount for that rate — a compensating pair of
/// wrong rows must not hide inside a correct line sum. `tax_rate_id`
/// keeps the FIRST rate's id (`None` for a Lua override line, whose
/// breakdown row carries a null `rate_id`).
fn assert_breakdown_stamps(
    line: &SaleLine,
    expected: &[(Option<&str>, i64, bool)],
    base: i64,
    mode: RoundingMode,
) {
    let with_modes: Vec<(Option<&str>, i64, bool, RoundingMode, &str)> = expected
        .iter()
        .map(|(id, bps, inclusive)| (*id, *bps, *inclusive, mode, "preference"))
        .collect();
    assert_breakdown_stamps_with_modes(line, &with_modes, base);
}

/// [`assert_breakdown_stamps`] with a per-row effective rounding mode
/// and provenance (`statutory` when the rate row's directive decided,
/// `preference` when the store preference did) — the E1 mixture.
fn assert_breakdown_stamps_with_modes(
    line: &SaleLine,
    expected: &[(Option<&str>, i64, bool, RoundingMode, &str)],
    base: i64,
) {
    assert_eq!(
        line.tax_rate_id.as_deref(),
        expected.first().and_then(|(id, _, _, _, _)| *id),
        "tax_rate_id must keep the first applicable rate"
    );
    if expected.is_empty() {
        assert!(
            line.tax_breakdown_json.is_none(),
            "no rates must stamp no breakdown"
        );
        return;
    }
    let rows: Vec<serde_json::Value> =
        serde_json::from_str(line.tax_breakdown_json.as_deref().unwrap()).unwrap();
    assert_eq!(rows.len(), expected.len(), "one breakdown row per rate");
    for (row, (rate_id, bps, inclusive, mode, source)) in rows.iter().zip(expected) {
        assert_eq!(
            row["rate_id"].as_str(),
            *rate_id,
            "breakdown rate_id stamp: {row}"
        );
        assert_eq!(
            row["rate_bps"].as_i64(),
            Some(*bps),
            "rate_bps stamp: {row}"
        );
        assert_eq!(
            row["is_inclusive"].as_bool(),
            Some(*inclusive),
            "is_inclusive stamp: {row}"
        );
        assert_eq!(
            i128::from(row["tax_minor"].as_i64().unwrap()),
            oracle_tax(base, *bps, *inclusive, *mode),
            "per-rate tax_minor must match the oracle, not just sum right: {row}"
        );
        assert_eq!(
            row["rounding"].as_str(),
            Some(mode.wire_name()),
            "rounding stamp: {row}"
        );
        assert_eq!(
            row["rounding_source"].as_str(),
            Some(*source),
            "rounding_source stamp: {row}"
        );
    }
}

/// The conservation + collectible identities every taxed sale must hold,
/// whatever rates produced it.
fn assert_conservation(sale: &Sale, initial_total: i64, tip: i64, service: i64) {
    let line_tax_sum: i128 = sale
        .lines
        .iter()
        .map(|l| i128::from(l.tax_amount.minor_units))
        .sum();
    assert_eq!(
        line_tax_sum,
        i128::from(sale.tax_total.minor_units),
        "sum of line tax must equal the header tax_total"
    );
    let base_sum: i128 = sale
        .lines
        .iter()
        .map(|l| i128::from(l.line_total.minor_units))
        .sum();
    assert_eq!(
        base_sum,
        i128::from(sale.subtotal.minor_units),
        "subtotal must equal the sum of line totals"
    );
    let (exclusive, inclusive) = breakdown_sums(sale);
    assert_eq!(
        exclusive + inclusive,
        i128::from(sale.tax_total.minor_units),
        "breakdown exclusive + inclusive must equal tax_total"
    );
    assert_eq!(
        i128::from(sale.total.minor_units),
        i128::from(initial_total) + exclusive + i128::from(tip) + i128::from(service),
        "collectible total = discounted total + exclusive tax + tip + service \
         (inclusive tax is embedded, never added)"
    );
    for line in &sale.lines {
        assert!(
            line.tax_amount.minor_units >= 0,
            "line tax must never be negative"
        );
    }
}

// ── 1. Single default rate, wide seeded sweep ────────────────────────

#[test]
fn single_rate_allocation_conserves_over_seeded_sweep() {
    // Realistic rates plus the extremes the authoring door allows
    // (0 and the 1_000_000 bps ceiling are exercised separately below
    // with single lines, where the totals stay in i64 range).
    let bps_choices = [0i64, 1, 11, 100, 550, 1000, 1100, 2100, 2500, 10_000];
    let mut rng = Rng(0x5EED_2026_1229_0001);

    for case in 0..300u32 {
        let bps = *rng.pick(&bps_choices);
        let inclusive = rng.below(2) == 0;
        let mode = if rng.below(2) == 0 {
            RoundingMode::HalfUp
        } else {
            RoundingMode::Truncate
        };
        let n = 1 + rng.below(40) as usize;
        let bases: Vec<i64> = (0..n)
            .map(|_| match rng.below(6) {
                0 => 0,
                1 => 1,
                2 => rng.below(10) as i64,
                3 => rng.below(1_000) as i64,
                4 => rng.below(1_000_000) as i64,
                // Huge base only where bps keeps the product/totals sane.
                _ if bps <= 2500 => rng.below(10_000_000_000) as i64,
                _ => rng.below(1_000_000) as i64,
            })
            .collect();
        let subtotal: i64 = bases.iter().sum();
        // Cart discount moves the collectible total, never the tax basis.
        let discount = if subtotal > 0 {
            rng.below((subtotal / 2 + 1) as u64) as i64
        } else {
            0
        };
        let initial_total = subtotal - discount;
        let tip = rng.below(500) as i64;
        let service = rng.below(500) as i64;

        let conn = fresh_db();
        let store = Store::new(&conn);
        let sweep_rate = store
            .create_tax_rate("Sweep VAT", bps, true, inclusive)
            .unwrap();

        let lines: Vec<(&str, i64)> = bases.iter().map(|b| ("SKU-1", *b)).collect();
        let mut sale = make_sale(&lines, initial_total, tip, service);
        store.compute_sale_tax(&mut sale, &[], mode).unwrap();

        // Exact oracle per line.
        for (line, base) in sale.lines.iter().zip(&bases) {
            assert_eq!(
                i128::from(line.tax_amount.minor_units),
                oracle_tax(*base, bps, inclusive, mode),
                "case {case}: line tax oracle mismatch base={base} bps={bps} \
                 inclusive={inclusive} mode={mode:?}"
            );
            assert_breakdown_stamps(
                line,
                &[(Some(sweep_rate.id.as_str()), bps, inclusive)],
                *base,
                mode,
            );
            if inclusive {
                // Extraction: net + tax == gross, tax never exceeds gross,
                // and re-taxing the net reproduces the extracted tax
                // within rounding error (bps <= 10_000 in this sweep).
                let tax = line.tax_amount.minor_units;
                assert!(tax <= *base, "case {case}: inclusive tax exceeds gross");
                let net = base - tax;
                assert_eq!(net + tax, *base);
                let retaxed = oracle_tax(net, bps, false, mode);
                assert!(
                    (retaxed - i128::from(tax)).abs() <= 2,
                    "case {case}: inclusive round-trip drift base={base} bps={bps} \
                     tax={tax} retaxed={retaxed}"
                );
            }
        }

        assert_conservation(&sale, initial_total, tip, service);

        // Per-line vs per-invoice rounding bound.
        let invoice_tax = oracle_tax(subtotal, bps, inclusive, mode);
        let diff = i128::from(sale.tax_total.minor_units) - invoice_tax;
        let n128 = i128::try_from(n).unwrap();
        match mode {
            RoundingMode::HalfUp => assert!(
                2 * diff.abs() <= n128 + 1,
                "case {case}: per-line/per-invoice diff {diff} exceeds bound for {n} lines"
            ),
            RoundingMode::Truncate => assert!(
                diff <= 0 && diff >= -(n128 - 1),
                "case {case}: truncate per-line diff {diff} outside [-(n-1), 0] for {n} lines"
            ),
        }

        // Preview parity: the cart quote must equal the receipt tax.
        let cart_lines: Vec<CartLineTaxInput> = bases
            .iter()
            .map(|b| CartLineTaxInput {
                sku: "SKU-1".into(),
                qty: 1,
                unit_price_minor: *b,
            })
            .collect();
        let preview = store.compute_cart_tax(&cart_lines, idr(), mode).unwrap();
        assert_eq!(
            preview.tax_minor, sale.tax_total.minor_units,
            "case {case}: cart preview tax must equal sale tax"
        );
        assert_eq!(
            preview.has_exclusive, !inclusive,
            "case {case}: has_exclusive must mirror the applied rate"
        );
    }
}

// ── 2. Mixed rates on one line + default rate on another ─────────────

#[test]
fn mixed_rates_conserve_and_match_oracle_over_seeded_sweep() {
    // (bps, inclusive) stacked on SKU-MIX; SKU-PLAIN falls to the default.
    let mixed: [(i64, bool); 3] = [(1000, false), (500, true), (25, false)];
    let default_rate: (i64, bool) = (1100, false);
    let mut rng = Rng(0x5EED_2026_1229_0002);

    for case in 0..120u32 {
        let mode = if rng.below(2) == 0 {
            RoundingMode::HalfUp
        } else {
            RoundingMode::Truncate
        };
        let n = 1 + rng.below(24) as usize;
        let spec: Vec<(&str, i64)> = (0..n)
            .map(|i| {
                let sku = if i % 2 == 0 { "SKU-MIX" } else { "SKU-PLAIN" };
                let base = match rng.below(4) {
                    0 => 0,
                    1 => 1,
                    2 => rng.below(10_000) as i64,
                    _ => rng.below(5_000_000) as i64,
                };
                (sku, base)
            })
            .collect();
        let subtotal: i64 = spec.iter().map(|(_, b)| b).sum();
        let tip = rng.below(200) as i64;
        let service = rng.below(200) as i64;

        let conn = fresh_db();
        let store = Store::new(&conn);
        let default = store
            .create_tax_rate("Default VAT", default_rate.0, true, default_rate.1)
            .unwrap();
        let mut mixed_ids = Vec::new();
        for (i, (bps, inclusive)) in mixed.iter().enumerate() {
            let rate = store
                .create_tax_rate(&format!("Mixed {i}"), *bps, false, *inclusive)
                .unwrap();
            mixed_ids.push(rate.id);
        }
        // product_taxes FKs to products: the mixed SKU must exist.
        store
            .create_product("SKU-MIX", "Mixed Item", money(1000), None, None, 0, None)
            .unwrap();
        store.set_product_tax_rates("SKU-MIX", &mixed_ids).unwrap();

        let mut sale = make_sale(&spec, subtotal, tip, service);
        store.compute_sale_tax(&mut sale, &[], mode).unwrap();

        for (line, (sku, base)) in sale.lines.iter().zip(&spec) {
            let expected: i128 = if *sku == "SKU-MIX" {
                mixed
                    .iter()
                    .map(|(bps, incl)| oracle_tax(*base, *bps, *incl, mode))
                    .sum()
            } else {
                oracle_tax(*base, default_rate.0, default_rate.1, mode)
            };
            assert_eq!(
                i128::from(line.tax_amount.minor_units),
                expected,
                "case {case}: mixed-rate line tax oracle mismatch sku={sku} base={base}"
            );
            if *sku == "SKU-MIX" {
                let stamps: Vec<(Option<&str>, i64, bool)> = mixed_ids
                    .iter()
                    .zip(&mixed)
                    .map(|(id, (bps, incl))| (Some(id.as_str()), *bps, *incl))
                    .collect();
                assert_breakdown_stamps(line, &stamps, *base, mode);
            } else {
                assert_breakdown_stamps(
                    line,
                    &[(Some(default.id.as_str()), default_rate.0, default_rate.1)],
                    *base,
                    mode,
                );
            }
        }
        assert_conservation(&sale, subtotal, tip, service);

        // Preview parity under mixed rates too.
        let cart_lines: Vec<CartLineTaxInput> = spec
            .iter()
            .map(|(sku, base)| CartLineTaxInput {
                sku: (*sku).into(),
                qty: 1,
                unit_price_minor: *base,
            })
            .collect();
        let preview = store.compute_cart_tax(&cart_lines, idr(), mode).unwrap();
        assert_eq!(preview.tax_minor, sale.tax_total.minor_units, "case {case}");
        assert!(
            preview.has_exclusive,
            "case {case}: exclusive rates applied"
        );
    }
}

// ── 3. Edge extremes: 0 / 1 minor unit, rate ceiling, huge base ──────

#[test]
fn edge_extremes_match_oracle_and_conserve() {
    for bps in [0i64, 1, 1100, 10_000, 1_000_000] {
        for inclusive in [false, true] {
            for mode in [RoundingMode::HalfUp, RoundingMode::Truncate] {
                for base in [0i64, 1, 2, 9_000_000_000_000] {
                    // 9e12 * 1e6 bps = 9e18 < i64::MAX, so even the
                    // ceiling rate on the huge base must compute, not
                    // refuse or wrap.
                    let conn = fresh_db();
                    let store = Store::new(&conn);
                    store
                        .create_tax_rate("Edge VAT", bps, true, inclusive)
                        .unwrap();
                    let mut sale = make_sale(&[("SKU-1", base)], base, 0, 0);
                    store.compute_sale_tax(&mut sale, &[], mode).unwrap();
                    assert_eq!(
                        i128::from(sale.tax_total.minor_units),
                        oracle_tax(base, bps, inclusive, mode),
                        "base={base} bps={bps} inclusive={inclusive} mode={mode:?}"
                    );
                    assert_conservation(&sale, base, 0, 0);
                    if inclusive {
                        assert!(
                            sale.tax_total.minor_units <= base,
                            "inclusive tax must not exceed gross base={base} bps={bps}"
                        );
                    }
                }
            }
        }
    }
}

// ── 4. Remainder distribution across many tiny lines ─────────────────

#[test]
fn many_tiny_lines_round_per_line_within_invoice_bound() {
    // 500 lines of 1 minor at 11% HalfUp: each line rounds 0.11 -> 0, so
    // the header tax is 0 even though invoice-level tax on 500 would be
    // 55. Per-line is the contract (breakdown sums to header); the gap
    // must stay inside the n/2 rounding bound, and conservation exact.
    let conn = fresh_db();
    let store = Store::new(&conn);
    store.create_tax_rate("VAT 11%", 1100, true, false).unwrap();
    let lines: Vec<(&str, i64)> = (0..500).map(|_| ("SKU-1", 1)).collect();
    let mut sale = make_sale(&lines, 500, 0, 0);
    store
        .compute_sale_tax(&mut sale, &[], RoundingMode::HalfUp)
        .unwrap();
    assert_eq!(sale.tax_total.minor_units, 0);
    assert_eq!(sale.total.minor_units, 500);
    assert_conservation(&sale, 500, 0, 0);

    // The other boundary: 500 lines of 5 minor at 10% HalfUp, each
    // 0.5 -> 1 (tie toward +inf), header 500 vs invoice-level 250 —
    // exactly the n/2 maximum divergence, never beyond it.
    let conn = fresh_db();
    let store = Store::new(&conn);
    store.create_tax_rate("VAT 10%", 1000, true, false).unwrap();
    let lines: Vec<(&str, i64)> = (0..500).map(|_| ("SKU-1", 5)).collect();
    let mut sale = make_sale(&lines, 2500, 0, 0);
    store
        .compute_sale_tax(&mut sale, &[], RoundingMode::HalfUp)
        .unwrap();
    assert_eq!(sale.tax_total.minor_units, 500);
    assert_eq!(sale.total.minor_units, 3000);
    assert_conservation(&sale, 2500, 0, 0);
}

// ── 5. Lua override lines conserve like DB lines ─────────────────────

#[test]
fn lua_override_allocation_conserves_and_stamps_breakdown() {
    // Mutation survivors this pins (2026-12-29 sweep): dropping the Lua
    // arm's line-tax accumulation, inverting its exclusive tracking, or
    // stamping a wrong breakdown `tax_minor` all passed this suite,
    // because no test here drove an override. The collectible identity
    // in `assert_conservation` is the detector: exclusive override tax
    // must join the total, inclusive override tax must never be added.
    for mode in [RoundingMode::HalfUp, RoundingMode::Truncate] {
        for (lua_bps, lua_inclusive) in [
            (1500i64, false),
            (1000, false), // 5-minor line is the exact 0.5 tie under HalfUp
            (1000, true),
            (2500, true),
            (0, false),
        ] {
            let conn = fresh_db();
            let store = Store::new(&conn);
            // A DB default the override must WIN over on SKU-LUA lines,
            // and which still prices the plain line.
            let default = store
                .create_tax_rate("Default VAT", 500, true, false)
                .unwrap();

            let spec: [(&str, i64); 3] = [("SKU-LUA", 3335), ("SKU-LUA", 5), ("SKU-PLAIN", 10_000)];
            let subtotal: i64 = spec.iter().map(|(_, b)| b).sum();
            let (tip, service) = (70i64, 30i64);
            let mut sale = make_sale(&spec, subtotal, tip, service);
            store
                .compute_sale_tax(
                    &mut sale,
                    &[("SKU-LUA".to_string(), lua_bps, lua_inclusive)],
                    mode,
                )
                .unwrap();

            for (line, (sku, base)) in sale.lines.iter().zip(&spec) {
                if *sku == "SKU-LUA" {
                    assert_eq!(
                        i128::from(line.tax_amount.minor_units),
                        oracle_tax(*base, lua_bps, lua_inclusive, mode),
                        "lua line tax oracle sku={sku} base={base} bps={lua_bps} \
                         inclusive={lua_inclusive} mode={mode:?}"
                    );
                    assert_breakdown_stamps(line, &[(None, lua_bps, lua_inclusive)], *base, mode);
                    let rows: Vec<serde_json::Value> =
                        serde_json::from_str(line.tax_breakdown_json.as_deref().unwrap()).unwrap();
                    assert_eq!(
                        rows[0]["rate_source"].as_str(),
                        Some("lua_override"),
                        "override provenance stamp: {}",
                        rows[0]
                    );
                } else {
                    assert_eq!(
                        i128::from(line.tax_amount.minor_units),
                        oracle_tax(*base, 500, false, mode),
                        "plain line keeps the DB default beside an override"
                    );
                    assert_breakdown_stamps(
                        line,
                        &[(Some(default.id.as_str()), 500, false)],
                        *base,
                        mode,
                    );
                }
            }
            assert_conservation(&sale, subtotal, tip, service);
        }
    }
}

// ── 6. Refusal atomicity: a refused computation is retry-safe ────────

/// Every refusal door must leave `sale.total` exactly as it arrived, so
/// the caller can correct the cause and retry the SAME sale without the
/// exclusive tax (or charges) folding in twice. The combined door is the
/// sharp one: exclusive tax fits into a near-maximum total but the
/// tip/service fold after it overflows — if the exclusive fold already
/// landed in `total` when the error returns, the corrected retry
/// double-counts the exclusive tax and overcharges the customer.
#[test]
fn refused_tax_computation_leaves_total_unchanged_and_retry_conserves() {
    // Door 1 (combined): exclusive fold fits, charges fold overflows.
    let conn = fresh_db();
    let store = Store::new(&conn);
    store.create_tax_rate("VAT 10%", 1000, true, false).unwrap();
    let initial_total = i64::MAX - 1500;
    let mut sale = make_sale(&[("SKU-1", 10_000)], initial_total, 1000, 0);
    let err = store
        .compute_sale_tax(&mut sale, &[], RoundingMode::HalfUp)
        .unwrap_err();
    assert!(
        matches!(
            err,
            kasirmu_core::CoreError::Validation { field: "total", .. }
        ),
        "combined overflow must refuse on total, got {err:?}"
    );
    assert_eq!(
        sale.total.minor_units, initial_total,
        "a refused computation must not fold exclusive tax into total"
    );
    // Correct the charge and retry the same sale: exclusive tax lands
    // exactly once.
    sale.tip_minor = 0;
    store
        .compute_sale_tax(&mut sale, &[], RoundingMode::HalfUp)
        .unwrap();
    assert_eq!(sale.tax_total.minor_units, 1000);
    assert_eq!(sale.total.minor_units, initial_total + 1000);
    assert_conservation(&sale, initial_total, 0, 0);

    // Door 2 (exclusive only): the exclusive fold itself overflows.
    let conn = fresh_db();
    let store = Store::new(&conn);
    store.create_tax_rate("VAT 10%", 1000, true, false).unwrap();
    let mut sale = make_sale(&[("SKU-1", 10_000)], i64::MAX - 10, 0, 0);
    let err = store
        .compute_sale_tax(&mut sale, &[], RoundingMode::HalfUp)
        .unwrap_err();
    assert!(
        matches!(
            err,
            kasirmu_core::CoreError::Validation { field: "total", .. }
        ),
        "exclusive overflow must refuse on total, got {err:?}"
    );
    assert_eq!(sale.total.minor_units, i64::MAX - 10);
    sale.total = money(10_000);
    store
        .compute_sale_tax(&mut sale, &[], RoundingMode::HalfUp)
        .unwrap();
    assert_eq!(sale.total.minor_units, 11_000);
    assert_conservation(&sale, 10_000, 0, 0);

    // Door 3 (mid-loop): the first line taxes cleanly, the second line
    // is denominated in another currency and refuses. The header total
    // must not move, and the corrected retry folds tax exactly once
    // even though the first line already carries a tax stamp.
    let conn = fresh_db();
    let store = Store::new(&conn);
    store.create_tax_rate("VAT 10%", 1000, true, false).unwrap();
    let mut sale = make_sale(&[("SKU-1", 10_000), ("SKU-2", 10_000)], 20_000, 0, 0);
    sale.lines[1].line_total = Money {
        minor_units: 10_000,
        currency: Currency::from_str("USD").unwrap(),
    };
    let err = store
        .compute_sale_tax(&mut sale, &[], RoundingMode::HalfUp)
        .unwrap_err();
    assert!(
        matches!(
            err,
            kasirmu_core::CoreError::Validation { field: "tax", .. }
        ),
        "mixed-currency line must refuse on tax, got {err:?}"
    );
    assert_eq!(sale.total.minor_units, 20_000);
    sale.lines[1].line_total = money(10_000);
    store
        .compute_sale_tax(&mut sale, &[], RoundingMode::HalfUp)
        .unwrap();
    assert_eq!(sale.tax_total.minor_units, 2000);
    assert_eq!(sale.total.minor_units, 22_000);
    assert_conservation(&sale, 20_000, 0, 0);
}

// ── 7. HAZARD PIN: cart preview payable under mixed rates ────────────

/// HAZARD (open bug, fix owned by the core/UI lanes — this crate owns
/// neither `CartTaxResult` nor its consumers): the cart preview
/// contract is "add `tax_minor` to the payable total ONLY when
/// `has_exclusive` is true", but `tax_minor` is the TOTAL tax
/// (inclusive + exclusive) while `has_exclusive` is a bare boolean.
/// Under mixed rates the add-on therefore includes the inclusive
/// portion a second time — it is already embedded in the price — so
/// the preview/payment payable exceeds what `compute_sale_tax` folds
/// into `sale.total` by exactly the inclusive tax. A boolean cannot
/// express the split; the fix is an exclusive-only amount on the
/// result (or equivalent) consumed by the POS screens, at which
/// point this pin must invert to assert preview add-on == sale
/// exclusive add-on. Until then it pins the divergence exactly so it
/// cannot silently grow or shrink unnoticed.
#[test]
fn hazard_cart_preview_payable_double_adds_inclusive_tax_under_mixed_rates() {
    let conn = fresh_db();
    let store = Store::new(&conn);
    // Default exclusive 11% prices the plain line.
    store
        .create_tax_rate("Default VAT", 1100, true, false)
        .unwrap();
    // Product line carries an inclusive 5% rate instead.
    let inclusive = store
        .create_tax_rate("Inclusive levy", 500, false, true)
        .unwrap();
    store
        .create_product(
            "SKU-INC",
            "Inclusive Item",
            money(1000),
            None,
            None,
            0,
            None,
        )
        .unwrap();
    store
        .set_product_tax_rates("SKU-INC", &[inclusive.id])
        .unwrap();

    let spec: [(&str, i64); 2] = [("SKU-INC", 10_000), ("SKU-PLAIN", 10_000)];
    let subtotal = 20_000;
    let mut sale = make_sale(&spec, subtotal, 0, 0);
    store
        .compute_sale_tax(&mut sale, &[], RoundingMode::HalfUp)
        .unwrap();
    let sale_exclusive_addon = sale.total.minor_units - subtotal;
    assert_eq!(sale_exclusive_addon, 1100, "sale adds only exclusive tax");
    assert_eq!(
        i128::from(sale.tax_total.minor_units),
        1100 + oracle_tax(10_000, 500, true, RoundingMode::HalfUp),
        "sale tax_total carries both portions for reporting"
    );

    let cart_lines: Vec<CartLineTaxInput> = spec
        .iter()
        .map(|(sku, base)| CartLineTaxInput {
            sku: (*sku).into(),
            qty: 1,
            unit_price_minor: *base,
        })
        .collect();
    let preview = store
        .compute_cart_tax(&cart_lines, idr(), RoundingMode::HalfUp)
        .unwrap();
    assert!(preview.has_exclusive, "an exclusive rate applied");
    assert_eq!(
        i128::from(preview.tax_minor),
        i128::from(sale.tax_total.minor_units),
        "preview tax_minor is the total tax, inclusive portion included"
    );
    // The documented consumer rule (add tax_minor when has_exclusive)
    // overstates the payable by exactly the inclusive tax: 476 here.
    let preview_addon = preview.tax_minor;
    assert_eq!(
        i128::from(preview_addon - sale_exclusive_addon),
        oracle_tax(10_000, 500, true, RoundingMode::HalfUp),
        "HAZARD: preview payable add-on exceeds the sale exclusive \
         add-on by the inclusive tax (double-added)"
    );
}

// ── 9. Statutory rounding directive rounds only its own contribution ──

#[test]
fn statutory_directive_rounds_only_its_own_contribution_over_seeded_sweep() {
    // Three stacked rates on one SKU: an exclusive rate under a
    // statutory Truncate directive, an exclusive rate with no directive
    // (store preference decides), and an inclusive rate under a
    // statutory HalfUp directive. Whatever the preference, each row's
    // amount must equal the oracle under ITS effective mode — a
    // directive leaking onto a sibling rate, or the preference
    // overriding a directive, moves money on exactly the fractional
    // bases this sweep is dense in.
    let rate_spec: [(i64, bool, Option<RoundingMode>); 3] = [
        (1000, false, Some(RoundingMode::Truncate)),
        (525, false, None),
        (1100, true, Some(RoundingMode::HalfUp)),
    ];
    let conn = fresh_db();
    let store = Store::new(&conn);
    let mut rate_ids = Vec::new();
    for (i, (bps, inclusive, directive)) in rate_spec.iter().enumerate() {
        let rate = store
            .create_tax_rate(&format!("Statutory {i}"), *bps, false, *inclusive)
            .unwrap();
        if let Some(directive) = directive {
            store
                .set_tax_rate_rounding_mode(&rate.id, *directive)
                .unwrap();
        }
        rate_ids.push(rate.id);
    }
    store
        .create_product(
            "SKU-STAT",
            "Statutory Item",
            money(1000),
            None,
            None,
            0,
            None,
        )
        .unwrap();
    store.set_product_tax_rates("SKU-STAT", &rate_ids).unwrap();

    let effective =
        |directive: Option<RoundingMode>, preference: RoundingMode| directive.unwrap_or(preference);
    let mut rng = Rng(0x5EED_2027_0101_0009);
    let mut distinguishing = 0u32;

    for case in 0..160u32 {
        let preference = if rng.below(2) == 0 {
            RoundingMode::HalfUp
        } else {
            RoundingMode::Truncate
        };
        let n = 1 + rng.below(12) as usize;
        let spec: Vec<(&str, i64)> = (0..n)
            .map(|_| {
                let base = match rng.below(4) {
                    0 => 0,
                    1 => 1,
                    // Small bases keep fractional parts dense, which is
                    // where HalfUp and Truncate actually disagree.
                    2 => rng.below(997) as i64,
                    _ => rng.below(5_000_000) as i64,
                };
                ("SKU-STAT", base)
            })
            .collect();
        let subtotal: i64 = spec.iter().map(|(_, b)| b).sum();
        let tip = rng.below(200) as i64;
        let service = rng.below(200) as i64;

        let mut sale = make_sale(&spec, subtotal, tip, service);
        store.compute_sale_tax(&mut sale, &[], preference).unwrap();

        let stamps: Vec<(Option<&str>, i64, bool, RoundingMode, &str)> = rate_ids
            .iter()
            .zip(&rate_spec)
            .map(|(id, (bps, inclusive, directive))| {
                (
                    Some(id.as_str()),
                    *bps,
                    *inclusive,
                    effective(*directive, preference),
                    if directive.is_some() {
                        "statutory"
                    } else {
                        "preference"
                    },
                )
            })
            .collect();
        for (line, (_, base)) in sale.lines.iter().zip(&spec) {
            let expected: i128 = rate_spec
                .iter()
                .map(|(bps, inclusive, directive)| {
                    oracle_tax(*base, *bps, *inclusive, effective(*directive, preference))
                })
                .sum();
            let all_preference: i128 = rate_spec
                .iter()
                .map(|(bps, inclusive, _)| oracle_tax(*base, *bps, *inclusive, preference))
                .sum();
            if expected != all_preference {
                distinguishing += 1;
            }
            assert_eq!(
                i128::from(line.tax_amount.minor_units),
                expected,
                "case {case}: statutory-mixture line tax oracle mismatch \
                 base={base} preference={preference:?}"
            );
            assert_breakdown_stamps_with_modes(line, &stamps, *base);
        }
        assert_conservation(&sale, subtotal, tip, service);

        // Preview parity under the directive mixture: the customer is
        // quoted the statutory amounts, not the preference amounts.
        let cart_lines: Vec<CartLineTaxInput> = spec
            .iter()
            .map(|(sku, base)| CartLineTaxInput {
                sku: (*sku).into(),
                qty: 1,
                unit_price_minor: *base,
            })
            .collect();
        let preview = store
            .compute_cart_tax(&cart_lines, idr(), preference)
            .unwrap();
        assert_eq!(
            preview.tax_minor, sale.tax_total.minor_units,
            "case {case}: preview must apply the same directives as the receipt"
        );
        assert!(preview.has_exclusive, "case {case}");
    }
    assert!(
        distinguishing > 100,
        "sweep must actually separate directive from preference, got {distinguishing} lines"
    );

    // Lua override arm: the plugin owns the rate (777 bps exclusive)
    // but the WINNING DB rate's statutory directive (Truncate, the
    // first assigned rate) owns the rounding — even under a HalfUp
    // preference the override amount truncates, and the breakdown row
    // stamps that provenance.
    let mut lua_distinguishing = 0u32;
    for case in 0..80u32 {
        let preference = if case % 2 == 0 {
            RoundingMode::HalfUp
        } else {
            RoundingMode::Truncate
        };
        let base = rng.below(997) as i64;
        let mut sale = make_sale(&[("SKU-STAT", base)], base, 0, 0);
        store
            .compute_sale_tax(
                &mut sale,
                &[("SKU-STAT".to_string(), 777, false)],
                preference,
            )
            .unwrap();
        let expected = oracle_tax(base, 777, false, RoundingMode::Truncate);
        if expected != oracle_tax(base, 777, false, preference) {
            lua_distinguishing += 1;
        }
        assert_eq!(
            i128::from(sale.lines[0].tax_amount.minor_units),
            expected,
            "case {case}: Lua override must round by the winning rate's \
             directive base={base} preference={preference:?}"
        );
        assert_breakdown_stamps_with_modes(
            &sale.lines[0],
            &[(None, 777, false, RoundingMode::Truncate, "statutory")],
            base,
        );
        let rows: Vec<serde_json::Value> =
            serde_json::from_str(sale.lines[0].tax_breakdown_json.as_deref().unwrap()).unwrap();
        assert_eq!(rows[0]["rate_source"].as_str(), Some("lua_override"));
        assert_conservation(&sale, base, 0, 0);
    }
    assert!(
        lua_distinguishing > 10,
        "Lua sweep must separate directive from preference, got {lua_distinguishing}"
    );

    // Clearing the first rate's directive returns ONLY that rate to
    // the preference; the inclusive rate's HalfUp directive stands.
    store.clear_tax_rate_rounding_mode(&rate_ids[0]).unwrap();
    for case in 0..40u32 {
        let preference = RoundingMode::HalfUp;
        let base = rng.below(997) as i64;
        let mut sale = make_sale(&[("SKU-STAT", base)], base, 0, 0);
        store.compute_sale_tax(&mut sale, &[], preference).unwrap();
        let cleared_spec: [(i64, bool, Option<RoundingMode>); 3] = [
            (1000, false, None),
            (525, false, None),
            (1100, true, Some(RoundingMode::HalfUp)),
        ];
        let expected: i128 = cleared_spec
            .iter()
            .map(|(bps, inclusive, directive)| {
                oracle_tax(base, *bps, *inclusive, effective(*directive, preference))
            })
            .sum();
        assert_eq!(
            i128::from(sale.lines[0].tax_amount.minor_units),
            expected,
            "case {case}: cleared directive must fall back to the preference base={base}"
        );
        let stamps: Vec<(Option<&str>, i64, bool, RoundingMode, &str)> = rate_ids
            .iter()
            .zip(&cleared_spec)
            .map(|(id, (bps, inclusive, directive))| {
                (
                    Some(id.as_str()),
                    *bps,
                    *inclusive,
                    effective(*directive, preference),
                    if directive.is_some() {
                        "statutory"
                    } else {
                        "preference"
                    },
                )
            })
            .collect();
        assert_breakdown_stamps_with_modes(&sale.lines[0], &stamps, base);
        assert_conservation(&sale, base, 0, 0);
    }
}

// ── 10. Quantity grouping: per-line, never per-unit ──────────────────

/// Every earlier sweep prices `qty = 1` lines, so two money-moving
/// mutants survive them: preview tax computed on the unit price alone
/// (quantity ignored — the customer is quoted tax on one unit and
/// charged on all of them), and tax rounded per unit then multiplied
/// (`qty * round(unit * bps)` instead of `round(qty * unit * bps)` —
/// rounding error amplified by quantity, preview and receipt alike).
/// The tax basis is the line total, so a `qty x unit_price` line must
/// tax exactly like a single line of `qty * unit_price`, in the cart
/// preview and on the receipt, under both rounding modes and both
/// inclusive/exclusive arms. The sweep counts the lines where the
/// per-unit and quantity-ignored answers actually differ from the
/// per-line oracle, so the pin cannot pass vacuously.
#[test]
fn quantity_lines_tax_on_line_total_not_per_unit_over_seeded_sweep() {
    let configs: [(i64, bool, RoundingMode); 8] = [
        (1100, false, RoundingMode::HalfUp),
        (1100, false, RoundingMode::Truncate),
        (1100, true, RoundingMode::HalfUp),
        (1100, true, RoundingMode::Truncate),
        (525, false, RoundingMode::HalfUp),
        (1000, true, RoundingMode::Truncate),
        (2500, false, RoundingMode::Truncate),
        (700, true, RoundingMode::HalfUp),
    ];
    let mut rng = Rng(0x5EED_2027_0101_0708);
    let mut per_unit_distinguishing = 0usize;
    let mut qty_ignored_distinguishing = 0usize;

    for (bps, inclusive, mode) in configs {
        let conn = fresh_db();
        let store = Store::new(&conn);
        store
            .create_tax_rate("Qty VAT", bps, true, inclusive)
            .unwrap();

        // Small odd unit prices with real quantities: exactly where
        // per-unit rounding and per-line rounding part ways.
        let qty_prices: Vec<(i64, i64)> = (0..60)
            .map(|_| {
                let qty = 1 + rng.below(37) as i64;
                let unit_price = 1 + rng.below(999) as i64;
                (qty, unit_price)
            })
            .collect();
        let bases: Vec<i64> = qty_prices.iter().map(|(q, p)| q * p).collect();
        let initial_total: i64 = bases.iter().sum();

        let lines: Vec<(&str, i64)> = bases.iter().map(|b| ("SKU-QTY", *b)).collect();
        let mut sale = make_sale(&lines, initial_total, 0, 0);
        for (line, (qty, unit_price)) in sale.lines.iter_mut().zip(&qty_prices) {
            line.qty = *qty;
            line.unit_price = money(*unit_price);
        }
        store.compute_sale_tax(&mut sale, &[], mode).unwrap();

        let mut expected_total: i128 = 0;
        for (line, ((qty, unit_price), base)) in
            sale.lines.iter().zip(qty_prices.iter().zip(&bases))
        {
            let expected = oracle_tax(*base, bps, inclusive, mode);
            expected_total += expected;
            assert_eq!(
                i128::from(line.tax_amount.minor_units),
                expected,
                "line tax must round on qty*unit_price={base}, not per unit \
                 (qty={qty} unit={unit_price} bps={bps} inclusive={inclusive} mode={mode:?})"
            );
            if i128::from(*qty) * oracle_tax(*unit_price, bps, inclusive, mode) != expected {
                per_unit_distinguishing += 1;
            }
            if oracle_tax(*unit_price, bps, inclusive, mode) != expected {
                qty_ignored_distinguishing += 1;
            }
        }
        assert_eq!(
            i128::from(sale.tax_total.minor_units),
            expected_total,
            "sale tax_total must be the sum of per-line-total oracle amounts"
        );
        assert_conservation(&sale, initial_total, 0, 0);

        // Preview parity at quantity: the quote taxes the same line
        // totals the receipt does.
        let cart_lines: Vec<CartLineTaxInput> = qty_prices
            .iter()
            .map(|(qty, unit_price)| CartLineTaxInput {
                sku: "SKU-QTY".into(),
                qty: *qty,
                unit_price_minor: *unit_price,
            })
            .collect();
        let preview = store.compute_cart_tax(&cart_lines, idr(), mode).unwrap();
        assert_eq!(
            i128::from(preview.tax_minor),
            expected_total,
            "cart preview must tax qty*unit_price per line \
             (bps={bps} inclusive={inclusive} mode={mode:?})"
        );
        assert_eq!(preview.has_exclusive, !inclusive);
    }

    assert!(
        per_unit_distinguishing > 20,
        "sweep must separate per-line from per-unit rounding, got {per_unit_distinguishing}"
    );
    assert!(
        qty_ignored_distinguishing > 20,
        "sweep must separate line-total from unit-price tax, got {qty_ignored_distinguishing}"
    );
}
