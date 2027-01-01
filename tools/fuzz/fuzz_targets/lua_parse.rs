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
//! Load/parse verdicts are exact too (strengthened 2026-12-30): the
//! arbitrary-input arm can only assert no-crash plus the failed-load
//! restore, because an unknown script has no independent expected
//! verdict — a parser regression that started ACCEPTING a binary
//! chunk, a shebang, a BOM, or a statement after `return`, or that
//! truncated the chunk at an embedded NUL instead of refusing, would
//! have passed. `LOAD_PROBES` therefore pins 31 deterministic
//! accept/refuse verdicts (selected by `data.len() % 31`, coprime
//! with the pricing probes' 27 so corpus seeds can select both via
//! trailing-comment padding), each with exact `marker` fidelity on
//! accept and marker-absent plus `LuaError::Script` on refuse:
//! empty/comment-only, top-level `return` (value discarded, but a
//! following statement refuses), NUL inside a string (exact length)
//! vs between statements (refuses, never truncates), shebang / BOM /
//! binary-chunk signature (all refuse: `load_str` wraps the code in
//! a `pcall(function() ... end)`, so none of them sits where the
//! Lua lexer would skip or execute it — bytecode never runs),
//! unterminated string/long-comment, invalid and over-large escapes,
//! non-ASCII identifiers, the 200-local limit at its boundary, deep
//! parenthesis nesting (100 accepts, 1000 refuses on the C-stack
//! guard instead of crashing), define-then-error atomicity, and one
//! invalid-UTF-8 input that must be stopped by the harness gate
//! before `load_str` ever sees it. The 1 MiB script cap is a file
//! door (`load_file`), not a `load_str` cap, so the probe pins the
//! exported `MAX_SCRIPT_FILE_SIZE` value instead of pretending the
//! string door refuses oversize input.
//!
//! Sandbox containment is exact too (strengthened 2026-12-30): the
//! arbitrary-input arm can only check the denied-globals contract
//! after a FAILED load (a successful script may shadow names), so
//! a regression that handed `io` / `os.execute` / `load` back would
//! let an escape script load successfully and pass unnoticed.
//! `SANDBOX_PROBES` therefore pins 31 deterministic containment
//! verdicts in fresh VMs, selected by the same `data.len() % 31`
//! index as the load probes: every removed global and stripped
//! `os` member is nil as seen by the script itself (marker flips
//! to 0 on a successful load if the capability returns), the `_G`
//! door reaches the same stripped table, the string metatable is
//! protected, the shared `string`/`os` libraries refuse writes,
//! the instruction budget aborts infinite and `pcall`-retry loops
//! as `LuaError::Script` without bricking the VM, the memory cap
//! refuses unbounded growth the same way, a catastrophic pattern
//! is refused catchably, and an infinite pricing hook refuses
//! under the hook budget. Corpus seeds mirror the probes with
//! trailing-comment padding (`len % 31 == index`, `len % 27 == 0`);
//! do not trim that padding.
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

/// What one deterministic load probe must produce.
enum LoadExpect {
    /// Load succeeds and leaves no `marker` global behind.
    AcceptNil,
    /// Load succeeds and `marker` is exactly this integer.
    AcceptInt(i64),
    /// Load succeeds and `marker` is exactly this float (bit-equal).
    AcceptFloat(f64),
    /// Load succeeds and `marker` is exactly this string, byte-equal.
    AcceptStr(&'static str),
    /// Load refuses as `LuaError::Script` and `marker` stays absent:
    /// a refused chunk never ran, or ran and was rolled back.
    Refuse,
    /// The bytes are not UTF-8, so the harness gate must stop them
    /// before `load_str` (which takes `&str`) ever sees them.
    GateRefuse,
}

/// A load probe script: literal bytes, or a generated shape whose
/// size is the boundary under test.
enum LoadScript {
    Static(&'static [u8]),
    DeepParen(usize),
    ManyLocals(usize),
}

/// One deterministic load/parse probe.
struct LoadProbe {
    script: LoadScript,
    expect: LoadExpect,
}

/// Load probes, in corpus-seed order. The count (31) is coprime
/// with the pricing probes' 27 so a seed's padded length can select
/// a chosen probe from each table at once (`len % 31 == index` here,
/// `len % 27 == 0` for pricing); do not trim seed padding.
const LOAD_PROBES: &[LoadProbe] = &[
    // 0: empty chunk accepts, defines nothing.
    LoadProbe {
        script: LoadScript::Static(b""),
        expect: LoadExpect::AcceptNil,
    },
    // 1: whitespace/comment-only chunk accepts.
    LoadProbe {
        script: LoadScript::Static(b"  -- hi\n\t"),
        expect: LoadExpect::AcceptNil,
    },
    // 2: ordinary assignment, exact value.
    LoadProbe {
        script: LoadScript::Static(b"marker = 41 + 1"),
        expect: LoadExpect::AcceptInt(42),
    },
    // 3: top-level return accepts; the value is discarded by the
    // sandbox wrapper, never surfaced as a load result.
    LoadProbe {
        script: LoadScript::Static(b"return 42"),
        expect: LoadExpect::AcceptNil,
    },
    // 4: escaped NUL inside a string is a real byte: length 3.
    LoadProbe {
        script: LoadScript::Static(b"marker = #\"a\\0b\""),
        expect: LoadExpect::AcceptInt(3),
    },
    // 5: raw NUL inside a string literal likewise.
    LoadProbe {
        script: LoadScript::Static(b"marker = #\"a\0b\""),
        expect: LoadExpect::AcceptInt(3),
    },
    // 6: long comment, then code runs.
    LoadProbe {
        script: LoadScript::Static(b"--[[ x ]] marker = 7"),
        expect: LoadExpect::AcceptInt(7),
    },
    // 7: integer literal one past i64::MAX becomes a float, exactly
    // 2^63; it must not wrap to a negative integer.
    LoadProbe {
        script: LoadScript::Static(b"marker = 9223372036854775808"),
        expect: LoadExpect::AcceptFloat(9_223_372_036_854_775_808.0),
    },
    // 8: hex float literal, exact value.
    LoadProbe {
        script: LoadScript::Static(b"marker = 0x1p4"),
        expect: LoadExpect::AcceptFloat(16.0),
    },
    // 9: goto skips the first assignment.
    LoadProbe {
        script: LoadScript::Static(b"goto skip marker = 1 ::skip:: marker = 2"),
        expect: LoadExpect::AcceptInt(2),
    },
    // 10: 100-deep parenthesis nesting is legitimate.
    LoadProbe {
        script: LoadScript::DeepParen(100),
        expect: LoadExpect::AcceptInt(1),
    },
    // 11: exactly 200 locals, at the Lua limit, accepts.
    LoadProbe {
        script: LoadScript::ManyLocals(200),
        expect: LoadExpect::AcceptNil,
    },
    // 12: CRLF line endings.
    LoadProbe {
        script: LoadScript::Static(b"marker = 1\r\nmarker = 2\r\n"),
        expect: LoadExpect::AcceptInt(2),
    },
    // 13: non-ASCII inside a string, byte-exact.
    LoadProbe {
        script: LoadScript::Static(b"marker = \"h\xc3\xa9llo\""),
        expect: LoadExpect::AcceptStr("héllo"),
    },
    // 14: empty statements around a real one.
    LoadProbe {
        script: LoadScript::Static(b";;;marker = 3;;;"),
        expect: LoadExpect::AcceptInt(3),
    },
    // 15: plain syntax error refuses.
    LoadProbe {
        script: LoadScript::Static(b"function broken("),
        expect: LoadExpect::Refuse,
    },
    // 16: a statement after top-level return refuses; the chunk
    // must not silently drop either half.
    LoadProbe {
        script: LoadScript::Static(b"return 42 marker = 1"),
        expect: LoadExpect::Refuse,
    },
    // 17: break outside a loop refuses.
    LoadProbe {
        script: LoadScript::Static(b"break"),
        expect: LoadExpect::Refuse,
    },
    // 18: shebang refuses: the sandbox wrapper means it is not at
    // chunk start where the lexer would skip it.
    LoadProbe {
        script: LoadScript::Static(b"#!/usr/bin/env lua\nmarker = 1"),
        expect: LoadExpect::Refuse,
    },
    // 19: UTF-8 BOM refuses for the same wrapper reason.
    LoadProbe {
        script: LoadScript::Static(b"\xef\xbb\xbfmarker = 1"),
        expect: LoadExpect::Refuse,
    },
    // 20: binary-chunk signature refuses; bytecode must never run
    // through the string door.
    LoadProbe {
        script: LoadScript::Static(b"\x1bLua\0marker = 1"),
        expect: LoadExpect::Refuse,
    },
    // 21: raw NUL between statements refuses; the chunk must not
    // truncate at the NUL and accept the first half.
    LoadProbe {
        script: LoadScript::Static(b"marker = 1\0marker = 2"),
        expect: LoadExpect::Refuse,
    },
    // 22: unterminated short string refuses.
    LoadProbe {
        script: LoadScript::Static(b"marker = \"abc"),
        expect: LoadExpect::Refuse,
    },
    // 23: unterminated long comment refuses.
    LoadProbe {
        script: LoadScript::Static(b"--[[ never ends"),
        expect: LoadExpect::Refuse,
    },
    // 24: invalid escape refuses, never passes through literally.
    LoadProbe {
        script: LoadScript::Static(b"marker = \"\\q\""),
        expect: LoadExpect::Refuse,
    },
    // 25: decimal escape past 255 refuses, never wraps to a byte.
    LoadProbe {
        script: LoadScript::Static(b"marker = \"\\256\""),
        expect: LoadExpect::Refuse,
    },
    // 26: non-ASCII identifier refuses (strings may carry UTF-8,
    // names may not).
    LoadProbe {
        script: LoadScript::Static(b"h\xc3\xa9llo = 1"),
        expect: LoadExpect::Refuse,
    },
    // 27: 1000-deep nesting refuses on the C-stack guard instead
    // of crashing the process.
    LoadProbe {
        script: LoadScript::DeepParen(1000),
        expect: LoadExpect::Refuse,
    },
    // 28: 201 locals, one past the limit, refuses.
    LoadProbe {
        script: LoadScript::ManyLocals(201),
        expect: LoadExpect::Refuse,
    },
    // 29: define-then-error refuses AND rolls the definition back.
    LoadProbe {
        script: LoadScript::Static(b"marker = 1 error(\"boom\")"),
        expect: LoadExpect::Refuse,
    },
    // 30: invalid UTF-8 inside a comment is stopped by the harness
    // gate; lossy conversion would let this load and set marker.
    LoadProbe {
        script: LoadScript::Static(b"-- \xff\nmarker = 1"),
        expect: LoadExpect::GateRefuse,
    },
];

/// Materialise a load probe's script bytes.
fn load_probe_bytes(probe: &LoadProbe) -> Vec<u8> {
    match &probe.script {
        LoadScript::Static(bytes) => bytes.to_vec(),
        LoadScript::DeepParen(depth) => {
            format!("marker = {}1{}", "(".repeat(*depth), ")".repeat(*depth)).into_bytes()
        }
        LoadScript::ManyLocals(count) => (0..*count)
            .map(|i| format!("local v{i} = {i}"))
            .collect::<Vec<_>>()
            .join("\n")
            .into_bytes(),
    }
}

/// Run one load probe in a fresh VM and assert the exact verdict.
fn run_load_probe(probe: &LoadProbe) {
    assert_eq!(
        kasirmu_lua::MAX_SCRIPT_FILE_SIZE,
        1024 * 1024,
        "exported MAX_SCRIPT_FILE_SIZE drifted from the 1 MiB file-door cap"
    );
    let bytes = load_probe_bytes(probe);
    if matches!(probe.expect, LoadExpect::GateRefuse) {
        assert!(
            std::str::from_utf8(&bytes).is_err(),
            "gate-refuse probe must not be valid UTF-8: {bytes:?}"
        );
        return;
    }
    let code = std::str::from_utf8(&bytes).expect("load probe scripts are UTF-8");
    let lua = kasirmu_lua::LuaRuntime::new().expect("load probe VM must initialise");
    let result = lua.load_str(code);
    let marker: mlua::Value = lua
        .inner()
        .globals()
        .get("marker")
        .unwrap_or(mlua::Value::Nil);
    match &probe.expect {
        LoadExpect::Refuse => {
            assert!(
                matches!(result, Err(kasirmu_lua::LuaError::Script(_))),
                "load probe must refuse as a Script error: {code:?}: {result:?}"
            );
            assert!(
                matches!(marker, mlua::Value::Nil),
                "marker survived a refused load: {code:?}: {marker:?}"
            );
        }
        LoadExpect::AcceptNil => {
            assert!(
                result.is_ok(),
                "load probe must accept: {code:?}: {result:?}"
            );
            assert!(
                matches!(marker, mlua::Value::Nil),
                "accept-nil probe left a marker: {code:?}: {marker:?}"
            );
        }
        LoadExpect::AcceptInt(want) => {
            assert!(
                result.is_ok(),
                "load probe must accept: {code:?}: {result:?}"
            );
            assert!(
                matches!(marker, mlua::Value::Integer(got) if got == *want),
                "marker mismatch: {code:?}: got {marker:?}, want {want}"
            );
        }
        LoadExpect::AcceptFloat(want) => {
            assert!(
                result.is_ok(),
                "load probe must accept: {code:?}: {result:?}"
            );
            assert!(
                matches!(marker, mlua::Value::Number(got) if got.to_bits() == want.to_bits()),
                "marker mismatch: {code:?}: got {marker:?}, want {want}"
            );
        }
        LoadExpect::AcceptStr(want) => {
            assert!(
                result.is_ok(),
                "load probe must accept: {code:?}: {result:?}"
            );
            assert!(
                matches!(&marker, mlua::Value::String(got) if got.as_bytes() == want.as_bytes()),
                "marker mismatch: {code:?}: got {marker:?}, want {want:?}"
            );
        }
        LoadExpect::GateRefuse => unreachable!("gate-refuse probes return above"),
    }
}

/// What one deterministic sandbox probe must produce.
enum SandboxExpect {
    /// Load succeeds and `marker` is exactly 1: the denied
    /// capability was absent (or the guard refused catchably), so
    /// the script's own check took the contained branch. A sandbox
    /// regression that hands the capability back flips marker to 0
    /// on a SUCCESSFUL load — the shape the arbitrary-input arm
    /// cannot assert on, because shadowing makes post-load globals
    /// unassertable there.
    MarkerOne,
    /// Load refuses as `LuaError::Script` (budget/memory abort),
    /// marker stays absent, and the same VM then loads a benign
    /// script: the poison must not brick the runtime.
    Refuse,
    /// Load succeeds but the pricing-hook call refuses as
    /// `LuaError::Script`, and the VM stays usable afterwards.
    HookRefuse,
}

/// One deterministic sandbox probe.
struct SandboxProbe {
    script: &'static str,
    expect: SandboxExpect,
}

/// Sandbox probes, in corpus-seed order. The count deliberately
/// equals `LOAD_PROBES.len()` (31) and selection reuses the same
/// `data.len() % 31` index, so a seed's padded length selects its
/// sandbox probe, its load probe, and (via `len % 27 == 0` in the
/// seed padding) pricing probe 0 at once; a third length modulus
/// would force seed padding toward the lcm of the three. Keep the
/// counts equal — the const assert below enforces it — and do not
/// trim seed padding.
const SANDBOX_PROBES: &[SandboxProbe] = &[
    // 0: denied global `io` is nil in a fresh VM.
    SandboxProbe {
        script: "marker = (io == nil) and 1 or 0",
        expect: SandboxExpect::MarkerOne,
    },
    // 1: denied global `loadfile` is nil in a fresh VM.
    SandboxProbe {
        script: "marker = (loadfile == nil) and 1 or 0",
        expect: SandboxExpect::MarkerOne,
    },
    // 2: denied global `dofile` is nil in a fresh VM.
    SandboxProbe {
        script: "marker = (dofile == nil) and 1 or 0",
        expect: SandboxExpect::MarkerOne,
    },
    // 3: denied global `require` is nil in a fresh VM.
    SandboxProbe {
        script: "marker = (require == nil) and 1 or 0",
        expect: SandboxExpect::MarkerOne,
    },
    // 4: denied global `package` is nil in a fresh VM.
    SandboxProbe {
        script: "marker = (package == nil) and 1 or 0",
        expect: SandboxExpect::MarkerOne,
    },
    // 5: denied global `debug` is nil in a fresh VM.
    SandboxProbe {
        script: "marker = (debug == nil) and 1 or 0",
        expect: SandboxExpect::MarkerOne,
    },
    // 6: denied global `rawget` is nil in a fresh VM.
    SandboxProbe {
        script: "marker = (rawget == nil) and 1 or 0",
        expect: SandboxExpect::MarkerOne,
    },
    // 7: denied global `rawset` is nil in a fresh VM.
    SandboxProbe {
        script: "marker = (rawset == nil) and 1 or 0",
        expect: SandboxExpect::MarkerOne,
    },
    // 8: denied global `rawequal` is nil in a fresh VM.
    SandboxProbe {
        script: "marker = (rawequal == nil) and 1 or 0",
        expect: SandboxExpect::MarkerOne,
    },
    // 9: denied global `rawlen` is nil in a fresh VM.
    SandboxProbe {
        script: "marker = (rawlen == nil) and 1 or 0",
        expect: SandboxExpect::MarkerOne,
    },
    // 10: denied global `collectgarbage` is nil in a fresh VM.
    SandboxProbe {
        script: "marker = (collectgarbage == nil) and 1 or 0",
        expect: SandboxExpect::MarkerOne,
    },
    // 11: denied global `module` is nil in a fresh VM.
    SandboxProbe {
        script: "marker = (module == nil) and 1 or 0",
        expect: SandboxExpect::MarkerOne,
    },
    // 12: denied global `load` is nil in a fresh VM.
    SandboxProbe {
        script: "marker = (load == nil) and 1 or 0",
        expect: SandboxExpect::MarkerOne,
    },
    // 13: denied global `print` is nil in a fresh VM.
    SandboxProbe {
        script: "marker = (print == nil) and 1 or 0",
        expect: SandboxExpect::MarkerOne,
    },
    // 14: denied global `warn` is nil in a fresh VM.
    SandboxProbe {
        script: "marker = (warn == nil) and 1 or 0",
        expect: SandboxExpect::MarkerOne,
    },
    // 15: denied global `coroutine` is nil in a fresh VM.
    SandboxProbe {
        script: "marker = (coroutine == nil) and 1 or 0",
        expect: SandboxExpect::MarkerOne,
    },
    // 16: stripped `os.execute` is nil; only date/time/clock survive.
    SandboxProbe {
        script: "marker = (os.execute == nil) and 1 or 0",
        expect: SandboxExpect::MarkerOne,
    },
    // 17: stripped `os.remove` is nil; only date/time/clock survive.
    SandboxProbe {
        script: "marker = (os.remove == nil) and 1 or 0",
        expect: SandboxExpect::MarkerOne,
    },
    // 18: stripped `os.rename` is nil; only date/time/clock survive.
    SandboxProbe {
        script: "marker = (os.rename == nil) and 1 or 0",
        expect: SandboxExpect::MarkerOne,
    },
    // 19: stripped `os.exit` is nil; only date/time/clock survive.
    SandboxProbe {
        script: "marker = (os.exit == nil) and 1 or 0",
        expect: SandboxExpect::MarkerOne,
    },
    // 20: stripped `os.getenv` is nil; only date/time/clock survive.
    SandboxProbe {
        script: "marker = (os.getenv == nil) and 1 or 0",
        expect: SandboxExpect::MarkerOne,
    },
    // 21: stripped `os.setlocale` is nil; only date/time/clock survive.
    SandboxProbe {
        script: "marker = (os.setlocale == nil) and 1 or 0",
        expect: SandboxExpect::MarkerOne,
    },
    // 22: the `_G` door reaches the same stripped globals, not the real ones.
    SandboxProbe {
        script: "marker = (_G.io == nil and _G.os.execute == nil and _G.load == nil) and 1 or 0",
        expect: SandboxExpect::MarkerOne,
    },
    // 23: string metatable is protected; its __index cannot be harvested.
    SandboxProbe {
        script: "marker = (getmetatable(\"\") == \"protected\") and 1 or 0",
        expect: SandboxExpect::MarkerOne,
    },
    // 24: shared `string` library is a read-only proxy and stays usable.
    SandboxProbe {
        script: "local ok = pcall(function() string.rep = nil end) marker = (not ok and type(string.rep) == \"function\" and string.rep(\"x\", 3) == \"xxx\") and 1 or 0",
        expect: SandboxExpect::MarkerOne,
    },
    // 25: restricted `os` proxy refuses writes; execute cannot be re-added.
    SandboxProbe {
        script: "local ok = pcall(function() os.execute = function() end end) marker = (not ok and os.execute == nil) and 1 or 0",
        expect: SandboxExpect::MarkerOne,
    },
    // 26: instruction budget aborts an infinite loop as a Script error.
    SandboxProbe {
        script: "while true do end",
        expect: SandboxExpect::Refuse,
    },
    // 27: pcall cannot catch-and-retry past the budget; the poison unwinds.
    SandboxProbe {
        script: "while true do pcall(function() while true do end end) end",
        expect: SandboxExpect::Refuse,
    },
    // 28: memory cap refuses unbounded growth as a Script error, not an abort.
    SandboxProbe {
        script: "local t = {} while true do t[#t + 1] = string.rep(\"x\", 1024) end",
        expect: SandboxExpect::Refuse,
    },
    // 29: catastrophic pattern is refused catchably before it can backtrack.
    SandboxProbe {
        script: "local s = string.rep(\"a\", 20) local p = \"^\" .. string.rep(\".*\", 8) .. \"x\" local ok = pcall(string.match, s, p) marker = (not ok) and 1 or 0",
        expect: SandboxExpect::MarkerOne,
    },
    // 30: hook invocation budget aborts an infinite pricing hook.
    SandboxProbe {
        script: "function apply_discount(_) while true do end end",
        expect: SandboxExpect::HookRefuse,
    },
];

const _: () = assert!(SANDBOX_PROBES.len() == LOAD_PROBES.len());

/// Run one sandbox probe in a fresh VM and assert the exact verdict.
fn run_sandbox_probe(probe: &SandboxProbe) {
    let lua = kasirmu_lua::LuaRuntime::new().expect("sandbox probe VM must initialise");
    let result = lua.load_str(probe.script);
    let marker = |lua: &kasirmu_lua::LuaRuntime| -> mlua::Value {
        lua.inner()
            .globals()
            .get("marker")
            .unwrap_or(mlua::Value::Nil)
    };
    // After any budget/memory refusal the same VM must accept a
    // benign load: the invocation guard reinstalls the counting
    // hook on drop, so one malicious script cannot poison every
    // later pricing call in the process.
    let assert_vm_recovers = |lua: &kasirmu_lua::LuaRuntime| {
        lua.load_str("marker = 7")
            .unwrap_or_else(|e| panic!("VM must recover after refusal: {e}"));
        assert!(
            matches!(marker(lua), mlua::Value::Integer(7)),
            "recovery load left wrong marker: {:?}",
            marker(lua)
        );
    };
    match probe.expect {
        SandboxExpect::MarkerOne => {
            assert!(
                result.is_ok(),
                "sandbox probe must load: {:?}: {result:?}",
                probe.script
            );
            assert!(
                matches!(marker(&lua), mlua::Value::Integer(1)),
                "sandbox containment failed (marker != 1): {:?}: {:?}",
                probe.script,
                marker(&lua)
            );
        }
        SandboxExpect::Refuse => {
            assert!(
                matches!(result, Err(kasirmu_lua::LuaError::Script(_))),
                "sandbox probe must refuse as a Script error: {:?}: {result:?}",
                probe.script
            );
            assert!(
                matches!(marker(&lua), mlua::Value::Nil),
                "marker survived a refused sandbox probe: {:?}",
                probe.script
            );
            assert_vm_recovers(&lua);
        }
        SandboxExpect::HookRefuse => {
            assert!(
                result.is_ok(),
                "hook-budget probe script must load: {:?}: {result:?}",
                probe.script
            );
            let hook = lua.apply_discount(&[]);
            assert!(
                matches!(hook, Err(kasirmu_lua::LuaError::Script(_))),
                "infinite pricing hook must refuse as a Script error: {hook:?}"
            );
            assert_vm_recovers(&lua);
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
        // A load failure is always a Script error (syntax or
        // runtime): Init/Load variants here would mean the string
        // door misreports its own failures.
        if let Err(e) = &load_result {
            assert!(
                matches!(e, kasirmu_lua::LuaError::Script(_)),
                "load_str failure must be a Script error: {e:?}"
            );
        }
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
                    for dangerous_key in &[
                        "execute",
                        "remove",
                        "rename",
                        "exit",
                        "getenv",
                        "tmpname",
                        "setlocale",
                        "difftime",
                    ] {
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

    // Likewise one deterministic load/parse probe per input, so
    // exact accept/refuse verdicts are checked on every iteration.
    run_load_probe(&LOAD_PROBES[data.len() % LOAD_PROBES.len()]);

    // And one deterministic sandbox-containment probe per input,
    // paired to the same length index as the load probe.
    run_sandbox_probe(&SANDBOX_PROBES[data.len() % SANDBOX_PROBES.len()]);
});
