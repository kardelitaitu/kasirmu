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
//
// # Safety
//
// This fuzz target is `no_main` and compiled only with cargo-fuzz.
// It does not use `unsafe` directly.
//
// kasirmu-lua migrated from rlua to mlua (vendored Lua 5.4); the sandbox
// checks below use `mlua::Value` types. `LuaRuntime` is used behind a
// Mutex in production; fuzzing is single-threaded, so no concurrency
// concerns apply.

#![no_main]

use libfuzzer_sys::fuzz_target;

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

        // After a FAILED load the atomic restore must leave the sandbox
        // contract exact (see the module note on shadowing). Only check
        // short inputs, matching the historical gate.
        //
        // The contract (pinned in kasirmu-lua as
        // `sandbox_contract_survives_the_fuzz_crash_input`):
        //   - os       → restricted table: date/time/clock present,
        //                execute/remove/rename/exit nil
        //   - everything else below → nil
        if load_result.is_err() && s.len() < 500 {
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

        // Also fuzz the apply_discount hook with the current sandbox state.
        // Even if load_str failed, the VM should be in a recoverable state.
        let lines = kasirmu_lua::CartLineData {
            sku: s.chars().take(50).collect(),
            qty: 1,
            unit_price_minor: 100,
            currency: "USD".to_string(),
        };
        let _ = lua.apply_discount(&[lines]);
    }

    // Non-UTF-8 bytes should be handled by `std::str::from_utf8`
    // returning Err — we simply skip them. No crash should occur.
});
