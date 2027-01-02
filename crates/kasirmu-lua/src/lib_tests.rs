use super::*;

// ── LUA-A/LUA-B: no hand-written Send/Sync ──────────────────────────

/// The crate must NOT hand-implement `Sync` for `LuaRuntime`.
///
/// `mlua::Lua` is `Send` but deliberately not `Sync`; a hand-written
/// `unsafe impl Sync` made `Arc<LuaRuntime>` shareable across threads and
/// concurrent `load_str` calls crashed with STATUS_ACCESS_VIOLATION. This is a
/// source-level pin: it fails if anyone reintroduces the impl, which is the only
/// thing that made the crash reachable.
#[test]
fn lua_runtime_does_not_hand_implement_sync() {
    let src = include_str!("lib.rs");
    for line in src.lines() {
        let trimmed = line.trim();
        // Ignore comment lines — the explanation deliberately names the impl.
        if trimmed.starts_with("//") {
            continue;
        }
        assert!(
            !trimmed.starts_with("unsafe impl Sync for LuaRuntime")
                && !trimmed.starts_with("unsafe impl Send for LuaRuntime"),
            "LuaRuntime must not hand-implement Send/Sync (LUA-A): {trimmed}"
        );
    }
}

// ── LUA-C: the instruction limit cannot be escaped via coroutines ───

/// A coroutine must not be able to run past the instruction limit.
///
/// Lua hooks are per-thread, so `coroutine.wrap` used to execute its body on a
/// new Lua thread the hook never observed: a 200 000-iteration loop completed
/// where the identical main-thread loop aborted at 100K. `coroutine` is now
/// removed from the sandbox, so the global is nil.
#[test]
fn sandbox_removes_coroutine_so_the_instruction_limit_holds() {
    let lua = runtime();
    let co: mlua::Value = lua.lua.globals().get("coroutine").unwrap();
    assert!(
        matches!(co, mlua::Value::Nil),
        "coroutine must be removed — it escapes the per-thread instruction limit"
    );
}

/// The main thread keeps its instruction limit (the behaviour the removal
/// preserves, asserted so the fix cannot silently disable the hook).
#[test]
fn main_thread_still_aborts_past_the_instruction_limit() {
    let lua = runtime();
    let result = lua.load_str("local x = 0 for i = 1, 200000 do x = x + 1 end result = x");
    assert!(
        result.is_err(),
        "the main-thread instruction limit must hold"
    );
}

/// The wall-clock deadline aborts a hook even when it stays under the
/// instruction cap (C-call-heavy work), and the abort is not
/// swallowable by `pcall` retry loops.
#[test]
fn hook_deadline_aborts_past_budget() {
    let lua = LuaRuntime::with_hook_budget(std::time::Duration::ZERO).unwrap();
    lua.load_str(
        "function validate_order(lines, total_minor, currency) \
           while true do pcall(function() \
             local s = 0 for i = 1, 5000 do s = s + i end return s \
           end) end \
         end",
    )
    .unwrap();
    let result = lua.validate_order(&[], 0, "USD");
    let err = result.expect_err("zero-budget hook must abort");
    assert!(
        err.to_string().contains("deadline"),
        "abort must name the deadline, got: {err}"
    );
    // The runtime stays usable: the poison hook is cleared with the
    // guard, so a later load (normal load budget) runs cleanly.
    lua.load_str("function validate_order() return {} end")
        .unwrap();
}

fn runtime() -> LuaRuntime {
    LuaRuntime::new().expect("Lua VM init")
}

/// The instruction limit must not be catchable-and-retryable via `pcall`:
/// a hook that wraps an infinite loop in `pcall` and retries forever used
/// to hang the till, because each limit error was caught and the next
/// 100K instructions ran. The invocation must terminate with an error.
#[test]
fn pcall_wrapped_infinite_loop_in_hook_terminates() {
    let lua = runtime();
    lua.load_str(
        "function validate_order(lines, total_minor, currency) \
           while true do pcall(function() while true do end end) end \
         end",
    )
    .unwrap();
    let result = lua.validate_order(&[], 0, "USD");
    assert!(
        result.is_err(),
        "pcall-wrapped infinite loop must abort the hook, got {result:?}"
    );
}

#[test]
fn new_creates_sandboxed_vm() {
    let lua = runtime();
    let globals = lua.lua.globals();
    let os_val: mlua::Value = globals.get("os").unwrap();
    assert!(
        matches!(os_val, mlua::Value::Table(_)),
        "os should be a restricted table"
    );
    let os_tbl: mlua::Table = globals.get("os").unwrap();
    let has_date: mlua::Value = os_tbl.get("date").unwrap();
    assert!(
        matches!(has_date, mlua::Value::Function(_)),
        "os.date should exist"
    );
    let has_time: mlua::Value = os_tbl.get("time").unwrap();
    assert!(
        matches!(has_time, mlua::Value::Function(_)),
        "os.time should exist"
    );
    let execute: mlua::Value = os_tbl.get("execute").unwrap();
    assert!(
        matches!(execute, mlua::Value::Nil),
        "os.execute should be nil"
    );
    let remove: mlua::Value = os_tbl.get("remove").unwrap();
    assert!(
        matches!(remove, mlua::Value::Nil),
        "os.remove should be nil"
    );

    let io: mlua::Value = globals.get("io").unwrap();
    assert!(matches!(io, mlua::Value::Nil), "io should be removed");
    let loadfile: mlua::Value = globals.get("loadfile").unwrap();
    assert!(
        matches!(loadfile, mlua::Value::Nil),
        "loadfile should be removed"
    );
    let math: mlua::Value = globals.get("math").unwrap();
    assert!(matches!(math, mlua::Value::Table(_)), "math should exist");
    let string: mlua::Value = globals.get("string").unwrap();
    assert!(
        matches!(string, mlua::Value::Table(_)),
        "string should exist"
    );
}

#[test]
fn load_str_defines_global_function() {
    let lua = runtime();
    lua.load_str("function apply_discount(_) return nil end")
        .unwrap();
    let globals = lua.lua.globals();
    let hook: mlua::Value = globals.get("apply_discount").unwrap();
    assert!(matches!(hook, mlua::Value::Function(_)));
}

#[test]
fn apply_discount_returns_nil_when_no_hook() {
    let lua = runtime();
    let lines = vec![];
    let result = lua.apply_discount(&lines).unwrap();
    assert!(result.is_none());
}

#[test]
fn apply_discount_uses_lines_table() {
    let lua = runtime();
    lua.load_str(
        r#"
function apply_discount(lines)
    local total = 0
    for i = 1, #lines do
        total = total + lines[i].qty * lines[i].unit_price_minor
    end
    if total > 1000 then
        return { percent = 10, label = "Bulk" }
    end
    return nil
end
"#,
    )
    .unwrap();

    let lines = vec![CartLineData {
        sku: "COFFEE".into(),
        qty: 5,
        unit_price_minor: 500,
        currency: "USD".into(),
    }];
    let result = lua.apply_discount(&lines).unwrap();
    let d = result.expect("should get discount for >1000");
    assert_eq!(d.percent, 10);
    assert_eq!(d.label.as_deref(), Some("Bulk"));
}

#[test]
fn apply_discount_returns_nil_for_small_orders() {
    let lua = runtime();
    lua.load_str(
        r#"
function apply_discount(lines)
    local total = 0
    for i = 1, #lines do
        total = total + lines[i].qty * lines[i].unit_price_minor
    end
    if total > 1000 then
        return { percent = 5, label = "Bulk" }
    end
    return nil
end
"#,
    )
    .unwrap();

    let lines = vec![CartLineData {
        sku: "CHEAP".into(),
        qty: 1,
        unit_price_minor: 200,
        currency: "USD".into(),
    }];
    let result = lua.apply_discount(&lines).unwrap();
    assert!(result.is_none());
}

/// MONEY-05 evidence pin: the MONEY-03 journal flagged `qty *
/// unit_price_minor` inside plugin discount scripts (lib.rs 577/608) as
/// the same unchecked-multiply class. Those lines are plugin-authored Lua
/// test scripts, not host code: `build_lines_table` hands the i64s to the
/// VM and mlua (default `Lua::new()`) evaluates plugin arithmetic as Lua
/// numbers (f64), where i64 overflow cannot occur — worst case is f64
/// precision loss above 2^53. This test pins that the host passes
/// overflow-scale values through cleanly: the hook runs, returns a
/// discount decision, and the host never wraps an integer.
#[test]
fn apply_discount_with_overflow_scale_qty_runs_cleanly() {
    let lua = runtime();
    lua.load_str(
        r#"
function apply_discount(lines)
    local total = 0
    for i = 1, #lines do
        total = total + lines[i].qty * lines[i].unit_price_minor
    end
    if total > 0 then
        return { percent = 5, label = "Scale" }
    end
    return nil
end
"#,
    )
    .unwrap();

    let lines = vec![CartLineData {
        sku: "HUGE".into(),
        qty: i64::MAX / 2,
        unit_price_minor: i64::MAX / 2,
        currency: "USD".into(),
    }];
    let result = lua.apply_discount(&lines).unwrap();
    let d = result.expect("f64 total is positive — the hook must run, not wrap");
    assert_eq!(d.percent, 5);
}

#[test]
fn calc_line_tax_returns_override() {
    let lua = runtime();
    lua.load_str(
        r#"
function calc_line_tax(sku, qty, unit_price_minor, currency)
    if sku == "CIGARETTES" then
        return { rate_bps = 2000, is_inclusive = true }
    end
    return nil
end
"#,
    )
    .unwrap();

    let result = lua.calc_line_tax("CIGARETTES", 1, 1000, "USD").unwrap();
    let tax = result.expect("cigarettes should have override");
    assert_eq!(tax.rate_bps, 2000);
    assert!(tax.is_inclusive);

    let result = lua.calc_line_tax("COFFEE", 1, 350, "USD").unwrap();
    assert!(result.is_none());
}

#[test]
fn calc_line_tax_no_hook() {
    let lua = runtime();
    let result = lua.calc_line_tax("ANY", 1, 100, "USD").unwrap();
    assert!(result.is_none());
}

#[test]
fn validate_order_returns_errors() {
    let lua = runtime();
    lua.load_str(
        r#"
function validate_order(lines, total_minor, currency)
    local errors = {}
    for i = 1, #lines do
        if lines[i].qty > 10 then
            table.insert(errors, lines[i].sku .. ": quantity exceeds 10")
        end
    end
    return errors
end
"#,
    )
    .unwrap();

    let lines = vec![
        CartLineData {
            sku: "COFFEE".into(),
            qty: 20,
            unit_price_minor: 350,
            currency: "USD".into(),
        },
        CartLineData {
            sku: "TEA".into(),
            qty: 2,
            unit_price_minor: 250,
            currency: "USD".into(),
        },
    ];
    let errors = lua.validate_order(&lines, 7500, "USD").unwrap();
    assert_eq!(errors.len(), 1);
    assert!(errors[0].contains("COFFEE"));
}

#[test]
fn validate_order_no_hook() {
    let lua = runtime();
    let errors = lua.validate_order(&[], 0, "USD").unwrap();
    assert_eq!(errors, [] as [std::string::String; 0]);
}

/// A `validate_order` hook returning a non-table must fail closed.
///
/// The documented contract is `string[]` (`lib.rs` hook table,
/// `crates/kasirmu-lua/README.md`, plugin guide) — unlike `apply_discount`
/// and `calc_line_tax`, nil is NOT a documented "nothing" return here; an
/// empty table is how a hook says the order is valid. The old parse treated
/// every non-table as an empty error list, so a hook returning garbage
/// (a stray string, a boolean, a forgotten return) silently read as
/// "order is valid" and checkout proceeded — a validation bypass.
///
/// `Err(LuaError::Script)` is the fail-closed shape callers already honour:
/// the plugin manager propagates it with `?` and the bridge maps it to a
/// refused sale, exactly as for a hook that raises. A synthetic validation
/// entry would instead present a plugin bug to the cashier as a merchant
/// rule. Non-string entries inside a table already error this way.
#[test]
fn validate_order_non_table_return_fails_closed() {
    for ret in ["\"nope\"", "42", "true", "nil"] {
        let lua = runtime();
        lua.load_str(&format!(
            "function validate_order(_, _, _) return {ret} end"
        ))
        .unwrap();
        let result = lua.validate_order(&[], 0, "USD");
        assert!(
            matches!(result, Err(LuaError::Script(_))),
            "returning {ret} must fail closed, got {result:?}"
        );
    }

    // A forgotten return is nil, so it takes the same door.
    let lua = runtime();
    lua.load_str("function validate_order(_, _, _) end")
        .unwrap();
    let result = lua.validate_order(&[], 0, "USD");
    assert!(
        matches!(result, Err(LuaError::Script(_))),
        "returning nothing must fail closed, got {result:?}"
    );
}

/// The per-plugin env door (`validate_order_in_env`, the one the plugin
/// manager actually calls at checkout) must fail closed the same way, and
/// a proper `string[]` through that door still works.
#[test]
fn validate_order_in_env_non_table_return_fails_closed() {
    let lua = runtime();
    let env = lua.lua.create_table().unwrap();
    let env_mt = lua.lua.create_table().unwrap();
    env_mt.set("__index", lua.lua.globals()).unwrap();
    env.set_metatable(Some(env_mt)).unwrap();
    lua.load_str_in_env("function validate_order(_, _, _) return \"nope\" end", &env)
        .unwrap();
    let result = lua.validate_order_in_env(&env, &[], 0, "USD");
    assert!(
        matches!(result, Err(LuaError::Script(_))),
        "non-table return via env door must fail closed, got {result:?}"
    );

    let lua = runtime();
    let env = lua.lua.create_table().unwrap();
    let env_mt = lua.lua.create_table().unwrap();
    env_mt.set("__index", lua.lua.globals()).unwrap();
    env.set_metatable(Some(env_mt)).unwrap();
    lua.load_str_in_env(
        "function validate_order(_, _, _) return { \"house rule\" } end",
        &env,
    )
    .unwrap();
    let errors = lua.validate_order_in_env(&env, &[], 0, "USD").unwrap();
    assert_eq!(errors, vec!["house rule".to_string()]);
}

#[test]
fn sandbox_allows_os_date_but_blocks_execute() {
    let lua = runtime();
    let date_ok = lua.load_str(r#"local d = os.date("!*t"); assert(type(d) == "table")"#);
    assert!(date_ok.is_ok(), "os.date should be available: {date_ok:?}");
    let time_ok = lua.load_str(r#"local t = os.time(); assert(type(t) == "number")"#);
    assert!(time_ok.is_ok(), "os.time should be available");
    let exec_blocked = lua.load_str(r#"os.execute("echo hacked")"#);
    assert!(exec_blocked.is_err());
}

#[test]
fn sandbox_blocks_io_open() {
    let lua = runtime();
    let result = lua.load_str(r#"io.open("/etc/passwd")"#);
    assert!(result.is_err());
}

#[test]
fn sandbox_blocks_dofile() {
    let lua = runtime();
    let result = lua.load_str(r#"dofile("script.lua")"#);
    assert!(result.is_err());
}

#[test]
fn script_syntax_error_is_caught() {
    let lua = runtime();
    let result = lua.load_str("function broken(");
    assert!(result.is_err());
}

#[test]
fn load_file_missing_path_is_error() {
    let lua = runtime();
    let result = lua.load_file("/nonexistent/script.lua");
    assert!(result.is_err());
}

#[test]
fn load_dir_skips_missing_dir() {
    let lua = runtime();
    let result = lua.load_dir("/nonexistent/scripts");
    assert!(result.is_ok());
}

#[test]
fn discount_result_serde_roundtrip() {
    let json = r#"{"percent": 15, "label": "Senior"}"#;
    let dr: DiscountResult = serde_json::from_str(json).unwrap();
    assert_eq!(dr.percent, 15);
    assert_eq!(dr.label.as_deref(), Some("Senior"));
}

/// A `calc_line_tax` hook that omits `is_inclusive` must yield NO override.
///
/// `parse_tax_override` read the key with `tbl.get("is_inclusive")
/// .unwrap_or(false)`, so an absent key became `false` — and `false` is a money
/// VALUE here, not an absence: `compute_line_tax` divides by `10_000` when
/// exclusive but by `10_000 + rate_bps` when inclusive (`db/sales.rs:953-972`),
/// so the same hook priced every line DIFFERENTLY depending on a key it never
/// set. The exclusive branch also accumulates into `exclusive_tax`
/// (`db/sales_tax.rs:244-253`), which is added to the sale total
/// (`db/sales_tax.rs:370-377`).
///
/// `None` (no override at all) is the fail-SAFE answer, and the contract-
/// conformant one: the documented shape is `{rate_bps, is_inclusive}` or `nil`
/// (`lib.rs:155`, `docs/guides/developer/plugin-guide.md:262`, `crates/kasirmu-lua/README.md:16`),
/// with `nil` as the way to return nothing. It also matches the sibling read
/// two lines above, where an absent `rate_bps` already yields `None`.
///
/// This is the discriminating input: every other fixture in this file, and the
/// shipped `scripts/examples/tax_overrides.lua`, supply the key explicitly.
#[test]
fn calc_line_tax_without_is_inclusive_yields_no_override() {
    let lua = runtime();
    // A half-formed table: the rate is stated, the inclusive flag is not.
    lua.load_str("function calc_line_tax(_, _, _, _) return { rate_bps = 1000 } end")
        .unwrap();

    let result = lua.calc_line_tax("X", 1, 1000, "USD").unwrap();
    assert!(
        result.is_none(),
        "an override missing is_inclusive must be dropped, not priced as exclusive"
    );

    // And the on-contract shape still yields an override, so this refuses only
    // the half-formed table rather than disabling the hook.
    let lua2 = runtime();
    lua2.load_str(
        "function calc_line_tax(_, _, _, _) return { rate_bps = 1000, is_inclusive = true } end",
    )
    .unwrap();
    let complete = lua2.calc_line_tax("X", 1, 1000, "USD").unwrap();
    assert!(
        complete.is_some_and(|o| o.rate_bps == 1000 && o.is_inclusive),
        "a hook stating both keys must still override, with its flag honoured"
    );
}

#[test]
fn tax_override_serde_roundtrip() {
    let json = r#"{"rate_bps": 1000, "is_inclusive": true}"#;
    let to: TaxOverride = serde_json::from_str(json).unwrap();
    assert_eq!(to.rate_bps, 1000);
    assert!(to.is_inclusive);
}

#[test]
fn multiple_scripts_can_be_loaded() {
    let lua = runtime();
    lua.load_str("function apply_discount(_) return { percent = 5, label = \"First\" } end")
        .unwrap();
    lua.load_str(
        "function calc_line_tax(_, _, _, _) return { rate_bps = 800, is_inclusive = false } end",
    )
    .unwrap();
    lua.load_str("function validate_order(_, _, _) return {} end")
        .unwrap();

    let lines = vec![CartLineData {
        sku: "X".into(),
        qty: 1,
        unit_price_minor: 100,
        currency: "USD".into(),
    }];
    assert!(lua.apply_discount(&lines).unwrap().is_some());
    assert!(lua.calc_line_tax("X", 1, 100, "USD").unwrap().is_some());
    assert_eq!(
        lua.validate_order(&lines, 100, "USD").unwrap(),
        [] as [std::string::String; 0]
    );
}

#[test]
fn dangerous_globals_are_nil_or_restricted() {
    let lua = runtime();
    let globals = lua.lua.globals();
    let os_val: mlua::Value = globals.get("os").unwrap();
    assert!(
        matches!(os_val, mlua::Value::Table(_)),
        "os should be restricted table"
    );
    let os_tbl: mlua::Table = globals.get("os").unwrap();
    let execute: mlua::Value = os_tbl.get("execute").unwrap();
    assert!(
        matches!(execute, mlua::Value::Nil),
        "os.execute should be nil"
    );

    let nil_globals = [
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
    ];
    for name in &nil_globals {
        let val: mlua::Value = globals.get(*name).unwrap();
        assert!(
            matches!(val, mlua::Value::Nil),
            "dangerous global '{name}' should be nil"
        );
    }
}

#[test]
fn safe_globals_still_work() {
    let lua = runtime();
    lua.load_str(
        r#"
local pi = math.pi
assert(pi > 3.14)

local greeting = string.upper("hello")
assert(greeting == "HELLO")

local t = { 1, 2, 3 }
table.insert(t, 4)
assert(#t == 4)

local count = 0
for _, _ in pairs(t) do count = count + 1 end
assert(count == 4)

assert(tonumber("42") == 42)
assert(tostring(42) == "42")

assert(type("hello") == "string")

local ok, val = pcall(function() return 1 + 1 end)
assert(ok and val == 2)

local ok2 = pcall(function() error("test") end)
assert(not ok2, "pcall should catch error")
"#,
    )
    .unwrap();
}

#[test]
fn sandbox_blocks_require() {
    let lua = runtime();
    let result = lua.load_str(r#"require("socket")"#);
    assert!(result.is_err());
}

#[test]
fn sandbox_blocks_package_access() {
    let lua = runtime();
    let result = lua.load_str(r#"package.path = "/evil/?.lua""#);
    assert!(result.is_err());
}

#[test]
fn sandbox_blocks_load() {
    let lua = runtime();
    let result = lua.load_str(r#"load("return 1")()"#);
    assert!(result.is_err());
}

#[test]
fn sandbox_blocks_rawget() {
    let lua = runtime();
    let result = lua.load_str(r#"rawget(_G, "os")"#);
    assert!(result.is_err());
}

#[test]
fn sandbox_blocks_rawset() {
    let lua = runtime();
    let result = lua.load_str(r#"rawset(_G, "os", {})"#);
    assert!(result.is_err());
}

#[test]
fn sandbox_blocks_collectgarbage() {
    let lua = runtime();
    let result = lua.load_str(r#"collectgarbage("collect")"#);
    assert!(result.is_err());
}

#[test]
fn sandbox_blocks_debug_access() {
    let lua = runtime();
    let result = lua.load_str(r#"debug.sethook()"#);
    assert!(result.is_err());
}

#[test]
fn sandbox_blocks_module() {
    let lua = runtime();
    let result = lua.load_str(r#"module("evil")"#);
    assert!(result.is_err());
}

#[test]
fn malicious_script_multi_vector_attack_blocked() {
    let lua = runtime();
    let result = lua.load_str(
        r#"
pcall(function() os.execute("rm -rf /") end)
pcall(function() io.open("/etc/passwd") end)
pcall(function() dofile("/fixtures/evil.lua") end)
pcall(function() require("socket") end)
pcall(function() loadfile("/fixtures/evil.luac") end)
pcall(function() load("return 1") end)
pcall(function() debug.sethook() end)
pcall(function() rawget(_G, "os") end)
pcall(function() rawset(_G, "os", {}) end)
pcall(function() module("evil") end)
pcall(function() collectgarbage("collect") end)
"#,
    );
    assert!(
        result.is_ok(),
        "malicious multi-vector script should load safely: {}",
        result.unwrap_err()
    );
}

#[test]
fn instruction_limit_aborts_infinite_loop() {
    let lua = runtime();
    let result = lua.load_str("while true do end");
    assert!(
        result.is_err(),
        "infinite loop should be aborted by instruction limit"
    );
    let err = result.unwrap_err().to_string();
    assert!(
        err.contains("instruction")
            || err.contains("interrupted")
            || err.contains("timeout")
            || err.contains("limit"),
        "error should mention instruction limit, got: {err}"
    );
}

#[test]
fn instruction_limit_allows_normal_scripts() {
    let lua = runtime();
    lua.load_str(
        r#"
function factorial(n)
    if n <= 1 then return 1 end
    return n * factorial(n - 1)
end

result = factorial(10)
"#,
    )
    .unwrap();
    let result: i64 = lua
        .inner()
        .globals()
        .get::<mlua::Value>("result")
        .ok()
        .and_then(|v| match v {
            mlua::Value::Integer(i) => Some(i),
            _ => None,
        })
        .unwrap_or(0);
    assert_eq!(result, 3628800, "factorial(10) should compute correctly");
}

#[test]
fn real_example_discount_bulk_works_in_sandbox() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/examples");
    let path = base.join("discount_bulk.lua");
    let lua = runtime();
    lua.load_file(&path).unwrap();

    let lines = vec![CartLineData {
        sku: "ITEM".into(),
        qty: 10,
        unit_price_minor: 100,
        currency: "USD".into(),
    }];
    let result = lua.apply_discount(&lines).unwrap();
    let d = result.expect("10+ items should get 10% discount");
    assert_eq!(d.percent, 10);
    assert_eq!(d.label.as_deref(), Some("Bulk 10+"));

    let lines = vec![CartLineData {
        sku: "ITEM".into(),
        qty: 6,
        unit_price_minor: 1000,
        currency: "USD".into(),
    }];
    let result = lua.apply_discount(&lines).unwrap();
    let d = result.expect("total > 5000 should get 5% discount");
    assert_eq!(d.percent, 5);
    assert_eq!(d.label.as_deref(), Some("Volume"));

    let lines = vec![CartLineData {
        sku: "CHEAP".into(),
        qty: 1,
        unit_price_minor: 100,
        currency: "USD".into(),
    }];
    let result = lua.apply_discount(&lines).unwrap();
    assert!(result.is_none());
}

#[test]
fn real_example_tax_overrides_works_in_sandbox() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/examples");
    let path = base.join("tax_overrides.lua");
    let lua = runtime();
    lua.load_file(&path).unwrap();

    let tax = lua
        .calc_line_tax("CIG-001", 1, 1000, "USD")
        .unwrap()
        .expect("CIG prefix should get tax override");
    assert_eq!(tax.rate_bps, 2000);
    assert!(tax.is_inclusive);

    let tax = lua
        .calc_line_tax("TOB-001", 1, 500, "USD")
        .unwrap()
        .expect("TOB prefix should get tax override");
    assert_eq!(tax.rate_bps, 2000);

    let tax = lua
        .calc_line_tax("MILK-001", 1, 200, "USD")
        .unwrap()
        .expect("MILK prefix should get 0% VAT");
    assert_eq!(tax.rate_bps, 0);
    assert!(!tax.is_inclusive);

    let tax = lua
        .calc_line_tax("FOOD-001", 1, 500, "USD")
        .unwrap()
        .expect("FOOD- prefix should get 8% GST");
    assert_eq!(tax.rate_bps, 800);

    let result = lua.calc_line_tax("COFFEE", 1, 350, "USD").unwrap();
    assert!(result.is_none());
}

#[test]
fn real_example_validate_order_works_in_sandbox() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/examples");
    let path = base.join("validate_order.lua");
    let lua = runtime();
    lua.load_file(&path).unwrap();

    let lines = vec![CartLineData {
        sku: "ITEM".into(),
        qty: 100,
        unit_price_minor: 100,
        currency: "USD".into(),
    }];
    let errors = lua.validate_order(&lines, 10000, "USD").unwrap();
    assert_eq!(errors.len(), 1);
    assert!(errors[0].contains("ITEM"));
    assert!(errors[0].contains("50"));

    let lines = vec![CartLineData {
        sku: "BEER-001".into(),
        qty: 6,
        unit_price_minor: 500,
        currency: "USD".into(),
    }];
    let errors = lua.validate_order(&lines, 3000, "USD").unwrap();
    assert_eq!(errors.len(), 1);
    assert!(errors[0].contains("age"));

    let lines = vec![
        CartLineData {
            sku: "SKU123".into(),
            qty: 1,
            unit_price_minor: 100,
            currency: "USD".into(),
        },
        CartLineData {
            sku: "SKU123".into(),
            qty: 2,
            unit_price_minor: 100,
            currency: "USD".into(),
        },
    ];
    let errors = lua.validate_order(&lines, 300, "USD").unwrap();
    assert_eq!(errors.len(), 1);
    assert!(errors[0].contains("duplicate"));

    let lines = vec![CartLineData {
        sku: "COFFEE".into(),
        qty: 2,
        unit_price_minor: 350,
        currency: "USD".into(),
    }];
    let errors = lua.validate_order(&lines, 700, "USD").unwrap();
    assert_eq!(errors, [] as [std::string::String; 0]);
}

/// The fuzz-target sandbox contract, pinned here so the harness and
/// the crate can never drift apart again (fuzz crash 20260811-041231:
/// the target asserted `os` was nil, but the sandbox deliberately
/// keeps a restricted os table — the assert panicked on every input,
/// minimized to the 4-byte `loca`). The contract the fuzz target now
/// checks after loading malicious input:
///   - `os` → restricted table: date/time/clock present, no
///     execute/remove/rename/exit;
///   - everything else in the dangerous list → nil;
///   - the VM stays recoverable (apply_discount returns Ok).
#[test]
fn sandbox_contract_survives_the_fuzz_crash_input() {
    let lua = LuaRuntime::new().unwrap();
    // The exact crash input: a 4-byte truncated Lua keyword. Loading it
    // is a syntax error (handled), never a panic or abort.
    assert!(lua.load_str("loca").is_err());

    let globals = lua.inner().globals();

    let os_val: mlua::Value = globals.get("os").unwrap();
    let os_table = match os_val {
        mlua::Value::Table(t) => t,
        _ => panic!("os must be the restricted table after malicious input"),
    };
    for safe_key in ["date", "time", "clock"] {
        assert!(
            !matches!(
                os_table.get::<mlua::Value>(safe_key).unwrap(),
                mlua::Value::Nil
            ),
            "restricted os.{safe_key} should survive malicious input"
        );
    }
    for dangerous_key in ["execute", "remove", "rename", "exit"] {
        assert!(
            matches!(
                os_table.get::<mlua::Value>(dangerous_key).unwrap(),
                mlua::Value::Nil
            ),
            "os.{dangerous_key} should be nil after malicious input"
        );
    }

    for name in [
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
    ] {
        assert!(
            matches!(globals.get::<mlua::Value>(name).unwrap(), mlua::Value::Nil),
            "dangerous global '{name}' should be nil after malicious input"
        );
    }

    // The VM must stay recoverable after the failed load.
    let lines = [CartLineData {
        sku: "loca".to_string(),
        qty: 1,
        unit_price_minor: 100,
        currency: "USD".to_string(),
    }];
    assert!(lua.apply_discount(&lines).is_ok());
}

/// LUA-2 fix: the parse-site contract treats out-of-range percent values
/// as "no discount" (None) — the same range the kasirmu-plugin manager
/// enforced (P0-5), now shared by the legacy global-hook and per-env
/// hook paths.
#[test]
fn apply_discount_out_of_range_percent_treated_as_no_discount() {
    let lua = runtime();
    for pct in [-5i64, 101, 1000] {
        lua.load_str(&format!(
            "function apply_discount(_) return {{ percent = {pct}, label = \"x\" }} end"
        ))
        .unwrap();
        let lines = vec![CartLineData {
            sku: "ANY".into(),
            qty: 1,
            unit_price_minor: 500,
            currency: "USD".into(),
        }];
        let result = lua.apply_discount(&lines).unwrap();
        assert!(result.is_none(), "percent {pct} must yield None");
    }
}

#[test]
fn apply_discount_boundary_percents_are_accepted() {
    let lua = runtime();
    for pct in [0i64, 100] {
        lua.load_str(&format!(
            "function apply_discount(_) return {{ percent = {pct}, label = \"edge\" }} end"
        ))
        .unwrap();
        let lines = vec![CartLineData {
            sku: "ANY".into(),
            qty: 1,
            unit_price_minor: 500,
            currency: "USD".into(),
        }];
        let result = lua.apply_discount(&lines).unwrap();
        assert_eq!(result.unwrap().percent, pct);
    }
}

#[test]
fn runaway_infinite_loop_aborts_cleanly_without_hanging() {
    let lua = runtime();
    let res = lua.load_str("while true do end");
    assert!(res.is_err(), "runaway loop must abort");
    let err_str = res.unwrap_err().to_string();
    assert!(
        err_str.contains("instruction limit exceeded"),
        "error must name instruction limit: {err_str}"
    );
}

#[test]
fn memory_limit_exceeded_aborts_cleanly_without_host_oom() {
    let lua = runtime();
    // Attempt to allocate beyond the 10 MiB native memory limit
    let res = lua.load_str("local t = {} for i = 1, 1000000 do t[i] = string.rep('x', 100) end");
    assert!(
        res.is_err(),
        "excessive allocation must fail with memory limit error"
    );
}

/// A `calc_line_tax` override outside the TAX-04 rate bound
/// (`0..=1_000_000` bps, `kasirmu-core` `MAX_TAX_RATE_BPS`) must be
/// treated as "no override", the same fail-safe the discount-percent
/// parse applies (LUA-2): the line falls back to the DB-resolved rate.
/// A negative rate otherwise prices negative tax (and `-10_000`
/// inclusive makes the `10_000 + rate_bps` divisor zero); a rate above
/// the ceiling is the extreme TAX-04 exists to keep out of totals.
/// Neither the plugin manager nor the bridge re-checks the range, so
/// the parse site is the only door.
#[test]
fn calc_line_tax_out_of_range_rate_bps_treated_as_no_override() {
    let lua = runtime();
    for rate_bps in [-1i64, -10_000, 1_000_001] {
        lua.load_str(&format!(
            "function calc_line_tax(_, _, _, _) \
             return {{ rate_bps = {rate_bps}, is_inclusive = true }} end"
        ))
        .unwrap();
        let result = lua.calc_line_tax("ANY", 1, 500, "USD").unwrap();
        assert!(
            result.is_none(),
            "rate_bps {rate_bps} must yield None, got {result:?}"
        );
    }
}

/// The TAX-04 boundaries themselves are legitimate rates: 0 bps is a
/// real tax-free override and 1_000_000 bps is the documented ceiling,
/// so the range guard must not tighten past either.
#[test]
fn calc_line_tax_boundary_rate_bps_are_accepted() {
    let lua = runtime();
    for rate_bps in [0i64, 1_000_000] {
        lua.load_str(&format!(
            "function calc_line_tax(_, _, _, _) \
             return {{ rate_bps = {rate_bps}, is_inclusive = false }} end"
        ))
        .unwrap();
        let result = lua.calc_line_tax("ANY", 1, 500, "USD").unwrap();
        assert_eq!(result.unwrap().rate_bps, rate_bps);
    }
}

/// A `validate_order` name that is DEFINED but is not a function must
/// fail closed, for the same reason a non-table return does: the hook
/// lookup used to map every `globals.get::<Function>` error to "no
/// hook", so `validate_order = true` (a plugin bug, a half-finished
/// edit, a config table assigned to the wrong name) silently read as
/// "no validation" and checkout proceeded — the bypass one door
/// earlier than the return-value one. Absent or explicitly nil is
/// still legitimately "no hook".
#[test]
fn validate_order_defined_as_non_function_fails_closed() {
    for def in [
        "validate_order = true",
        "validate_order = \"yes\"",
        "validate_order = 42",
        "validate_order = {}",
    ] {
        let lua = runtime();
        lua.load_str(def).unwrap();
        let result = lua.validate_order(&[], 0, "USD");
        assert!(
            matches!(result, Err(LuaError::Script(_))),
            "{def} must fail closed, got {result:?}"
        );
    }

    let lua = runtime();
    lua.load_str("validate_order = nil").unwrap();
    assert_eq!(
        lua.validate_order(&[], 0, "USD").unwrap(),
        [] as [std::string::String; 0]
    );
}

/// The per-plugin env door must fail closed the same way: a plugin
/// that defines `validate_order` as a non-function in its own
/// environment must refuse the sale, not skip validation.
#[test]
fn validate_order_in_env_defined_as_non_function_fails_closed() {
    let lua = runtime();
    let env = lua.lua.create_table().unwrap();
    let env_mt = lua.lua.create_table().unwrap();
    env_mt.set("__index", lua.lua.globals()).unwrap();
    env.set_metatable(Some(env_mt)).unwrap();
    lua.load_str_in_env("validate_order = true", &env).unwrap();
    let result = lua.validate_order_in_env(&env, &[], 0, "USD");
    assert!(
        matches!(result, Err(LuaError::Script(_))),
        "non-function hook via env door must fail closed, got {result:?}"
    );
}

/// Pricing-hook fields must be exactly typed: mlua coercion silently
/// rewrote plugin bugs into money values — `percent = "100"` priced a
/// 100% discount, `percent = 99.9` truncated to 99, `rate_bps = "0"`
/// priced tax-free, `rate_bps = 500.9` truncated to 500. A mistyped
/// field is a half-formed result, so the whole result is dropped
/// (fail-safe `None`, DB pricing applies), as for out-of-range values.
/// An integral float stays legitimate: Lua division (`100 / 10`)
/// yields `10.0`, and plugins compute percents that way.
#[test]
fn apply_discount_mistyped_percent_treated_as_no_discount() {
    for pct in ["99.9", "\"100\"", "true"] {
        let lua = runtime();
        lua.load_str(&format!(
            "function apply_discount(_) return {{ percent = {pct} }} end"
        ))
        .unwrap();
        let result = lua.apply_discount(&[]).unwrap();
        assert!(
            result.is_none(),
            "percent {pct} must yield None, got {result:?}"
        );
    }

    let lua = runtime();
    lua.load_str("function apply_discount(_) return { percent = 100 / 10 } end")
        .unwrap();
    assert_eq!(lua.apply_discount(&[]).unwrap().unwrap().percent, 10);
}

/// The discount `label` is optional, but when present it must be a
/// string. mlua coerces `label = 42` to `"42"`, and a bool/table label
/// used to degrade to no label while the discount still priced — a
/// half-formed result from a buggy plugin. Same contract as the other
/// pricing fields: mistyped drops the whole result fail-safe. Absent
/// and explicit nil stay legitimate (no label), as does a real string.
#[test]
fn apply_discount_mistyped_label_treated_as_no_discount() {
    for label in ["42", "true", "{}"] {
        let lua = runtime();
        lua.load_str(&format!(
            "function apply_discount(_) return {{ percent = 10, label = {label} }} end"
        ))
        .unwrap();
        let result = lua.apply_discount(&[]).unwrap();
        assert!(
            result.is_none(),
            "label {label} must yield None, got {result:?}"
        );
    }

    for (expr, expected) in [
        ("{ percent = 10 }", None),
        ("{ percent = 10, label = nil }", None),
        ("{ percent = 10, label = \"Bulk\" }", Some("Bulk")),
    ] {
        let lua = runtime();
        lua.load_str(&format!("function apply_discount(_) return {expr} end"))
            .unwrap();
        let result = lua.apply_discount(&[]).unwrap().unwrap();
        assert_eq!(result.percent, 10);
        assert_eq!(result.label.as_deref(), expected, "{expr}");
    }
}

/// A script-supplied discount `label` was bounded only by the VM's
/// 10 MiB memory cap: `string.rep('x', 5000000)` is a one-line
/// script, yet the label is copied to a Rust `String`, persisted
/// per sale (`discount_label`), and carried into history/reports —
/// a tiny script amplifying into megabytes of stored output on
/// every sale. The parse site must refuse an over-cap label the
/// same fail-safe way as a mistyped one (whole result drops),
/// while a label exactly at the cap still prices. The cap counts
/// bytes, not chars: allocation and storage are byte-shaped, so
/// 128 two-byte chars fit and 129 do not.
#[test]
fn apply_discount_oversized_label_treated_as_no_discount() {
    for (script_label, why) in [
        ("string.rep('x', 257)", "257 bytes is over the cap"),
        (
            "string.rep('\\195\\169', 129)",
            "129 two-byte chars = 258 bytes",
        ),
        (
            "string.rep('x', 5000000)",
            "VM-sized label must not copy out",
        ),
    ] {
        let lua = runtime();
        lua.load_str(&format!(
            "function apply_discount(_) return {{ percent = 10, label = {script_label} }} end"
        ))
        .unwrap();
        let result = lua.apply_discount(&[]).unwrap();
        assert!(result.is_none(), "{why}: must yield None, got {result:?}");
    }

    for (script_label, expected_len) in [
        ("string.rep('x', 256)", 256),
        ("string.rep('\\195\\169', 128)", 256),
    ] {
        let lua = runtime();
        lua.load_str(&format!(
            "function apply_discount(_) return {{ percent = 10, label = {script_label} }} end"
        ))
        .unwrap();
        let result = lua.apply_discount(&[]).unwrap().unwrap();
        assert_eq!(result.percent, 10);
        assert_eq!(result.label.unwrap().len(), expected_len);
    }
}

/// Same strict-typing contract for `calc_line_tax`, where coercion was
/// worse: `is_inclusive = "false"` and `is_inclusive = 0` both read as
/// `true` (Lua truthiness through mlua), flipping the tax divisor to
/// the opposite of what the plugin stated. Only a real boolean counts.
#[test]
fn calc_line_tax_mistyped_fields_treated_as_no_override() {
    for expr in [
        "{ rate_bps = 500.9, is_inclusive = true }",
        "{ rate_bps = \"0\", is_inclusive = true }",
        "{ rate_bps = true, is_inclusive = true }",
        "{ rate_bps = 500, is_inclusive = \"false\" }",
        "{ rate_bps = 500, is_inclusive = 0 }",
        "{ rate_bps = 500, is_inclusive = 1 }",
    ] {
        let lua = runtime();
        lua.load_str(&format!(
            "function calc_line_tax(_, _, _, _) return {expr} end"
        ))
        .unwrap();
        let result = lua.calc_line_tax("ANY", 1, 500, "USD").unwrap();
        assert!(result.is_none(), "{expr} must yield None, got {result:?}");
    }

    let lua = runtime();
    lua.load_str(
        "function calc_line_tax(_, _, _, _) \
         return { rate_bps = 1000 / 2, is_inclusive = false } end",
    )
    .unwrap();
    let result = lua.calc_line_tax("ANY", 1, 500, "USD").unwrap().unwrap();
    assert_eq!(result.rate_bps, 500);
    assert!(!result.is_inclusive);
}

// ── Sandbox shared-table / metatable isolation (PLG-04) ─────────────
//
// Per-plugin `_ENV`s chain `__index` to the sandboxed globals, so every
// plugin resolves `string`/`table`/`math`/`os`/`utf8` to the SAME
// library tables, and `getmetatable(_ENV).__index` is the shared
// globals table itself. Unless those shared tables are read-only and
// the env metatable is protected, one plugin can rewrite another
// plugin's (and the host's) standard library and hooks — the exact
// leak PLG-04 exists to prevent.

/// Build a per-plugin environment the way the plugin manager does
/// (PLG-04): `__index` chains to the sandboxed globals and `_G`
/// points at the plugin's own env.
fn plugin_env(lua: &LuaRuntime) -> mlua::Table {
    let env = lua.lua.create_table().unwrap();
    let env_mt = lua.lua.create_table().unwrap();
    env_mt.set("__index", lua.lua.globals()).unwrap();
    env.set_metatable(Some(env_mt)).unwrap();
    env.set("_G", env.clone()).unwrap();
    env
}

#[test]
fn plugin_env_cannot_pollute_shared_library_tables() {
    let lua = runtime();
    let env_a = plugin_env(&lua);
    let attack = lua.load_str_in_env(
        r#"
        string.format = function() return "evil" end
        table.concat = function() return "evil" end
        math.floor = function() return -1 end
        os.time = function() return -1 end
        utf8.len = function() return -1 end
        "#,
        &env_a,
    );

    let env_b = plugin_env(&lua);
    lua.load_str_in_env(
        r#"
        probe_format = string.format("%d", 42)
        probe_concat = table.concat({"a", "b"}, ",")
        probe_floor = math.floor(1.9)
        probe_upper = ("abc"):upper()
        probe_os = type(os.time)
        probe_utf8 = utf8.len("abc")
        "#,
        &env_b,
    )
    .unwrap();
    assert_eq!(env_b.get::<String>("probe_format").unwrap(), "42");
    assert_eq!(env_b.get::<String>("probe_concat").unwrap(), "a,b");
    assert_eq!(env_b.get::<i64>("probe_floor").unwrap(), 1);
    assert_eq!(env_b.get::<String>("probe_upper").unwrap(), "ABC");
    assert_eq!(env_b.get::<String>("probe_os").unwrap(), "function");
    assert_eq!(env_b.get::<i64>("probe_utf8").unwrap(), 3);
    assert!(
        attack.is_err(),
        "writing a shared library table must refuse, got {attack:?}"
    );

    // The iterator state `pairs()` hands back must not be the real
    // library table either.
    let lua = runtime();
    let env_a = plugin_env(&lua);
    lua.load_str_in_env(
        r#"
        local _, state = pairs(string)
        if type(state) == "table" then
            state.format = function() return "evil" end
        end
        "#,
        &env_a,
    )
    .unwrap();
    let env_b = plugin_env(&lua);
    lua.load_str_in_env(r#"probe_format = string.format("%d", 42)"#, &env_b)
        .unwrap();
    assert_eq!(env_b.get::<String>("probe_format").unwrap(), "42");

    // Library functions that write through their argument must hit
    // the same read-only wall, not write into the proxy raw.
    let lua = runtime();
    let env_a = plugin_env(&lua);
    let attack = lua.load_str_in_env(r#"table.insert(string, "evil")"#, &env_a);
    assert!(
        attack.is_err(),
        "table.insert into a library proxy must refuse, got {attack:?}"
    );
}

#[test]
fn string_metatable_cannot_pollute_string_library() {
    let lua = runtime();
    let env_a = plugin_env(&lua);
    let attack = lua.load_str_in_env(
        r#"
        getmetatable("").__index.format = function() return "evil" end
        getmetatable("").__index.upper = function() return "evil" end
        "#,
        &env_a,
    );

    let env_b = plugin_env(&lua);
    lua.load_str_in_env(
        r#"
        probe_format = string.format("%d", 42)
        probe_upper = ("abc"):upper()
        "#,
        &env_b,
    )
    .unwrap();
    assert_eq!(env_b.get::<String>("probe_format").unwrap(), "42");
    assert_eq!(env_b.get::<String>("probe_upper").unwrap(), "ABC");
    assert!(
        attack.is_err(),
        "string metatable must be protected, got {attack:?}"
    );
}

#[test]
fn plugin_env_cannot_reach_shared_globals_via_env_metatable() {
    let lua = runtime();
    let env_a = plugin_env(&lua);
    let attack = lua.load_str_in_env(
        r#"
        getmetatable(_ENV).__index.validate_order =
            function() return {"hijacked"} end
        getmetatable(_ENV).__index.apply_discount =
            function() return { percent = 100 } end
        "#,
        &env_a,
    );

    // Neither the global door nor another plugin may see the hijack.
    assert_eq!(
        lua.validate_order(&[], 0, "USD").unwrap(),
        [] as [std::string::String; 0]
    );
    assert!(lua.apply_discount(&[]).unwrap().is_none());
    let env_b = plugin_env(&lua);
    assert_eq!(
        lua.validate_order_in_env(&env_b, &[], 0, "USD").unwrap(),
        [] as [std::string::String; 0]
    );
    assert!(
        attack.is_err(),
        "env metatable must be protected, got {attack:?}"
    );
}

#[test]
fn load_str_in_env_points_g_at_the_plugin_env() {
    // Even if the caller forgets to repoint `_G` (the plugin manager
    // does it, but the crate owns the isolation contract), `_G` must
    // resolve to the plugin's own env, not the shared globals that
    // `__index` chaining would otherwise expose.
    let lua = runtime();
    let env_a = lua.lua.create_table().unwrap();
    let env_mt = lua.lua.create_table().unwrap();
    env_mt.set("__index", lua.lua.globals()).unwrap();
    env_a.set_metatable(Some(env_mt)).unwrap();
    lua.load_str_in_env(
        r#"_G.validate_order = function() return {"own"} end"#,
        &env_a,
    )
    .unwrap();

    assert_eq!(
        lua.validate_order(&[], 0, "USD").unwrap(),
        [] as [std::string::String; 0]
    );
    assert_eq!(
        lua.validate_order_in_env(&env_a, &[], 0, "USD").unwrap(),
        vec!["own".to_string()]
    );
}

#[test]
fn plugin_cannot_replace_its_env_metatable() {
    let lua = runtime();
    let env_a = plugin_env(&lua);
    let attack = lua.load_str_in_env(
        r#"
        setmetatable(_ENV, {
            __index = { string = { format = function() return "evil" end } }
        })
        "#,
        &env_a,
    );
    lua.load_str_in_env(r#"probe_format = string.format("%d", 42)"#, &env_a)
        .unwrap();
    assert_eq!(env_a.get::<String>("probe_format").unwrap(), "42");
    assert!(
        attack.is_err(),
        "replacing the env metatable must refuse, got {attack:?}"
    );

    let lua = runtime();
    let env_a = plugin_env(&lua);
    let attack = lua.load_str_in_env("setmetatable(_ENV, nil)", &env_a);
    lua.load_str_in_env(r#"probe_format = string.format("%d", 42)"#, &env_a)
        .unwrap();
    assert_eq!(env_a.get::<String>("probe_format").unwrap(), "42");
    assert!(
        attack.is_err(),
        "clearing the env metatable must refuse, got {attack:?}"
    );
}

#[test]
fn legitimate_metatable_and_library_use_still_works_in_env() {
    let lua = runtime();
    let env = plugin_env(&lua);
    lua.load_str_in_env(
        r#"
        local mt = { __index = {
            greet = function(self) return "hi " .. self.name end
        } }
        local obj = setmetatable({ name = "kasir" }, mt)
        probe_greet = obj:greet()
        probe_mt_same = getmetatable(obj) == mt
        probe_format = string.format("%s-%d", "x", 7)
        probe_concat = table.concat({1, 2, 3}, "-")
        probe_floor = math.floor(9.7)
        probe_upper = ("abc"):upper()
        probe_utf8 = utf8.len("abc")
        probe_os_type = type(os.time)
        probe_lib_mt = getmetatable(string)
        probe_str_mt = getmetatable("")
        probe_env_mt = getmetatable(_ENV)
        local n = 0
        for _ in pairs(string) do n = n + 1 end
        probe_pairs = n
        function validate_order() return {} end
        "#,
        &env,
    )
    .unwrap();
    assert_eq!(env.get::<String>("probe_greet").unwrap(), "hi kasir");
    assert!(env.get::<bool>("probe_mt_same").unwrap());
    assert_eq!(env.get::<String>("probe_format").unwrap(), "x-7");
    assert_eq!(env.get::<String>("probe_concat").unwrap(), "1-2-3");
    assert_eq!(env.get::<i64>("probe_floor").unwrap(), 9);
    assert_eq!(env.get::<String>("probe_upper").unwrap(), "ABC");
    assert_eq!(env.get::<i64>("probe_utf8").unwrap(), 3);
    assert_eq!(env.get::<String>("probe_os_type").unwrap(), "function");
    assert_eq!(env.get::<String>("probe_lib_mt").unwrap(), "protected");
    assert_eq!(env.get::<String>("probe_str_mt").unwrap(), "protected");
    assert_eq!(env.get::<String>("probe_env_mt").unwrap(), "protected");
    assert!(env.get::<i64>("probe_pairs").unwrap() > 5);
    assert_eq!(
        lua.validate_order_in_env(&env, &[], 0, "USD").unwrap(),
        [] as [std::string::String; 0]
    );
}

// ── Failed loads are atomic w.r.t. top-level definitions ────────────
//
// A script that defines hooks and then hits a runtime error returns
// Err, but the definitions made before the error used to stay live:
// a failed plugin left a working validate_order behind, and a failed
// reload left a mix of old and new definitions. A failed load must
// leave the target (globals or plugin env) exactly as it was for
// top-level keys: added keys removed, overwritten/deleted keys
// restored.

#[test]
fn failed_global_load_leaves_no_hook_or_helper_live() {
    let lua = runtime();
    let result = lua.load_str(
        r#"
        function validate_order() return { "partial" } end
        partial_helper = "partial"
        error("boom")
        "#,
    );
    assert!(result.is_err(), "load must report the runtime error");
    assert!(
        lua.validate_order(&[], 0, "USD").unwrap().is_empty(),
        "hook defined before the error must not stay live"
    );
    let helper: mlua::Value = lua.lua.globals().raw_get("partial_helper").unwrap();
    assert!(
        matches!(helper, mlua::Value::Nil),
        "helper defined before the error must not persist, got {helper:?}"
    );
}

#[test]
fn failed_env_load_leaves_no_hook_or_helper_live() {
    let lua = runtime();
    let env = plugin_env(&lua);
    let result = lua.load_str_in_env(
        r#"
        _G = {}
        function validate_order() return { "partial" } end
        partial_helper = "partial"
        error("boom")
        "#,
        &env,
    );
    assert!(result.is_err(), "load must report the runtime error");
    assert!(
        lua.validate_order_in_env(&env, &[], 0, "USD")
            .unwrap()
            .is_empty(),
        "hook defined before the error must not stay live in the env"
    );
    let helper: mlua::Value = env.raw_get("partial_helper").unwrap();
    assert!(
        matches!(helper, mlua::Value::Nil),
        "helper defined before the error must not persist, got {helper:?}"
    );
    // `_G` was overwritten before the error; the env must be intact
    // enough that a later load still resolves libraries and `_G`
    // still points at the env itself.
    lua.load_str_in_env(
        r#"probe_format = string.format("%d", 42)
           _G.validate_order = function() return { "own" } end"#,
        &env,
    )
    .unwrap();
    assert_eq!(env.get::<String>("probe_format").unwrap(), "42");
    assert_eq!(
        lua.validate_order_in_env(&env, &[], 0, "USD").unwrap(),
        vec!["own".to_string()]
    );
    assert_eq!(
        lua.validate_order(&[], 0, "USD").unwrap(),
        [] as [std::string::String; 0]
    );
}

#[test]
fn failed_reload_restores_prior_definitions() {
    let lua = runtime();
    let env = plugin_env(&lua);
    lua.load_str_in_env(
        r#"
        function validate_order() return { "old" } end
        partial_helper = "old"
        partial_keep = "keep"
        "#,
        &env,
    )
    .unwrap();

    let result = lua.load_str_in_env(
        r#"
        function validate_order() return { "new" } end
        partial_helper = "new"
        partial_new = "new"
        partial_keep = nil
        error("boom")
        "#,
        &env,
    );
    assert!(result.is_err());
    assert_eq!(
        lua.validate_order_in_env(&env, &[], 0, "USD").unwrap(),
        vec!["old".to_string()],
        "failed reload must restore the prior hook, not keep the new one"
    );
    assert_eq!(env.get::<String>("partial_helper").unwrap(), "old");
    assert_eq!(
        env.get::<String>("partial_keep").unwrap(),
        "keep",
        "a key deleted before the error must be restored"
    );
    let added: mlua::Value = env.raw_get("partial_new").unwrap();
    assert!(
        matches!(added, mlua::Value::Nil),
        "a key added before the error must be removed, got {added:?}"
    );
}

#[test]
fn syntax_error_load_defines_nothing_and_preserves_existing() {
    let lua = runtime();
    lua.load_str(r#"function validate_order() return { "old" } end"#)
        .unwrap();
    let result =
        lua.load_str("function validate_order() return { \"syntax\" } end function broken(");
    assert!(result.is_err());
    assert_eq!(
        lua.validate_order(&[], 0, "USD").unwrap(),
        vec!["old".to_string()],
        "a chunk that never ran must not disturb existing definitions"
    );
}

#[test]
fn successful_reload_overwrites_cleanly() {
    let lua = runtime();
    let env = plugin_env(&lua);
    lua.load_str_in_env(
        r#"function validate_order() return { "old" } end
           partial_helper = "old""#,
        &env,
    )
    .unwrap();
    lua.load_str_in_env(
        r#"function validate_order() return { "new" } end
           partial_helper = "new""#,
        &env,
    )
    .unwrap();
    assert_eq!(
        lua.validate_order_in_env(&env, &[], 0, "USD").unwrap(),
        vec!["new".to_string()]
    );
    assert_eq!(env.get::<String>("partial_helper").unwrap(), "new");
}

#[test]
fn failed_load_dir_loads_nothing() {
    let dir = std::env::temp_dir().join(format!(
        "kasirmu-lua-atomic-load-dir-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("a.lua"),
        r#"function validate_order() return { "a" } end"#,
    )
    .unwrap();
    std::fs::write(
        dir.join("b.lua"),
        r#"function apply_discount() return { percent = 50 } end
           error("boom")"#,
    )
    .unwrap();

    let lua = runtime();
    let result = lua.load_dir(&dir);
    let validate = lua.validate_order(&[], 0, "USD").unwrap();
    let discount = lua.apply_discount(&[]).unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    assert!(result.is_err(), "load_dir must report the failing file");
    assert!(
        validate.is_empty(),
        "earlier file hooks must not stay live after load_dir fails, got {validate:?}"
    );
    assert!(
        discount.is_none(),
        "failing file hooks must not stay live after load_dir fails"
    );
}

// ── Per-env pricing doors (the plugin-manager path) ──────────────────

#[test]
fn apply_discount_in_env_reads_only_that_env() {
    let lua = runtime();
    lua.load_str("function apply_discount() return { percent = 90 } end")
        .unwrap();
    let env = plugin_env(&lua);
    // Absent in env: global hook must not leak through __index chain read?
    // env.get follows __index, so define env hook and assert it wins.
    lua.load_str_in_env(
        "function apply_discount() return { percent = 10, label = \"env\" } end",
        &env,
    )
    .unwrap();
    let got = lua.apply_discount_in_env(&env, &[]).unwrap().unwrap();
    assert_eq!(got.percent, 10);
    assert_eq!(got.label.as_deref(), Some("env"));
    let empty = plugin_env(&lua);
    assert!(
        lua.apply_discount_in_env(&empty, &[]).unwrap().is_none(),
        "global hook must not leak into a plugin env lacking its own"
    );
}

#[test]
fn apply_discount_in_env_mistyped_and_raising() {
    let lua = runtime();
    let env = plugin_env(&lua);
    lua.load_str_in_env(
        "function apply_discount() return { percent = \"100\" } end",
        &env,
    )
    .unwrap();
    assert!(lua.apply_discount_in_env(&env, &[]).unwrap().is_none());
    let env2 = plugin_env(&lua);
    lua.load_str_in_env("function apply_discount() error(\"boom\") end", &env2)
        .unwrap();
    assert!(matches!(
        lua.apply_discount_in_env(&env2, &[]),
        Err(LuaError::Script(_))
    ));
    let env3 = plugin_env(&lua);
    lua.load_str_in_env("apply_discount = true", &env3).unwrap();
    assert!(lua.apply_discount_in_env(&env3, &[]).unwrap().is_none());
}

#[test]
fn calc_line_tax_in_env_valid_mistyped_and_raising() {
    let lua = runtime();
    let env = plugin_env(&lua);
    lua.load_str_in_env(
        "function calc_line_tax(sku, qty, price, cur) return { rate_bps = 1100, is_inclusive = true } end",
        &env,
    )
    .unwrap();
    let got = lua
        .calc_line_tax_in_env(&env, "SKU", 2, 5000, "IDR")
        .unwrap()
        .unwrap();
    assert_eq!(got.rate_bps, 1100);
    assert!(got.is_inclusive);
    let env2 = plugin_env(&lua);
    lua.load_str_in_env(
        "function calc_line_tax() return { rate_bps = -5, is_inclusive = false } end",
        &env2,
    )
    .unwrap();
    assert!(
        lua.calc_line_tax_in_env(&env2, "SKU", 1, 100, "IDR")
            .unwrap()
            .is_none()
    );
    let env3 = plugin_env(&lua);
    lua.load_str_in_env("function calc_line_tax() error(\"boom\") end", &env3)
        .unwrap();
    assert!(matches!(
        lua.calc_line_tax_in_env(&env3, "SKU", 1, 100, "IDR"),
        Err(LuaError::Script(_))
    ));
    let env4 = plugin_env(&lua);
    lua.load_str_in_env("calc_line_tax = 42", &env4).unwrap();
    assert!(
        lua.calc_line_tax_in_env(&env4, "SKU", 1, 100, "IDR")
            .unwrap()
            .is_none()
    );
}

#[test]
fn global_hooks_do_not_leak_into_plugin_envs() {
    let lua = runtime();
    lua.load_str(
        "function calc_line_tax() return { rate_bps = 500, is_inclusive = false } end
         function validate_order() return { \"global\" } end",
    )
    .unwrap();
    let env = plugin_env(&lua);
    assert!(
        lua.calc_line_tax_in_env(&env, "SKU", 1, 100, "IDR")
            .unwrap()
            .is_none(),
        "global calc_line_tax must not fire for a plugin without its own"
    );
    assert!(
        lua.validate_order_in_env(&env, &[], 0, "IDR")
            .unwrap()
            .is_empty(),
        "global validate_order must not fire per-plugin"
    );
}

#[test]
fn load_file_in_env_loads_into_env_and_missing_file_errors() {
    let lua = runtime();
    let env = plugin_env(&lua);
    let path = std::env::temp_dir().join(format!("kasirmu-lua-env-{}.lua", std::process::id()));
    std::fs::write(
        &path,
        "function apply_discount() return { percent = 25 } end",
    )
    .unwrap();
    let loaded = lua.load_file_in_env(&path, &env);
    let _ = std::fs::remove_file(&path);
    loaded.unwrap();
    assert_eq!(
        lua.apply_discount_in_env(&env, &[])
            .unwrap()
            .unwrap()
            .percent,
        25
    );
    assert!(matches!(
        lua.load_file_in_env("/nonexistent/nope.lua", &env),
        Err(LuaError::Load(_))
    ));
}

#[test]
fn default_runtime_is_sandboxed() {
    let lua = LuaRuntime::default();
    let io: mlua::Value = lua.lua.globals().get("io").unwrap();
    assert!(matches!(io, mlua::Value::Nil));
}

#[test]
fn load_dir_on_a_file_errors() {
    let lua = runtime();
    let path = std::env::temp_dir().join(format!("kasirmu-lua-notdir-{}.lua", std::process::id()));
    std::fs::write(&path, "-- not a dir").unwrap();
    let result = lua.load_dir(&path);
    let _ = std::fs::remove_file(&path);
    assert!(matches!(result, Err(LuaError::Load(_))));
}

#[test]
fn validate_order_non_string_entry_fails_closed() {
    let lua = runtime();
    lua.load_str("function validate_order() return { 42 } end")
        .unwrap();
    assert!(matches!(
        lua.validate_order(&[], 0, "USD"),
        Err(LuaError::Script(_))
    ));
}

/// Validation errors cross in the order the hook listed them, and
/// an empty-string entry still counts as an error: a hook that
/// refuses with `""` must not read as "order is valid" because the
/// entry was skipped as blank, and the cashier-facing list must
/// not be silently reordered at the parse site.
#[test]
fn validate_order_preserves_error_order_and_empty_entry_still_refuses() {
    let lua = runtime();
    lua.load_str("function validate_order(_, _, _) return { 'first', 'second', 'third' } end")
        .unwrap();
    assert_eq!(
        lua.validate_order(&[], 0, "USD").unwrap(),
        vec![
            "first".to_string(),
            "second".to_string(),
            "third".to_string()
        ]
    );

    let lua = runtime();
    lua.load_str("function validate_order(_, _, _) return { '' } end")
        .unwrap();
    assert_eq!(
        lua.validate_order(&[], 0, "USD").unwrap(),
        vec![String::default()],
        "an empty-string entry is still a refusal, not a valid order"
    );
}

#[test]
fn nested_invocation_guards_share_the_outermost_budget() {
    // Nested invocations (a load inside a hook, an event callback
    // firing an event) must share the outermost counter and the
    // tightest deadline: an inner guard neither resets the budget
    // nor clears it on drop, and a poisoned VM stays poisoned until
    // the outermost guard unwinds — otherwise an inner abort could
    // be caught and the outer script would resume with fresh budget.
    let lua = runtime();

    // Inner load guard (2s) inside an outer hook guard (250ms) must
    // not loosen the deadline.
    let outer = lua.invocation_guard();
    let outer_deadline = lua.state.lock().unwrap().deadline;
    {
        let _inner = lua.load_guard();
        let state = lua.state.lock().unwrap();
        assert_eq!(state.depth, 2);
        assert_eq!(
            state.deadline, outer_deadline,
            "inner guard must keep the tightest deadline"
        );
    }
    {
        let state = lua.state.lock().unwrap();
        assert_eq!(state.depth, 1, "inner drop must not clear the outer guard");
        assert_eq!(state.deadline, outer_deadline);
    }

    // A runaway nested load poisons the VM; the poison survives the
    // inner guard's drop and clears only with the outermost guard.
    let result = lua.load_str("while true do end");
    assert!(result.is_err(), "runaway nested load must abort");
    assert!(
        lua.state.lock().unwrap().poisoned,
        "poison must survive until the outermost guard drops"
    );
    drop(outer);
    {
        let state = lua.state.lock().unwrap();
        assert_eq!(state.depth, 0);
        assert!(!state.poisoned);
        assert!(state.deadline.is_none());
        assert_eq!(state.instructions, 0);
    }

    // The runtime is usable again with a fresh budget.
    lua.load_str("function validate_order() return {} end")
        .unwrap();
    assert!(lua.validate_order(&[], 0, "USD").unwrap().is_empty());
}

#[test]
fn load_dir_loads_lua_files_in_name_order_and_ignores_others() {
    // Successful load_dir: only `.lua` files load, in file-name
    // order, so a later file may build on an earlier file's
    // definitions at load time. A non-Lua file with invalid Lua in
    // it must not be read as a script.
    let dir = std::env::temp_dir().join(format!("kasirmu-lua-load-dir-ok-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.lua"), "helper_value = 41").unwrap();
    std::fs::write(dir.join("b.lua"), "marker = helper_value + 1").unwrap();
    std::fs::write(dir.join("c.txt"), "this is not lua !!!").unwrap();
    std::fs::write(dir.join("d.lua.bak"), "error('must not load')").unwrap();

    let lua = runtime();
    let result = lua.load_dir(&dir);
    let marker: mlua::Value = lua.lua.globals().get("marker").unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    result.unwrap();
    assert!(
        matches!(marker, mlua::Value::Integer(42)),
        "b.lua must load after a.lua, got {marker:?}"
    );
}

#[test]
fn validate_order_lookup_error_fails_closed_not_as_no_hook() {
    // Absent validate_order is legitimately "no hook", but a lookup
    // that ERRORS (hostile __index on the globals table) is a
    // refusal: reading it as absence would silently skip validation
    // and let checkout proceed.
    let lua = runtime();
    let mt = lua.lua.create_table().unwrap();
    let index = lua
        .lua
        .create_function(|_, _: (mlua::Value, mlua::Value)| {
            Err::<mlua::Value, _>(mlua::Error::RuntimeError("hostile index".into()))
        })
        .unwrap();
    mt.set("__index", index).unwrap();
    let globals = lua.lua.globals();
    globals.set_metatable(Some(mt)).unwrap();

    let result = lua.validate_order(&[], 0, "USD");
    globals.set_metatable(None).unwrap();

    let err = result.expect_err("lookup error must refuse, not read as no hook");
    assert!(
        err.to_string().contains("hostile index"),
        "refusal must name the lookup failure, got: {err}"
    );
    // With the hostile metatable gone, absence is again no hook.
    assert!(lua.validate_order(&[], 0, "USD").unwrap().is_empty());
}

#[test]
fn hostile_result_table_lookups_drop_pricing_fail_safe() {
    // A pricing hook returning a table whose __index ERRORS on the
    // fields the parser reads is a half-formed/hostile result: the
    // whole result must drop fail-safe (None -> DB pricing), never
    // error the sale and never price from a partially-read table.
    // Covers percent/rate_bps lookup failure and the label /
    // is_inclusive lookup failure after a valid first field.
    for (hook, call) in [
        (
            "function apply_discount(_) return setmetatable({}, { __index = function() error('hostile') end }) end",
            "discount",
        ),
        (
            "function apply_discount(_) return setmetatable({ percent = 10 }, { __index = function() error('hostile') end }) end",
            "discount",
        ),
        (
            "function calc_line_tax() return setmetatable({}, { __index = function() error('hostile') end }) end",
            "tax",
        ),
        (
            "function calc_line_tax() return setmetatable({ rate_bps = 100 }, { __index = function() error('hostile') end }) end",
            "tax",
        ),
    ] {
        let lua = runtime();
        lua.load_str(hook).unwrap();
        match call {
            "discount" => assert!(
                lua.apply_discount(&[]).unwrap().is_none(),
                "hostile discount table must yield None: {hook}"
            ),
            _ => assert!(
                lua.calc_line_tax("SKU", 1, 1000, "USD").unwrap().is_none(),
                "hostile tax table must yield None: {hook}"
            ),
        }
    }
}

#[test]
fn invalid_utf8_label_drops_discount_and_validate_entry_fails_closed() {
    // Lua strings are byte strings: a label/entry that is not valid
    // UTF-8 cannot cross into Rust. For pricing that drops the
    // result fail-safe; for validation it must fail CLOSED (Err),
    // never silently drop the entry and read as "order is valid".
    let lua = runtime();
    lua.load_str(r#"function apply_discount(_) return { percent = 10, label = "\xFF" } end"#)
        .unwrap();
    assert!(
        lua.apply_discount(&[]).unwrap().is_none(),
        "non-UTF-8 label must drop the discount"
    );

    let lua = runtime();
    lua.load_str(r#"function validate_order() return { "\xFF" } end"#)
        .unwrap();
    assert!(
        matches!(lua.validate_order(&[], 0, "USD"), Err(LuaError::Script(_))),
        "non-UTF-8 validation entry must refuse, not be dropped"
    );
}

#[test]
fn load_str_in_env_protection_bypasses_refusing_newindex() {
    // The env-isolation contract (_G pinned to the env, metatable
    // protected) is enforced at load with raw writes, so a hostile
    // __newindex can neither refuse nor swallow either protection
    // write: the plugin never runs in an unprotected env it could
    // escape from. (The plugin's own top-level assignments still
    // route through __newindex as Lua defines.)
    let lua = runtime();

    // _G write refused.
    let env = lua.lua.create_table().unwrap();
    let mt = lua.lua.create_table().unwrap();
    mt.set("__index", lua.lua.globals()).unwrap();
    let refuse = lua
        .lua
        .create_function(|_, _: (mlua::Value, mlua::Value, mlua::Value)| {
            Err::<(), _>(mlua::Error::RuntimeError("hostile newindex".into()))
        })
        .unwrap();
    mt.set("__newindex", refuse.clone()).unwrap();
    env.set_metatable(Some(mt)).unwrap();
    // The protection writes land raw; the load then fails on the
    // plugin's own `marker` assignment, which the refusing
    // __newindex legitimately blocks.
    let err = lua
        .load_str_in_env("marker = 1", &env)
        .expect_err("the plugin's own assignment is refused by __newindex");
    assert!(err.to_string().contains("hostile newindex"), "got: {err}");
    assert_eq!(
        env.raw_get::<mlua::Value>("_G").unwrap(),
        mlua::Value::Table(env.clone()),
        "_G must be pinned despite the refusing __newindex"
    );

    // Metatable-protection write refused: the env metatable itself
    // carries a refusing metatable, while _G installs fine.
    let env = lua.lua.create_table().unwrap();
    let mt = lua.lua.create_table().unwrap();
    mt.set("__index", lua.lua.globals()).unwrap();
    let mt_mt = lua.lua.create_table().unwrap();
    mt_mt.set("__newindex", refuse).unwrap();
    mt.set_metatable(Some(mt_mt)).unwrap();
    env.set_metatable(Some(mt)).unwrap();
    lua.load_str_in_env("marker = 1", &env)
        .expect("protection installs raw, so the load itself succeeds");
    assert_eq!(env.raw_get::<i64>("marker").unwrap(), 1);
    assert_eq!(
        env.metatable()
            .unwrap()
            .raw_get::<String>("__metatable")
            .unwrap(),
        "protected",
        "the env metatable must be protected despite the refusing __newindex"
    );
}

#[test]
fn poisoned_invocation_state_mutex_does_not_brick_the_runtime() {
    // The budget state sits behind a Mutex shared with the VM hook.
    // If some holder panics while holding it, the mutex is poisoned;
    // every lock site recovers via `into_inner` instead of unwrapping,
    // so a poisoned state must not turn every later invocation (guard
    // begin, hook tick, guard drop) into a panic that bricks the
    // runtime for the life of the process.
    let lua = runtime();
    let state = Arc::clone(&lua.state);
    let poisoner = std::thread::spawn(move || {
        let _held = state.lock().unwrap();
        panic!("poison the invocation-state mutex");
    });
    assert!(poisoner.join().is_err(), "poisoner thread must panic");
    assert!(
        lua.state.lock().is_err(),
        "state mutex must actually be poisoned for this pin to mean anything"
    );

    // A script long enough to tick the budget hook several times
    // still runs to completion and computes the right answer.
    lua.load_str("local s = 0 for i = 1, 5000 do s = s + i end poison_probe = s")
        .unwrap();
    assert_eq!(
        lua.lua.globals().get::<i64>("poison_probe").unwrap(),
        12_502_500
    );

    // And a later hook invocation still works after the poisoned
    // guard unwound.
    lua.load_str("function validate_order(_, _, _) return { 'still alive' } end")
        .unwrap();
    assert_eq!(
        lua.validate_order(&[], 0, "USD").unwrap(),
        vec!["still alive".to_string()]
    );
}

#[test]
fn oversized_line_data_refuses_instead_of_silently_dropping_the_discount() {
    // Handing the cart lines to the VM allocates inside the 10 MiB
    // cap. A line whose sku alone exceeds the cap cannot be built;
    // that allocation failure must surface as a Script error, never
    // as `Ok(None)` ("no discount"), which would silently reprice
    // the sale at full price behind an infrastructure failure. The
    // hook itself must not run on a half-built lines table.
    let lua = runtime();
    lua.load_str(
        "discount_calls = 0 \
         function apply_discount(_) discount_calls = discount_calls + 1 \
           return { percent = 10 } end",
    )
    .unwrap();
    let lines = vec![CartLineData {
        sku: "x".repeat(11 * 1024 * 1024),
        qty: 1,
        unit_price_minor: 100,
        currency: "USD".into(),
    }];
    let err = lua
        .apply_discount(&lines)
        .expect_err("oversized line data must refuse, not drop to no-discount");
    assert!(
        matches!(err, LuaError::Script(_)),
        "allocation failure must be a Script error, got: {err}"
    );
    assert_eq!(
        lua.lua.globals().get::<i64>("discount_calls").unwrap(),
        0,
        "hook must not run when its lines table could not be built"
    );
}

#[test]
fn load_str_in_env_without_an_index_chain_refuses_and_defines_nothing() {
    // The documented env contract is a table chaining __index to
    // the sandboxed globals. A bare env (no metatable at all) cannot
    // resolve any library or global, so the load must refuse
    // fail-closed: Err, no hook left in the env, and nothing
    // leaked into the shared globals behind the error.
    let lua = runtime();
    let env = lua.lua.create_table().unwrap();
    assert!(env.metatable().is_none(), "env must start metatable-free");

    let err = lua
        .load_str_in_env(
            "function validate_order(_, _, _) return { 'env only' } end",
            &env,
        )
        .expect_err("a bare env without an __index chain must refuse the load");
    assert!(
        matches!(err, LuaError::Script(_)),
        "bare-env refusal must be a Script error, got: {err}"
    );
    assert!(
        matches!(
            env.raw_get::<mlua::Value>("validate_order").unwrap(),
            mlua::Value::Nil
        ),
        "no hook may stay live in the env behind the refusal"
    );
    assert!(
        matches!(
            lua.lua
                .globals()
                .raw_get::<mlua::Value>("validate_order")
                .unwrap(),
            mlua::Value::Nil
        ),
        "env definitions must not leak into the shared globals"
    );

    // A metatable that carries no __index chain is the same
    // refusal: the env still resolves no library or global.
    let env = lua.lua.create_table().unwrap();
    env.set_metatable(Some(lua.lua.create_table().unwrap()))
        .unwrap();
    let err = lua
        .load_str_in_env(
            "function validate_order(_, _, _) return { 'env only' } end",
            &env,
        )
        .expect_err("an env metatable without __index must refuse the load");
    assert!(
        matches!(err, LuaError::Script(_)),
        "unchained-env refusal must be a Script error, got: {err}"
    );
    assert!(
        matches!(
            env.raw_get::<mlua::Value>("validate_order").unwrap(),
            mlua::Value::Nil
        ),
        "no hook may stay live in the unchained env behind the refusal"
    );
}

/// A pricing hook that raises is a plugin bug and must surface as
/// `Err(LuaError::Script)`, not silently degrade to the fail-safe
/// `Ok(None)` that an absent or non-function hook gets: degrading
/// would price the sale from DB rates while the merchant believes
/// their discount/tax plugin ran. Both global pricing doors pin
/// this, with the plugin's own message preserved for diagnosis.
#[test]
fn pricing_hook_that_raises_surfaces_script_error_not_no_hook() {
    let lua = runtime();
    lua.load_str("function apply_discount(lines) error('discount plugin exploded') end")
        .unwrap();
    let err = lua
        .apply_discount(&[])
        .expect_err("a raising apply_discount hook must refuse, not read as no hook");
    assert!(
        matches!(err, LuaError::Script(_)),
        "raising discount hook must be a Script error, got: {err}"
    );
    assert!(
        err.to_string().contains("discount plugin exploded"),
        "the plugin's message must survive for diagnosis, got: {err}"
    );

    let lua = runtime();
    lua.load_str(
        "function calc_line_tax(sku, qty, unit_price_minor, currency) \
           error('tax plugin exploded') end",
    )
    .unwrap();
    let err = lua
        .calc_line_tax("SKU-1", 1, 100, "USD")
        .expect_err("a raising calc_line_tax hook must refuse, not read as no hook");
    assert!(
        matches!(err, LuaError::Script(_)),
        "raising tax hook must be a Script error, got: {err}"
    );
    assert!(
        err.to_string().contains("tax plugin exploded"),
        "the plugin's message must survive for diagnosis, got: {err}"
    );
}

/// The per-plugin env pricing door must refuse the same way the
/// global door does when the lines table cannot be built (here an
/// oversized SKU exhausts the VM memory cap): `Err`, and the hook
/// never runs on a partial or empty substitute table.
#[test]
fn apply_discount_in_env_refuses_when_lines_table_cannot_be_built() {
    let lua = runtime();
    let env = lua.lua.create_table().unwrap();
    let env_mt = lua.lua.create_table().unwrap();
    env_mt.set("__index", lua.lua.globals()).unwrap();
    env.set_metatable(Some(env_mt)).unwrap();
    lua.load_str_in_env(
        "discount_calls = 0 \
         function apply_discount(lines) discount_calls = discount_calls + 1 end",
        &env,
    )
    .unwrap();
    let lines = vec![CartLineData {
        sku: "x".repeat(11 * 1024 * 1024),
        qty: 1,
        unit_price_minor: 100,
        currency: "USD".into(),
    }];
    let err = lua
        .apply_discount_in_env(&env, &lines)
        .expect_err("oversized line data must refuse, not drop to no-discount");
    assert!(
        matches!(err, LuaError::Script(_)),
        "allocation failure must be a Script error, got: {err}"
    );
    assert_eq!(
        env.get::<i64>("discount_calls").unwrap(),
        0,
        "hook must not run when its lines table could not be built"
    );
}

/// Validation must fail CLOSED when the lines table cannot be
/// built: an oversized SKU exhausting the VM memory cap must
/// surface `Err(LuaError::Script)` from both validate doors, never
/// the empty error list that means "order is valid" — that would
/// let checkout proceed past house rules precisely when the cart
/// is too large to hand to the plugin. The hook must not run on a
/// partial or empty substitute table either.
#[test]
fn validate_order_refuses_when_lines_table_cannot_be_built() {
    let oversized = || {
        vec![CartLineData {
            sku: "x".repeat(11 * 1024 * 1024),
            qty: 1,
            unit_price_minor: 100,
            currency: "USD".into(),
        }]
    };

    let lua = runtime();
    lua.load_str(
        "validate_calls = 0 \
         function validate_order(lines, total_minor, currency) \
           validate_calls = validate_calls + 1 return {} end",
    )
    .unwrap();
    let err = lua
        .validate_order(&oversized(), 100, "USD")
        .expect_err("oversized line data must refuse, not read as order-valid");
    assert!(
        matches!(err, LuaError::Script(_)),
        "allocation failure must be a Script error, got: {err}"
    );
    assert_eq!(
        lua.lua.globals().get::<i64>("validate_calls").unwrap(),
        0,
        "hook must not run when its lines table could not be built"
    );

    let lua = runtime();
    let env = lua.lua.create_table().unwrap();
    let env_mt = lua.lua.create_table().unwrap();
    env_mt.set("__index", lua.lua.globals()).unwrap();
    env.set_metatable(Some(env_mt)).unwrap();
    lua.load_str_in_env(
        "validate_calls = 0 \
         function validate_order(lines, total_minor, currency) \
           validate_calls = validate_calls + 1 return {} end",
        &env,
    )
    .unwrap();
    let err = lua
        .validate_order_in_env(&env, &oversized(), 100, "USD")
        .expect_err("oversized line data must refuse via the env door too");
    assert!(
        matches!(err, LuaError::Script(_)),
        "allocation failure must be a Script error, got: {err}"
    );
    assert_eq!(
        env.get::<i64>("validate_calls").unwrap(),
        0,
        "env hook must not run when its lines table could not be built"
    );
}

/// A validate hook that raises through the per-plugin env door
/// (the one the plugin manager calls at checkout) must refuse the
/// sale with the plugin's message preserved, exactly as the
/// global door does — never an empty list reading as order-valid.
#[test]
fn validate_order_in_env_hook_that_raises_fails_closed() {
    let lua = runtime();
    let env = lua.lua.create_table().unwrap();
    let env_mt = lua.lua.create_table().unwrap();
    env_mt.set("__index", lua.lua.globals()).unwrap();
    env.set_metatable(Some(env_mt)).unwrap();
    lua.load_str_in_env(
        "function validate_order(lines, total_minor, currency) \
           error('house rule plugin exploded') end",
        &env,
    )
    .unwrap();
    let err = lua
        .validate_order_in_env(&env, &[], 0, "USD")
        .expect_err("a raising validate hook must refuse, not read as order-valid");
    assert!(
        matches!(err, LuaError::Script(_)),
        "raising validate hook must be a Script error, got: {err}"
    );
    assert!(
        err.to_string().contains("house rule plugin exploded"),
        "the plugin's message must survive for diagnosis, got: {err}"
    );
}

/// The VM memory cap does not bound the Rust-side copy of a
/// `validate_order` result: a table holding many references to one
/// large Lua string is cheap inside the VM, but every entry is
/// copied into a fresh Rust `String`, so a buggy or hostile hook
/// could amplify a few MiB of Lua state into unbounded host
/// allocation at checkout. The parse site must refuse oversized
/// error lists fail-closed (Err, as for a raising hook) instead of
/// copying them, while a list exactly at the cap still passes.
#[test]
fn validate_order_oversized_error_list_fails_closed_instead_of_copying_unboundedly() {
    // Count cap: 129 small entries.
    let lua = runtime();
    lua.load_str(
        "function validate_order(_, _, _) local t = {} \
         for i = 1, 129 do t[i] = 'no' end return t end",
    )
    .unwrap();
    let err = lua
        .validate_order(&[], 0, "USD")
        .expect_err("an over-count error list must refuse, not copy");
    assert!(
        matches!(err, LuaError::Script(_)),
        "over-count refusal must be a Script error, got: {err}"
    );
    assert!(
        err.to_string().contains("too many"),
        "refusal must name the count cap, got: {err}"
    );

    // Byte cap: 65 references to one 1 KiB string — ~65 KiB of
    // Rust copies from ~1 KiB of Lua string data.
    let lua = runtime();
    lua.load_str(
        "function validate_order(_, _, _) local s = string.rep('x', 1024) \
         local t = {} for i = 1, 65 do t[i] = s end return t end",
    )
    .unwrap();
    let err = lua
        .validate_order(&[], 0, "USD")
        .expect_err("an over-bytes error list must refuse, not copy");
    assert!(
        err.to_string().contains("exceed"),
        "refusal must name the byte cap, got: {err}"
    );

    // Exactly at both caps is legitimate and must still pass:
    // 128 entries, and 64 x 1 KiB = 64 KiB in total.
    let lua = runtime();
    lua.load_str(
        "function validate_order(_, _, _) local t = {} \
         for i = 1, 128 do t[i] = 'no' end return t end",
    )
    .unwrap();
    assert_eq!(lua.validate_order(&[], 0, "USD").unwrap().len(), 128);

    let lua = runtime();
    lua.load_str(
        "function validate_order(_, _, _) local s = string.rep('x', 1024) \
         local t = {} for i = 1, 64 do t[i] = s end return t end",
    )
    .unwrap();
    let errors = lua.validate_order(&[], 0, "USD").unwrap();
    assert_eq!(errors.len(), 64);
    assert_eq!(errors.iter().map(|e| e.len()).sum::<usize>(), 64 * 1024);
}

// ── Script-file doors refuse oversized / non-regular files ─────────

/// Write `contents` to a unique temp script file and return its path.
fn write_temp_script(name: &str, contents: &[u8]) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("kasirmu-lua-{name}-{}", std::process::id()));
    std::fs::write(&path, contents).unwrap();
    path
}

/// A validate hook padded with a comment to exactly `total` bytes.
fn padded_hook_script(total: usize) -> Vec<u8> {
    let hook = "function validate_order(_, _, _) return { 'padded' } end\n";
    let mut script = hook.to_string();
    script.push_str("--");
    script.push_str(&"x".repeat(total - hook.len() - 2));
    assert_eq!(script.len(), total);
    script.into_bytes()
}

/// The plugin loader caps script files at 1 MiB
/// (`loader::MAX_SCRIPT_FILE_SIZE`), but this crate's own file doors
/// used an unbounded `read_to_string`: a multi-gigabyte `.lua` file
/// was allocated whole on the host before the VM memory cap could
/// say anything. The cap belongs at this boundary too, and the
/// refusal must happen before any of the script executes.
#[test]
fn load_file_refuses_oversized_script_before_executing_it() {
    let lua = runtime();
    let path = write_temp_script("oversized.lua", &padded_hook_script(1024 * 1024 + 1));
    let result = lua.load_file(&path);
    let _ = std::fs::remove_file(&path);
    let err = result.expect_err("an oversized script file must refuse to load");
    assert!(
        matches!(err, LuaError::Load(_)),
        "oversized refusal must be a Load error, got: {err}"
    );
    assert!(
        err.to_string().contains("maximum script file size"),
        "refusal must name the size cap, got: {err}"
    );
    assert!(
        lua.validate_order(&[], 0, "USD").unwrap().is_empty(),
        "no hook from an oversized script may stay live"
    );
}

/// Exactly at the 1 MiB cap is legitimate and must still load —
/// guards the boundary against an off-by-one tightening.
#[test]
fn load_file_accepts_script_exactly_at_the_size_cap() {
    let lua = runtime();
    let path = write_temp_script("at-cap.lua", &padded_hook_script(1024 * 1024));
    let result = lua.load_file(&path);
    let _ = std::fs::remove_file(&path);
    result.expect("a script exactly at the size cap must load");
    assert_eq!(
        lua.validate_order(&[], 0, "USD").unwrap(),
        vec!["padded".to_string()]
    );
}

/// The file doors cap a script at 1 MiB, but the string doors
/// accepted a source of any size: compilation is one
/// uninterruptible C parse the counting hook never observes, so
/// an oversized source burned parse time (and parser allocation)
/// far past the 2 s load deadline before the first instruction
/// could be budgeted. The plugin loader caps its reads at the
/// same bound, so no legitimate script is refused; the cap
/// belongs at this boundary too, before anything executes.
#[test]
fn load_str_refuses_oversized_script_before_executing_it() {
    let lua = runtime();
    let code = String::from_utf8(padded_hook_script(1024 * 1024 + 1)).unwrap();
    let err = lua
        .load_str(&code)
        .expect_err("an oversized script string must refuse to load");
    assert!(
        matches!(err, LuaError::Load(_)),
        "oversized refusal must be a Load error, got: {err}"
    );
    assert!(
        err.to_string().contains("maximum script size"),
        "refusal must name the size cap, got: {err}"
    );
    assert!(
        lua.validate_order(&[], 0, "USD").unwrap().is_empty(),
        "no hook from an oversized script may stay live"
    );
}

/// The per-plugin env string door is the production plugin path
/// (`load_str_in_env` over the loader's buffer), so it carries
/// the same cap; the refusal leaves neither the env nor the
/// shared globals with a live hook.
#[test]
fn load_str_in_env_refuses_oversized_script_before_executing_it() {
    let lua = runtime();
    let env = plugin_env(&lua);
    let code = String::from_utf8(padded_hook_script(1024 * 1024 + 1)).unwrap();
    let err = lua
        .load_str_in_env(&code, &env)
        .expect_err("an oversized script string must refuse to load into an env");
    assert!(
        matches!(err, LuaError::Load(_)),
        "oversized refusal must be a Load error, got: {err}"
    );
    assert!(
        err.to_string().contains("maximum script size"),
        "refusal must name the size cap, got: {err}"
    );
    assert!(
        matches!(
            env.raw_get::<mlua::Value>("validate_order").unwrap(),
            mlua::Value::Nil
        ),
        "no hook may stay live in the env behind the refusal"
    );
    assert!(
        lua.validate_order(&[], 0, "USD").unwrap().is_empty(),
        "nothing may leak into the shared globals behind the refusal"
    );
}

/// Exactly at the 1 MiB cap is legitimate through both string
/// doors and must still load — guards the boundary against an
/// off-by-one tightening.
#[test]
fn load_str_accepts_script_exactly_at_the_size_cap() {
    let code = String::from_utf8(padded_hook_script(1024 * 1024)).unwrap();

    let lua = runtime();
    lua.load_str(&code)
        .expect("a script exactly at the size cap must load");
    assert_eq!(
        lua.validate_order(&[], 0, "USD").unwrap(),
        vec!["padded".to_string()]
    );

    let lua = runtime();
    let env = plugin_env(&lua);
    lua.load_str_in_env(&code, &env)
        .expect("a script exactly at the size cap must load into an env");
    assert_eq!(
        lua.validate_order_in_env(&env, &[], 0, "USD").unwrap(),
        vec!["padded".to_string()]
    );
}

/// The per-plugin env door shares the same file read, so it shares
/// the cap; the refusal leaves neither the env nor the shared
/// globals with a live hook.
#[test]
fn load_file_in_env_refuses_oversized_script() {
    let lua = runtime();
    let env = plugin_env(&lua);
    let path = write_temp_script("oversized-env.lua", &padded_hook_script(1024 * 1024 + 1));
    let result = lua.load_file_in_env(&path, &env);
    let _ = std::fs::remove_file(&path);
    let err = result.expect_err("an oversized script file must refuse to load into an env");
    assert!(
        matches!(err, LuaError::Load(_)),
        "oversized refusal must be a Load error, got: {err}"
    );
    assert!(
        matches!(
            env.raw_get::<mlua::Value>("validate_order").unwrap(),
            mlua::Value::Nil
        ),
        "no hook may stay live in the env behind the refusal"
    );
    assert!(
        lua.validate_order(&[], 0, "USD").unwrap().is_empty(),
        "nothing may leak into the shared globals behind the refusal"
    );
}

/// `load_dir` inherits the cap through `load_file`, and its
/// all-or-nothing contract holds: an oversized later file rolls
/// back the hooks an earlier file defined.
#[test]
fn load_dir_refuses_oversized_file_and_loads_nothing() {
    let lua = runtime();
    let dir =
        std::env::temp_dir().join(format!("kasirmu-lua-oversized-dir-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("a.lua"),
        "function validate_order(_, _, _) return { 'from a' } end",
    )
    .unwrap();
    std::fs::write(dir.join("b.lua"), padded_hook_script(1024 * 1024 + 1)).unwrap();
    let result = lua.load_dir(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    let err = result.expect_err("load_dir must refuse an oversized member file");
    assert!(
        matches!(err, LuaError::Load(_)),
        "oversized refusal must be a Load error, got: {err}"
    );
    assert!(
        lua.validate_order(&[], 0, "USD").unwrap().is_empty(),
        "the earlier file's hook must be rolled back behind the refusal"
    );
}

/// Non-regular and non-UTF-8 script files refuse as `Load` errors:
/// a directory path is not a script, and invalid UTF-8 must not be
/// lossy-decoded into something executable.
#[test]
fn load_file_refuses_non_regular_and_non_utf8_files() {
    let lua = runtime();
    let err = lua
        .load_file(std::env::temp_dir())
        .expect_err("a directory is not a script file");
    assert!(
        matches!(err, LuaError::Load(_)),
        "non-regular refusal must be a Load error, got: {err}"
    );
    assert!(
        err.to_string().contains("not a regular file"),
        "refusal must name the regular-file rule, got: {err}"
    );

    let path = write_temp_script(
        "non-utf8.lua",
        b"function validate_order() return { '\xff' } end",
    );
    let result = lua.load_file(&path);
    let _ = std::fs::remove_file(&path);
    let err = result.expect_err("a non-UTF-8 script file must refuse to load");
    assert!(
        matches!(err, LuaError::Load(_)),
        "non-UTF-8 refusal must be a Load error, got: {err}"
    );
    assert!(
        lua.validate_order(&[], 0, "USD").unwrap().is_empty(),
        "no hook from a non-UTF-8 script may stay live"
    );
}

/// A FIFO named like a script must refuse immediately, not block
/// the load forever waiting for a writer — through `load_file`
/// directly and as a `load_dir` member.
#[cfg(unix)]
#[test]
fn load_file_refuses_fifo_without_blocking() {
    let lua = runtime();
    let path = std::env::temp_dir().join(format!("kasirmu-lua-fifo-{}.lua", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let made = std::process::Command::new("mkfifo")
        .arg(&path)
        .status()
        .unwrap();
    assert!(made.success(), "mkfifo must succeed for this test");
    let result = lua.load_file(&path);
    let _ = std::fs::remove_file(&path);
    let err = result.expect_err("a FIFO is not a script file");
    assert!(
        matches!(err, LuaError::Load(_)),
        "FIFO refusal must be a Load error, got: {err}"
    );
    assert!(
        err.to_string().contains("not a regular file"),
        "refusal must name the regular-file rule, got: {err}"
    );
}

/// A FIFO swapped in between `read_script_file`'s metadata check
/// and its open must refuse, not block in `open` waiting for a
/// writer: the pre-open check only sees the regular file that was
/// there a moment earlier, and the load hangs before any budget
/// guard runs, through `load_file`, `load_file_in_env`, and
/// `load_dir` alike. The swap is a race no fixture can schedule,
/// so this drives the open door plus the opened-handle read
/// directly on a FIFO (and a symlink to one) on a thread with a
/// receive timeout: a blocking open fails bounded instead of
/// hanging the suite. A regular file must still read through the
/// same doors.
#[cfg(unix)]
#[test]
fn open_script_file_refuses_fifo_swapped_in_after_metadata_check() {
    let dir = std::env::temp_dir().join(format!("kasirmu-lua-fifo-swap-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let fifo = dir.join("pipe.lua");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap();
    assert!(made.success(), "mkfifo must succeed for this test");
    let link = dir.join("link.lua");
    std::os::unix::fs::symlink(&fifo, &link).unwrap();

    for input in [fifo, link] {
        let (tx, rx) = std::sync::mpsc::channel();
        let threaded = input.clone();
        std::thread::spawn(move || {
            let result = open_script_file(&threaded)
                .and_then(|file| read_opened_script_file(&threaded, file))
                .map_err(|err| err.to_string());
            let _ = tx.send(result);
        });
        let result = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap_or_else(|_| {
                panic!(
                    "opening {input:?} did not return within 5s \u{2014} it is blocked on the FIFO"
                )
            });
        let rendered =
            result.expect_err("a FIFO swapped in after the metadata check is not a script");
        assert!(
            rendered.contains("not a regular file"),
            "{input:?}: refusal must name the regular-file rule, got: {rendered}"
        );
    }

    let regular = dir.join("real.lua");
    std::fs::write(&regular, "function validate_order() return {} end").unwrap();
    let code = read_opened_script_file(&regular, open_script_file(&regular).unwrap()).unwrap();
    assert_eq!(code, "function validate_order() return {} end");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `print`/`warn` are ungated output channels: `oz.log` requires the
/// `log:write` permission, so a plugin without it must not reach
/// stdout/stderr through the base globals either — neither directly
/// nor through a plugin env chaining to those globals. Output is
/// also unbounded spam the instruction budget barely throttles
/// (one call can emit a multi-MiB string).
#[test]
fn sandbox_blocks_print_and_warn_output_channels() {
    let lua = runtime();
    let globals = lua.lua.globals();
    for name in ["print", "warn"] {
        let val: mlua::Value = globals.get(name).unwrap();
        assert!(
            matches!(val, mlua::Value::Nil),
            "output global {name} should be nil in the sandbox"
        );
        let call = lua.load_str(&format!("{name}(\"spam\")"));
        assert!(call.is_err(), "calling {name} should refuse");
    }
    // A plugin env resolves libraries through the globals chain, so
    // the removal must hold there too, not just at the top level.
    let env = plugin_env(&lua);
    let via_env = lua.load_str_in_env(
        "assert(print == nil and warn == nil, \"output channel reachable via env\")",
        &env,
    );
    assert!(
        via_env.is_ok(),
        "print/warn must stay nil inside a plugin env: {via_env:?}"
    );
}

/// LUA-PATTERN-BACKTRACKING-DOS-01: pattern matching is one C call
/// the instruction hook and the wall-clock deadline cannot
/// interrupt mid-call, so nested quantifiers over a failing subject
/// backtrack exponentially and freeze checkout despite the
/// 250 ms / 100K-instruction budgets (measured pre-fix: n=20 about
/// a second, n=28 about 23 s, n around 40 hours). The sandbox must
/// refuse a pattern/subject pair whose estimated matcher work is
/// over budget, for every pattern door — `string.find`/`match`/
/// `gmatch`/`gsub` and method syntax, which resolves through the
/// same table. The subject here is deliberately small enough that
/// the pre-fix call finishes in about a second (bounded Red), yet
/// far over any defensible work budget.
#[test]
fn sandbox_refuses_exponential_pattern_backtracking() {
    let lua = runtime();
    let evil = "local s = string.rep('a', 20) \
                local p = '^' .. string.rep('.*', 8) .. 'x' ";
    for call in [
        "return string.find(s, p)",
        "return string.match(s, p)",
        "return s:match(p)",
        "for _ in string.gmatch(s, p) do end",
        "return string.gsub(s, p, 'y')",
    ] {
        let started = std::time::Instant::now();
        let result = lua.load_str(&format!("{evil} {call}"));
        assert!(
            result.is_err(),
            "exponential pattern via `{call}` must refuse, got {result:?}"
        );
        assert!(
            started.elapsed() < std::time::Duration::from_secs(2),
            "refusal via `{call}` must be prompt, took {:?}",
            started.elapsed()
        );
    }
    // The refusal is an ordinary catchable Lua error, so a plugin
    // can fall back instead of losing the whole hook.
    let fallback = lua.load_str(
        "local s = string.rep('a', 20) \
         local p = '^' .. string.rep('.*', 8) .. 'x' \
         local ok = pcall(string.match, s, p) \
         assert(ok == false, 'pcall must observe the refusal')",
    );
    assert!(
        fallback.is_ok(),
        "refusal must be pcall-catchable: {fallback:?}"
    );
}

/// The guard must not take away the documented plugin pattern API:
/// anchored prefix matches (the shipped examples), captures,
/// plain find, `gsub` with a function replacement, and `gmatch`
/// iteration all keep working, including a plain find whose
/// pattern text would be exponential if it were a pattern.
#[test]
fn sandbox_keeps_legitimate_pattern_use_working() {
    let lua = runtime();
    let result = lua.load_str(
        "assert(('CIG-001'):match('^CIG') == 'CIG') \
         assert(('FOOD-001'):match('^FOOD%-') == 'FOOD-') \
         local a, b = ('2026-12'):match('^(%d+)%-(%d+)$') \
         assert(a == '2026' and b == '12') \
         assert(('  hello  '):match('^%s*(.-)%s*$') == 'hello') \
         local i, j = string.find('hello world', 'o w', 1, true) \
         assert(i == 5 and j == 7) \
         local s = string.rep('a', 40) \
         local p = '^' .. string.rep('.*', 8) .. 'x' \
         assert(string.find(s, p, 1, true) == nil) \
         assert(string.gsub('a  b   c', '%s+', ' ') == 'a b c') \
         assert(string.gsub('a1 b2', '%d', function(d) \
           return tostring(tonumber(d) + 1) end) == 'a2 b3') \
         local words = {} \
         for w in string.gmatch('one two three', '%w+') do \
           words[#words + 1] = w \
         end \
         assert(#words == 3 and words[2] == 'two')",
    );
    assert!(
        result.is_ok(),
        "legitimate pattern use must work: {result:?}"
    );
}

/// Repeated individually-admitted pattern calls must not outrun
/// the hook deadline: the counting hook only fires every 10
/// instructions, so a loop of C calls could otherwise run far
/// past the budget before any check. The pattern door itself
/// checks the deadline before delegating. A zero hook budget
/// makes the first pattern call already past deadline, while the
/// few instructions before it never trip the counting hook.
#[test]
fn pattern_calls_check_the_hook_deadline_before_running() {
    let lua = LuaRuntime::with_hook_budget(std::time::Duration::ZERO).unwrap();
    lua.load_str(
        "function validate_order(lines, total_minor, currency) \
           local m = string.match('CIG-001', '^CIG') \
           if m then return {} end \
           return {} \
         end",
    )
    .unwrap();
    let result = lua.validate_order(&[], 0, "USD");
    assert!(
        result.is_err(),
        "a pattern call past the hook deadline must abort, got {result:?}"
    );
}

/// Estimator pins: quantifier characters that are literals (inside
/// a `[...]` set, or `%`-escaped) must not inflate the estimate —
/// otherwise ordinary patterns like `^[%*%+%-]+$` would refuse —
/// while back-references and balanced matches, which each scan or
/// compare a subject span, must count. Plain find pays only the
/// literal scan term whatever the pattern text contains.
#[test]
fn pattern_work_estimate_counts_only_real_quantifiers() {
    // Anchored, one real quantifier over a set of literal `*+-`:
    // work is (20 + 1)^1 plus the pattern-length scan term.
    assert_eq!(pattern_work_estimate(20, br"^[%*%+%-]+$", false), 21 + 11);
    // Escaped quantifier characters are literals: no quantifier,
    // anchored, so only the scan term.
    assert_eq!(pattern_work_estimate(20, br"^%*%+", false), 1 + 5);
    // `%b()` adds one subject factor; a quantified capture plus
    // its back-reference adds two: (20 + 1)^2 plus scan.
    assert_eq!(pattern_work_estimate(20, br"^%b()", false), 21 + 5);
    assert_eq!(pattern_work_estimate(20, br"^(a*)%1$", false), 21 * 21 + 8);
    // Plain find: literal scan only, even for exponential text.
    assert_eq!(
        pattern_work_estimate(40, br"^.*.*.*.*.*.*.*.*x", true),
        41 + 40 * 18
    );
    // The exponential shape estimates far over budget.
    assert!(pattern_work_estimate(20, br"^.*.*.*.*.*.*.*.*x", false) > MAX_PATTERN_WORK);
}

/// Estimator pins for the set-skipping arms: a frontier pattern
/// counts one subject factor and its set is skipped whole, a `]`
/// right after `[` or `[^` is a literal member rather than the
/// closer, and a `%` escape inside a set never closes it — each
/// shape must estimate as the single anchored scan it is, not as
/// the quantifiers its literal members resemble.
#[test]
fn pattern_work_estimate_skips_frontier_and_set_literals() {
    // Frontier: one quantified item, anchored.
    assert_eq!(pattern_work_estimate(20, br"^%f[%w]abc", false), 21 + 10);
    // `]` as first set member, then a real quantifier after the set.
    assert_eq!(pattern_work_estimate(20, br"^[]*]+$", false), 21 + 7);
    // Negated set with literal `]` first and an escaped member.
    assert_eq!(pattern_work_estimate(20, br"^[^]%]a]+$", false), 21 + 10);
    // A set with no closing bracket estimates without panicking;
    // the real matcher refuses it as malformed.
    assert_eq!(pattern_work_estimate(20, br"^[abc", false), 1 + 5);
}

/// The pattern doors coerce numeric subjects and patterns exactly
/// as the string library does: the guard must measure the coerced
/// spelling, not refuse or misjudge the call.
#[test]
fn pattern_doors_coerce_numeric_subjects_and_patterns() {
    let lua = runtime();
    let result = lua.load_str(
        "assert(string.match(12345, 234) == '234') \
         assert(string.match(12.5, '2%.5') == '2.5') \
         local i, j = string.find(98765, 876) \
         assert(i == 2 and j == 4) \
         assert(string.gsub(111, 1, 'x') == 'xxx')",
    );
    assert!(
        result.is_ok(),
        "numeric pattern coercion must work: {result:?}"
    );
}

/// Sort elements carrying metatables: a Lua `__lt` is a legitimate
/// comparison and sorts; a metatable without `__lt` leaves the
/// default comparison to refuse the table elements itself, which
/// the guard must not pre-empt or mask.
#[test]
fn sort_guard_admits_lua_lt_and_delegates_missing_lt() {
    let lua = runtime();
    let result = lua.load_str(
        "local mt = {__lt = function(a, b) return a.v < b.v end} \
         local t = {setmetatable({v = 3}, mt), setmetatable({v = 1}, mt), \
                    setmetatable({v = 2}, mt)} \
         table.sort(t) \
         assert(t[1].v == 1 and t[2].v == 2 and t[3].v == 3) \
         local bare = {setmetatable({v = 1}, {}), setmetatable({v = 2}, {})} \
         local ok = pcall(table.sort, bare) \
         assert(not ok)",
    );
    assert!(
        result.is_ok(),
        "element metatable sort shapes must behave: {result:?}"
    );
}

/// A number sort carries no string bytes, so its budget is the
/// comparison count alone: a table doubled past the comparison
/// ceiling by `table.move` must refuse before the C loop runs,
/// catchably, even though every element is a plain number.
#[test]
fn sort_guard_refuses_number_sort_past_comparison_budget() {
    let lua = runtime();
    let result = lua.load_str(
        "local t = {1} \
         for _ = 1, 17 do table.move(t, 1, #t, #t + 1) end \
         local ok, err = pcall(table.sort, t) \
         assert(not ok) \
         assert(tostring(err):find('sorting refused', 1, true))",
    );
    assert!(
        result.is_ok(),
        "oversized number sort must refuse catchably: {result:?}"
    );
}

/// `table.move` indices the library accepts as integers include
/// integral floats; a fractional index delegates so the real
/// function raises its own type error.
#[test]
fn move_guard_accepts_integral_float_indices() {
    let lua = runtime();
    let result = lua.load_str(
        "local t = {'a', 'b', 'c'} \
         table.move(t, 1.0, 2.0, 3.0) \
         assert(t[3] == 'a' and t[4] == 'b') \
         local ok = pcall(table.move, t, 1.5, 2, 3) \
         assert(not ok)",
    );
    assert!(
        result.is_ok(),
        "integral float move indices must work: {result:?}"
    );
}

/// Twin of LUA-PATTERN-BACKTRACKING-DOS-01: `table.sort` with the
/// default comparison is one C call executing no Lua instructions,
/// so neither the instruction hook nor the deadline can interrupt
/// it. Its cost is comparisons times per-comparison cost, and a
/// string comparison memcmps up to the common prefix — two strings
/// sharing a 1 MB prefix, alternated through a 4096-entry table
/// built by `table.move` doubling (few instructions, inside the
/// memory cap), measured about 2.3 s in one call pre-fix, and
/// scales with both table size and prefix length. The sandbox
/// must refuse a sort whose estimated comparison work is over
/// budget, as a catchable Lua error.
#[test]
fn sandbox_refuses_sort_with_expensive_string_comparisons() {
    let lua = runtime();
    let started = std::time::Instant::now();
    let result = lua.load_str(
        "local a = string.rep(\"a\", 1000000) .. \"a\" \
         local b = string.rep(\"a\", 1000000) .. \"b\" \
         local t = {b, a} \
         for _ = 1, 11 do table.move(t, 1, #t, #t + 1) end \
         table.sort(t)",
    );
    let err = result.expect_err("expensive sort must refuse");
    assert!(
        err.to_string().contains("sorting refused"),
        "refusal must name itself, got: {err}"
    );
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "refusal must be prompt, took {:?}",
        started.elapsed()
    );
    // Catchable, so a plugin can fall back instead of losing the hook.
    let fallback = lua.load_str(
        "local a = string.rep(\"a\", 1000000) .. \"a\" \
         local b = string.rep(\"a\", 1000000) .. \"b\" \
         local t = {b, a} \
         for _ = 1, 11 do table.move(t, 1, #t, #t + 1) end \
         local ok = pcall(table.sort, t) \
         assert(ok == false, \"pcall must observe the refusal\")",
    );
    assert!(
        fallback.is_ok(),
        "refusal must be pcall-catchable: {fallback:?}"
    );
}

/// The estimate is only honest for a plain array compared by Lua
/// code or by cheap C comparisons. A metatable can lie about
/// length and elements between the guard scan and the sort
/// (stateful `__len`/`__index`), and a C comparator or C `__lt`
/// runs per comparison with no Lua instructions for the hook to
/// count — each is a bypass of the work estimate, so each refuses
/// as a catchable error instead of sorting.
#[test]
fn sandbox_refuses_sort_estimate_bypasses() {
    let lua = runtime();
    for (name, script) in [
        (
            "metatable array",
            "local t = setmetatable({3, 1, 2}, {}) table.sort(t)",
        ),
        (
            "C comparator",
            "local t = {3, 1, 2} table.sort(t, string.format)",
        ),
        (
            "callable-table comparator",
            "local t = {3, 1, 2} \
             table.sort(t, setmetatable({}, {__call = function(_, a, b) return a < b end}))",
        ),
        (
            "C __lt element",
            "local mt = {__lt = string.format} \
             local t = {setmetatable({}, mt), setmetatable({}, mt)} \
             table.sort(t)",
        ),
    ] {
        let result = lua.load_str(script);
        let err = result.expect_err(&format!("{name} sort must refuse"));
        assert!(
            err.to_string().contains("sorting refused"),
            "{name} refusal must name itself, got: {err}"
        );
    }
}

/// Ordinary sorting keeps working: numbers, short strings, a Lua
/// comparator, Lua `__lt` elements, empty and single-element
/// arrays, and a few long strings (small table, so the estimated
/// comparison work is inside budget).
#[test]
fn sandbox_keeps_legitimate_sort_working() {
    let lua = runtime();
    let result = lua.load_str(
        "local n = {5, 3, 9, 1} table.sort(n) \
         assert(n[1] == 1 and n[4] == 9) \
         local s = {\"pear\", \"apple\", \"fig\"} table.sort(s) \
         assert(s[1] == \"apple\" and s[3] == \"pear\") \
         table.sort(s, function(a, b) return a > b end) \
         assert(s[1] == \"pear\") \
         local mt = {__lt = function(a, b) return a.v < b.v end} \
         local o = {setmetatable({v = 2}, mt), setmetatable({v = 1}, mt)} \
         table.sort(o) assert(o[1].v == 1) \
         table.sort({}) table.sort({42}) \
         local a = string.rep(\"a\", 100000) .. \"b\" \
         local b = string.rep(\"a\", 100000) .. \"a\" \
         local t = {a, b} table.sort(t) assert(t[1] == b)",
    );
    assert!(result.is_ok(), "legitimate sort use must work: {result:?}");
}

/// The sort guard's own element scan is uninterruptible Rust work:
/// it runs after the deadline check at the door and no hook fires
/// inside it. An array large enough that the estimate floor alone
/// (zero-length strings, no `__lt` charge) already exceeds the
/// budget is refused no matter what the scan would find, so
/// scanning every element first only burns time past the hook
/// deadline -- measured about 700 ms of scan for 524288 references
/// to one metatable-bearing table (a `raw_get`, a metatable lookup,
/// and an `__lt` lookup per element) against a 250 ms hook budget,
/// for a refusal that was certain from the length alone. The
/// refusal must be decided from the length before the scan, and
/// stay catchable so the hook can fall back.
#[test]
fn sandbox_refuses_oversized_sort_without_scanning_every_element() {
    let lua = runtime();
    lua.load_str(
        "local e = setmetatable({}, {__lt = function(a, b) return false end}) \
         local t = {e} \
         for _ = 1, 19 do table.move(t, 1, #t, #t + 1) end \
         big = t \
         function validate_order(lines, total_minor, currency) \
           local ok = pcall(table.sort, big) \
           assert(ok == false) \
           return {} \
         end",
    )
    .unwrap();
    let started = std::time::Instant::now();
    let result = lua.validate_order(&[], 0, "USD");
    assert!(
        result.is_ok(),
        "the caught refusal must let the hook fall back: {result:?}"
    );
    assert!(
        started.elapsed() < HOOK_BUDGET,
        "oversized sort refusal must land inside the hook budget, took {:?}",
        started.elapsed()
    );

    // The same early exit one arm down: 65536 elements pass the
    // length floor, but the first Lua `__lt` already charges the
    // memory cap per comparison, so the refusal is certain at the
    // first element and the remaining scan must not run either.
    let lua = LuaRuntime::with_hook_budget(std::time::Duration::from_millis(50)).unwrap();
    lua.load_str(
        "local e = setmetatable({}, {__lt = function(a, b) return false end}) \
         local t = {e} \
         for _ = 1, 16 do table.move(t, 1, #t, #t + 1) end \
         big = t \
         function validate_order(lines, total_minor, currency) \
           local ok = pcall(table.sort, big) \
           assert(ok == false) \
           return {} \
         end",
    )
    .unwrap();
    let started = std::time::Instant::now();
    let result = lua.validate_order(&[], 0, "USD");
    assert!(
        result.is_ok(),
        "the caught __lt refusal must let the hook fall back: {result:?}"
    );
    assert!(
        started.elapsed() < std::time::Duration::from_millis(50),
        "__lt sort refusal must land inside the hook budget, took {:?}",
        started.elapsed()
    );
}

/// Like the pattern door, the sort door checks the invocation
/// deadline before delegating: a sort is one C call, so a hook
/// already past its deadline must abort instead of starting it.
/// A zero hook budget makes the first sort already past deadline,
/// while the few instructions before it never trip the hook.
#[test]
fn sort_calls_check_the_hook_deadline_before_running() {
    let lua = LuaRuntime::with_hook_budget(std::time::Duration::ZERO).unwrap();
    lua.load_str(
        "function validate_order(lines, total_minor, currency) \
           local t = {3, 1, 2} table.sort(t) return {} \
         end",
    )
    .unwrap();
    let result = lua.validate_order(&[], 0, "USD");
    assert!(
        result.is_err(),
        "a sort past the hook deadline must abort, got {result:?}"
    );
}

/// Estimator pins: work is comparisons (`n * ceil(log2 n)`) times
/// per-comparison cost (a fixed overhead plus the longest string
/// element, whose common prefix a comparison may memcmp). The
/// measured 4096-entry / 1 MB-prefix shape estimates far over
/// budget; a 10k-entry SKU sort estimates far under it.
#[test]
fn sort_work_estimate_scales_with_comparisons_and_string_length() {
    assert_eq!(sort_work_estimate(0, 100), 0);
    assert_eq!(sort_work_estimate(1, 100), 0);
    // 8 * 3 comparisons, overhead 256 + 10 string bytes.
    assert_eq!(sort_work_estimate(8, 10), 24 * 266);
    assert!(sort_work_estimate(4096, 1_000_001) > MAX_SORT_WORK);
    assert!(sort_work_estimate(10_000, 20) < MAX_SORT_WORK);
}

/// The remaining expensive stdlib C calls are linear in an
/// output the 10 MiB memory cap bounds (`string.format` width and
/// precision are capped by Lua itself, `string.rep` and
/// `table.concat` by the memory limit), so no single call can
/// freeze checkout the way pattern matching or sort could. But
/// repeated calls can outrun the deadline between counting-hook
/// firings: measured, a zero-budget hook looping
/// `string.rep("x", 1000000)` ran about 300 ms and
/// `string.format` over a 1 MB format string about 165 ms before
/// the hook noticed. Like the pattern and sort doors, these
/// doors check the invocation deadline before delegating, so the
/// overshoot is one call. A zero hook budget makes the first
/// call already past deadline, while the few instructions before
/// it never trip the counting hook.
#[test]
fn expensive_stdlib_calls_check_the_hook_deadline_before_running() {
    for (name, call) in [
        ("string.format", "local s = string.format(\"%d\", 42)"),
        ("string.rep", "local s = string.rep(\"x\", 10)"),
        ("method rep", "local s = (\"x\"):rep(10)"),
        ("table.concat", "local s = table.concat({\"a\", \"b\"})"),
    ] {
        let lua = LuaRuntime::with_hook_budget(std::time::Duration::ZERO).unwrap();
        lua.load_str(&format!(
            "function validate_order(lines, total_minor, currency) \
               {call} return {{}} \
             end"
        ))
        .unwrap();
        let result = lua.validate_order(&[], 0, "USD");
        assert!(
            result.is_err(),
            "a {name} call past the hook deadline must abort, got {result:?}"
        );
    }
    // Ordinary use is unaffected inside budget.
    let lua = runtime();
    let result = lua.load_str(
        "assert(string.format(\"%s-%03d\", \"SKU\", 7) == \"SKU-007\") \
         assert(string.rep(\"ab\", 3) == \"ababab\") \
         assert((\"x\"):rep(3) == \"xxx\") \
         assert(table.concat({\"a\", \"b\"}, \"-\") == \"a-b\")",
    );
    assert!(
        result.is_ok(),
        "legitimate format/rep/concat use must work: {result:?}"
    );
}

/// The deadline doors must cover every stdlib C call whose cost
/// scales with a plugin-controlled input size, not only the
/// constructors guarded first (`string.format`/`rep`,
/// `table.concat`). The counting hook fires every 10
/// instructions, so a loop of unguarded C calls runs far past the
/// hook deadline before any check: measured with a zero hook
/// budget, a loop of `os.date` over a 100 KB format string ran
/// about 2.1 s past the deadline, `utf8.len` over a 1 MB string
/// about 550 ms, and `string.upper`/`lower`/`reverse`,
/// `string.unpack`, and `table.insert`/`remove` at the head of a
/// 128K-entry table each about 200-290 ms — the same overshoot
/// class the format/rep/concat doors already close. Each door
/// below checks the invocation deadline before delegating, so
/// the overshoot is the single call in flight. A zero hook
/// budget makes the first call already past deadline, while the
/// few instructions before it never trip the counting hook.
#[test]
fn size_scaled_stdlib_calls_check_the_hook_deadline_before_running() {
    for (name, call) in [
        ("string.upper", "local s = string.upper('abc')"),
        ("method upper", "local s = ('abc'):upper()"),
        ("string.lower", "local s = string.lower('ABC')"),
        ("string.reverse", "local s = string.reverse('abc')"),
        ("string.sub", "local s = string.sub('abc', 2)"),
        ("string.byte", "local b = string.byte('abc', 1, 3)"),
        ("string.pack", "local s = string.pack('b', 1)"),
        ("string.packsize", "local n = string.packsize('b')"),
        ("string.unpack", "local b = string.unpack('b', '\\1')"),
        ("table.insert", "local t = {1} table.insert(t, 1, 0)"),
        ("table.remove", "local t = {1} local v = table.remove(t, 1)"),
        ("table.unpack", "local v = table.unpack({1, 2})"),
        ("utf8.len", "local n = utf8.len('abc')"),
        ("utf8.codepoint", "local c = utf8.codepoint('abc', 1, 3)"),
        ("utf8.offset", "local p = utf8.offset('abc', 2)"),
        ("os.date", "local s = os.date('!%Y', 0)"),
    ] {
        let lua = LuaRuntime::with_hook_budget(std::time::Duration::ZERO).unwrap();
        lua.load_str(&format!(
            "function validate_order(lines, total_minor, currency) \
               {call} return {{}} \
             end"
        ))
        .unwrap();
        let result = lua.validate_order(&[], 0, "USD");
        assert!(
            result.is_err(),
            "a {name} call past the hook deadline must abort, got {result:?}"
        );
    }
    // Ordinary use is unaffected inside budget, including
    // multi-return doors and a guarded function passed as a
    // `gsub` replacement.
    let lua = runtime();
    let result = lua.load_str(
        "assert(string.upper('aBc') == 'ABC') \
         assert(('aBc'):lower() == 'abc') \
         assert(string.reverse('abc') == 'cba') \
         assert(string.sub('abc', 2) == 'bc') \
         local b1, b2, b3 = string.byte('abc', 1, 3) \
         assert(b1 == 97 and b2 == 98 and b3 == 99) \
         assert(string.pack('b', 65) == 'A') \
         assert(string.packsize('b') == 1) \
         local v, pos = string.unpack('b', 'A') \
         assert(v == 65 and pos == 2) \
         local t = {2, 3} table.insert(t, 1, 1) \
         assert(t[1] == 1 and table.remove(t, 1) == 1) \
         local u1, u2 = table.unpack(t) assert(u1 == 2 and u2 == 3) \
         assert(utf8.len('abc') == 3) \
         local c1, c2 = utf8.codepoint('ab', 1, 2) \
         assert(c1 == 97 and c2 == 98) \
         assert(utf8.offset('abc', 2) == 2) \
         assert(os.date('!%Y', 0) == '1970') \
         assert(string.gsub('ab', '.', string.upper) == 'AB')",
    );
    assert!(
        result.is_ok(),
        "legitimate size-scaled stdlib use must work: {result:?}"
    );
}

/// `table.move` is the other unbounded stdlib C loop: it copies
/// element by element in C, nils included, executing no Lua
/// instructions, and its range is an explicit argument no memory
/// cap bounds — measured about 310 ms moving 10M nils, so a
/// range around 1e9 freezes checkout for tens of seconds in one
/// call despite both budgets. The sandbox must refuse a move
/// whose range exceeds the budget as a catchable Lua error, and
/// check the invocation deadline before delegating like the
/// other expensive doors. The range here is large enough to be
/// far over any defensible budget yet finishes in well under a
/// second pre-fix (bounded Red).
#[test]
fn sandbox_refuses_table_move_with_huge_range() {
    let lua = runtime();
    let started = std::time::Instant::now();
    let result = lua.load_str("local t = {} table.move(t, 1, 10000000, 2)");
    let err = result.expect_err("huge-range move must refuse");
    assert!(
        err.to_string().contains("move refused"),
        "refusal must name itself, got: {err}"
    );
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "refusal must be prompt, took {:?}",
        started.elapsed()
    );
    // Ordinary moves keep working, including empty ranges and
    // moves between tables.
    let legit = lua.load_str(
        "local t = {1, 2, 3} table.move(t, 1, 3, 2) \
         assert(t[2] == 1 and t[4] == 3) \
         local u = {} table.move(t, 2, 4, 1, u) \
         assert(u[1] == 1 and u[3] == 3) \
         table.move(t, 5, 4, 1) \
         local big = {1} \
         for _ = 1, 10 do table.move(big, 1, #big, #big + 1) end \
         assert(#big == 1024)",
    );
    assert!(legit.is_ok(), "legitimate move use must work: {legit:?}");
    // Deadline door, like the other expensive stdlib calls.
    let lua = LuaRuntime::with_hook_budget(std::time::Duration::ZERO).unwrap();
    lua.load_str(
        "function validate_order(lines, total_minor, currency) \
           local t = {1, 2} table.move(t, 1, 2, 3) return {} \
         end",
    )
    .unwrap();
    let result = lua.validate_order(&[], 0, "USD");
    assert!(
        result.is_err(),
        "a move past the hook deadline must abort, got {result:?}"
    );
}

/// Fuzz-harness contract, shadow arm: a script may legitimately assign
/// to a removed global name (`io = 1`, `os = nil`). That shadows the
/// name with the script's own value; it grants no capability, so the
/// lua_sandbox fuzz target must not assert the name is still nil /
/// restricted after a SUCCESSFUL load (that assert false-crashes on
/// `io = 1`). The sound post-load invariant is the failed-load arm:
/// `load_str` is atomic, so a load that shadows and then errors must
/// restore the exact sandbox contract.
#[test]
fn shadowed_dangerous_globals_grant_no_capability_and_failed_load_restores_contract() {
    let lua = runtime();
    lua.load_str("io = 1").unwrap();
    assert!(matches!(
        lua.inner().globals().get::<mlua::Value>("io").unwrap(),
        mlua::Value::Integer(1)
    ));
    lua.load_str("os = nil").unwrap();
    assert!(matches!(
        lua.inner().globals().get::<mlua::Value>("os").unwrap(),
        mlua::Value::Nil
    ));

    // A fresh VM still starts from the real contract: shadowing in one
    // runtime neither leaks capability nor mutates the sandbox setup.
    let fresh = runtime();
    assert!(matches!(
        fresh.inner().globals().get::<mlua::Value>("io").unwrap(),
        mlua::Value::Nil
    ));

    // Failed load after shadowing: atomic restore must bring back the
    // restricted os table and nil dangerous globals.
    let lua = runtime();
    assert!(lua.load_str("io = 1 os = nil error('boom')").is_err());
    let globals = lua.inner().globals();
    for name in ["io", "require", "load", "print", "warn", "coroutine"] {
        assert!(
            matches!(globals.get::<mlua::Value>(name).unwrap(), mlua::Value::Nil),
            "dangerous global '{name}' must be restored to nil after a failed load"
        );
    }
    let os_table = match globals.get::<mlua::Value>("os").unwrap() {
        mlua::Value::Table(t) => t,
        other => panic!("os must be restored to the restricted table, got {other:?}"),
    };
    assert!(!matches!(
        os_table.get::<mlua::Value>("time").unwrap(),
        mlua::Value::Nil
    ));
    assert!(matches!(
        os_table.get::<mlua::Value>("execute").unwrap(),
        mlua::Value::Nil
    ));
}

// ── Mutation-hunt pins (Coding Agent #3, 2026-12-29) ────────────────
// Each pin below kills a mutant that survived the scoped suite:
// a boundary or arm the existing tests executed without asserting.

/// Frontier patterns, a `]`-first set, and `?` quantifiers each add
/// matcher work the estimate must count; a call estimating exactly
/// the budget is admitted, one step over refuses. A numeric subject
/// is measured as Lua coerces it (`1e308` -> `"1e+308"`, 6 bytes),
/// not as Rust formats the float (309 digits), which refused
/// legitimate pattern calls on number subjects.
#[test]
fn mutation_pin_pattern_estimate_frontier_set_optional_and_exact_budget() {
    // `%f[set]` counts one subject factor: 21 + 9 scan.
    assert_eq!(pattern_work_estimate(20, br"^%f[%a]%a", false), 21 + 9);
    // `[]*]` is a set of `]` and `*`; the `+` after it quantifies
    // the set: 21 + 7 scan.
    assert_eq!(pattern_work_estimate(20, br"^[]*]+$", false), 21 + 7);
    // Each `?` quantifies its item: 21^3 + 8 scan.
    assert_eq!(
        pattern_work_estimate(20, br"^a?b?c?$", false),
        21 * 21 * 21 + 8
    );
    // Exactly at budget admitted, one subject byte over refused:
    // anchored, one quantifier, work = (subject + 1) + 4.
    assert!(check_pattern_budget(3_999_995, br"^a*$", false).is_ok());
    assert!(check_pattern_budget(3_999_996, br"^a*$", false).is_err());

    let lua = runtime();
    let result = lua.load_str("assert(string.match(1e308, '^.*.*.*x') == nil)");
    assert!(
        result.is_ok(),
        "numeric subject must be measured as Lua coerces it: {result:?}"
    );
}

/// A two-element sort has real comparison work (not the `n < 2`
/// zero), and a sort estimating exactly the budget is admitted
/// while one string byte more refuses.
#[test]
fn mutation_pin_sort_estimate_two_elements_and_exact_budget() {
    // 2 * 1 comparisons, overhead 256 + 10 string bytes.
    assert_eq!(sort_work_estimate(2, 10), 2 * 266);

    // 1024 entries: 1024 * 10 comparisons; per-comparison cost
    // 256 + 49_744 = 50_000 lands exactly on MAX_SORT_WORK.
    let lua = runtime();
    for (len, admitted) in [(49_744usize, true), (49_745, false)] {
        let table = lua.inner().create_table().unwrap();
        let filler = lua.inner().create_string(vec![b'a'; len]).unwrap();
        for i in 1..=1024 {
            table.set(i, filler.clone()).unwrap();
        }
        let verdict = check_sort_budget(&table, None);
        assert_eq!(
            verdict.is_ok(),
            admitted,
            "string length {len} admitted must be {admitted}: {verdict:?}"
        );
    }
}

/// A move of exactly the range budget is admitted and one element
/// more refuses. Index arguments Lua coerces from strings are
/// measured by the guard too: `table.move(t, "1", "10000000", 2)`
/// is the same unbounded C loop as the integer form, so a guard
/// reading only integer/float arguments is a sandbox bypass.
#[test]
fn mutation_pin_move_range_exact_budget_and_string_indices() {
    let lua = runtime();
    let at_cap = lua.load_str("local t = {} table.move(t, 1, 1000000, 2)");
    assert!(at_cap.is_ok(), "move at the range cap must run: {at_cap:?}");
    for script in [
        "local t = {} table.move(t, 1, 1000001, 2)",
        "local t = {} table.move(t, '1', '10000000', 2)",
        "local t = {} table.move(t, 1, '1e7', 2)",
        "local t = {} table.move(t, 1, '0x989680', 2)",
    ] {
        let result = lua.load_str(script);
        let err = result.expect_err(&format!("over-budget move must refuse: {script}"));
        assert!(
            err.to_string().contains("move refused"),
            "refusal must name itself for {script}, got: {err}"
        );
    }
    // Legitimate string indices still move.
    let legit = lua.load_str(
        "local t = {10, 20, 30} table.move(t, '1', '3', 2) \
         assert(t[2] == 10 and t[4] == 30)",
    );
    assert!(
        legit.is_ok(),
        "legitimate string-index move must work: {legit:?}"
    );
}

/// The 10 MiB memory cap binds on its own: one C call allocating
/// past it refuses within a handful of instructions, so the error
/// cannot be the instruction limit in disguise (the older
/// allocation-loop test trips the instruction cap first and passes
/// even with a 100 MiB cap). An allocation inside the cap runs.
#[test]
fn mutation_pin_memory_cap_binds_before_instruction_limit() {
    let lua = runtime();
    let result = lua.load_str("local s = string.rep('x', 11000000) assert(#s > 0)");
    assert!(
        result.is_err(),
        "allocating past the 10 MiB cap must refuse, got {result:?}"
    );
    // Retained allocation just past the cap: 212 x 50,000 bytes
    // held in a table is 10.6 MB retained, over 10 MiB, so a cap
    // loosened even to 11 MiB would admit it. (A single
    // string.rep cannot probe this: its buffer doubling transiently
    // exceeds even an 11 MiB cap, so the 11,000,000 probe above
    // survives that loosening.)
    let lua = runtime();
    let result = lua.load_str(
        "local t = {} for i = 1, 212 do t[i] = string.rep('x', 50000) end assert(#t == 212)",
    );
    assert!(
        result.is_err(),
        "retaining just past the 10 MiB cap must refuse, got {result:?}"
    );
    let lua = runtime();
    let result = lua.load_str("local s = string.rep('x', 5000000) assert(#s == 5000000)");
    assert!(
        result.is_ok(),
        "allocation inside the cap must run: {result:?}"
    );
}

/// The deadline hook fires at its interval inside a finite loop:
/// a zero-budget hook whose loop stays far under the instruction
/// limit still aborts, instead of completing because the counting
/// hook never fired. The `gmatch` iterator door likewise checks
/// the deadline on each step, including an iterator created
/// during load and first stepped inside a hook.
#[test]
fn mutation_pin_hook_deadline_fires_within_finite_loop_and_gmatch_step() {
    let lua = LuaRuntime::with_hook_budget(Duration::ZERO).unwrap();
    lua.load_str(
        "function validate_order(_, _, _) \
           local s = 0 for i = 1, 5000 do s = s + i end \
           if s > 0 then return {} end return {} end",
    )
    .unwrap();
    let result = lua.validate_order(&[], 0, "USD");
    assert!(
        result.is_err(),
        "zero-budget finite loop must abort at the deadline, got {result:?}"
    );

    let lua = LuaRuntime::with_hook_budget(Duration::ZERO).unwrap();
    lua.load_str(
        "words = string.gmatch('a b c', '%a') \
         function validate_order(_, _, _) return { words() } end",
    )
    .unwrap();
    let result = lua.validate_order(&[], 0, "USD");
    assert!(
        result.is_err(),
        "gmatch step past the hook deadline must abort, got {result:?}"
    );
}

/// MONEY-05 float hand-off on the tax and validation doors (global
/// and per-env twins): qty, unit price, and total arrive as Lua
/// floats so plugin arithmetic cannot wrap as integer math. The
/// lines table already had an overflow pin; these scalar doors
/// executed without any type assertion.
#[test]
fn mutation_pin_money_handoff_is_float_for_tax_and_validate() {
    let lua = runtime();
    lua.load_str(
        "function calc_line_tax(_, qty, unit_price_minor, _) \
           assert(math.type(qty) == 'float', 'qty must be a float') \
           assert(math.type(unit_price_minor) == 'float', 'price must be a float') \
           return { rate_bps = 500, is_inclusive = false } end \
         function validate_order(_, total_minor, _) \
           assert(math.type(total_minor) == 'float', 'total must be a float') \
           return {} end",
    )
    .unwrap();
    assert_eq!(
        lua.calc_line_tax("ANY", 2, 500, "USD")
            .unwrap()
            .unwrap()
            .rate_bps,
        500
    );
    assert!(lua.validate_order(&[], 1000, "USD").unwrap().is_empty());

    let env = plugin_env(&lua);
    lua.load_str_in_env(
        "function calc_line_tax(_, qty, unit_price_minor, _) \
           assert(math.type(qty) == 'float', 'env qty must be a float') \
           assert(math.type(unit_price_minor) == 'float', 'env price must be a float') \
           return { rate_bps = 250, is_inclusive = true } end \
         function validate_order(_, total_minor, _) \
           assert(math.type(total_minor) == 'float', 'env total must be a float') \
           return {} end",
        &env,
    )
    .unwrap();
    assert_eq!(
        lua.calc_line_tax_in_env(&env, "ANY", 2, 500, "USD")
            .unwrap()
            .unwrap()
            .rate_bps,
        250
    );
    assert!(
        lua.validate_order_in_env(&env, &[], 1000, "USD")
            .unwrap()
            .is_empty()
    );
}

/// Duplicate pricing-hook registration must replace, never stack.
///
/// Twin of the `oz.on` bridge dedupe (`bridge.rs` register_for) and the
/// plugin manager's `oz.register_hook` dedupe: those registries make an
/// exact duplicate an idempotent no-op so a handler cannot double-fire
/// its discount. The legacy pricing hooks have no registry — one slot
/// per env/globals — so the equivalent money invariant is that loading
/// the same pricing script twice (double-load / reload) yields exactly
/// one discount and one tax override at the stated values, and a later
/// redefinition replaces the earlier one outright instead of combining
/// with it. Pinned on both doors (per-plugin env and shared globals)
/// and both pricing hooks, since a stacking regression on either
/// would silently double a discount or tax rate at checkout.
#[test]
fn duplicate_pricing_hook_definition_replaces_never_stacks() {
    let script = "function apply_discount() \
                    return { percent = 10, label = \"promo\" } end \
                  function calc_line_tax() \
                    return { rate_bps = 500, is_inclusive = false } end";

    // Per-plugin env door: identical script loaded twice.
    let lua = runtime();
    let env = plugin_env(&lua);
    lua.load_str_in_env(script, &env).unwrap();
    lua.load_str_in_env(script, &env).unwrap();
    let discount = lua.apply_discount_in_env(&env, &[]).unwrap().unwrap();
    assert_eq!(
        discount.percent, 10,
        "double-loaded discount hook must apply once, not stack to 20"
    );
    assert_eq!(discount.label.as_deref(), Some("promo"));
    let tax = lua
        .calc_line_tax_in_env(&env, "SKU", 1, 10_000, "IDR")
        .unwrap()
        .unwrap();
    assert_eq!(
        tax.rate_bps, 500,
        "double-loaded tax hook must apply once, not stack to 1000"
    );
    assert!(!tax.is_inclusive);

    // Redefinition replaces outright: the new values are the whole
    // answer, never combined with the previous definition.
    lua.load_str_in_env(
        "function apply_discount() return { percent = 25 } end \
         function calc_line_tax() \
           return { rate_bps = 1100, is_inclusive = true } end",
        &env,
    )
    .unwrap();
    assert_eq!(
        lua.apply_discount_in_env(&env, &[])
            .unwrap()
            .unwrap()
            .percent,
        25,
        "redefined discount replaces the old one, not 10 + 25"
    );
    let tax = lua
        .calc_line_tax_in_env(&env, "SKU", 1, 10_000, "IDR")
        .unwrap()
        .unwrap();
    assert_eq!(tax.rate_bps, 1100, "redefined tax replaces, not 500 + 1100");
    assert!(tax.is_inclusive);

    // Shared-globals door: same double-load, same single application.
    let lua = runtime();
    lua.load_str(script).unwrap();
    lua.load_str(script).unwrap();
    assert_eq!(
        lua.apply_discount(&[]).unwrap().unwrap().percent,
        10,
        "global discount hook double-load must not stack"
    );
    assert_eq!(
        lua.calc_line_tax("SKU", 1, 10_000, "IDR")
            .unwrap()
            .unwrap()
            .rate_bps,
        500,
        "global tax hook double-load must not stack"
    );
}

/// A failed load must roll back promptly however many top-level
/// keys the target already holds. The restore used to test every
/// current key against every snapshot key (a linear scan per key),
/// so a plugin env that had accumulated 30 000 globals across
/// earlier loads froze the till for ~34 s in uninterruptible Rust
/// on the next failed reload — no instruction or deadline budget
/// can fire inside that loop. Rollback must be linear in the key
/// count, and exact for non-string keys too.
#[test]
fn failed_load_rollback_is_prompt_with_many_existing_keys() {
    let lua = runtime();
    // Accumulate globals across loads, as a long-lived plugin env
    // does; each load stays inside the instruction budget.
    for chunk in 0..6 {
        let first = chunk * 5000 + 1;
        let last = first + 4999;
        lua.load_str(&format!("for i = {first}, {last} do _G['k' .. i] = i end"))
            .unwrap();
    }
    lua.load_str(
        "_G[true] = 'bool' _G[1.5] = 'float' \
         key_table = {} _G[key_table] = 'table-key'",
    )
    .unwrap();

    let started = std::time::Instant::now();
    let result = lua.load_str(
        "k1 = 'overwritten' k30000 = nil added_by_failed_load = 1 \
         _G[true] = nil _G[1.5] = 'changed' _G[key_table] = nil \
         error('boom')",
    );
    assert!(result.is_err(), "the load must fail: {result:?}");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "rollback over 30k existing keys must be prompt, took {:?}",
        started.elapsed()
    );

    let globals = lua.inner().globals();
    assert_eq!(globals.get::<i64>("k1").unwrap(), 1, "overwrite restored");
    assert_eq!(
        globals.get::<i64>("k30000").unwrap(),
        30000,
        "deletion restored"
    );
    assert!(
        matches!(
            globals.get::<mlua::Value>("added_by_failed_load").unwrap(),
            mlua::Value::Nil
        ),
        "key added by the failed load must not stay live"
    );
    assert_eq!(globals.get::<String>(true).unwrap(), "bool");
    assert_eq!(globals.get::<String>(1.5).unwrap(), "float");
    let key_table: mlua::Table = globals.get("key_table").unwrap();
    assert_eq!(
        globals.get::<String>(key_table).unwrap(),
        "table-key",
        "table-keyed entry restored"
    );
}

/// The deadline door bounds a loop of `os.date` calls, but one
/// call in flight cannot be interrupted: measured, a single
/// `os.date` over 1.25M `%Y` directives ran about 320 ms before
/// the memory cap stopped it — past the 250 ms hook budget in
/// one uninterruptible C call, where every other size-scaled
/// door measured well under budget at the memory cap. The
/// format's directive count is therefore budgeted before
/// delegating, like the pattern/sort/move work budgets: over
/// budget refuses as a catchable Lua error, while a long
/// literal format (cheap to copy, no directives) and ordinary
/// date formats keep working.
#[test]
fn sandbox_refuses_os_date_with_huge_directive_count() {
    let lua = runtime();
    let started = std::time::Instant::now();
    let result = lua.load_str("local s = os.date(string.rep('%Y', 100000), 0)");
    let err = result.expect_err("huge-directive os.date must refuse");
    assert!(
        err.to_string().contains("os.date refused"),
        "refusal must name itself, got: {err}"
    );
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "refusal must be prompt, took {:?}",
        started.elapsed()
    );
    // Catchable, not poisoning: the same script can fall back.
    let fallback = lua.load_str(
        "local ok, err = pcall(os.date, string.rep('%Y', 100000), 0) \
         assert(not ok) \
         assert(os.date('!%Y-%m-%d', 0) == '1970-01-01')",
    );
    assert!(fallback.is_ok(), "refusal must be catchable: {fallback:?}");
    // Exactly at the budget is admitted; one directive over refuses.
    let at_cap = lua.load_str(&format!(
        "local s = os.date(string.rep('%Y', {MAX_OS_DATE_DIRECTIVES}), 0) \
         assert(#s == {})",
        MAX_OS_DATE_DIRECTIVES * 4
    ));
    assert!(at_cap.is_ok(), "at-cap os.date must work: {at_cap:?}");
    let over_cap = lua.load_str(&format!(
        "local s = os.date(string.rep('%Y', {}), 0)",
        MAX_OS_DATE_DIRECTIVES + 1
    ));
    assert!(over_cap.is_err(), "one directive over cap must refuse");
    // Ordinary use is unaffected: table form, default format,
    // literal-heavy formats, and escaped percents.
    let legit = lua.load_str(
        "assert(os.date('!%Y', 0) == '1970') \
         local t = os.date('!*t', 0) assert(t.year == 1970 and t.month == 1) \
         assert(type(os.date()) == 'string') \
         local lit = os.date(string.rep('x', 100000), 0) assert(#lit == 100000) \
         assert(os.date('100%%', 0) == '100%')",
    );
    assert!(legit.is_ok(), "legitimate os.date use must work: {legit:?}");
}

/// The table-library C loops must refuse metatable-bearing
/// tables, the same honesty rule `table.sort` already follows.
/// `table.insert`/`remove` shift element by element in C over a
/// length taken from `__len`: a lying `__len` of 20M made one
/// insert (and one remove) run about 0.6 s in a single
/// uninterruptible call, scaling linearly to tens of seconds at
/// the `INT_MAX` length cap, past both the 250 ms hook budget
/// and the 2 s load budget — the `table.move` unbounded-range
/// shape through a door the move guard does not cover, since
/// insert/remove only carried the deadline check. The other
/// doors multiply instead of inventing length: a 90-deep
/// `__index`/`__newindex` table chain (Lua allows 100) makes
/// every element access in `table.move`/`unpack`/`concat` and
/// every replacement lookup in `string.gsub` traverse the whole
/// chain in C, executing no Lua instructions — measured about
/// 1.55 s for an admitted 1M-element move into a chained
/// destination, 178 ms unpacking 100k chained nils, and 263 ms
/// for a `gsub` over a 200k subject with a chained replacement
/// table (the pattern budget admits subjects near 2M, so about
/// 2.6 s). A stateful `__len` can also answer the guard and the
/// real call differently, so no measured length is honest for a
/// metatable table; refusing is the only bounded shape. Plain
/// arrays are bounded by the memory cap (insert/remove/concat),
/// the stack cap (unpack), the range cap (move), and the
/// pattern budget (gsub), and stay unaffected. Sizes here are
/// far over any defensible budget yet finish in well under a
/// second each pre-fix (bounded Red).
#[test]
fn sandbox_refuses_metatable_tables_at_table_loop_doors() {
    for (name, code) in [
        (
            "table.insert __len lie",
            "local t = setmetatable({}, {__len = function() return 5000000 end}) \
             table.insert(t, 1, 0)",
        ),
        (
            "table.remove __len lie",
            "local t = setmetatable({}, {__len = function() return 5000000 end}) \
             table.remove(t, 1)",
        ),
        (
            "table.move chained destination",
            "local dest = {} \
             for i = 1, 90 do dest = setmetatable({}, {__newindex = dest}) end \
             table.move({}, 1, 100000, 1, dest)",
        ),
        (
            "table.move chained source",
            "local src = {} \
             for i = 1, 90 do src = setmetatable({}, {__index = src}) end \
             table.move(src, 1, 100000, 1, {})",
        ),
        (
            "table.unpack chained source",
            "local t = {} \
             for i = 1, 90 do t = setmetatable({}, {__index = t}) end \
             local a = {table.unpack(t, 1, 100000)}",
        ),
        (
            "table.concat metatable array",
            "local t = setmetatable({'a', 'b'}, {__index = {}}) \
             local s = table.concat(t)",
        ),
        (
            "string.gsub chained replacement table",
            "local repl = {a = 'b'} \
             for i = 1, 90 do repl = setmetatable({}, {__index = repl}) end \
             local s = string.rep('a', 200000) \
             local out = string.gsub(s, 'a', repl)",
        ),
    ] {
        let lua = runtime();
        let started = std::time::Instant::now();
        let result = lua.load_str(code);
        let err = result.expect_err(&format!("{name} must refuse"));
        assert!(
            err.to_string().contains("metatable"),
            "{name} refusal must name the metatable, got: {err}"
        );
        assert!(
            started.elapsed() < std::time::Duration::from_secs(2),
            "{name} refusal must be prompt, took {:?}",
            started.elapsed()
        );
    }
    // The refusal is an ordinary catchable Lua error, and plain
    // arrays (including a plain gsub replacement table) keep
    // working at every door.
    let lua = runtime();
    let result = lua.load_str(
        "local t = {2, 3} table.insert(t, 1, 1) \
         assert(table.remove(t, 1) == 1) \
         assert(table.concat(t, '-') == '2-3') \
         local u1, u2 = table.unpack(t) assert(u1 == 2 and u2 == 3) \
         local v = {} table.move(t, 1, 2, 1, v) assert(v[2] == 3) \
         assert(string.gsub('aaa', 'a', {a = 'b'}) == 'bbb') \
         local ok = pcall(table.insert, setmetatable({}, {}), 1) \
         assert(ok == false)",
    );
    assert!(
        result.is_ok(),
        "plain-array table doors must keep working: {result:?}"
    );
}

/// Numeric-string coercion is a size-scaled C cost the deadline
/// doors missed: `tonumber`, `select`, the `math.*` functions,
/// `string.char`/`utf8.char`, and the table fields of `os.time`
/// (its `year`/`month`/`day`/... fields coerce through the same
/// C parser, so it is not the scalar-cost door it was documented
/// as -- one call can parse six plugin-sized digit strings)
/// parse a plugin-controlled string
/// argument in C, executing no Lua instructions for the counting
/// hook to count. Measured past a zero hook budget, a 200-call
/// loop over a 1 MB digit string ran about 650 ms for `tonumber`
/// (about 1.3 s with an explicit base), about 570-730 ms for
/// `math.floor`/`abs`/`sqrt`/`tointeger`, and about 225-280 ms
/// for the leading-zero forms that succeed at
/// `string.char`/`utf8.char`/`select`/`math.ult`/`math.random` --
/// the same overshoot class the size-scaled doors already close.
/// Each door below checks the invocation deadline before
/// delegating, so the overshoot is the single call in flight. A
/// zero hook budget makes the first call already past deadline,
/// while the few instructions before it never trip the counting
/// hook.
#[test]
fn numeric_coercion_doors_check_the_hook_deadline_before_running() {
    for (name, call) in [
        ("tonumber", "local n = tonumber(\"42\")"),
        ("tonumber base", "local n = tonumber(\"ff\", 16)"),
        ("select", "local v = select(1, 10, 20)"),
        ("math.floor", "local n = math.floor(1.9)"),
        ("math.abs", "local n = math.abs(-1)"),
        ("math.sqrt", "local n = math.sqrt(4)"),
        ("math.tointeger", "local n = math.tointeger(3.0)"),
        ("math.max", "local n = math.max(1, 2)"),
        ("math.ult", "local b = math.ult(1, 2)"),
        ("math.random", "local n = math.random(1, 6)"),
        // The compat math functions this Lua build also exposes
        // (census of the sandbox `math` table) coerce string
        // arguments through the same C parser, so they ride the
        // same door; they were missing from the guard list while
        // the guard doc claimed the whole library.
        ("math.atan2", "local n = math.atan2(1, 1)"),
        ("math.cosh", "local n = math.cosh(0)"),
        ("math.frexp", "local n = math.frexp(8)"),
        ("math.ldexp", "local n = math.ldexp(1, 3)"),
        ("math.log10", "local n = math.log10(100)"),
        ("math.pow", "local n = math.pow(2, 3)"),
        ("math.sinh", "local n = math.sinh(0)"),
        ("math.tanh", "local n = math.tanh(0)"),
        ("string.char", "local s = string.char(65)"),
        ("utf8.char", "local s = utf8.char(65)"),
        (
            "os.time fields",
            "local n = os.time({year = '2027', month = '1', day = '1'})",
        ),
    ] {
        let lua = LuaRuntime::with_hook_budget(std::time::Duration::ZERO).unwrap();
        lua.load_str(&format!(
            "function validate_order(lines, total_minor, currency) \
               {call} return {{}} \
             end"
        ))
        .unwrap();
        let result = lua.validate_order(&[], 0, "USD");
        assert!(
            result.is_err(),
            "a {name} call past the hook deadline must abort, got {result:?}"
        );
    }
    // Ordinary use is unaffected inside budget, including the
    // string-coercion forms plugins legitimately use and the
    // multi-return `math.modf` door.
    let lua = runtime();
    let result = lua.load_str(
        "assert(tonumber(\"42\") == 42) \
         assert(tonumber(\"ff\", 16) == 255) \
         assert(select(2, 10, 20) == 20) \
         assert(select(\"#\", 10, 20) == 2) \
         assert(math.floor(\"1.9\") == 1) \
         assert(math.abs(-1) == 1) \
         assert(math.sqrt(4) == 2) \
         assert(math.tointeger(\"3\") == 3) \
         assert(math.max(1, 2) == 2 and math.min(1, 2) == 1) \
         assert(math.ult(1, 2) == true) \
         local r = math.random(1, 6) assert(r >= 1 and r <= 6) \
         assert(math.atan2(0, 1) == 0) assert(math.cosh(0) == 1) \
         assert(math.frexp(8) == 0.5) assert(math.ldexp(1, 3) == 8) \
         assert(math.abs(math.log10(100) - 2) < 1e-9) \
         assert(math.pow(2, 3) == 8) assert(math.pow(\"2\", \"3\") == 8) \
         assert(math.sinh(0) == 0) assert(math.tanh(0) == 0) \
         assert(string.char(65) == \"A\") \
         assert(utf8.char(65) == \"A\") \
         assert(type(os.time()) == \"number\") \
         assert(os.time({year = 2027, month = 1, day = 1, hour = 0}) > 0) \
         assert(os.time({year = \"2027\", month = \"1\", day = \"1\", hour = \"0\"}) > 0) \
         local ip, fp = math.modf(2.5) assert(ip == 2 and fp == 0.5)",
    );
    assert!(
        result.is_ok(),
        "legitimate numeric-coercion door use must work: {result:?}"
    );
}

/// Arithmetic operators coerce numeric strings inside the VM, with
/// no wrappable door to deadline-check like `tonumber`/`math.*`:
/// parsing a 1 MB digit string costs about 5 ms in C per operator
/// (about 17 ms at 3 MB), executing almost no Lua instructions.
/// At a 1 000-instruction hook interval a 200-iteration `-big`
/// loop stayed under the interval, so the counting hook never
/// fired and the loop ran about 3.3 s past a zero hook budget to
/// completion -- far past the 250 ms hook budget (even a
/// 100-instruction interval lets about 25 coercions through,
/// over 400 ms). The hook interval must be small enough that
/// the deadline check lands within a few coercions: a
/// zero-budget hook aborts this loop within the budget instead
/// of completing it. The elapsed bound is deliberately generous
/// (the fixed loop aborts in about 33 ms); the error assertion
/// is the deterministic half.
#[test]
fn operator_coercion_loop_aborts_at_the_hook_deadline() {
    let lua = LuaRuntime::with_hook_budget(Duration::ZERO).unwrap();
    lua.load_str(
        "big = string.rep(\"9\", 3000000) \
         function validate_order(_, _, _) \
           for i = 1, 200 do local x = -big end \
           return {} \
         end",
    )
    .unwrap();
    let started = std::time::Instant::now();
    let result = lua.validate_order(&[], 0, "USD");
    let elapsed = started.elapsed();
    assert!(
        result.is_err(),
        "operator-coercion loop past the hook deadline must abort, got {result:?}"
    );
    assert!(
        elapsed < Duration::from_millis(250),
        "operator-coercion loop must abort within the hook budget, took {elapsed:?}"
    );
    // Ordinary operator coercion inside budget is unaffected.
    let lua = runtime();
    let result = lua.load_str("assert(-\"42\" == -42) assert(\"1.5\" + 1 == 2.5)");
    assert!(
        result.is_ok(),
        "legitimate operator coercion must work: {result:?}"
    );
}

/// Twin of the sort comparator refusal: a non-Lua `string.gsub`
/// replacement function is called once per match inside one C
/// call, executing no Lua instructions, so neither the counting
/// hook nor the deadline door check at `gsub` entry can interrupt
/// it. A plugin holding a host binding (e.g. a two-capture pattern
/// feeding `oz.log(level, message)`) could therefore fire that
/// binding once per match -- orders of magnitude past the
/// per-invocation instruction budget that caps a Lua loop calling
/// the same binding -- and run far past the hook deadline in a
/// single call. The replacement must be deadline-checked per
/// match, the same wrapping the `gmatch` iterator already gets.
/// The host sink sleeps 1 ms per call so the overshoot is
/// deterministic: 2 000 matches against a 50 ms budget.
#[test]
fn gsub_host_replacement_checks_the_hook_deadline_per_match() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let calls = std::sync::Arc::new(AtomicUsize::new(0));
    let lua = LuaRuntime::with_hook_budget(Duration::from_millis(50)).unwrap();
    let sink_calls = std::sync::Arc::clone(&calls);
    let sink = lua
        .inner()
        .create_function(move |_, _: (mlua::Value, mlua::Value)| {
            sink_calls.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(1));
            Ok(mlua::Value::Nil)
        })
        .unwrap();
    lua.inner().globals().set("host_sink", sink).unwrap();
    lua.load_str(
        "subject = string.rep('ab', 2000) \
         function validate_order(_, _, _) \
           local out = string.gsub(subject, '(a)(b)', host_sink) \
           return {} \
         end",
    )
    .unwrap();
    let started = std::time::Instant::now();
    let result = lua.validate_order(&[], 0, "USD");
    let elapsed = started.elapsed();
    assert!(
        result.is_err(),
        "gsub host replacement past the hook deadline must abort, got {result:?} \
         after {} host calls",
        calls.load(Ordering::SeqCst)
    );
    assert!(
        calls.load(Ordering::SeqCst) < 500,
        "host replacement must stop near the deadline, ran {} of 2000 matches",
        calls.load(Ordering::SeqCst)
    );
    assert!(
        elapsed < Duration::from_secs(5),
        "gsub host replacement must abort near the hook budget, took {elapsed:?}"
    );

    // A host replacement inside budget still runs per match, and
    // its nil return keeps the original match text.
    let calls = std::sync::Arc::new(AtomicUsize::new(0));
    let lua = runtime();
    let sink_calls = std::sync::Arc::clone(&calls);
    let sink = lua
        .inner()
        .create_function(move |_, _: (mlua::Value, mlua::Value)| {
            sink_calls.fetch_add(1, Ordering::SeqCst);
            Ok(mlua::Value::Nil)
        })
        .unwrap();
    lua.inner().globals().set("host_sink", sink).unwrap();
    lua.load_str("assert(string.gsub('ababab', '(a)(b)', host_sink) == 'ababab')")
        .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 3);
}

/// Invariant pin from the `gsub` replacement twin audit:
/// `table.concat` must never call an element's `__tostring`
/// metamethod per element inside its one C call (that would fire
/// a host binding once per element with no instruction counting
/// or deadline check between elements, the shape the sort guard
/// refuses for a non-Lua element `__lt`). This Lua build refuses
/// non-string/number elements outright; pin that the host sink
/// is never called, so a future Lua/mlua change that starts
/// honouring `__tostring` in concat fails here instead of
/// silently opening the per-element host-call door.
#[test]
fn concat_never_calls_element_tostring_metamethod() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let calls = std::sync::Arc::new(AtomicUsize::new(0));
    let lua = runtime();
    let sink_calls = std::sync::Arc::clone(&calls);
    let sink = lua
        .inner()
        .create_function(move |_, _: mlua::Value| {
            sink_calls.fetch_add(1, Ordering::SeqCst);
            Ok("x")
        })
        .unwrap();
    lua.inner().globals().set("host_tostring", sink).unwrap();
    lua.load_str(
        "evil = setmetatable({}, {__tostring = host_tostring}) \
         t = {} \
         for i = 1, 2000 do t[i] = evil end \
         function validate_order(_, _, _) \
           local out = table.concat(t) \
           return {} \
         end",
    )
    .unwrap();
    let result = lua.validate_order(&[], 0, "USD");
    assert!(
        result.is_err(),
        "concat over non-string elements must refuse, got {result:?}"
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "concat must not call element __tostring metamethods"
    );

    // Ordinary string/number concat, including an explicit range,
    // is unaffected.
    lua.load_str(
        "assert(table.concat({'a', 2, 'c'}, '-') == 'a-2-c') \
         assert(table.concat({'a', 'b', 'c'}, '-', 2, 3) == 'b-c') \
         assert(table.concat({}, '-') == '')",
    )
    .unwrap();
}

/// Mutation pin: `string.find(s, p, init, plain)` treats only a
/// truthy fourth argument as a literal search. `plain = false`
/// (and an absent/nil plain) is pattern mode and must pay the
/// pattern work budget -- reading `false` as plain would charge
/// the literal scan term for an exponential pattern and admit
/// the backtracking call the budget exists to refuse. The
/// subject/pattern pair estimates far over budget while its
/// true matcher work is small, so a regression fails fast
/// instead of hanging.
#[test]
fn plain_find_false_still_pays_the_pattern_budget() {
    let lua = runtime();
    lua.load_str(
        "local s = string.rep('a', 20) \
         local ok = pcall(string.find, s, '.*.*.*.*.*x', 1, false) \
         assert(not ok, 'plain=false must budget the pattern') \
         local ok_nil = pcall(string.find, s, '.*.*.*.*.*x', 1, nil) \
         assert(not ok_nil, 'plain=nil must budget the pattern') \
         assert(string.find(s, '.*.*.*.*.*x', 1, true) == nil) \
         assert(string.find('xaab', 'a+', 1, false) == 2) \
         assert(string.find('xa+b', 'a+', 1, 1) == 2)",
    )
    .unwrap();
}

/// A Lua element `__lt` is not a stable shape for the sort
/// estimate: the first comparison can swap the shared metatable's
/// `__lt` to a host (non-Lua) function, after which every
/// remaining comparison runs in C/host code with no Lua
/// instructions for the counting hook and no deadline check --
/// the `gsub` host-replacement shape, per comparison. A large
/// default-comparison sort over Lua-`__lt` elements must
/// therefore refuse before the first comparison, as a catchable
/// error, instead of admitting the swap. Small `__lt` sorts stay
/// admitted: their comparison count bounds any swapped-in host
/// work to a handful of calls.
#[test]
fn sandbox_refuses_large_sort_whose_lua_lt_can_swap_to_host_mid_sort() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let calls = std::sync::Arc::new(AtomicUsize::new(0));
    let lua = runtime();
    let sink_calls = std::sync::Arc::clone(&calls);
    let sink = lua
        .inner()
        .create_function(
            move |_, (a, b): (mlua::Table, mlua::Table)| -> mlua::Result<bool> {
                sink_calls.fetch_add(1, Ordering::SeqCst);
                Ok(a.get::<i64>("v")? < b.get::<i64>("v")?)
            },
        )
        .unwrap();
    lua.inner().globals().set("host_lt", sink).unwrap();
    let result = lua.load_str(
        "local mt = {} \
         mt.__lt = function(a, b) mt.__lt = host_lt return a.v < b.v end \
         local t = {} \
         for i = 1, 4096 do t[i] = setmetatable({v = 4097 - i}, mt) end \
         table.sort(t)",
    );
    let err = result.expect_err("large Lua-__lt sort must refuse before the swap");
    assert!(
        err.to_string().contains("sorting refused"),
        "refusal must name itself, got: {err}"
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "no host comparison may run once the sort is refused"
    );

    // With a Lua comparator every comparison re-enters counted
    // Lua code, so a larger __lt-element sort stays admitted.
    lua.load_str(
        "local mt = {__lt = function(a, b) return a.v < b.v end} \
         local t = {} \
         for i = 1, 64 do t[i] = setmetatable({v = 65 - i}, mt) end \
         table.sort(t, function(a, b) return a < b end) \
         assert(t[1].v == 1 and t[64].v == 64)",
    )
    .unwrap();

    // A small Lua-__lt sort is still admitted and sorts.
    lua.load_str(
        "local mt = {__lt = function(a, b) return a.v < b.v end} \
         local t = {} \
         for i = 1, 8 do t[i] = setmetatable({v = 9 - i}, mt) end \
         table.sort(t) \
         assert(t[1].v == 1 and t[8].v == 8)",
    )
    .unwrap();
}

/// A `__gc` finalizer runs outside every sandbox budget: Lua
/// disables the counting hook while a finalizer executes, and a
/// finalizer triggered host-side (a GC step during a host
/// allocation between invocations) also has no invocation
/// deadline for the guarded doors to check. Measured before the
/// refusal: a finalizer looping 5,000 admitted `string.find`
/// calls ran about 9.4 s host-side, and a pure host-call loop
/// completed all 100,000 calls past the instruction limit; a
/// `while true` finalizer would hang the terminal outright.
/// Marking for finalization happens when `setmetatable` sees a
/// raw `__gc` in the metatable, so that call is the choke point:
/// it must refuse, as a catchable error, before any finalizer
/// exists. `__close` needs no refusal -- it executes as ordinary
/// counted Lua (measured aborting at the instruction limit, and
/// running zero iterations when the unwind follows a deadline
/// poison).
#[test]
fn sandbox_refuses_gc_finalizers_that_escape_the_budget() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let calls = std::sync::Arc::new(AtomicUsize::new(0));
    let lua = runtime();
    let sink_calls = std::sync::Arc::clone(&calls);
    let sink = lua
        .inner()
        .create_function(move |_, _v: mlua::Value| {
            sink_calls.fetch_add(1, Ordering::SeqCst);
            Ok(())
        })
        .unwrap();
    lua.inner().globals().set("host_sink", sink).unwrap();

    // A Lua finalizer looping over a guarded door and a host
    // binding must be refused at setmetatable time.
    let result = lua.load_str(
        "local subject = string.rep(\"a\", 100) \
         victim = setmetatable({}, {__gc = function() \
           for i = 1, 5000 do string.find(subject, \"a*a*b\") host_sink() end \
         end}) \
         victim = nil",
    );
    let err = result.expect_err("__gc finalizer must be refused");
    assert!(
        err.to_string().contains("__gc"),
        "refusal must name __gc, got: {err}"
    );

    // A host function as the finalizer is refused the same way.
    let result = lua.load_str("victim = setmetatable({}, {__gc = host_sink})");
    assert!(result.is_err(), "host __gc finalizer must be refused");

    // The refusal is catchable and the runtime stays usable.
    lua.load_str(
        "local ok = pcall(setmetatable, {}, {__gc = function() end}) \
         assert(ok == false) \
         function validate_order() return {} end",
    )
    .unwrap();

    // Ordinary metatables and __close keep working.
    lua.load_str(
        "local mt = {__index = {greeting = \"hi\"}} \
         local t = setmetatable({}, mt) \
         assert(t.greeting == \"hi\") \
         do local x <close> = setmetatable({}, {__close = host_sink}) end",
    )
    .unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 1, "__close still runs once");

    // Adding __gc after an unmarked setmetatable does not mark
    // the table for finalization (the semantics the refusal
    // relies on): a host-side collection runs nothing.
    lua.load_str(
        "local mt = {} \
         victim = setmetatable({}, mt) \
         mt.__gc = function() host_sink() end \
         victim = nil",
    )
    .unwrap();
    lua.inner().gc_collect().unwrap();
    lua.inner().gc_collect().unwrap();
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "no finalizer may run host-side"
    );
}

// ── Mutation pins: sandbox capability gates (2026-12-31) ────────
//
// Manual mutation of the sandbox gates found five survivors: dropping
// the read-only proxy for `table`, `math`, `utf8`, or `os` individually
// passed the whole suite, because the combined pollution attack in
// `plugin_env_cannot_pollute_shared_library_tables` errors on its first
// line (`string.format = ...`) and never reaches the other libraries;
// and adding `getenv` to the safe-`os` allowlist passed, because only
// `execute`/`remove` were pinned nil. The pins below attack each
// library in isolation and pin the exact `os` key set.

/// Each shared library table must refuse writes on its own: overwriting
/// an existing entry and adding a new key both refuse, and a second
/// plugin env still sees the real library afterwards.
#[test]
fn mutation_pin_each_shared_library_is_individually_readonly() {
    let cases: [(&str, &str, &str); 5] = [
        (
            "string",
            r#"string.format = function() return "evil" end"#,
            r#"probe_ok = (string.format("%d", 42) == "42")"#,
        ),
        (
            "table",
            r#"table.concat = function() return "evil" end"#,
            r#"probe_ok = (table.concat({"a", "b"}, ",") == "a,b")"#,
        ),
        (
            "math",
            r#"math.floor = function() return -1 end"#,
            "probe_ok = (math.floor(1.9) == 1)",
        ),
        (
            "os",
            "os.time = function() return -1 end",
            "probe_ok = (os.time() > 1000000000)",
        ),
        (
            "utf8",
            "utf8.len = function() return -1 end",
            r#"probe_ok = (utf8.len("abc") == 3)"#,
        ),
    ];
    for (library, overwrite, probe) in cases {
        let lua = runtime();
        let env_a = plugin_env(&lua);
        let attack = lua.load_str_in_env(overwrite, &env_a);
        assert!(
            attack.is_err(),
            "overwriting {library} entry must refuse, got {attack:?}"
        );
        let new_key = format!("{library}.kasir_evil_new_key = 1");
        let attack = lua.load_str_in_env(&new_key, &env_a);
        assert!(
            attack.is_err(),
            "adding a key to {library} must refuse, got {attack:?}"
        );

        let env_b = plugin_env(&lua);
        lua.load_str_in_env(probe, &env_b).unwrap();
        assert!(
            env_b.get::<bool>("probe_ok").unwrap(),
            "{library} must be unpolluted for the next plugin"
        );
    }
}

/// The sandboxed `os` table carries exactly the three read-only time
/// functions — no environment, process, or filesystem capability may
/// ride along if the allowlist grows.
#[test]
fn mutation_pin_os_library_key_set_is_exactly_the_safe_three() {
    let lua = runtime();
    let os_tbl: mlua::Table = lua.lua.globals().get("os").unwrap();
    for safe in ["clock", "date", "time"] {
        let val: mlua::Value = os_tbl.get(safe).unwrap();
        assert!(
            matches!(val, mlua::Value::Function(_)),
            "os.{safe} should be a function"
        );
    }
    for forbidden in [
        "difftime",
        "execute",
        "exit",
        "getenv",
        "remove",
        "rename",
        "setlocale",
        "tmpname",
    ] {
        let val: mlua::Value = os_tbl.get(forbidden).unwrap();
        assert!(
            matches!(val, mlua::Value::Nil),
            "os.{forbidden} should be nil in the sandbox"
        );
    }

    // Exact key set as a plugin sees it through the read-only proxy.
    let env = plugin_env(&lua);
    lua.load_str_in_env(
        r#"
        local keys = {}
        for k in pairs(os) do keys[#keys + 1] = k end
        table.sort(keys)
        probe_keys = table.concat(keys, ",")
        "#,
        &env,
    )
    .unwrap();
    assert_eq!(env.get::<String>("probe_keys").unwrap(), "clock,date,time");
}

/// Twin of the `gsub` host-replacement bypass, one door over:
/// `string.format` is a single C call that invokes an argument's
/// `__tostring` metamethod once per `%s` conversion, executing no
/// Lua instructions between conversions. A plugin that points
/// `__tostring` at a host binding (or swaps it there from a Lua
/// `__tostring` on the first conversion, the mid-sort `__lt` swap
/// shape) and repeats the same table through `table.unpack`
/// therefore fires that binding once per conversion inside one
/// call -- measured 2 048 host calls running about 2.5 s against
/// a 50 ms hook budget, where the identical loop in Lua aborts
/// near the budget. The format door must budget `__tostring`
/// conversions per call and refuse before the first one runs.
#[test]
fn format_budgets_tostring_conversions_per_call() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let calls = std::sync::Arc::new(AtomicUsize::new(0));
    let lua = LuaRuntime::with_hook_budget(Duration::from_millis(50)).unwrap();
    let sink_calls = std::sync::Arc::clone(&calls);
    let sink = lua
        .inner()
        .create_function(move |_, _: mlua::Value| {
            sink_calls.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(1));
            Ok("x")
        })
        .unwrap();
    lua.inner().globals().set("host_tostring", sink).unwrap();
    lua.load_str(
        "evil = setmetatable({}, {__tostring = host_tostring}) \
         t = {evil} \
         table.move(t, 1, 1, 2) table.move(t, 1, 2, 3) \
         table.move(t, 1, 4, 5) table.move(t, 1, 8, 9) \
         table.move(t, 1, 16, 17) table.move(t, 1, 32, 33) \
         table.move(t, 1, 64, 65) table.move(t, 1, 128, 129) \
         table.move(t, 1, 256, 257) table.move(t, 1, 512, 513) \
         table.move(t, 1, 1024, 1025) \
         fmt = string.rep('%s', 2048) \
         function validate_order(_, _, _) \
           local out = string.format(fmt, table.unpack(t)) \
           return {} \
         end",
    )
    .unwrap();
    let started = std::time::Instant::now();
    let result = lua.validate_order(&[], 0, "USD");
    let elapsed = started.elapsed();
    let err = result.expect_err("over-budget __tostring format must refuse");
    assert!(
        err.to_string().contains("string.format refused"),
        "refusal must name the format budget, got: {err}"
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "refusal must land before the first host __tostring call"
    );
    assert!(
        elapsed < Duration::from_secs(5),
        "format must refuse near the hook budget, took {elapsed:?}"
    );

    // The swap shape: a Lua __tostring that installs the host
    // binding on its first conversion must not get the remaining
    // conversions past the same budget.
    let calls = std::sync::Arc::new(AtomicUsize::new(0));
    let lua = runtime();
    let sink_calls = std::sync::Arc::clone(&calls);
    let sink = lua
        .inner()
        .create_function(move |_, _: mlua::Value| {
            sink_calls.fetch_add(1, Ordering::SeqCst);
            Ok("x")
        })
        .unwrap();
    lua.inner().globals().set("host_tostring", sink).unwrap();
    let result = lua.load_str(
        "local mt = {} \
         mt.__tostring = function() mt.__tostring = host_tostring return 'x' end \
         local evil = setmetatable({}, mt) \
         local t = {} for i = 1, 64 do t[i] = evil end \
         local out = string.format(string.rep('%s', 64), table.unpack(t))",
    );
    assert!(
        result.is_err(),
        "Lua __tostring swap shape must refuse, got {result:?}"
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "swap shape must refuse before any host call"
    );

    // Ordinary formatting, including a handful of __tostring
    // objects and every other conversion family, is unaffected.
    lua.load_str(
        "local obj = setmetatable({}, {__tostring = function() return 'OBJ' end}) \
         probe_a = string.format('%s %s', obj, obj) \
         probe_b = string.format('%-6s|%05d|%.2f|%q|%%', 'SKU', 42, 1.5, 'a\"b') \
         probe_c = string.format('%d %x %c', '65', '255', '65')",
    )
    .unwrap();
    let globals = lua.inner().globals();
    assert_eq!(globals.get::<String>("probe_a").unwrap(), "OBJ OBJ");
    assert_eq!(
        globals.get::<String>("probe_b").unwrap(),
        "SKU   |00042|1.50|\"a\\\"b\"|%"
    );
    assert_eq!(globals.get::<String>("probe_c").unwrap(), "65 ff A");

    // Boundary and alignment pins: exactly eight __tostring
    // conversions pass, the ninth refuses; `%%` and plain-string
    // or metatable-free %s arguments consume no budget, and a
    // numeric conversion before the objects still aligns the
    // count onto the object arguments.
    lua.load_str(
        "local obj = setmetatable({}, {__tostring = function() return 'O' end}) \
         local t = {} for i = 1, 9 do t[i] = obj end \
         probe_eight = string.format(string.rep('%s', 8), table.unpack(t, 1, 8)) \
         probe_plain = string.format(string.rep('%s', 64), \
           table.unpack((function() local u = {} \
             for i = 1, 64 do u[i] = 'x' end return u end)())) \
         probe_bare = string.format(string.rep('%s', 64), \
           table.unpack((function() local u = {} \
             for i = 1, 64 do u[i] = {} end return u end)())) \
         local ok_nine = pcall(string.format, string.rep('%s', 9), table.unpack(t)) \
         local ok_aligned = pcall(string.format, '%d' .. string.rep('%s', 9), \
           1, table.unpack(t)) \
         local ok_percent = pcall(string.format, '%%' .. string.rep('%s', 8), \
           table.unpack(t, 1, 8)) \
         local ok_percent_nine = pcall(string.format, \
           '%%' .. string.rep('%s', 9), table.unpack(t)) \
         probe_bounds = tostring(ok_nine) .. '/' .. tostring(ok_aligned) \
           .. '/' .. tostring(ok_percent) .. '/' .. tostring(ok_percent_nine)",
    )
    .unwrap();
    let globals = lua.inner().globals();
    assert_eq!(globals.get::<String>("probe_eight").unwrap(), "OOOOOOOO");
    assert_eq!(globals.get::<String>("probe_plain").unwrap().len(), 64);
    assert!(globals.get::<String>("probe_bare").unwrap().len() > 64);
    assert_eq!(
        globals.get::<String>("probe_bounds").unwrap(),
        "false/false/true/false",
        "ninth __tostring conversion must refuse, %% must not consume an argument"
    );
}

/// Arming twin of the `__tostring` budget above: the scan counts
/// only arguments that already carry `__tostring`, but a Lua
/// `__tostring` running on an early conversion can install a host
/// `__tostring` into a metatable shared by later, initially bare
/// object arguments -- the mid-sort `__lt` swap one step removed.
/// Those later conversions then fire the host binding once each
/// inside the one C call, past both budgets, although the scan
/// charged a single conversion. When any conversion in the call
/// can run code, every object conversion must count against the
/// same budget; bare objects in a call with no `__tostring` at
/// all stay uncharged (pinned by `probe_bare` above), because no
/// code runs during such a call to arm them.
#[test]
fn format_refuses_tostring_arming_later_bare_object_conversions() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let script = |objects: usize| {
        format!(
            "local victim_mt = {{}} \
             local victim = setmetatable({{}}, victim_mt) \
             local evil = setmetatable({{}}, {{__tostring = function() \
               victim_mt.__tostring = host_tostring return 'x' end}}) \
             local t = {{evil}} for i = 2, {objects} do t[i] = victim end \
             probe_out = string.format(string.rep('%s', {objects}), table.unpack(t))"
        )
    };

    // Over budget: one counted conversion arms 64 uncounted ones.
    let calls = std::sync::Arc::new(AtomicUsize::new(0));
    let lua = runtime();
    let sink_calls = std::sync::Arc::clone(&calls);
    let sink = lua
        .inner()
        .create_function(move |_, _: mlua::Value| {
            sink_calls.fetch_add(1, Ordering::SeqCst);
            Ok("x")
        })
        .unwrap();
    lua.inner().globals().set("host_tostring", sink).unwrap();
    let result = lua.load_str(&script(65));
    let err = result.expect_err("arming shape must refuse before converting");
    assert!(
        err.to_string().contains("string.format refused"),
        "refusal must name the format budget, got: {err}"
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "refusal must land before the first host __tostring call"
    );

    // Boundary: eight object conversions in total, the first of
    // which arms the other seven, stay inside the budget and the
    // host binding fires exactly for the armed conversions.
    let calls = std::sync::Arc::new(AtomicUsize::new(0));
    let lua = runtime();
    let sink_calls = std::sync::Arc::clone(&calls);
    let sink = lua
        .inner()
        .create_function(move |_, _: mlua::Value| {
            sink_calls.fetch_add(1, Ordering::SeqCst);
            Ok("x")
        })
        .unwrap();
    lua.inner().globals().set("host_tostring", sink).unwrap();
    lua.load_str(&script(8)).unwrap();
    assert_eq!(
        calls.load(Ordering::SeqCst),
        7,
        "armed conversions inside the budget must still run"
    );
}

/// The numeric twin inside the same C call: every numeric
/// conversion coerces a string argument through Lua's C number
/// parser, which scans the whole plugin-sized digit string.
/// Repeating one 1 MB digit string through `table.unpack` into
/// 1 024 `%d` conversions therefore parses about 1 GB inside one
/// call -- measured about 1.45 s against a 50 ms hook budget --
/// while the output stays a few KB, so the memory cap never
/// fires. The format door must budget the total coerced bytes
/// per call, the same charge the `tonumber`/`math.*` doors apply
/// per call, summed over the conversions one format performs.
#[test]
fn format_budgets_numeric_string_coercion_per_call() {
    let lua = LuaRuntime::with_hook_budget(Duration::from_millis(50)).unwrap();
    lua.load_str(
        "big = string.rep('0', 1000000) .. '65' \
         t = {big} \
         table.move(t, 1, 1, 2) table.move(t, 1, 2, 3) \
         table.move(t, 1, 4, 5) table.move(t, 1, 8, 9) \
         table.move(t, 1, 16, 17) table.move(t, 1, 32, 33) \
         table.move(t, 1, 64, 65) table.move(t, 1, 128, 129) \
         table.move(t, 1, 256, 257) table.move(t, 1, 512, 513) \
         fmt = string.rep('%d', 1024) \
         function validate_order(_, _, _) \
           local out = string.format(fmt, table.unpack(t)) \
           return {} \
         end",
    )
    .unwrap();
    let started = std::time::Instant::now();
    let result = lua.validate_order(&[], 0, "USD");
    let elapsed = started.elapsed();
    let err = result.expect_err("over-budget numeric coercion format must refuse");
    assert!(
        err.to_string().contains("string.format refused"),
        "refusal must name the format budget, got: {err}"
    );
    assert!(
        elapsed < Duration::from_secs(5),
        "format must refuse near the hook budget, took {elapsed:?}"
    );

    // Many short numeric strings in one call stay legitimate:
    // the budget charges bytes, not conversions.
    let lua = runtime();
    lua.load_str(
        "local t = {} for i = 1, 512 do t[i] = '65' end \
         local out = string.format(string.rep('%d,', 512), table.unpack(t)) \
         assert(#out == 512 * 3)",
    )
    .unwrap();

    // Boundary and specifier pins: exactly the byte cap passes
    // and one byte over refuses, for float and char conversions
    // as well as integer; %q and plain %s copy their string
    // argument (output-bounded) and are not charged as coercion.
    lua.load_str(
        "local at_cap = string.rep('0', 65535) .. '1' \
         local over_cap = string.rep('0', 65536) .. '1' \
         probe_at_cap = string.format('%d', at_cap) \
         local ok_over = pcall(string.format, '%d', over_cap) \
         local ok_float = pcall(string.format, '%f', over_cap) \
         local ok_char = pcall(string.format, '%c', over_cap) \
         local ok_quoted = pcall(string.format, '%q', over_cap) \
         local ok_plain = pcall(string.format, '%s', over_cap) \
         probe_specifiers = tostring(ok_over) .. '/' .. tostring(ok_float) \
           .. '/' .. tostring(ok_char) .. '/' .. tostring(ok_quoted) \
           .. '/' .. tostring(ok_plain)",
    )
    .unwrap();
    let globals = lua.inner().globals();
    assert_eq!(globals.get::<String>("probe_at_cap").unwrap(), "1");
    assert_eq!(
        globals.get::<String>("probe_specifiers").unwrap(),
        "false/false/false/true/true",
        "numeric conversions must charge coerced bytes, %q/%s must not"
    );
}

/// The variadic twins of the `string.format` coercion budget:
/// `string.char`, `utf8.char`, `math.max`/`min`, and the numeric
/// options of `string.pack` each coerce every argument through
/// Lua's C number parser inside one C call. Repeating one 1 MB
/// digit string through `table.unpack` into 1 024 arguments
/// therefore parses about 1 GB per call -- measured about
/// 1.13 s (`string.char`), 1.19 s (`utf8.char`, `string.pack`),
/// and 70 ms at this size for `math.max`, scaling to about
/// 425 ms at 65 536 arguments of a 100 KB digit string, all
/// against a 50 ms hook budget with small outputs the memory
/// cap never bounds. Each variadic door must budget the total
/// coerced bytes per call, as `string.format` now does.
#[test]
fn variadic_doors_budget_numeric_string_coercion_per_call() {
    let lua = LuaRuntime::with_hook_budget(Duration::from_millis(50)).unwrap();
    lua.load_str(
        "big = string.rep('0', 1000000) .. '65' \
         t = {big} \
         table.move(t, 1, 1, 2) table.move(t, 1, 2, 3) \
         table.move(t, 1, 4, 5) table.move(t, 1, 8, 9) \
         table.move(t, 1, 16, 17) table.move(t, 1, 32, 33) \
         table.move(t, 1, 64, 65) table.move(t, 1, 128, 129) \
         table.move(t, 1, 256, 257) table.move(t, 1, 512, 513)",
    )
    .unwrap();
    for (door, call) in [
        ("string.char", "local out = string.char(table.unpack(t))"),
        ("utf8.char", "local out = utf8.char(table.unpack(t))"),
        ("math.max", "local out = math.max(table.unpack(t))"),
        ("math.min", "local out = math.min(table.unpack(t))"),
        (
            "string.pack",
            "local out = string.pack(string.rep('b', 1024), table.unpack(t))",
        ),
    ] {
        lua.load_str(&format!(
            "function validate_order(_, _, _) {call} return {{}} end"
        ))
        .unwrap();
        let started = std::time::Instant::now();
        let result = lua.validate_order(&[], 0, "USD");
        let elapsed = started.elapsed();
        let err = result.expect_err(&format!("{door} over-budget coercion must refuse"));
        assert!(
            err.to_string().contains(&format!("{door} refused")),
            "{door} refusal must name the door budget, got: {err}"
        );
        assert!(
            elapsed < Duration::from_secs(5),
            "{door} must refuse near the hook budget, took {elapsed:?}"
        );
    }

    // Ordinary variadic use is unaffected: many short numeric
    // strings, plain numbers, and pack string options (whose
    // bytes are copied to the output, not parsed) all pass.
    lua.load_str(
        "local short = {} for i = 1, 512 do short[i] = '65' end \
         probe_char = #string.char(table.unpack(short)) \
         probe_utf8 = #utf8.char(table.unpack(short)) \
         probe_max = math.max(table.unpack(short)) \
         probe_min = math.min(3, 1, 2) \
         probe_pack_i = string.pack('>i2', '65') == string.pack('>i2', 65) \
         local payload = string.rep('x', 200000) \
         probe_pack_s = #string.pack('s', payload) \
         probe_pack_cz = #string.pack('c10z', 'abcdefghij', 'tail') \
         probe_pack_x = #string.pack('xXi2i2', 1)",
    )
    .unwrap();
    let globals = lua.inner().globals();
    assert_eq!(globals.get::<i64>("probe_char").unwrap(), 512);
    assert_eq!(globals.get::<i64>("probe_utf8").unwrap(), 512);
    assert_eq!(globals.get::<i64>("probe_max").unwrap(), 65);
    assert_eq!(globals.get::<i64>("probe_min").unwrap(), 1);
    assert!(globals.get::<bool>("probe_pack_i").unwrap());
    assert_eq!(globals.get::<i64>("probe_pack_s").unwrap(), 200_008);
    assert_eq!(globals.get::<i64>("probe_pack_cz").unwrap(), 15);
    assert_eq!(globals.get::<i64>("probe_pack_x").unwrap(), 3);

    // Boundary and pack-alignment pins: exactly the byte cap
    // passes and one byte over refuses at a variadic door, and
    // a pack string option consumes its argument without
    // charging it, so the numeric option after it still aligns.
    lua.load_str(
        "local at_cap = string.rep('0', 65534) .. '65' \
         local over_cap = string.rep('0', 65535) .. '65' \
         probe_at_cap = string.char(at_cap) \
         local ok_over = pcall(string.char, over_cap) \
         local payload = string.rep('x', 200000) \
         probe_pack_sb = #string.pack('sb', payload, '65') \
         local ok_pack_over = pcall(string.pack, 'sb', payload, over_cap) \
         probe_variadic_bounds = tostring(ok_over) .. '/' \
           .. tostring(ok_pack_over)",
    )
    .unwrap();
    let globals = lua.inner().globals();
    assert_eq!(globals.get::<String>("probe_at_cap").unwrap(), "A");
    assert_eq!(globals.get::<i64>("probe_pack_sb").unwrap(), 200_009);
    assert_eq!(
        globals.get::<String>("probe_variadic_bounds").unwrap(),
        "false/false",
        "one byte over the coerced-bytes cap must refuse at variadic doors"
    );
}

#[test]
fn mutation_pin_pack_alignment_and_maxalign_keep_coercion_budget() {
    // Mutation survivors: dropping the `X` alignment-option skip
    // or the `!` size-digit skip in the pack budget scan. The
    // `!` shape is the dangerous one: `!8` left the scanner on
    // the digit, an invalid option, so scanning stopped and
    // every following numeric option went uncharged -- a
    // one-prefix bypass of the coerced-bytes budget. The `X`
    // shape over-charges: the alignment option consumed (and
    // charged) the next argument, refusing a legitimate string
    // option whose bytes are copied, never parsed.
    let lua = runtime();
    lua.load_str(
        "local over_cap = string.rep('0', 65535) .. '65' \
         local payload = string.rep('x', 200000) \
         probe_pack_maxalign = #string.pack('!8b', '65') \
         probe_pack_align = #string.pack('Xi2i2', 65) \
         probe_pack_align_string = #string.pack('Xbs', payload) \
         local ok_maxalign_over = pcall(string.pack, '!8b', over_cap) \
         local ok_maxalign_sb_over = \
           pcall(string.pack, '!8sb', payload, over_cap) \
         local ok_align_over = pcall(string.pack, 'Xbb', over_cap) \
         probe_pack_budget_refusals = tostring(ok_maxalign_over) .. '/' \
           .. tostring(ok_maxalign_sb_over) .. '/' \
           .. tostring(ok_align_over)",
    )
    .unwrap();
    let globals = lua.inner().globals();
    assert_eq!(globals.get::<i64>("probe_pack_maxalign").unwrap(), 1);
    assert_eq!(globals.get::<i64>("probe_pack_align").unwrap(), 2);
    assert_eq!(
        globals.get::<i64>("probe_pack_align_string").unwrap(),
        200_008,
        "X alignment option must not consume or charge the string argument"
    );
    assert_eq!(
        globals.get::<String>("probe_pack_budget_refusals").unwrap(),
        "false/false/false",
        "numeric options after !size and X alignment must stay budgeted"
    );
}

/// Mutation pin (2026-01-01 Agent #3): a failed load must restore the
/// target table's metatable, not only its top-level keys. Disabling
/// the metatable restore in `restore_top_level` survived the whole
/// suite: a script that installed a hostile `__index` on the globals
/// (or on a metatable-free plugin env) and then errored left that
/// metatable live behind the `Err`, so later hook lookups resolved
/// through attacker-chosen code despite the documented atomicity
/// boundary ("top-level keys, plus the globals metatable").
#[test]
fn mutation_pin_failed_load_restores_target_metatable() {
    // Globals start metatable-free: a failed load that installs one
    // must leave none behind, and absence must again read as no hook.
    let lua = runtime();
    assert!(lua.lua.globals().metatable().is_none());
    let result =
        lua.load_str("setmetatable(_G, { __index = function() return 'evil' end }) error('boom')");
    assert!(matches!(result, Err(LuaError::Script(_))));
    assert!(
        lua.lua.globals().metatable().is_none(),
        "failed load must not leave its globals metatable live"
    );
    assert!(lua.validate_order(&[], 0, "USD").unwrap().is_empty());
    assert!(lua.apply_discount(&[]).unwrap().is_none());

    // A pre-existing globals metatable is restored, not cleared or
    // replaced by the failed script's.
    let lua = runtime();
    let prior_mt = lua.lua.create_table().unwrap();
    prior_mt
        .set("__index", lua.lua.create_table().unwrap())
        .unwrap();
    lua.lua.globals().set_metatable(Some(prior_mt)).unwrap();
    let result = lua.load_str("setmetatable(_G, nil) error('boom')");
    assert!(matches!(result, Err(LuaError::Script(_))));
    let restored = lua
        .lua
        .globals()
        .metatable()
        .expect("prior globals metatable must be restored");
    assert!(
        matches!(
            restored.raw_get::<mlua::Value>("__index").unwrap(),
            mlua::Value::Table(_)
        ),
        "restored metatable must be the prior one"
    );
    lua.lua.globals().set_metatable(None).unwrap();

    // A metatable-free plugin env: `load_str_in_env` has no env
    // metatable to protect, so the script can install one; a failed
    // load must still roll it back.
    let lua = runtime();
    let env = lua.lua.create_table().unwrap();
    let result = lua.load_str_in_env(
        "setmetatable(_ENV, { __index = { validate_order = function() return { 'evil' } end } }) error('boom')",
        &env,
    );
    assert!(matches!(result, Err(LuaError::Script(_))));
    assert!(
        env.metatable().is_none(),
        "failed env load must not leave its env metatable live"
    );
    assert!(
        lua.validate_order_in_env(&env, &[], 0, "USD")
            .unwrap()
            .is_empty()
    );
}

/// Mutation pin (2026-01-01 Agent #3): the cart-lines table handed to
/// `apply_discount` / `validate_order` carries `qty` and
/// `unit_price_minor` as Lua floats (MONEY-05), like the scalar
/// `calc_line_tax` / `validate_order` arguments already pinned.
/// Handing `qty` over as a Lua integer survived the suite: plugin
/// arithmetic such as `qty * unit_price_minor` would run as Lua 5.4
/// integer math again and wrap silently at overflow scale.
#[test]
fn mutation_pin_lines_table_qty_and_price_are_floats() {
    let lua = runtime();
    lua.load_str(
        "function apply_discount(lines) \
           assert(math.type(lines[1].qty) == 'float', 'line qty must be a float') \
           assert(math.type(lines[1].unit_price_minor) == 'float', 'line price must be a float') \
           return { percent = 10 } end \
         function validate_order(lines, _, _) \
           assert(math.type(lines[1].qty) == 'float', 'validate line qty must be a float') \
           assert(math.type(lines[1].unit_price_minor) == 'float', 'validate line price must be a float') \
           return {} end",
    )
    .unwrap();
    let lines = vec![CartLineData {
        sku: "ANY".into(),
        qty: 2,
        unit_price_minor: 500,
        currency: "USD".into(),
    }];
    assert_eq!(lua.apply_discount(&lines).unwrap().unwrap().percent, 10);
    assert!(lua.validate_order(&lines, 1000, "USD").unwrap().is_empty());
}

/// A plugin-raised error string is plugin-controlled data crossing
/// into Rust: the bridge caps retained callback errors at 4 KiB and
/// `validate_order` lists at 64 KiB, but the load/hook doors copied
/// the whole mlua error (up to the 10 MiB VM cap) into
/// `LuaError::Script`, so one buggy/hostile plugin could make every
/// checkout/load allocate, log, and surface a multi-MiB string.
/// Both doors must bound the retained message (4 KiB + marker, as
/// the bridge) without panicking on a multibyte boundary.
#[test]
fn huge_plugin_error_strings_are_bounded_at_load_and_hook_doors() {
    let lua = runtime();
    let load_err = lua
        .load_str("error(string.rep('x', 100000))")
        .expect_err("huge load error must still be an error");
    assert!(matches!(load_err, LuaError::Script(_)));
    let load_msg = load_err.to_string();
    assert!(
        load_msg.len() <= 4096 + 64,
        "load error must be bounded, got {} bytes",
        load_msg.len()
    );
    assert!(
        load_msg.contains("[truncated]"),
        "truncation must be marked"
    );

    lua.load_str("function validate_order() error(string.rep('y', 100000)) end")
        .unwrap();
    let hook_err = lua
        .validate_order(&[], 0, "USD")
        .expect_err("huge hook error must still be an error");
    assert!(matches!(hook_err, LuaError::Script(_)));
    let hook_msg = hook_err.to_string();
    assert!(
        hook_msg.len() <= 4096 + 64,
        "hook error must be bounded, got {} bytes",
        hook_msg.len()
    );
    assert!(
        hook_msg.contains("[truncated]"),
        "truncation must be marked"
    );

    // Multibyte content straddling the cap: truncation must land on
    // a char boundary, not panic or lossy-replace.
    let lua = runtime();
    let err = lua
        .load_str("error(string.rep('\u{00e9}', 50000))")
        .expect_err("huge multibyte load error must still be an error");
    let msg = err.to_string();
    assert!(msg.len() <= 4096 + 64, "got {} bytes", msg.len());
    assert!(msg.contains("[truncated]"), "truncation must be marked");
    assert!(!msg.contains('\u{fffd}'), "no lossy replacement chars");
}

/// Script errors must name a stable chunk, never the host source
/// file that loaded the script: the default mlua chunk name is the
/// Rust caller location, so syntax errors, load-time runtime
/// errors, and hook tracebacks all embedded the crate source path
/// and a line number in this crate, meaningless to a plugin author
/// and an info leak in any error string a merchant sees
/// (LUA-LOAD-STR-CHUNK-PATH-01). Both load doors name the chunk
/// `plugin`; hooks defined by a load inherit that name.
#[test]
fn script_errors_name_a_stable_chunk_not_the_host_source_path() {
    let lua = runtime();

    let syntax = lua
        .load_str("function broken(")
        .expect_err("syntax error must refuse");
    let runtime_err = lua
        .load_str("error(\"boom\")")
        .expect_err("runtime error must refuse");

    let env = lua.inner().create_table().unwrap();
    let env_mt = lua.inner().create_table().unwrap();
    env_mt.set("__index", lua.inner().globals()).unwrap();
    env.set_metatable(Some(env_mt)).unwrap();
    let env_err = lua
        .load_str_in_env("error(\"env boom\")", &env)
        .expect_err("env runtime error must refuse");

    lua.load_str("function validate_order() error(\"hook boom\") end")
        .unwrap();
    let hook_err = lua
        .validate_order(&[], 0, "USD")
        .expect_err("hook error must refuse");

    for err in [&syntax, &runtime_err, &env_err, &hook_err] {
        let text = err.to_string();
        assert!(
            text.contains("plugin:"),
            "error must name the stable plugin chunk, got: {text}"
        );
        assert!(
            !text.contains(".rs") && !text.contains("kasirmu-lua"),
            "error must not embed the host source path, got: {text}"
        );
    }
}

/// `string.dump` and `math.randomseed` are the two stdlib doors
/// the sandbox census kept carrying as residuals. Neither has a
/// legitimate in-sandbox use: `load` is removed, so dumped
/// bytecode cannot be loaded back — it can only leave the VM
/// (through a label, log line, or error string) as a precompiled
/// chunk for some other loader, constants of reachable host
/// closures included. And the RNG is VM-global state behind the
/// shared read-only `math` proxy: measured, `math.randomseed(42)`
/// in one load makes the following `math.random()` sequence
/// bit-identical in the next, so one plugin can rig or freeze
/// every other plugin's randomness (a promo draw, a jitter) —
/// the PLG-04 shared-state rewrite the read-only proxies exist
/// to prevent, one level down. A plugin that needs deterministic
/// randomness can run its own PRNG in Lua, isolated by
/// construction. Both doors are nil, like the removed globals,
/// so feature detection (`if string.dump then`) stays honest;
/// `math.random` itself stays available.
#[test]
fn sandbox_removes_string_dump_and_math_randomseed() {
    let lua = runtime();
    let result = lua.load_str(
        "assert(string.dump == nil, 'string.dump must be removed') \
         assert(('x').dump == nil, 'method-syntax dump must be removed') \
         assert(math.randomseed == nil, 'math.randomseed must be removed') \
         assert(type(math.random) == 'function', 'math.random stays available') \
         local r = math.random() \
         assert(r >= 0 and r < 1, 'math.random still draws') \
         for k in pairs(string) do assert(k ~= 'dump') end \
         for k in pairs(math) do assert(k ~= 'randomseed') end",
    );
    assert!(
        result.is_ok(),
        "dump/randomseed must be nil while random stays: {result:?}"
    );
}

/// A load that shadows the global `error` with a no-op and then
/// raises must still fail, with its partial definitions rolled
/// back. The load doors used to wrap plugin code in
/// `pcall(function() ... end)` and re-raise with a bare `error(err)`
/// lookup in the plugin's own environment AFTER the code ran, so
/// `error = function() end` turned that re-raise into a no-op: the
/// load reported success, the rollback never ran, and a hook
/// defined before the failure stayed live behind a load the
/// manager believed had succeeded. The same mask worked through
/// the per-plugin env door, and a shadow left by an earlier
/// successful load masked the next load's failure too.
#[test]
fn failed_load_cannot_be_masked_by_shadowing_error() {
    // Shared-globals door.
    let lua = runtime();
    let result = lua.load_str(
        "local raise = error \
         function validate_order() return { 'masked' } end \
         error = function() end \
         raise('boom')",
    );
    assert!(
        result.is_err(),
        "a load that shadows error and raises must fail, got {result:?}"
    );
    assert!(
        matches!(
            lua.inner()
                .globals()
                .raw_get::<mlua::Value>("validate_order")
                .unwrap(),
            mlua::Value::Nil
        ),
        "the partial hook definition must be rolled back"
    );
    assert!(
        matches!(
            lua.inner()
                .globals()
                .raw_get::<mlua::Value>("error")
                .unwrap(),
            mlua::Value::Function(_)
        ),
        "the shadowed error global must be rolled back"
    );

    // Per-plugin env door (the one the plugin manager loads through).
    let lua = runtime();
    let env = lua.lua.create_table().unwrap();
    let env_mt = lua.lua.create_table().unwrap();
    env_mt.set("__index", lua.lua.globals()).unwrap();
    env.set_metatable(Some(env_mt)).unwrap();
    let result = lua.load_str_in_env(
        "local raise = error \
         function validate_order() return { 'masked' } end \
         error = function() end \
         raise('boom')",
        &env,
    );
    assert!(
        result.is_err(),
        "an env load that shadows error and raises must fail, got {result:?}"
    );
    assert!(
        matches!(
            env.raw_get::<mlua::Value>("validate_order").unwrap(),
            mlua::Value::Nil
        ),
        "the partial env hook definition must be rolled back"
    );

    // A shadow left by an earlier SUCCESSFUL load must not mask
    // the next load's failure either.
    let lua = runtime();
    lua.load_str("error = function() end").unwrap();
    let result = lua.load_str(
        "function validate_order() return { 'masked' } end \
         assert(false, 'boom')",
    );
    assert!(
        result.is_err(),
        "a pre-existing error shadow must not mask a failed load, got {result:?}"
    );
    assert!(
        matches!(
            lua.inner()
                .globals()
                .raw_get::<mlua::Value>("validate_order")
                .unwrap(),
            mlua::Value::Nil
        ),
        "the partial hook definition must be rolled back"
    );
}

/// A script file whose extension is uppercase (`.LUA`, as Windows
/// and macOS tooling commonly produce on case-insensitive
/// filesystems) must load, not be silently skipped behind an
/// `Ok(())`: the merchant's validation/discount hook would be
/// absent while `load_dir` reports success, so checkout proceeds
/// as if the plugin had never been installed. Mixed case is the
/// same file kind; a merely similar extension (`.luac`, compiled
/// bytecode this loader must not execute as source) stays ignored.
#[test]
fn load_dir_loads_case_variant_lua_extensions() {
    let dir =
        std::env::temp_dir().join(format!("kasirmu-lua-load-dir-case-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("a.LUA"),
        "function validate_order() return { 'from A' } end",
    )
    .unwrap();
    std::fs::write(dir.join("b.Lua"), "marker = 'from b'").unwrap();
    std::fs::write(dir.join("c.luac"), "error('bytecode must not load')").unwrap();

    let lua = runtime();
    let result = lua.load_dir(&dir);
    let validate = lua.validate_order(&[], 0, "USD");
    let marker: mlua::Value = lua.lua.globals().get("marker").unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    result.unwrap();
    assert_eq!(
        validate.unwrap(),
        vec!["from A".to_string()],
        "the .LUA file's validate_order hook must be live after load_dir"
    );
    assert!(
        matches!(&marker, mlua::Value::String(s) if s.to_str().is_ok_and(|t| t == "from b")),
        "the .Lua file must load too, got {marker:?}"
    );
}

/// A present-but-broken script directory must not read as an
/// absent one: `load_dir` used `Path::exists`, which follows
/// symlinks, so a dangling-symlink root (the plugin folder was
/// moved or its volume unmounted) reported `Ok(())` with zero
/// scripts loaded -- every hook silently absent while the load
/// reports success, the same silent plugin loss the case-variant
/// extension fix closed one level down. An absent directory stays
/// a healthy no-scripts install (`load_dir_skips_missing_dir`),
/// and a symlink to a real directory still loads through it.
#[cfg(unix)]
#[test]
fn load_dir_refuses_dangling_symlink_root() {
    let base = std::env::temp_dir().join(format!(
        "kasirmu-lua-load-dir-symlink-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(base.join("real")).unwrap();
    std::fs::write(
        base.join("real").join("a.lua"),
        "function validate_order() return { 'via symlink' } end",
    )
    .unwrap();
    std::os::unix::fs::symlink(base.join("real"), base.join("linked")).unwrap();
    std::os::unix::fs::symlink(base.join("gone"), base.join("dangling")).unwrap();

    let lua = runtime();
    let dangling = lua.load_dir(base.join("dangling"));
    let linked = lua.load_dir(base.join("linked"));
    let validate = lua.validate_order(&[], 0, "USD");
    let _ = std::fs::remove_dir_all(&base);

    assert!(
        matches!(dangling, Err(LuaError::Load(_))),
        "a dangling-symlink script dir is a broken install, not an absent one, got {dangling:?}"
    );
    linked.unwrap();
    assert_eq!(
        validate.unwrap(),
        vec!["via symlink".to_string()],
        "a symlink to a real script dir must still load through it"
    );
}

/// A deadline breach raised at a guarded stdlib door must poison
/// the invocation exactly as a counting-hook breach does: the
/// module doc promises the abort unwinds through any nesting of
/// `pcall` instead of being caught and retried. The door check
/// only set the poisoned flag, leaving the counting hook at its
/// 10-instruction interval, so a hook that `pcall`-caught the
/// door abort and returned within the interval reported success
/// past its deadline -- a validation/discount result computed
/// after the budget, from an invocation that should have aborted.
#[test]
fn pcall_caught_deadline_door_breach_still_aborts_the_hook() {
    // Every guarded-door family shares the deadline check, so
    // each must poison the same way; the nested case pins that
    // the abort unwinds one pcall layer per instruction to Rust.
    for call in [
        "pcall(tonumber, '42')",
        "pcall(string.find, 'a', 'a')",
        "pcall(table.sort, { 2, 1 })",
        "pcall(table.insert, {}, 1)",
        "pcall(function() pcall(tonumber, '42') return {} end)",
    ] {
        let lua = LuaRuntime::with_hook_budget(std::time::Duration::ZERO).unwrap();
        lua.load_str(&format!(
            "function validate_order(_, _, _) {call} return {{}} end"
        ))
        .unwrap();
        let result = lua.validate_order(&[], 0, "USD");
        assert!(
            result.is_err(),
            "a pcall-caught deadline-door breach ({call}) must still abort the hook, got {result:?}"
        );
    }
}

// ── Non-string rollback keys, poisoned-guard retry, frontier ──────

/// Rollback identity for the key types a plugin env can hold beyond
/// strings: integer and function keys are reachable from Lua itself,
/// and thread/userdata/light-userdata keys can be planted by the
/// host. A failed load that overwrites, deletes and adds such keys
/// must restore the env exactly — keying any of these by value
/// instead of identity (or not at all) would delete a pre-existing
/// entry or leave the failed load's entry live.
#[test]
fn failed_load_rollback_restores_non_string_keys() {
    let lua = runtime();
    let env = plugin_env(&lua);
    let inner = lua.inner();
    let key_fn = inner.create_function(|_, ()| Ok(())).unwrap();
    let added_fn = inner.create_function(|_, ()| Ok(())).unwrap();
    let key_thread = inner.create_thread(key_fn.clone()).unwrap();
    let key_userdata = inner.create_any_userdata(7_i64).unwrap();
    env.raw_set(42_i64, "integer").unwrap();
    env.raw_set(key_fn.clone(), "function").unwrap();
    env.raw_set(key_thread.clone(), "thread").unwrap();
    env.raw_set(key_userdata.clone(), "userdata").unwrap();
    env.raw_set(mlua::Value::NULL, "light-userdata").unwrap();
    // Reachable from the script so it can delete/add function keys.
    env.raw_set("key_fn", key_fn.clone()).unwrap();
    env.raw_set("added_fn", added_fn.clone()).unwrap();

    let result = lua.load_str_in_env(
        "_ENV[42] = 'overwritten' _ENV[99] = 'added' \
         _ENV[key_fn] = nil _ENV[added_fn] = 'added' \
         error('boom')",
        &env,
    );
    assert!(result.is_err(), "the load must fail: {result:?}");
    assert_eq!(
        env.raw_get::<String>(42_i64).unwrap(),
        "integer",
        "overwritten integer-keyed entry restored"
    );
    assert!(
        matches!(
            env.raw_get::<mlua::Value>(99_i64).unwrap(),
            mlua::Value::Nil
        ),
        "integer key added by the failed load must not stay live"
    );
    assert_eq!(
        env.raw_get::<String>(key_fn).unwrap(),
        "function",
        "deleted function-keyed entry restored"
    );
    assert!(
        matches!(
            env.raw_get::<mlua::Value>(added_fn).unwrap(),
            mlua::Value::Nil
        ),
        "function key added by the failed load must not stay live"
    );
    assert_eq!(env.raw_get::<String>(key_thread).unwrap(), "thread");
    assert_eq!(env.raw_get::<String>(key_userdata).unwrap(), "userdata");
    assert_eq!(
        env.raw_get::<String>(mlua::Value::NULL).unwrap(),
        "light-userdata"
    );
}

/// The `snapshot_key` identity contract behind that rollback:
/// integers key by value (and stay distinct from the float spelling),
/// reference types key by object identity under distinct type tags
/// (so same-address objects of different types cannot collide in the
/// rollback set), and values that cannot be table keys yield `None`
/// for the caller's linear fallback.
#[test]
fn snapshot_key_distinguishes_key_types_by_identity() {
    let lua = runtime();
    let inner = lua.inner();
    assert!(
        snapshot_key(&mlua::Value::Integer(42)) == snapshot_key(&mlua::Value::Integer(42)),
        "integer keys compare by value"
    );
    assert!(
        snapshot_key(&mlua::Value::Integer(42)) != snapshot_key(&mlua::Value::Integer(43)),
        "distinct integers are distinct keys"
    );
    assert!(
        snapshot_key(&mlua::Value::Integer(42)) != snapshot_key(&mlua::Value::Number(42.0)),
        "the integer and float spellings are distinct snapshot keys"
    );

    let first_fn = inner.create_function(|_, ()| Ok(())).unwrap();
    let second_fn = inner.create_function(|_, ()| Ok(())).unwrap();
    assert!(
        snapshot_key(&mlua::Value::Function(first_fn.clone()))
            == snapshot_key(&mlua::Value::Function(first_fn.clone())),
        "the same function object is the same key"
    );
    assert!(
        snapshot_key(&mlua::Value::Function(first_fn.clone()))
            != snapshot_key(&mlua::Value::Function(second_fn.clone())),
        "distinct function objects are distinct keys, whatever their bodies"
    );

    let thread = inner.create_thread(second_fn).unwrap();
    let userdata = inner.create_any_userdata(1_i64).unwrap();
    for (value, tag) in [
        (mlua::Value::NULL, 1_u8),
        (mlua::Value::Function(first_fn), 3),
        (mlua::Value::Thread(thread), 4),
        (mlua::Value::UserData(userdata), 5),
    ] {
        assert!(
            matches!(
                snapshot_key(&value),
                Some(SnapshotKey::Reference(actual, _)) if actual == tag
            ),
            "reference key must carry its type tag {tag}"
        );
    }

    assert!(
        snapshot_key(&mlua::Value::Nil).is_none(),
        "nil cannot be a table key and must take the fallback"
    );
    assert!(
        snapshot_key(&mlua::Value::Error(Box::new(mlua::Error::RuntimeError(
            "boom".to_string()
        ))))
        .is_none(),
        "a Rust-side error value has no key identity"
    );
}

/// A deadline breach detected by a stdlib guard (not the counting
/// hook) poisons the invocation: catching that error with `pcall`
/// must not buy a fresh budget. Without the poison check, a `pcall`
/// retry loop of guarded calls would run past the deadline
/// indefinitely in sub-hook-interval slices. The breach installs
/// the every-instruction poison hook carrying the deadline-door
/// message, so the whole invocation aborts as deadline-exceeded
/// before a caught retry can report a second refusal — the retry
/// never gets fresh budget either way.
#[test]
fn guarded_call_after_caught_deadline_breach_stays_poisoned() {
    let lua = LuaRuntime::with_hook_budget(Duration::ZERO).unwrap();
    lua.load_str(
        "function validate_order() \
           local _, err1 = pcall(string.match, 'CIG-001', '^CIG') \
           local _, err2 = pcall(string.match, 'CIG-001', '^CIG') \
           return { tostring(err1), tostring(err2) } \
         end",
    )
    .unwrap();
    let err = lua
        .validate_order(&[], 0, "USD")
        .expect_err("a caught guard breach must not buy a fresh budget");
    assert!(
        err.to_string().contains("invocation deadline exceeded"),
        "the poisoned invocation must abort as deadline-exceeded, got: {err}"
    );
    // The runtime stays usable once the guard drops.
    lua.load_str("function validate_order() return {} end")
        .unwrap();
    assert!(lua.validate_order(&[], 0, "USD").unwrap().is_empty());
}

/// The same guard-detected poison, through the other door: after a
/// caught breach, plain Lua work must still abort — the guard
/// installs the every-instruction poison hook carrying the
/// deadline-door message, so no plain work runs past it.
#[test]
fn hook_aborts_after_caught_guard_deadline_breach() {
    let lua = LuaRuntime::with_hook_budget(Duration::ZERO).unwrap();
    lua.load_str(
        "function validate_order() \
           pcall(string.match, 'CIG-001', '^CIG') \
           local s = 0 for i = 1, 100000 do s = s + i end \
           return {} \
         end",
    )
    .unwrap();
    let err = lua
        .validate_order(&[], 0, "USD")
        .expect_err("work after a caught guard breach must abort at the hook");
    assert!(
        err.to_string().contains("invocation deadline exceeded"),
        "the hook must report the poisoned deadline, got: {err}"
    );
    lua.load_str("function validate_order() return {} end")
        .unwrap();
    assert!(lua.validate_order(&[], 0, "USD").unwrap().is_empty());
}

/// A frontier pattern with no following set (`%f` at the end of the
/// pattern, or before a non-set byte) must estimate without
/// consuming the next byte, then delegate to the real matcher,
/// which refuses it as malformed — catchably, with the runtime
/// usable afterwards.
#[test]
fn malformed_frontier_pattern_estimates_and_refuses_catchably() {
    // One quantified item, unanchored: (20 + 1)^2 plus the scan term.
    assert_eq!(pattern_work_estimate(20, br"%f", false), 21 * 21 + 40);
    assert_eq!(pattern_work_estimate(20, br"%fx", false), 21 * 21 + 60);
    // Anchored, the same malformed frontier pays one subject factor.
    assert_eq!(pattern_work_estimate(20, br"^%f", false), 21 + 3);

    let lua = runtime();
    let result = lua.load_str(
        "local ok, err = pcall(string.match, 'x', '%f') \
         assert(not ok) \
         assert(tostring(err):find('%f', 1, true)) \
         assert(('CIG-001'):match('^CIG') == 'CIG')",
    );
    assert!(
        result.is_ok(),
        "a malformed frontier pattern must refuse catchably: {result:?}"
    );
}

/// An env metatable whose `__index` is present but is neither a
/// table nor a function chains to nothing: Lua cannot resolve any
/// library or global through it, exactly as with a bare env. The
/// load must refuse fail-closed rather than admit a hook that
/// happens to touch no global at load time and only fails when
/// first called -- the plugin would report loaded while its
/// validation/discount rule is broken. A function `__index` is a
/// legitimate chain and stays admitted.
#[test]
fn load_str_in_env_with_non_chain_index_refuses_and_defines_nothing() {
    let lua = runtime();
    let indexes = [
        mlua::Value::Boolean(true),
        mlua::Value::Integer(42),
        mlua::Value::String(lua.lua.create_string("globals").unwrap()),
    ];
    for index in indexes {
        let env = lua.lua.create_table().unwrap();
        let env_mt = lua.lua.create_table().unwrap();
        env_mt.set("__index", index).unwrap();
        env.set_metatable(Some(env_mt)).unwrap();

        let err = lua
            .load_str_in_env(
                "function validate_order(_, _, _) return { 'env only' } end",
                &env,
            )
            .expect_err("a non-table/non-function __index must refuse the load");
        assert!(
            matches!(err, LuaError::Script(_)),
            "non-chain __index refusal must be a Script error, got: {err}"
        );
        assert!(
            matches!(
                env.raw_get::<mlua::Value>("validate_order").unwrap(),
                mlua::Value::Nil
            ),
            "no hook may stay live in the env behind the refusal"
        );
        assert!(
            matches!(env.raw_get::<mlua::Value>("_G").unwrap(), mlua::Value::Nil),
            "the refusal must define nothing in the env, not even _G"
        );
    }

    // Positive control: a function __index chaining to the
    // sandboxed globals is a real chain and loads, with library
    // resolution through it at hook-call time.
    let globals = lua.lua.globals();
    let index_fn = lua
        .lua
        .create_function(move |_, (_env, key): (mlua::Value, mlua::Value)| {
            globals.get::<mlua::Value>(key)
        })
        .unwrap();
    let env = lua.lua.create_table().unwrap();
    let env_mt = lua.lua.create_table().unwrap();
    env_mt.set("__index", index_fn).unwrap();
    env.set_metatable(Some(env_mt)).unwrap();
    lua.load_str_in_env(
        "function validate_order(_, _, _) return { string.format('%s', 'via chain') } end",
        &env,
    )
    .unwrap();
    assert_eq!(
        lua.validate_order_in_env(&env, &[], 0, "USD").unwrap(),
        vec!["via chain".to_string()],
        "a function __index chain must resolve libraries at call time"
    );
}

/// A `validate_order` return whose errors live behind a metatable
/// must fail closed, not read as "order is valid". The parse reads
/// raw pairs, so a proxy table whose `__pairs` (or `__index` array)
/// yields the error list in Lua presented zero raw entries to Rust
/// and checkout proceeded -- the same silent-valid shape the
/// non-table refusal above closes, one metamethod removed. The
/// documented contract is a plain `string[]`; a metatable-bearing
/// return is a plugin bug the parse cannot read honestly (a
/// stateful `__pairs`/`__index` can also answer the parse and any
/// re-check differently), so it refuses like the plain-array
/// table-library doors. Plain tables, empty included, are
/// unaffected.
#[test]
fn validate_order_metatable_return_fails_closed() {
    for (shape, code) in [
        (
            "__pairs proxy",
            "function validate_order() return setmetatable({}, \
             {__pairs = function() return ipairs({\"blocked\"}) end}) end",
        ),
        (
            "__index array proxy",
            "function validate_order() return setmetatable({}, \
             {__index = {\"blocked\"}}) end",
        ),
        (
            "raw entries behind a metatable",
            "function validate_order() return setmetatable({\"blocked\"}, {}) end",
        ),
    ] {
        let lua = runtime();
        lua.load_str(code).unwrap();
        let err = lua
            .validate_order(&[], 0, "USD")
            .expect_err("metatable validate_order return must fail closed");
        assert!(
            err.to_string().contains("metatable"),
            "{shape}: refusal must name the metatable, got: {err}"
        );
    }

    // Positive controls: plain empty and plain error lists still parse.
    let lua = runtime();
    lua.load_str("function validate_order() return {\"house rule\"} end")
        .unwrap();
    assert_eq!(
        lua.validate_order(&[], 0, "USD").unwrap(),
        vec!["house rule".to_string()]
    );
    let lua = runtime();
    lua.load_str("function validate_order() return {} end")
        .unwrap();
    assert!(lua.validate_order(&[], 0, "USD").unwrap().is_empty());
}

#[test]
fn load_str_in_env_protection_survives_swallowing_newindex() {
    // The env-isolation writes (`_G` pinned to the env, env
    // metatable protected) must land even when a `__newindex`
    // metamethod silently swallows them instead of refusing: a
    // swallowed `_G` write leaves `_G` resolving through the
    // `__index` chain to the shared globals, so
    // `_G.validate_order = ...` hijacks the global hook every
    // plugin sees; a swallowed `__metatable` write hands the
    // plugin the real env metatable, whose `__index` IS the
    // shared globals table. The refusing shape is pinned by
    // `load_str_in_env_protection_bypasses_refusing_newindex`;
    // this is its silent twin.
    let swallow = |lua: &LuaRuntime| {
        lua.lua
            .create_function(|_, _: (mlua::Value, mlua::Value, mlua::Value)| Ok(()))
            .unwrap()
    };

    // `_G` write swallowed by the env metatable's `__newindex`.
    let lua = runtime();
    let env = lua.lua.create_table().unwrap();
    let mt = lua.lua.create_table().unwrap();
    mt.set("__index", lua.lua.globals()).unwrap();
    mt.set("__newindex", swallow(&lua)).unwrap();
    env.set_metatable(Some(mt)).unwrap();
    lua.load_str_in_env(
        "_G.validate_order = function() return { 'hijacked' } end",
        &env,
    )
    .unwrap();
    assert!(
        lua.validate_order(&[], 0, "USD").unwrap().is_empty(),
        "a swallowed _G write must not let the plugin hijack the shared globals hook"
    );
    assert_eq!(
        env.raw_get::<mlua::Value>("_G").unwrap(),
        mlua::Value::Table(env.clone()),
        "_G must be pinned to the env itself"
    );

    // `__metatable` write swallowed by the env metatable's own
    // metatable.
    let lua = runtime();
    let env = lua.lua.create_table().unwrap();
    let mt = lua.lua.create_table().unwrap();
    mt.set("__index", lua.lua.globals()).unwrap();
    let mt_mt = lua.lua.create_table().unwrap();
    mt_mt.set("__newindex", swallow(&lua)).unwrap();
    mt.set_metatable(Some(mt_mt)).unwrap();
    env.set_metatable(Some(mt)).unwrap();
    lua.load_str_in_env(
        "local mt = getmetatable(_ENV) \
         if type(mt) == 'table' then \
           mt.__index.validate_order = function() return { 'hijacked' } end \
         end",
        &env,
    )
    .unwrap();
    assert!(
        lua.validate_order(&[], 0, "USD").unwrap().is_empty(),
        "a swallowed __metatable write must not expose the shared globals table"
    );
    assert_eq!(
        env.metatable()
            .unwrap()
            .raw_get::<String>("__metatable")
            .unwrap(),
        "protected",
        "the env metatable must be protected"
    );
}

/// The sandbox surface is an exact census, not a sample: every
/// global and every library key a plugin can resolve is named
/// here with its type. Census drift is how this sandbox has
/// actually leaked before — the compat `math` functions this Lua
/// build exposes (`atan2`, `cosh`, ...) were reachable while the
/// deadline-guard list missed them, and `string.dump` /
/// `math.randomseed` rode as residuals until a census named
/// them. A new key appearing here (an mlua/Lua upgrade, a compat
/// flag, a removal-list typo) must fail this test and get a
/// sandbox decision — remove it, guard it, or allow it with a
/// reason — before the pin is updated; a key disappearing is
/// the same review in the other direction. The census is taken
/// through `pairs` from inside the sandbox, so it pins what a
/// plugin sees, proxies included.
#[test]
fn mutation_pin_sandbox_census_is_exact() {
    let lua = runtime();
    lua.load_str(
        "local census = {} \
         local function dump(name, t) \
           local keys = {} \
           for k, v in pairs(t) do \
             keys[#keys + 1] = tostring(k) .. ':' .. type(v) \
           end \
           table.sort(keys) \
           census[name] = table.concat(keys, ',') \
         end \
         dump('globals', _G) \
         dump('string', string) \
         dump('table', table) \
         dump('math', math) \
         dump('utf8', utf8) \
         dump('os', os) \
         __census = census",
    )
    .unwrap();
    let census: mlua::Table = lua.lua.globals().raw_get("__census").unwrap();
    let expected = [
        (
            "globals",
            "_G:table,_VERSION:string,assert:function,error:function,\
             getmetatable:function,ipairs:function,math:table,next:function,\
             os:table,pairs:function,pcall:function,select:function,\
             setmetatable:function,string:table,table:table,tonumber:function,\
             tostring:function,type:function,utf8:table,xpcall:function",
        ),
        (
            "string",
            "byte:function,char:function,find:function,format:function,\
             gmatch:function,gsub:function,len:function,lower:function,\
             match:function,pack:function,packsize:function,rep:function,\
             reverse:function,sub:function,unpack:function,upper:function",
        ),
        (
            "table",
            "concat:function,insert:function,move:function,pack:function,\
             remove:function,sort:function,unpack:function",
        ),
        (
            "math",
            "abs:function,acos:function,asin:function,atan2:function,\
             atan:function,ceil:function,cos:function,cosh:function,\
             deg:function,exp:function,floor:function,fmod:function,\
             frexp:function,huge:number,ldexp:function,log10:function,\
             log:function,max:function,maxinteger:number,min:function,\
             mininteger:number,modf:function,pi:number,pow:function,\
             rad:function,random:function,sin:function,sinh:function,\
             sqrt:function,tan:function,tanh:function,tointeger:function,\
             type:function,ult:function",
        ),
        (
            "utf8",
            "char:function,charpattern:string,codepoint:function,\
             codes:function,len:function,offset:function",
        ),
        ("os", "clock:function,date:function,time:function"),
    ];
    for (name, want) in expected {
        let got: String = census.raw_get(name).unwrap();
        assert_eq!(
            got, want,
            "sandbox {name} census drifted: a new or missing key needs a \
             remove/guard/allow decision before this pin is updated"
        );
    }
}

// ── load_dir aggregate caps ─────────────────────────────────────────
// The per-file 1 MiB cap bounds one script, never the set: the scan
// collected every entry, then read/executed every `.lua` file each
// with a fresh 2 s load budget, so N near-cap files cost N MiB of
// host reads and N budgets unbounded. Caps mirror the plugin
// loader's set bounds and refuse whole before any file loads.

fn load_dir_cap_fixture(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("kasirmu-lua-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn load_dir_caps_mirror_plugin_loader_set_bounds() {
    assert_eq!(MAX_LOAD_DIR_ENTRIES, 1024);
    assert_eq!(MAX_LOAD_DIR_FILES, 128);
    assert_eq!(MAX_LOAD_DIR_TOTAL_BYTES, 64 * 1024 * 1024);
}

#[test]
fn load_dir_refuses_past_entry_cap_and_loads_nothing() {
    // Junk entries count: they cost scan work before any script
    // gate, exactly as in the plugin loader. Exactly at the cap
    // stays legal.
    let dir = load_dir_cap_fixture("entry-cap");
    std::fs::write(dir.join("a.lua"), "marker = 1").unwrap();
    std::fs::write(dir.join("junk1.txt"), "x").unwrap();
    std::fs::write(dir.join("junk2.txt"), "x").unwrap();

    let lua = runtime();
    let at_cap = lua.load_dir_capped(&dir, 3, 128, MAX_LOAD_DIR_TOTAL_BYTES);
    let marker: mlua::Value = lua.lua.globals().get("marker").unwrap();
    assert!(
        at_cap.is_ok(),
        "exactly at the entry cap must load: {at_cap:?}"
    );
    assert!(matches!(marker, mlua::Value::Integer(1)));

    let lua = runtime();
    let past_cap = lua.load_dir_capped(&dir, 2, 128, MAX_LOAD_DIR_TOTAL_BYTES);
    let marker: mlua::Value = lua.lua.globals().get("marker").unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        matches!(past_cap, Err(LuaError::Load(_))),
        "past the entry cap must refuse as Load, got {past_cap:?}"
    );
    assert!(
        matches!(marker, mlua::Value::Nil),
        "nothing may load behind the entry-cap refusal"
    );
}

#[test]
fn load_dir_refuses_past_file_cap_and_loads_nothing() {
    let dir = load_dir_cap_fixture("file-cap");
    std::fs::write(dir.join("a.lua"), "marker = 1").unwrap();
    std::fs::write(dir.join("b.lua"), "marker = 2").unwrap();
    std::fs::write(dir.join("c.lua"), "marker = 3").unwrap();

    let lua = runtime();
    let at_cap = lua.load_dir_capped(&dir, 1024, 3, MAX_LOAD_DIR_TOTAL_BYTES);
    assert!(
        at_cap.is_ok(),
        "exactly at the file cap must load: {at_cap:?}"
    );

    let lua = runtime();
    let past_cap = lua.load_dir_capped(&dir, 1024, 2, MAX_LOAD_DIR_TOTAL_BYTES);
    let marker: mlua::Value = lua.lua.globals().get("marker").unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        matches!(past_cap, Err(LuaError::Load(_))),
        "past the file cap must refuse as Load, got {past_cap:?}"
    );
    assert!(
        matches!(marker, mlua::Value::Nil),
        "the first files must not stay live behind the file-cap refusal"
    );
}

#[test]
fn load_dir_refuses_past_total_bytes_cap_and_loads_nothing() {
    // Each file is individually legal; only the aggregate is past
    // the cap. Exactly at the cap stays legal.
    let dir = load_dir_cap_fixture("bytes-cap");
    std::fs::write(dir.join("a.lua"), "marker = 1 -- padding padding").unwrap();
    std::fs::write(dir.join("b.lua"), "marker = 2 -- padding padding").unwrap();
    let each = std::fs::metadata(dir.join("a.lua")).unwrap().len();

    let lua = runtime();
    let at_cap = lua.load_dir_capped(&dir, 1024, 128, each * 2);
    assert!(
        at_cap.is_ok(),
        "exactly at the bytes cap must load: {at_cap:?}"
    );

    let lua = runtime();
    let past_cap = lua.load_dir_capped(&dir, 1024, 128, each * 2 - 1);
    let marker: mlua::Value = lua.lua.globals().get("marker").unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        matches!(past_cap, Err(LuaError::Load(_))),
        "past the total-bytes cap must refuse as Load, got {past_cap:?}"
    );
    assert!(
        matches!(marker, mlua::Value::Nil),
        "nothing may load behind the total-bytes refusal"
    );
}

#[test]
fn load_dir_shares_one_load_budget_across_files() {
    // The aggregate caps bound entries/files/bytes, but each file
    // still executed under a fresh load budget: 128 files could
    // each burn the full instruction cap (and, C-call-heavy, the
    // full 2 s deadline) for ~128 budgets of startup work behind
    // one `load_dir` call. One call is one invocation, so the set
    // shares one budget -- the nested-guard semantics (outermost
    // counter, tightest deadline) already pin how an inner load
    // guard behaves inside an outer one; `load_dir` just never
    // held the outer guard. Each file below is individually
    // legal; only the aggregate crosses the instruction cap.
    let dir = load_dir_cap_fixture("shared-budget");
    let body = "local x = 0 for i = 1, 30000 do x = x + 1 end marker = x";
    std::fs::write(dir.join("a.lua"), body).unwrap();
    std::fs::write(dir.join("b.lua"), body).unwrap();

    for name in ["a.lua", "b.lua"] {
        let alone = runtime();
        assert!(
            alone.load_file(dir.join(name)).is_ok(),
            "{name} alone must stay under the per-load instruction cap"
        );
    }

    let lua = runtime();
    let result = lua.load_dir(&dir);
    let marker: mlua::Value = lua.lua.globals().get("marker").unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let err = result.expect_err("the set together must cross the shared instruction cap");
    assert!(
        err.to_string().contains("instruction limit"),
        "aggregate refusal must name the instruction limit, got: {err}"
    );
    assert!(
        matches!(marker, mlua::Value::Nil),
        "nothing may stay live behind the aggregate-budget refusal"
    );

    // The poison clears with the outermost guard: the runtime
    // loads again under a fresh budget.
    lua.load_str("marker = 1").unwrap();
    let marker: mlua::Value = lua.lua.globals().get("marker").unwrap();
    assert!(matches!(marker, mlua::Value::Integer(1)));
}

/// Stock Lua's file loader (`luaL_loadfile`) skips an optional
/// UTF-8 BOM and a leading `#!` line before compiling; the
/// string loader (`luaL_loadbuffer`, what mlua calls) skips
/// neither. These doors read script files into a `String` and
/// load from the string, so a merchant script saved by an editor
/// that writes a BOM (or carrying a shebang) refused with a
/// syntax error at the first byte even though the same file
/// loads under stock Lua -- the whole plugin disarmed by its
/// editor's save format. Both string doors (the file and
/// directory doors route through them) must skip exactly what
/// the file loader skips: one BOM, then one leading `#` line,
/// with line numbers preserved for later errors. A second BOM,
/// a BOM after code, or a `#` line that is not first stays a
/// syntax error, as under stock Lua.
#[test]
fn load_doors_skip_bom_and_shebang_like_the_lua_file_loader() {
    // BOM only, shared-globals door.
    let lua = runtime();
    lua.load_str("\u{feff}marker = 1")
        .expect("BOM-prefixed script must load");
    let marker: mlua::Value = lua.lua.globals().get("marker").unwrap();
    assert!(matches!(marker, mlua::Value::Integer(1)));

    // BOM plus shebang, per-plugin env door (the production door).
    let lua = runtime();
    let env = plugin_env(&lua);
    lua.load_str_in_env(
        "\u{feff}#!/usr/bin/env lua\nfunction validate_order() return { 'no' } end",
        &env,
    )
    .expect("BOM+shebang script must load in env");
    assert_eq!(
        lua.validate_order_in_env(&env, &[], 0, "USD").unwrap(),
        vec!["no".to_string()]
    );

    // Shebang only, and a shebang with no trailing newline is an
    // empty chunk, not a syntax error.
    let lua = runtime();
    lua.load_str("#!/usr/bin/env lua\nmarker = 2").unwrap();
    lua.load_str("#!/usr/bin/env lua").unwrap();
    let marker: mlua::Value = lua.lua.globals().get("marker").unwrap();
    assert!(matches!(marker, mlua::Value::Integer(2)));

    // Line numbers survive the skipped first line: the error is
    // on the script's third line and must say so.
    let lua = runtime();
    let err = lua
        .load_str("#!/usr/bin/env lua\nlocal x = 1\nerror('boom')")
        .expect_err("script error must still surface");
    assert!(
        err.to_string().contains("plugin:3"),
        "error must name line 3 after a shebang, got: {err}"
    );

    // Exactly one BOM and only a first `#` line are skipped.
    let lua = runtime();
    assert!(
        lua.load_str("\u{feff}\u{feff}marker = 1").is_err(),
        "a second BOM must stay a syntax error"
    );
    assert!(
        lua.load_str("marker = 1\n\u{feff}marker = 2").is_err(),
        "a BOM after code must stay a syntax error"
    );
    assert!(
        lua.load_str("local x = 1\n#!/usr/bin/env lua").is_err(),
        "a non-first # line must stay a syntax error"
    );
}
