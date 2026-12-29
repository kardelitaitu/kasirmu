//! Fuzz target for Lua script sandbox — feeds arbitrary byte sequences
//! to `LuaRuntime::load_str()` and verifies the sandbox contains all
//! attacks without panicking or crashing the process.
//!
//! The sandbox strips dangerous globals (io, loadfile, dofile, require,
//! package, debug, raw*, etc.) and enforces a 100K VM-op instruction limit
//! and a 10 MiB memory limit. This fuzz target ensures no combination of
//! bytes can bypass the sandbox or cause a panic.
//!
//! NOTE: `os` is the ONE exception to the nil rule — `LuaRuntime`
//! deliberately keeps a RESTRICTED os table (date/time/clock only,
//! read-only) for scripts that need the clock. A plain nil assert on `os`
//! panics on every input (fuzz crash 20260811-041231, minimized to the
//! 4-byte input `loca`; the same stale assert bit this copy of the target
//! until round 171).
//!
//! The post-load contract check runs ONLY when the load FAILED. A
//! successful script may legitimately shadow a removed name with its
//! own value (`io = 1`, `os = nil`): that grants no capability, so
//! asserting the name is still nil/restricted after a successful load
//! false-crashes on such inputs (pinned in kasirmu-lua as
//! `shadowed_dangerous_globals_grant_no_capability_and_failed_load_restores_contract`;
//! corpus seeds `shadow-io` / `shadow-os-nil`). A failed load, by
//! contrast, is atomic in `load_str` — globals are restored to their
//! pre-load state — so after an error the exact contract must hold:
//! restricted os table, every dangerous global nil. That arm catches
//! restore/sandbox-construction regressions without punishing shadowing.
//!
//! Pricing-hook oracles are exact, not no-panic (strengthened
//! 2026-12-29): the previous target discarded the `apply_discount`
//! result (`let _ =`), so a parse regression that clamped an
//! out-of-range percent instead of refusing it, coerced a string /
//! fractional percent into money, accepted a mistyped or over-cap
//! label, or let a negative / over-ceiling tax rate through would
//! have passed as long as nothing crashed. Three arms now assert:
//!
//! - Failed load: the atomic restore on a fresh VM leaves NO pricing
//!   hook behind, so `apply_discount` and `calc_line_tax` must both
//!   return exactly `Ok(None)` — a hook surviving a failed load
//!   (defined-then-errored) pricing a later sale is the regression
//!   this catches.
//! - Successful load: the arbitrary script's own hooks are called and
//!   any accepted result must satisfy the parse contract exactly —
//!   discount percent in `0..=100`, label at most 256 bytes, tax
//!   `rate_bps` in `0..=1_000_000`. (`Err` stays legitimate: a hook
//!   may raise or exhaust its budget.)
//! - Deterministic boundary probes: one probe per input, selected by
//!   `data.len() % PROBES.len()`, installs a known hook in a FRESH VM
//!   (isolated from whatever the arbitrary script mutated) and asserts
//!   the result equals an independent `i128` recomputation of the
//!   documented refusal semantics — strict integer typing (integral
//!   floats count, fractional / string / bool / NaN / inf do not),
//!   percent `0..=100`, label string-only and at most 256 bytes, tax
//!   rate `0..=1_000_000` bps with a strictly-boolean `is_inclusive`.
//!   Refusal is `None` (fall back to DB pricing), never clamping or
//!   coercion. The committed corpus seeds mirror the probes and are
//!   padded with a trailing comment so each seed's byte length
//!   selects its own probe (`len % 27 == probe index`); do not trim
//!   that padding or the seed stops exercising its boundary.
//!
//! # Safety
//!
//! This fuzz target is `no_main` and compiled only with cargo-fuzz.
//! It does not use `unsafe` directly.
//!
//! kasirmu-lua migrated from rlua to mlua (vendored Lua 5.4); the sandbox
//! checks below use `mlua::Value` types. `LuaRuntime` is used behind a
//! Mutex in production; fuzzing is single-threaded, so no concurrency
//! concerns apply.

#![no_main]

use libfuzzer_sys::fuzz_target;

/// The discount-label cap the parse site enforces, in bytes.
/// Hardcoded here (not imported) so a production change to the cap
/// fails this oracle instead of silently moving it.
const MAX_LABEL_BYTES: usize = 256;

/// The TAX-04 rate ceiling the parse site enforces, in basis points.
/// Hardcoded for the same reason; `run_probe` also pins the exported
/// production constant to this value.
const MAX_RATE_BPS: i128 = 1_000_000;

/// What a probe hook returns as its discount `label`.
enum Label {
    /// Key absent: legitimate, reads as no label.
    Absent,
    /// A real string label.
    Text(&'static str),
    /// `string.rep('x', n)`: exactly `n` bytes of `x`.
    RepeatedX(usize),
    /// Present but not a string: the whole result must drop.
    Mistyped,
}

/// One deterministic boundary probe: a benign hook script plus the
/// parameters the independent oracle recomputes the expected result
/// from. `percent` / `rate_bps` are `None` when the script returns a
/// mistyped or non-table value (string, bool, fractional, NaN, inf,
/// nil, non-table) — every such shape must refuse as `None`.
enum Probe {
    Discount {
        script: &'static str,
        percent: Option<i128>,
        label: Label,
    },
    Tax {
        script: &'static str,
        rate_bps: Option<i128>,
        is_inclusive: Option<bool>,
    },
}

/// Boundary probes, in corpus-seed order. Keep the count in sync with
/// the header note and the seed padding (`len % 27 == index`).
const PROBES: &[Probe] = &[
    // 0: zero percent is a real (if useless) discount, label kept.
    Probe::Discount {
        script: "function apply_discount(_) return { percent = 0, label = \"zero\" } end",
        percent: Some(0),
        label: Label::Text("zero"),
    },
    // 1: hundred percent, label absent.
    Probe::Discount {
        script: "function apply_discount(_) return { percent = 100 } end",
        percent: Some(100),
        label: Label::Absent,
    },
    // 2: negative percent refuses, never clamps to zero.
    Probe::Discount {
        script: "function apply_discount(_) return { percent = -1, label = \"x\" } end",
        percent: Some(-1),
        label: Label::Text("x"),
    },
    // 3: over-hundred refuses, never clamps to 100.
    Probe::Discount {
        script: "function apply_discount(_) return { percent = 101, label = \"x\" } end",
        percent: Some(101),
        label: Label::Text("x"),
    },
    // 4: overflow-scale percent refuses.
    Probe::Discount {
        script: "function apply_discount(_) return { percent = math.maxinteger } end",
        percent: Some(9_223_372_036_854_775_807),
        label: Label::Absent,
    },
    // 5: negative overflow-scale percent refuses.
    Probe::Discount {
        script: "function apply_discount(_) return { percent = math.mininteger } end",
        percent: Some(-9_223_372_036_854_775_808),
        label: Label::Absent,
    },
    // 6: fractional percent refuses, never truncates to 99.
    Probe::Discount {
        script: "function apply_discount(_) return { percent = 99.9 } end",
        percent: None,
        label: Label::Absent,
    },
    // 7: integral float (Lua division) is legitimate: exactly 10.
    Probe::Discount {
        script: "function apply_discount(_) return { percent = 100 / 10, label = \"Bulk\" } end",
        percent: Some(10),
        label: Label::Text("Bulk"),
    },
    // 8: string percent refuses, never coerces to 100.
    Probe::Discount {
        script: "function apply_discount(_) return { percent = \"100\" } end",
        percent: None,
        label: Label::Absent,
    },
    // 9: bool percent refuses.
    Probe::Discount {
        script: "function apply_discount(_) return { percent = true } end",
        percent: None,
        label: Label::Absent,
    },
    // 10: mistyped label drops the whole result.
    Probe::Discount {
        script: "function apply_discount(_) return { percent = 10, label = 42 } end",
        percent: Some(10),
        label: Label::Mistyped,
    },
    // 11: label exactly at the byte cap prices, byte-exact.
    Probe::Discount {
        script: "function apply_discount(_) return { percent = 10, label = string.rep('x', 256) } end",
        percent: Some(10),
        label: Label::RepeatedX(256),
    },
    // 12: label one byte over the cap drops the whole result.
    Probe::Discount {
        script: "function apply_discount(_) return { percent = 10, label = string.rep('x', 257) } end",
        percent: Some(10),
        label: Label::RepeatedX(257),
    },
    // 13: nil return is the documented "no discount".
    Probe::Discount {
        script: "function apply_discount(_) return nil end",
        percent: None,
        label: Label::Absent,
    },
    // 14: non-table return is no discount, not a crash or a price.
    Probe::Discount {
        script: "function apply_discount(_) return 0 end",
        percent: None,
        label: Label::Absent,
    },
    // 15: NaN percent refuses.
    Probe::Discount {
        script: "function apply_discount(_) return { percent = 0 / 0 } end",
        percent: None,
        label: Label::Absent,
    },
    // 16: infinite percent refuses.
    Probe::Discount {
        script: "function apply_discount(_) return { percent = 1 / 0 } end",
        percent: None,
        label: Label::Absent,
    },
    // 17: zero tax rate, exclusive, is a real override.
    Probe::Tax {
        script: "function calc_line_tax(_, _, _, _) return { rate_bps = 0, is_inclusive = false } end",
        rate_bps: Some(0),
        is_inclusive: Some(false),
    },
    // 18: rate exactly at the TAX-04 ceiling, inclusive.
    Probe::Tax {
        script: "function calc_line_tax(_, _, _, _) return { rate_bps = 1000000, is_inclusive = true } end",
        rate_bps: Some(1_000_000),
        is_inclusive: Some(true),
    },
    // 19: one bp over the ceiling refuses.
    Probe::Tax {
        script: "function calc_line_tax(_, _, _, _) return { rate_bps = 1000001, is_inclusive = true } end",
        rate_bps: Some(1_000_001),
        is_inclusive: Some(true),
    },
    // 20: negative rate refuses (-10000 inclusive would zero the
    // 10000 + rate_bps divisor in line-tax computation).
    Probe::Tax {
        script: "function calc_line_tax(_, _, _, _) return { rate_bps = -10000, is_inclusive = true } end",
        rate_bps: Some(-10_000),
        is_inclusive: Some(true),
    },
    // 21: fractional bps refuses, never truncates to 500.
    Probe::Tax {
        script: "function calc_line_tax(_, _, _, _) return { rate_bps = 500.9, is_inclusive = true } end",
        rate_bps: None,
        is_inclusive: Some(true),
    },
    // 22: string rate refuses, never coerces to tax-free zero.
    Probe::Tax {
        script: "function calc_line_tax(_, _, _, _) return { rate_bps = \"0\", is_inclusive = true } end",
        rate_bps: None,
        is_inclusive: Some(true),
    },
    // 23: string is_inclusive refuses (truthiness would flip it).
    Probe::Tax {
        script: "function calc_line_tax(_, _, _, _) return { rate_bps = 500, is_inclusive = \"false\" } end",
        rate_bps: Some(500),
        is_inclusive: None,
    },
    // 24: missing is_inclusive refuses; false is a money value, not
    // an absence, so it must never be defaulted.
    Probe::Tax {
        script: "function calc_line_tax(_, _, _, _) return { rate_bps = 500 } end",
        rate_bps: Some(500),
        is_inclusive: None,
    },
    // 25: overflow-scale rate refuses.
    Probe::Tax {
        script: "function calc_line_tax(_, _, _, _) return { rate_bps = math.maxinteger, is_inclusive = false } end",
        rate_bps: Some(9_223_372_036_854_775_807),
        is_inclusive: Some(false),
    },
    // 26: integral-float rate (Lua division) is legitimate: 1000 bps.
    Probe::Tax {
        script: "function calc_line_tax(_, _, _, _) return { rate_bps = 10000 / 10, is_inclusive = true } end",
        rate_bps: Some(1_000),
        is_inclusive: Some(true),
    },
];

/// Independent recomputation of the discount parse contract: a
/// strictly-integer percent in `0..=100` plus an absent or
/// string label of at most [`MAX_LABEL_BYTES`] bytes prices;
/// anything else refuses as `None`.
fn expected_discount(percent: Option<i128>, label: &Label) -> Option<(i64, Option<String>)> {
    let percent = percent?;
    if !(0..=100).contains(&percent) {
        return None;
    }
    let label = match label {
        Label::Absent => None,
        Label::Text(text) if text.len() <= MAX_LABEL_BYTES => Some((*text).to_string()),
        Label::RepeatedX(n) if *n <= MAX_LABEL_BYTES => Some("x".repeat(*n)),
        Label::Text(_) | Label::RepeatedX(_) | Label::Mistyped => return None,
    };
    Some((i64::try_from(percent).expect("0..=100 fits i64"), label))
}

/// Independent recomputation of the tax-override parse contract: a
/// strictly-integer rate in `0..=MAX_RATE_BPS` plus a strictly
/// boolean `is_inclusive` prices; anything else refuses as `None`.
fn expected_tax(rate_bps: Option<i128>, is_inclusive: Option<bool>) -> Option<(i64, bool)> {
    let rate_bps = rate_bps?;
    if !(0..=MAX_RATE_BPS).contains(&rate_bps) {
        return None;
    }
    Some((
        i64::try_from(rate_bps).expect("0..=1_000_000 fits i64"),
        is_inclusive?,
    ))
}

/// Run one boundary probe in a fresh VM and assert the exact result.
/// The probe hooks are benign, so load and call must both succeed;
/// any `Err` is itself a regression.
fn run_probe(probe: &Probe) {
    assert_eq!(
        i128::from(kasirmu_lua::MAX_TAX_RATE_BPS),
        MAX_RATE_BPS,
        "exported MAX_TAX_RATE_BPS drifted from the TAX-04 ceiling"
    );
    let lua = kasirmu_lua::LuaRuntime::new().expect("probe VM must initialise");
    match probe {
        Probe::Discount {
            script,
            percent,
            label,
        } => {
            lua.load_str(script)
                .unwrap_or_else(|e| panic!("probe script must load: {script}: {e}"));
            let got = lua
                .apply_discount(&[])
                .unwrap_or_else(|e| panic!("probe hook must not error: {script}: {e}"))
                .map(|d| (d.percent, d.label));
            assert_eq!(
                got,
                expected_discount(*percent, label),
                "apply_discount probe mismatch: {script}"
            );
        }
        Probe::Tax {
            script,
            rate_bps,
            is_inclusive,
        } => {
            lua.load_str(script)
                .unwrap_or_else(|e| panic!("probe script must load: {script}: {e}"));
            let got = lua
                .calc_line_tax("PROBE", 1, 100, "USD")
                .unwrap_or_else(|e| panic!("probe hook must not error: {script}: {e}"))
                .map(|t| (t.rate_bps, t.is_inclusive));
            assert_eq!(
                got,
                expected_tax(*rate_bps, *is_inclusive),
                "calc_line_tax probe mismatch: {script}"
            );
        }
    }
}

fuzz_target!(|data: &[u8]| {
    // Only fuzz valid UTF-8 strings (Lua source is text).
    if let Ok(s) = std::str::from_utf8(data) {
        // Create a fresh sandboxed Lua VM per input.
        let lua = match kasirmu_lua::LuaRuntime::new() {
            Ok(lua) => lua,
            Err(_) => return, // VM init failure is not a bug we're testing for
        };

        // Load the arbitrary string as Lua code. The sandbox must:
        // - Not panic/crash on any UTF-8 input
        // - Block dangerous globals (io, loadfile, dofile, require, etc.)
        // - Keep only the restricted os table (date/time/clock, read-only)
        // - Abort infinite loops via 100K instruction limit
        let load_result = lua.load_str(s);
        let load_failed = load_result.is_err();

        // After a FAILED load the atomic restore must leave the sandbox
        // contract exact (see the module note on shadowing). Only check
        // short inputs, matching the historical gate.
        //
        // The contract (pinned in kasirmu-lua as
        // `sandbox_contract_survives_the_fuzz_crash_input`):
        //   - os       → restricted table: date/time/clock present,
        //                execute/remove/rename/exit nil
        //   - everything else below → nil
        if load_failed && s.len() < 500 {
            let globals = lua.inner().globals();
            let os_val: mlua::Value = globals.get("os").unwrap_or(mlua::Value::Nil);
            match &os_val {
                mlua::Value::Table(t) => {
                    for safe_key in &["date", "time", "clock"] {
                        let v: mlua::Value = t.get(*safe_key).unwrap_or(mlua::Value::Nil);
                        assert!(
                            !matches!(v, mlua::Value::Nil),
                            "restricted os.{safe_key} should survive malicious input"
                        );
                    }
                    for dangerous_key in &["execute", "remove", "rename", "exit"] {
                        let v: mlua::Value = t.get(*dangerous_key).unwrap_or(mlua::Value::Nil);
                        assert!(
                            matches!(v, mlua::Value::Nil),
                            "os.{dangerous_key} should be nil after malicious input"
                        );
                    }
                }
                _ => panic!("os should be restored to the restricted table after a failed load"),
            }

            let dangerous = [
                "io",
                "loadfile",
                "dofile",
                "require",
                "package",
                "debug",
                "rawget",
                "rawset",
                "rawequal",
                "rawlen",
                "collectgarbage",
                "module",
                "load",
                "print",
                "warn",
                "coroutine",
            ];
            for name in &dangerous {
                let val: mlua::Value = match globals.get(*name) {
                    Ok(v) => v,
                    Err(_) => continue,
                };
                assert!(
                    matches!(val, mlua::Value::Nil),
                    "dangerous global '{name}' should be nil after malicious input"
                );
            }
        }

        // Pricing hooks with the current sandbox state. The result is
        // never discarded: after a failed load the restore must leave
        // no hook behind (exactly `Ok(None)` on this fresh VM); after
        // a successful load any accepted result must meet the parse
        // contract bounds exactly.
        let lines = [kasirmu_lua::CartLineData {
            sku: s.chars().take(50).collect(),
            qty: 1,
            unit_price_minor: 100,
            currency: "USD".to_string(),
        }];
        match lua.apply_discount(&lines) {
            Ok(result) => {
                if load_failed {
                    assert!(
                        result.is_none(),
                        "apply_discount hook survived a failed load: {result:?}"
                    );
                }
                if let Some(discount) = result {
                    assert!(
                        (0..=100).contains(&discount.percent),
                        "accepted discount percent out of range: {}",
                        discount.percent
                    );
                    if let Some(label) = &discount.label {
                        assert!(
                            label.len() <= MAX_LABEL_BYTES,
                            "accepted discount label over cap: {} bytes",
                            label.len()
                        );
                    }
                }
            }
            Err(e) => assert!(
                !load_failed,
                "apply_discount errored after a failed load (hook survived restore?): {e}"
            ),
        }
        match lua.calc_line_tax(&lines[0].sku, 1, 100, "USD") {
            Ok(result) => {
                if load_failed {
                    assert!(
                        result.is_none(),
                        "calc_line_tax hook survived a failed load: {result:?}"
                    );
                }
                if let Some(tax) = result {
                    assert!(
                        (0..=MAX_RATE_BPS).contains(&i128::from(tax.rate_bps)),
                        "accepted tax rate_bps out of range: {}",
                        tax.rate_bps
                    );
                }
            }
            Err(e) => assert!(
                !load_failed,
                "calc_line_tax errored after a failed load (hook survived restore?): {e}"
            ),
        }
    }

    // Non-UTF-8 bytes should be handled by `std::str::from_utf8`
    // returning Err — we simply skip them. No crash should occur.

    // One deterministic boundary probe per input, in a fresh VM, so
    // the exact refusal semantics are checked on every iteration
    // whatever the arbitrary script did. Selection by length lets
    // the committed seeds each pin their own probe (see header).
    run_probe(&PROBES[data.len() % PROBES.len()]);
});
