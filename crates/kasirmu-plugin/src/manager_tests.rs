use super::*;
use std::path::PathBuf;

// ── Helpers ────────────────────────────────────────────────────────

/// Create a temp plugin directory with `plugin.toml` and `script.lua`,
/// declaring the given `required_permissions`.
/// Returns (TempDir, plugins_root_dir) — the TempDir must be kept alive.
///
/// Fixtures are unsigned, so tests load them through the explicit
/// dev-mode constructor (G8.1); the fail-closed production default is
/// pinned separately. Also writes a `plugin-grants.json` approving exactly the declared
/// permissions. The operator grant gate (C2) refuses a plugin whose
/// permissions were never approved, so a fixture that declared permissions
/// without granting them would now fail to load — and every test here is about
/// hook behaviour, not about the gate. The gate itself, including the refusal
/// case, is tested in `grants_tests.rs`.
fn create_plugin_dir(
    name: &str,
    lua_content: &str,
    perms: &[&str],
) -> (tempfile::TempDir, PathBuf) {
    let dir = kasirmu_test_support::tempdir();
    let plugin_dir = dir.path().join(name);
    std::fs::create_dir_all(&plugin_dir).unwrap();

    let perms_list = perms
        .iter()
        .map(|p| format!("\"{p}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let manifest = format!(
        "[plugin]\nname = \"{name}\"\nversion = \"1.0.0\"\n\n[capabilities]\nscripts = [\"script.lua\"]\n\n[permissions]\nrequired_permissions = [{perms_list}]\n"
    );
    std::fs::write(plugin_dir.join("plugin.toml"), manifest).unwrap();
    std::fs::write(plugin_dir.join("script.lua"), lua_content).unwrap();

    // Approve exactly what the manifest declares (see the doc comment above).
    std::fs::write(
        dir.path().join(crate::grants::GRANTS_FILE_NAME),
        format!("{{\"schema_version\":1,\"grants\":{{\"{name}\":[{perms_list}]}}}}"),
    )
    .unwrap();

    let plugins_root = dir.path().to_path_buf();
    (dir, plugins_root)
}

/// Approve the declared permissions of EVERY plugin directory under
/// `plugins_root`, writing one `plugin-grants.json`.
///
/// Scans the directory rather than taking a plugin name, so a multi-plugin
/// fixture is approved in one call and the file is built once — no merge, no
/// chance of a later call withdrawing an earlier approval.
fn grant_all_declared(plugins_root: &std::path::Path) {
    let mut map = serde_json::Map::new();
    for entry in std::fs::read_dir(plugins_root).unwrap() {
        let entry = entry.unwrap();
        let manifest_path = entry.path().join("plugin.toml");
        let Ok(manifest) = std::fs::read_to_string(&manifest_path) else {
            continue;
        };
        let name = manifest
            .lines()
            .find_map(|l| l.trim().strip_prefix("name = "))
            .map(|v| v.trim().trim_matches('"').to_string());
        let Some(name) = name else { continue };

        // The `required_permissions` array may span MANY lines (the
        // all-permission-types fixture does), so take everything from the key
        // to the closing bracket rather than assuming one line.
        let perms: Vec<serde_json::Value> = manifest
            .split("required_permissions")
            .nth(1)
            .and_then(|rest| rest.split('[').nth(1))
            .and_then(|rest| rest.split(']').next())
            .unwrap_or("")
            .split(',')
            .map(|s| s.trim().trim_matches('"').to_string())
            .filter(|s| !s.is_empty())
            .map(serde_json::Value::String)
            .collect();

        map.insert(name, serde_json::Value::Array(perms));
    }
    let doc = serde_json::json!({ "schema_version": 1, "grants": map });
    std::fs::write(
        plugins_root.join(crate::grants::GRANTS_FILE_NAME),
        serde_json::to_string_pretty(&doc).unwrap(),
    )
    .unwrap();
}

/// Helper to build a single `CartLineData`.
fn line(sku: &str, qty: i64, unit_price_minor: i64, currency: &str) -> CartLineData {
    CartLineData {
        sku: sku.into(),
        qty,
        unit_price_minor,
        currency: currency.into(),
    }
}

// ── PendingDiscount tests (existing) ───────────────────────────────

#[test]
fn pending_discount_new() {
    let d = PendingDiscount {
        plugin_id: "test".into(),
        target: "COFFEE".into(),
        percent: 10,
    };
    assert_eq!(d.target, "COFFEE");
    assert_eq!(d.percent, 10);
}

#[test]
fn pending_discount_debug() {
    let d = PendingDiscount {
        plugin_id: "test".into(),
        target: "COFFEE".into(),
        percent: 10,
    };
    let debug = format!("{d:?}");
    assert!(debug.contains("COFFEE"));
    assert!(debug.contains("10"));
}

#[test]
fn pending_discount_clone() {
    let d = PendingDiscount {
        plugin_id: "test".into(),
        target: "TEA".into(),
        percent: 25,
    };
    let cloned = d.clone();
    assert_eq!(d.target, cloned.target);
    assert_eq!(d.percent, cloned.percent);
}

#[test]
fn pending_discount_zero_percent() {
    let d = PendingDiscount {
        plugin_id: "test".into(),
        target: "ITEM".into(),
        percent: 0,
    };
    assert_eq!(d.percent, 0);
}

#[test]
fn pending_discount_large_percent() {
    let d = PendingDiscount {
        plugin_id: "test".into(),
        target: "ITEM".into(),
        percent: 100,
    };
    assert_eq!(d.percent, 100);
}

// ── PluginManager::new() tests ─────────────────────────────────────

#[test]
fn unsigned_plugin_is_refused_by_default_and_names_the_dev_mode_escape() {
    // G8.1 fail-closed default: a granted but unsigned plugin must not load
    // through the production constructor, and the refusal must name the
    // explicit dev-mode escape so a developer is not left guessing.
    // Precondition: neither KASIRMU_PLUGIN_PUBLIC_KEY nor
    // KASIRMU_PLUGIN_DEV_MODE is set in the test environment.
    let (_dir, plugins_root) = create_plugin_dir("unsigned-default", "", &["cart:read"]);
    let err = PluginManager::new(plugins_root.as_path())
        .expect_err("an unsigned plugin must be refused by default")
        .to_string();
    assert!(err.contains("unsigned-default"), "got: {err}");
    assert!(err.contains("KASIRMU_PLUGIN_DEV_MODE"), "got: {err}");
}

// ── Permission enforcement tests ─────────────────────────────────

#[test]
fn unsigned_plugin_loads_under_explicit_dev_mode_policy() {
    let (_dir, plugins_root) = create_plugin_dir("unsigned-dev", "", &["cart:read"]);
    let mgr =
        PluginManager::new_with_signing_policy(&plugins_root, SigningPolicy::AllowUnsignedDevMode)
            .unwrap();
    assert!(mgr.drain_pending_discounts().is_empty());
}

#[test]
fn dev_mode_env_parsing_fails_closed() {
    for on in ["1", "true", "TRUE", "on", "On", "yes", " 1 "] {
        assert!(dev_mode_enabled(Some(on)), "{on:?} must enable dev mode");
        assert_eq!(
            signing_policy_from_env(Some(on)),
            SigningPolicy::AllowUnsignedDevMode
        );
    }
    for off in [
        None,
        Some(""),
        Some("0"),
        Some("false"),
        Some("no"),
        Some("flase"),
    ] {
        assert!(!dev_mode_enabled(off), "{off:?} must not enable dev mode");
        assert_eq!(signing_policy_from_env(off), SigningPolicy::Required);
    }
}

#[test]
fn empty_signing_key_env_is_not_configured() {
    assert_eq!(signing_key_from_env(None), None);
    assert_eq!(signing_key_from_env(Some(String::default())), None);
    assert_eq!(signing_key_from_env(Some("  \n".into())), None);
    assert_eq!(
        signing_key_from_env(Some("-----BEGIN PUBLIC KEY-----".into())).as_deref(),
        Some("-----BEGIN PUBLIC KEY-----")
    );
}

#[test]
fn plugin_without_permissions_is_rejected() {
    let dir = kasirmu_test_support::tempdir();
    let plugin_dir = dir.path().join("no-perms");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    // No [permissions] section at all — should be rejected.
    std::fs::write(
        plugin_dir.join("plugin.toml"),
        "[plugin]\nname = \"no-perms\"\nversion = \"1.0.0\"\n\n[capabilities]\nscripts = []\n",
    )
    .unwrap();
    let result =
        PluginManager::new_with_signing_policy(dir.path(), SigningPolicy::AllowUnsignedDevMode);
    assert!(
        result.is_err(),
        "plugin without permissions should be rejected"
    );
    let err = result.unwrap_err().to_string();
    assert!(
        err.contains("required_permissions") || err.contains("no-perms"),
        "error should mention missing permissions, got: {err}"
    );
}

#[test]
fn plugin_with_cart_read_permission_succeeds() {
    let (_dir, plugins_root) = create_plugin_dir("cart-only", "", &["cart:read"]);
    // create_plugin_dir already includes required_permissions = ["cart:read"]
    let mgr =
        PluginManager::new_with_signing_policy(&plugins_root, SigningPolicy::AllowUnsignedDevMode)
            .unwrap();
    assert!(mgr.drain_pending_discounts().is_empty());
}

#[test]
fn multiple_plugins_with_valid_permissions_all_load() {
    let dir = kasirmu_test_support::tempdir();
    for (i, name) in ["plug-a", "plug-b"].iter().enumerate() {
        let plugin_dir = dir.path().join(name);
        std::fs::create_dir_all(&plugin_dir).unwrap();
        std::fs::write(
            plugin_dir.join("plugin.toml"),
            format!(
                r#"[plugin]
name = "{name}"
version = "1.0.0"

[capabilities]
scripts = []

[permissions]
required_permissions = ["cart:read"]
"#
            ),
        )
        .unwrap();
        let _ = i; // suppress warning
    }
    // Approve both plugins' declared permissions (C2 grant gate).
    grant_all_declared(dir.path());
    let mgr =
        PluginManager::new_with_signing_policy(dir.path(), SigningPolicy::AllowUnsignedDevMode)
            .unwrap();
    assert!(mgr.drain_pending_discounts().is_empty());
}

#[test]
fn plugin_with_unknown_permission_is_rejected() {
    let dir = kasirmu_test_support::tempdir();
    let plugin_dir = dir.path().join("unknown-perm");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    std::fs::write(
        plugin_dir.join("plugin.toml"),
        r#"[plugin]
name = "unknown-perm"
version = "1.0.0"

[permissions]
required_permissions = ["cart:read", "super:admin"]
"#,
    )
    .unwrap();
    // "super:admin" is unrecognised — PLG-08 rejects unknown permissions
    // with an actionable diagnostic instead of silently dropping them.
    let err =
        PluginManager::new_with_signing_policy(dir.path(), SigningPolicy::AllowUnsignedDevMode)
            .unwrap_err();
    assert!(
        err.to_string().contains("unknown permission"),
        "expected actionable rejection, got: {err}"
    );
    assert!(err.to_string().contains("super:admin"));
}

#[test]
fn plugin_with_all_permission_types_is_accepted() {
    let dir = kasirmu_test_support::tempdir();
    let plugin_dir = dir.path().join("all-perms");
    std::fs::create_dir_all(&plugin_dir).unwrap();
    std::fs::write(
        plugin_dir.join("plugin.toml"),
        r#"[plugin]
name = "all-perms"
version = "1.0.0"

[permissions]
required_permissions = [
    "cart:read",
    "cart:write",
    "tax:read",
    "inventory:read",
    "inventory:write",
    "reporting:read",
    "system:time",
    "log:write",
]
"#,
    )
    .unwrap();
    grant_all_declared(dir.path());
    let mgr =
        PluginManager::new_with_signing_policy(dir.path(), SigningPolicy::AllowUnsignedDevMode)
            .unwrap();
    assert!(mgr.drain_pending_discounts().is_empty());
}

#[test]
fn permission_display_format() {
    use crate::manifest::Permission;
    assert_eq!(Permission::CartRead.to_string(), "cart:read");
    assert_eq!(Permission::CartWrite.to_string(), "cart:write");
    assert_eq!(Permission::TaxRead.to_string(), "tax:read");
    assert_eq!(Permission::InventoryRead.to_string(), "inventory:read");
    assert_eq!(Permission::InventoryWrite.to_string(), "inventory:write");
    assert_eq!(Permission::ReportingRead.to_string(), "reporting:read");
    assert_eq!(Permission::SystemTime.to_string(), "system:time");
    assert_eq!(Permission::LogWrite.to_string(), "log:write");
}

// ── Existing tests ────────────────────────────────────────────────

#[test]
fn plugin_manager_new_with_empty_dir() {
    let dir = kasirmu_test_support::tempdir();
    let mgr =
        PluginManager::new_with_signing_policy(dir.path(), SigningPolicy::AllowUnsignedDevMode)
            .unwrap();
    assert!(mgr.drain_pending_discounts().is_empty());
}

#[test]
fn plugin_manager_new_with_nonexistent_dir() {
    let mgr = PluginManager::new(Path::new("/nonexistent/plugin/dir")).unwrap();
    assert!(mgr.drain_pending_discounts().is_empty());
}

#[test]
fn plugin_manager_new_with_empty_script() {
    let (_dir, plugins_root) = create_plugin_dir("empty-plugin", "", &["cart:read"]);
    let mgr =
        PluginManager::new_with_signing_policy(&plugins_root, SigningPolicy::AllowUnsignedDevMode)
            .unwrap();
    assert!(mgr.drain_pending_discounts().is_empty());
}

#[test]
fn plugin_manager_new_with_hook_registration_and_no_side_effects() {
    let lua = r#"
function my_hook(sale)
    -- no-op hook
end
oz.register_hook("sale.before_complete", "my_hook")
"#;
    let (_dir, plugins_root) = create_plugin_dir("hook-plugin", lua, &["cart:read"]);
    let mgr =
        PluginManager::new_with_signing_policy(&plugins_root, SigningPolicy::AllowUnsignedDevMode)
            .unwrap();
    // Hook was registered but not fired — no discounts pushed
    assert!(mgr.drain_pending_discounts().is_empty());
}

#[test]
fn plugin_manager_new_with_top_level_discount_push() {
    let lua = r#"
oz.apply_discount("cart", 10)
oz.apply_discount("line:SKU123", 20)
"#;
    let (_dir, plugins_root) = create_plugin_dir("discount-plugin", lua, &["cart:write"]);
    let mgr =
        PluginManager::new_with_signing_policy(&plugins_root, SigningPolicy::AllowUnsignedDevMode)
            .unwrap();
    let discounts = mgr.drain_pending_discounts();
    assert_eq!(discounts.len(), 2);
    assert_eq!(discounts[0].target, "cart");
    assert_eq!(discounts[0].percent, 10);
    assert_eq!(discounts[1].target, "line:SKU123");
    assert_eq!(discounts[1].percent, 20);
}

#[test]
fn plugin_manager_new_with_invalid_lua_syntax() {
    let lua = "function broken(syntax";
    let (_dir, plugins_root) = create_plugin_dir("broken-plugin", lua, &["cart:read"]);
    let result =
        PluginManager::new_with_signing_policy(&plugins_root, SigningPolicy::AllowUnsignedDevMode);
    assert!(result.is_err());
    let err = result.unwrap_err().to_string();
    assert!(
        err.contains("Lua") || err.contains("script"),
        "expected Lua error, got: {err}"
    );
}

#[test]
fn plugin_manager_new_with_real_example_discount_plugin() {
    // Use the real example-discount plugin from the workspace.
    //
    // The path is the PLUGIN directory, not `scripts/examples`: the operator
    // grant file (C2) is resolved inside the directory handed to
    // `PluginManager::new`, so pointing at the parent would look for a grants
    // file that has no business existing there.
    let plugins_dir =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../scripts/examples/example-discount");
    let mgr =
        PluginManager::new_with_signing_policy(&plugins_dir, SigningPolicy::AllowUnsignedDevMode)
            .unwrap();
    // The example-discount registers a hook, no top-level discount push.
    let discounts = mgr.drain_pending_discounts();
    assert!(discounts.is_empty());
}

#[test]
fn real_example_plugin_hook_executes_without_error() {
    // Regression test for P0-5: verify the real example-discount
    // plugin's hook fires without crashing or errors.
    // The plugin applies a 10% discount on Tuesdays (wday == 3),
    // so the discount may or may not be created depending on the
    // current day — this test verifies the hook machinery works.
    let plugins_dir =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../scripts/examples/example-discount");
    let mgr =
        PluginManager::new_with_signing_policy(&plugins_dir, SigningPolicy::AllowUnsignedDevMode)
            .unwrap();

    let lines = [line("TEST", 1, 1000, "USD")];
    let result = mgr.fire_sale_before_complete(&lines, 1000, "USD", "user-1");
    assert!(result.is_ok(), "hook should execute without error");

    // Hook may or may not push a discount (depends on day of week),
    // but drain must succeed without panic.
    let _ = mgr.drain_pending_discounts();
}

// ── drain_pending_discounts tests ──────────────────────────────────

#[test]
fn drain_pending_discounts_empty_after_fresh_init() {
    // Production constructor on purpose: an empty plugins dir loads under
    // the fail-closed default — there is nothing unsigned to refuse, so a
    // fresh install with no plugins is unaffected by G8.1.
    let dir = kasirmu_test_support::tempdir();
    let mgr = PluginManager::new(dir.path()).unwrap();
    assert!(mgr.drain_pending_discounts().is_empty());
}

#[test]
fn drain_pending_discounts_drains_after_top_level_push() {
    let lua = r#"
oz.apply_discount("cart", 5)
oz.apply_discount("cart", 15)
oz.apply_discount("line:A", 25)
"#;
    let (_dir, plugins_root) = create_plugin_dir("multi-discount", lua, &["cart:write"]);
    let mgr =
        PluginManager::new_with_signing_policy(&plugins_root, SigningPolicy::AllowUnsignedDevMode)
            .unwrap();

    let discounts = mgr.drain_pending_discounts();
    assert_eq!(discounts.len(), 3);

    // Second drain is empty (already drained)
    assert!(mgr.drain_pending_discounts().is_empty());
}

#[test]
fn drain_pending_discounts_after_hook_fire() {
    let lua = r#"
function my_hook(sale)
    oz.apply_discount("cart", 15)
end
oz.register_hook("sale.before_complete", "my_hook")
"#;
    let (_dir, plugins_root) =
        create_plugin_dir("hook-discount", lua, &["cart:read", "cart:write"]);
    let mgr =
        PluginManager::new_with_signing_policy(&plugins_root, SigningPolicy::AllowUnsignedDevMode)
            .unwrap();

    // Fire the hook — it should push a discount
    let lines = [line("ITEM", 1, 1000, "USD")];
    mgr.fire_sale_before_complete(&lines, 1000, "USD", "user-1")
        .unwrap();

    let discounts = mgr.drain_pending_discounts();
    assert_eq!(discounts.len(), 1);
    assert_eq!(discounts[0].target, "cart");
    assert_eq!(discounts[0].percent, 15);
}

// ── fire_sale_before_complete tests ────────────────────────────────

#[test]
fn fire_sale_before_complete_no_hooks() {
    let dir = kasirmu_test_support::tempdir();
    let mgr =
        PluginManager::new_with_signing_policy(dir.path(), SigningPolicy::AllowUnsignedDevMode)
            .unwrap();

    let result = mgr.fire_sale_before_complete(&[], 0, "USD", "anon");
    assert!(result.is_ok());
    assert!(mgr.drain_pending_discounts().is_empty());
}

#[test]
fn fire_sale_before_complete_with_hook_discounts() {
    let lua = r#"
function on_sale(sale)
    if sale.total_minor >= 5000 then
        oz.apply_discount("cart", 10)
    end
end
oz.register_hook("sale.before_complete", "on_sale")
"#;
    let (_dir, plugins_root) =
        create_plugin_dir("threshold-hook", lua, &["cart:read", "cart:write"]);
    let mgr =
        PluginManager::new_with_signing_policy(&plugins_root, SigningPolicy::AllowUnsignedDevMode)
            .unwrap();

    // Below threshold — no discount
    mgr.fire_sale_before_complete(&[line("CHEAP", 1, 100, "IDR")], 100, "IDR", "user-1")
        .unwrap();
    assert!(mgr.drain_pending_discounts().is_empty());

    // Above threshold — discount should fire
    mgr.fire_sale_before_complete(
        &[line("EXPENSIVE", 1, 10000, "IDR")],
        10000,
        "IDR",
        "user-1",
    )
    .unwrap();
    let discounts = mgr.drain_pending_discounts();
    assert_eq!(discounts.len(), 1);
    assert_eq!(discounts[0].percent, 10);
}

#[test]
fn fire_sale_before_complete_with_multiple_lines() {
    let lua = r#"
function count_lines(sale)
    local count = 0
    for i = 1, #sale.lines do
        count = count + 1
    end
    oz.apply_discount("cart", count * 5)
end
oz.register_hook("sale.before_complete", "count_lines")
"#;
    let (_dir, plugins_root) = create_plugin_dir("count-hook", lua, &["cart:read", "cart:write"]);
    let mgr =
        PluginManager::new_with_signing_policy(&plugins_root, SigningPolicy::AllowUnsignedDevMode)
            .unwrap();

    mgr.fire_sale_before_complete(
        &[
            line("A", 1, 500, "USD"),
            line("B", 2, 300, "USD"),
            line("C", 1, 1000, "USD"),
        ],
        2100,
        "USD",
        "user-1",
    )
    .unwrap();

    let discounts = mgr.drain_pending_discounts();
    assert_eq!(discounts.len(), 1);
    // 3 lines × 5 = 15
    assert_eq!(discounts[0].percent, 15);
}

/// MONEY-05: the sale table hands qty / unit_price_minor / total_minor to
/// the VM as Lua floats, so plugin `qty * unit_price_minor` arithmetic
/// cannot silently integer-wrap. Pinned with overflow-scale input — before
/// the float conversion this hook's total wrapped negative and the
/// discount never fired.
#[test]
fn fire_sale_before_complete_overflow_scale_money_uses_float_semantics() {
    let lua = r#"
function on_sale(sale)
    local total = 0
    for i = 1, #sale.lines do
        total = total + sale.lines[i].qty * sale.lines[i].unit_price_minor
    end
    if total > 0 then
        oz.apply_discount("cart", 5)
    end
end
oz.register_hook("sale.before_complete", "on_sale")
"#;
    let (_dir, plugins_root) = create_plugin_dir("scale-hook", lua, &["cart:read", "cart:write"]);
    let mgr =
        PluginManager::new_with_signing_policy(&plugins_root, SigningPolicy::AllowUnsignedDevMode)
            .unwrap();

    mgr.fire_sale_before_complete(
        &[line("HUGE", i64::MAX / 2, i64::MAX / 2, "USD")],
        i64::MAX / 2,
        "USD",
        "user-1",
    )
    .unwrap();

    let discounts = mgr.drain_pending_discounts();
    assert_eq!(
        discounts.len(),
        1,
        "float total is positive — the hook must fire, not wrap"
    );
    assert_eq!(discounts[0].percent, 5);
}

#[test]
fn fire_sale_before_complete_preserves_sale_fields() {
    let lua = r#"
function check_sale(sale)
    -- Verify fields then push a discount to signal success
    if sale.total_minor == 5000 and sale.currency == "IDR" and sale.user_id == "cashier-1" then
        oz.apply_discount("cart", 1)
    end
end
oz.register_hook("sale.before_complete", "check_sale")
"#;
    let (_dir, plugins_root) = create_plugin_dir("fields-hook", lua, &["cart:read", "cart:write"]);
    let mgr =
        PluginManager::new_with_signing_policy(&plugins_root, SigningPolicy::AllowUnsignedDevMode)
            .unwrap();

    mgr.fire_sale_before_complete(&[line("ITEM", 2, 2500, "IDR")], 5000, "IDR", "cashier-1")
        .unwrap();

    let discounts = mgr.drain_pending_discounts();
    assert_eq!(discounts.len(), 1, "hook should verify sale fields");
}

#[test]
fn fire_sale_before_complete_multiple_hooks_same_event() {
    let lua = r#"
function hook_a(sale)
    oz.apply_discount("cart", 5)
end
function hook_b(sale)
    oz.apply_discount("cart", 10)
end
oz.register_hook("sale.before_complete", "hook_a")
oz.register_hook("sale.before_complete", "hook_b")
"#;
    let (_dir, plugins_root) = create_plugin_dir("multi-hook", lua, &["cart:read", "cart:write"]);
    let mgr =
        PluginManager::new_with_signing_policy(&plugins_root, SigningPolicy::AllowUnsignedDevMode)
            .unwrap();

    mgr.fire_sale_before_complete(&[line("X", 1, 100, "USD")], 100, "USD", "u1")
        .unwrap();

    let discounts = mgr.drain_pending_discounts();
    assert_eq!(discounts.len(), 2, "both hooks should fire");
    assert_eq!(discounts[0].percent, 5);
    assert_eq!(discounts[1].percent, 10);
}

#[test]
fn register_hook_duplicate_same_plugin_event_and_name_fires_once() {
    // Registering the identical (event, plugin, func_name) twice must be an
    // idempotent no-op, mirroring the oz.on bridge dedupe: otherwise one
    // sale applies the handler's discount twice.
    let lua = r#"
function on_sale(sale)
    oz.apply_discount("cart", 5)
end
oz.register_hook("sale.before_complete", "on_sale")
oz.register_hook("sale.before_complete", "on_sale")
"#;
    let (_dir, plugins_root) = create_plugin_dir("dup-hook", lua, &["cart:read", "cart:write"]);
    let mgr =
        PluginManager::new_with_signing_policy(&plugins_root, SigningPolicy::AllowUnsignedDevMode)
            .unwrap();

    mgr.fire_sale_before_complete(&[line("X", 1, 100, "USD")], 100, "USD", "u1")
        .unwrap();

    let discounts = mgr.drain_pending_discounts();
    assert_eq!(
        discounts.len(),
        1,
        "duplicate registration must not double-fire the hook"
    );
    assert_eq!(discounts[0].percent, 5);
}

#[test]
fn register_hook_same_name_on_different_events_fires_per_event() {
    // Dedupe is scoped to the event: the same plugin registering the same
    // function name for two different events is two registrations.
    let lua = r#"
function on_event(arg)
    oz.apply_discount("cart", 7)
end
oz.register_hook("custom.one", "on_event")
oz.register_hook("custom.two", "on_event")
"#;
    let (_dir, plugins_root) =
        create_plugin_dir("two-events-hook", lua, &["cart:read", "cart:write"]);
    let mgr =
        PluginManager::new_with_signing_policy(&plugins_root, SigningPolicy::AllowUnsignedDevMode)
            .unwrap();

    mgr.fire_event("custom.one", mlua::Value::Nil).unwrap();
    mgr.fire_event("custom.two", mlua::Value::Nil).unwrap();

    let discounts = mgr.drain_pending_discounts();
    assert_eq!(
        discounts.len(),
        2,
        "same name on different events must fire once per event"
    );
}

// ── Delegation method tests ────────────────────────────────────────

#[test]
fn validate_order_returns_empty_when_no_hook() {
    let dir = kasirmu_test_support::tempdir();
    let mgr =
        PluginManager::new_with_signing_policy(dir.path(), SigningPolicy::AllowUnsignedDevMode)
            .unwrap();
    let errors = mgr.validate_order(&[], 0, "USD").unwrap();
    assert_eq!(errors, [] as [std::string::String; 0]);
}

#[test]
fn apply_discount_returns_none_when_no_hook() {
    let dir = kasirmu_test_support::tempdir();
    let mgr =
        PluginManager::new_with_signing_policy(dir.path(), SigningPolicy::AllowUnsignedDevMode)
            .unwrap();
    let result = mgr.apply_discount(&[]).unwrap();
    assert!(result.is_none());
}

#[test]
fn calc_line_tax_returns_none_when_no_hook() {
    let dir = kasirmu_test_support::tempdir();
    let mgr =
        PluginManager::new_with_signing_policy(dir.path(), SigningPolicy::AllowUnsignedDevMode)
            .unwrap();
    let result = mgr.calc_line_tax("SKU", 1, 100, "USD").unwrap();
    assert!(result.is_none());
}

#[test]
fn validate_order_with_non_empty_lines_no_hook() {
    let dir = kasirmu_test_support::tempdir();
    let mgr =
        PluginManager::new_with_signing_policy(dir.path(), SigningPolicy::AllowUnsignedDevMode)
            .unwrap();
    let lines = [line("A", 1, 500, "IDR"), line("B", 2, 250, "IDR")];
    let errors = mgr.validate_order(&lines, 1000, "IDR").unwrap();
    assert_eq!(errors, [] as [std::string::String; 0]);
}

#[test]
fn apply_discount_with_non_empty_lines_no_hook() {
    let dir = kasirmu_test_support::tempdir();
    let mgr =
        PluginManager::new_with_signing_policy(dir.path(), SigningPolicy::AllowUnsignedDevMode)
            .unwrap();
    let lines = [line("A", 3, 500, "USD")];
    let result = mgr.apply_discount(&lines).unwrap();
    assert!(result.is_none());
}

// ── fire_event tests ───────────────────────────────────────────────

#[test]
fn fire_event_unregistered_event_is_noop() {
    let dir = kasirmu_test_support::tempdir();
    let mgr =
        PluginManager::new_with_signing_policy(dir.path(), SigningPolicy::AllowUnsignedDevMode)
            .unwrap();

    let _lua = mgr.runtime.inner();
    let value = mlua::Value::Nil;
    let result = mgr.fire_event("some.event.never_registered", value);
    assert!(result.is_ok());
    assert!(mgr.drain_pending_discounts().is_empty());
}

#[test]
fn fire_event_with_registered_hook_executes() {
    let lua_script = r#"
function custom_hook(arg)
    oz.apply_discount("cart", 42)
end
oz.register_hook("custom.event", "custom_hook")
"#;
    // PLG-QUEUEMONEY-01: the fixture target was an undocumented spelling
    // ("custom") that the binding now refuses; "cart" keeps this test about
    // hook dispatch (the queued percent is what it asserts on), not about the
    // target vocabulary.
    let (_dir, plugins_root) =
        create_plugin_dir("custom-event", lua_script, &["cart:read", "cart:write"]);
    let mgr =
        PluginManager::new_with_signing_policy(&plugins_root, SigningPolicy::AllowUnsignedDevMode)
            .unwrap();

    let lua = mgr.runtime.inner();
    let value = lua.create_table().unwrap();
    mgr.fire_event("custom.event", mlua::Value::Table(value))
        .unwrap();

    let discounts = mgr.drain_pending_discounts();
    assert_eq!(discounts.len(), 1);
    assert_eq!(discounts[0].target, "cart");
    assert_eq!(discounts[0].percent, 42);
} // (target value updated with the fixture above — PLG-QUEUEMONEY-01)

#[test]
fn fire_event_registered_but_function_missing_is_ok() {
    let lua_script = r#"
-- Register a hook but don't define the function — manager should warn + continue
oz.register_hook("missing.event", "no_such_function")
"#;
    let (_dir, plugins_root) = create_plugin_dir("missing-func", lua_script, &["cart:read"]);
    let mgr =
        PluginManager::new_with_signing_policy(&plugins_root, SigningPolicy::AllowUnsignedDevMode)
            .unwrap();

    let _lua = mgr.runtime.inner();
    let value = mlua::Value::Nil;
    let result = mgr.fire_event("missing.event", value);
    // Should not panic; the missing function is logged and skipped.
    assert!(result.is_ok());
}

// ── PLG-03: per-binding capability gating ─────────────────────────

#[test]
fn binding_apply_discount_denied_without_cart_write() {
    // A cart:read-only plugin must NOT be able to call oz.apply_discount.
    // The binding is absent from its gated oz table, so the top-level call
    // fails at script load time and the manager rejects the plugin.
    let lua = "oz.apply_discount(\"cart\", 10)";
    let (_dir, plugins_root) = create_plugin_dir("no-cart-write", lua, &["cart:read"]);
    let result =
        PluginManager::new_with_signing_policy(&plugins_root, SigningPolicy::AllowUnsignedDevMode);
    assert!(
        result.is_err(),
        "cart:read-only plugin calling oz.apply_discount must be rejected"
    );
}

#[test]
fn binding_apply_discount_allowed_with_cart_write() {
    let lua = "oz.apply_discount(\"cart\", 10)";
    let (_dir, plugins_root) = create_plugin_dir("with-cart-write", lua, &["cart:write"]);
    let mgr =
        PluginManager::new_with_signing_policy(&plugins_root, SigningPolicy::AllowUnsignedDevMode)
            .unwrap();
    let discounts = mgr.drain_pending_discounts();
    assert_eq!(discounts.len(), 1);
    assert_eq!(discounts[0].percent, 10);
}

// ── PLG-QUEUEMONEY-01: the target spelling is the guide's contract ──────

/// Every target spelling the plugin guide documents, and the malformed ones
/// this round closes. `docs/guides/developer/plugin-guide.md:236` is the
/// published contract: `"cart"` or `"line:<SKU>"`.
const UNDOCUMENTED_TARGETS: &[&str] =
    &["", " ", "cartt", "Cart", "carts", "line", "line:", "line: "];

#[test]
fn apply_discount_refuses_a_target_the_guide_does_not_document() {
    // The percent was validated at this binding from the start (P0-5); the
    // TARGET never was. A typo therefore queued an opaque token that the
    // checkout could not read, and the only spelling it does read is "cart"
    // — so "cartt" or "line:" silently discounted the whole basket.
    for (index, target) in UNDOCUMENTED_TARGETS.iter().enumerate() {
        // The plugin NAME doubles as the fixture directory name, and a target
        // like " " is not a kebab-case id — so the index carries the identity
        // and the target stays only in the script body and the assertion.
        let lua = format!("oz.apply_discount({target:?}, 20)\n");
        let name = format!("bad-target-{index}");
        let (_dir, plugins_root) = create_plugin_dir(&name, &lua, &["cart:write"]);
        let err = PluginManager::new_with_signing_policy(
            &plugins_root,
            SigningPolicy::AllowUnsignedDevMode,
        )
        .unwrap_err()
        .to_string();
        assert!(
            err.contains("target must be") && err.contains(target),
            "target {target:?} must be refused at load with the contract named, got: {err}"
        );
    }
}

#[test]
fn apply_discount_still_accepts_both_documented_spellings() {
    // The guide advertises both spellings, so the binding must keep accepting
    // them; what the CHECKOUT can honour is a separate question (the
    // `line:<SKU>` half is PLG-LINETARGET-01, still open).
    let lua = "oz.apply_discount(\"cart\", 10)\noz.apply_discount(\"line:SKU123\", 20)\n";
    let (_dir, plugins_root) = create_plugin_dir("both-spellings", lua, &["cart:write"]);
    let mgr =
        PluginManager::new_with_signing_policy(&plugins_root, SigningPolicy::AllowUnsignedDevMode)
            .unwrap();
    let discounts = mgr.drain_pending_discounts();
    assert_eq!(discounts.len(), 2);
    assert_eq!(discounts[0].target, "cart");
    assert_eq!(discounts[0].percent, 10);
    assert_eq!(discounts[1].target, "line:SKU123");
    assert_eq!(discounts[1].percent, 20);
}

#[test]
fn a_bad_target_inside_a_hook_fails_the_checkout_loudly() {
    // A load-time push fails the plugin's load. The same typo inside a hook
    // must fail the checkout rather than queue a token nobody can read.
    let lua = r#"
function h(sale)
    oz.apply_discount("cartt", 20)
end
oz.register_hook("sale.before_complete", "h")
"#;
    let (_dir, plugins_root) = create_plugin_dir("hook-typo", lua, &["cart:read", "cart:write"]);
    let mgr =
        PluginManager::new_with_signing_policy(&plugins_root, SigningPolicy::AllowUnsignedDevMode)
            .unwrap();
    let err = mgr
        .fire_sale_before_complete(&[line("X", 1, 1000, "USD")], 1000, "USD", "u1")
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("target must be"),
        "a typo'd target inside a hook must fail the event, got: {err}"
    );
    assert!(
        mgr.drain_pending_discounts().is_empty(),
        "a refused push must not leave anything queued"
    );
}
#[test]
fn binding_get_time_denied_without_system_time() {
    let lua = "local t = oz.get_time()";
    let (_dir, plugins_root) = create_plugin_dir("no-system-time", lua, &["cart:read"]);
    assert!(
        PluginManager::new_with_signing_policy(&plugins_root, SigningPolicy::AllowUnsignedDevMode)
            .is_err(),
        "oz.get_time must be denied without system:time"
    );
}

#[test]
fn binding_log_denied_without_log_write() {
    let lua = "oz.log(\"info\", \"hi\")";
    let (_dir, plugins_root) = create_plugin_dir("no-log-write", lua, &["cart:read"]);
    assert!(
        PluginManager::new_with_signing_policy(&plugins_root, SigningPolicy::AllowUnsignedDevMode)
            .is_err(),
        "oz.log must be denied without log:write"
    );
}

#[test]
fn binding_register_hook_denied_without_cart_read() {
    let lua = "oz.register_hook(\"sale.before_complete\", \"h\")";
    let (_dir, plugins_root) = create_plugin_dir("no-cart-read", lua, &["system:time"]);
    assert!(
        PluginManager::new_with_signing_policy(&plugins_root, SigningPolicy::AllowUnsignedDevMode)
            .is_err(),
        "oz.register_hook must be denied without cart:read"
    );
}

// ── PLG-04: per-plugin environment isolation ──────────────────────

/// Helper: write two plugins with the SAME global function name but
/// different behavior, each registering it for `sale.before_complete`.
fn create_isolation_pair(dir: &std::path::Path) {
    // PLG-QUEUEMONEY-01: the targets were undocumented spellings the
    // binding now refuses; the "line:" prefix keeps them distinct per plugin
    // (which is all this pair asserts — that both hooks fired).
    for (subdir, name, percent, target) in [
        ("plug-a", "plug-a", 5, "line:from-a"),
        ("plug-b", "plug-b", 10, "line:from-b"),
    ] {
        let plugin_dir = dir.join(subdir);
        std::fs::create_dir_all(&plugin_dir).unwrap();
        std::fs::write(
                plugin_dir.join("plugin.toml"),
                format!(
                    "[plugin]\nname = \"{name}\"\nversion = \"1.0.0\"\n\n[capabilities]\nscripts = [\"script.lua\"]\n\n[permissions]\nrequired_permissions = [\"cart:read\", \"cart:write\"]\n"
                ),
            )
            .unwrap();
        std::fs::write(
                plugin_dir.join("script.lua"),
                format!(
                    "function shared_name(sale)\n    oz.apply_discount(\"{target}\", {percent})\nend\noz.register_hook(\"sale.before_complete\", \"shared_name\")\n"
                ),
            )
            .unwrap();
    }
}

#[test]
fn cross_plugin_globals_do_not_overwrite() {
    // Both plugins define `shared_name`; with a single global namespace
    // the second load would overwrite the first. Isolated envs must keep
    // each plugin's function intact, so firing runs BOTH hooks.
    let dir = kasirmu_test_support::tempdir();
    create_isolation_pair(dir.path());
    grant_all_declared(dir.path());
    let mgr =
        PluginManager::new_with_signing_policy(dir.path(), SigningPolicy::AllowUnsignedDevMode)
            .unwrap();

    mgr.fire_sale_before_complete(&[line("X", 1, 1000, "USD")], 1000, "USD", "u1")
        .unwrap();

    let discounts = mgr.drain_pending_discounts();
    assert_eq!(discounts.len(), 2, "both isolated hooks must fire");
    let mut targets: Vec<&str> = discounts.iter().map(|d| d.target.as_str()).collect();
    targets.sort();
    assert_eq!(targets, vec!["line:from-a", "line:from-b"]);
}

#[test]
fn duplicate_plugin_ids_are_rejected() {
    let dir = kasirmu_test_support::tempdir();
    for sub in ["a", "b"] {
        let plugin_dir = dir.path().join(sub);
        std::fs::create_dir_all(&plugin_dir).unwrap();
        std::fs::write(
                plugin_dir.join("plugin.toml"),
                "[plugin]\nname = \"dup\"\nversion = \"1.0.0\"\n\n[capabilities]\nscripts = []\n\n[permissions]\nrequired_permissions = [\"cart:read\"]\n",
            )
            .unwrap();
    }
    let result =
        PluginManager::new_with_signing_policy(dir.path(), SigningPolicy::AllowUnsignedDevMode);
    assert!(result.is_err(), "duplicate plugin ids must be rejected");
    let err = result.unwrap_err().to_string();
    assert!(err.contains("duplicate plugin id"), "got: {err}");
}

#[test]
fn hook_order_is_deterministic_by_plugin_id() {
    // Plugins load in id-sorted order (PLG-04), so hook execution order is
    // reproducible even though the temp dir iteration order is arbitrary.
    let dir = kasirmu_test_support::tempdir();
    // PLG-QUEUEMONEY-01: targets are now validated spellings; the
    // "from-<plugin>" discrimination this test needs survives as a SKU.
    for (subdir, name, target) in [
        ("zebra", "zebra", "line:from-zebra"),
        ("alpha", "alpha", "line:from-alpha"),
    ] {
        let plugin_dir = dir.path().join(subdir);
        std::fs::create_dir_all(&plugin_dir).unwrap();
        std::fs::write(
                plugin_dir.join("plugin.toml"),
                format!(
                    "[plugin]\nname = \"{name}\"\nversion = \"1.0.0\"\n\n[capabilities]\nscripts = [\"script.lua\"]\n\n[permissions]\nrequired_permissions = [\"cart:read\", \"cart:write\"]\n"
                ),
            )
            .unwrap();
        std::fs::write(
                plugin_dir.join("script.lua"),
                format!(
                    "function h(sale)\n    oz.apply_discount(\"{target}\", 1)\nend\noz.register_hook(\"sale.before_complete\", \"h\")\n"
                ),
            )
            .unwrap();
    }

    grant_all_declared(dir.path());
    let mgr =
        PluginManager::new_with_signing_policy(dir.path(), SigningPolicy::AllowUnsignedDevMode)
            .unwrap();
    mgr.fire_sale_before_complete(&[line("X", 1, 1000, "USD")], 1000, "USD", "u1")
        .unwrap();
    let discounts = mgr.drain_pending_discounts();
    assert_eq!(
        discounts
            .iter()
            .map(|d| d.target.as_str())
            .collect::<Vec<_>>(),
        vec!["line:from-alpha", "line:from-zebra"],
        "hooks must fire in id-sorted plugin order"
    );
}

#[test]
fn legacy_validate_order_aggregates_per_plugin() {
    // Two plugins each define a legacy global `validate_order`; the manager
    // must consult each plugin's own env and aggregate both error sets.
    let dir = kasirmu_test_support::tempdir();
    for (subdir, name, msg) in [
        ("one", "one", "error-from-one"),
        ("two", "two", "error-from-two"),
    ] {
        let plugin_dir = dir.path().join(subdir);
        std::fs::create_dir_all(&plugin_dir).unwrap();
        std::fs::write(
                plugin_dir.join("plugin.toml"),
                format!(
                    "[plugin]\nname = \"{name}\"\nversion = \"1.0.0\"\n\n[capabilities]\nscripts = [\"script.lua\"]\n\n[permissions]\nrequired_permissions = [\"cart:read\"]\n"
                ),
            )
            .unwrap();
        std::fs::write(
                plugin_dir.join("script.lua"),
                format!(
                    "function validate_order(lines, total_minor, currency)\n    return {{\"{msg}\"}}\nend\n"
                ),
            )
            .unwrap();
    }

    grant_all_declared(dir.path());
    let mgr =
        PluginManager::new_with_signing_policy(dir.path(), SigningPolicy::AllowUnsignedDevMode)
            .unwrap();
    let errors = mgr.validate_order(&[], 0, "USD").unwrap();
    assert_eq!(errors.len(), 2);
    assert!(errors.contains(&"error-from-one".to_string()));
    assert!(errors.contains(&"error-from-two".to_string()));
}

#[test]
fn aggregate_plugin_memory_limit_exceeded_protects_vm() {
    // Phase 6 governance: the shared Lua VM enforces MEMORY_LIMIT (10 MiB)
    // across ALL loaded plugins collectively.
    // Plugin A allocates a large string (~6 MiB). Plugin B attempts another ~6 MiB.
    // The aggregate allocation must hit the 10 MiB ceiling and fail safely.
    let dir = kasirmu_test_support::tempdir();

    let plugin_a = dir.path().join("plugin-a");
    std::fs::create_dir_all(&plugin_a).unwrap();
    std::fs::write(
        plugin_a.join("plugin.toml"),
        "[plugin]\nname = \"plugin-a\"\nversion = \"1.0.0\"\n\n[capabilities]\nscripts = [\"script.lua\"]\n\n[permissions]\nrequired_permissions = [\"cart:read\"]\n",
    ).unwrap();
    std::fs::write(
        plugin_a.join("script.lua"),
        "t_a = string.rep('A', 6 * 1024 * 1024)\n",
    )
    .unwrap();

    let plugin_b = dir.path().join("plugin-b");
    std::fs::create_dir_all(&plugin_b).unwrap();
    std::fs::write(
        plugin_b.join("plugin.toml"),
        "[plugin]\nname = \"plugin-b\"\nversion = \"1.0.0\"\n\n[capabilities]\nscripts = [\"script.lua\"]\n\n[permissions]\nrequired_permissions = [\"cart:read\"]\n",
    ).unwrap();
    std::fs::write(
        plugin_b.join("script.lua"),
        "t_b = string.rep('B', 6 * 1024 * 1024)\n",
    )
    .unwrap();

    grant_all_declared(dir.path());
    let result =
        PluginManager::new_with_signing_policy(dir.path(), SigningPolicy::AllowUnsignedDevMode);
    assert!(
        result.is_err(),
        "aggregate memory allocations across multiple plugins exceeding 10 MiB must be rejected"
    );
    let err_msg = result.err().unwrap().to_string();
    assert!(
        err_msg.to_lowercase().contains("memory")
            || err_msg.to_lowercase().contains("not enough memory"),
        "expected memory exhaustion error, got: {err_msg}"
    );
}

#[test]
fn runaway_hook_aborts_without_hanging_pos() {
    // Phase 6 governance: a plugin hook with an infinite loop or runaway computation
    // must be interrupted by the VM instruction limit (100K) and fail gracefully.
    let (_dir, root) = create_plugin_dir(
        "runaway-hook-plugin",
        "function on_sale(sale)\n    while true do end\nend\noz.register_hook('sale.before_complete', 'on_sale')\n",
        &["cart:read"],
    );
    let mgr =
        PluginManager::new_with_signing_policy(&root, SigningPolicy::AllowUnsignedDevMode).unwrap();
    let res =
        mgr.fire_sale_before_complete(&[line("ITEM-1", 1, 1000, "USD")], 1000, "USD", "user_1");
    assert!(res.is_err(), "runaway hook must be interrupted");
    let err_msg = res.unwrap_err().to_string();
    assert!(
        err_msg.contains("instruction limit exceeded"),
        "expected instruction limit error, got: {err_msg}"
    );
}

#[test]
fn plugin_reload_cleans_up_old_vm_and_memory() {
    // Phase 6 governance: replacing PluginManager cleanly drops previous VMs,
    // environments, and registry keys without memory leakage.
    let (_dir, root) = create_plugin_dir(
        "reload-test-plugin",
        "function on_sale(sale)\n    oz.apply_discount('cart', 5)\nend\noz.register_hook('sale.before_complete', 'on_sale')\n",
        &["cart:read", "cart:write"],
    );
    {
        let mgr1 =
            PluginManager::new_with_signing_policy(&root, SigningPolicy::AllowUnsignedDevMode)
                .unwrap();
        mgr1.fire_sale_before_complete(&[line("ITEM-1", 1, 1000, "USD")], 1000, "USD", "user_1")
            .unwrap();
        let discounts = mgr1.drain_pending_discounts();
        assert_eq!(discounts.len(), 1);
    }
    // Previous manager dropped cleanly; now create second manager
    let mgr2 =
        PluginManager::new_with_signing_policy(&root, SigningPolicy::AllowUnsignedDevMode).unwrap();
    mgr2.fire_sale_before_complete(&[line("ITEM-1", 1, 1000, "USD")], 1000, "USD", "user_1")
        .unwrap();
    let discounts = mgr2.drain_pending_discounts();
    assert_eq!(discounts.len(), 1);
}

#[test]
fn unregistered_or_disabled_plugin_hook_is_skipped() {
    // Phase 6 governance: if a hook registration references a plugin id that is not
    // among loaded plugins (e.g. disabled plugin), fire_event must skip it cleanly.
    let (_dir, root) = create_plugin_dir(
        "active-plugin",
        "function on_sale(sale)\n    oz.apply_discount('cart', 10)\nend\noz.register_hook('sale.before_complete', 'on_sale')\n",
        &["cart:read", "cart:write"],
    );
    let mgr =
        PluginManager::new_with_signing_policy(&root, SigningPolicy::AllowUnsignedDevMode).unwrap();
    // Inject a hook belonging to an unregistered/disabled plugin
    if let Ok(mut hooks) = mgr.hook_names.lock() {
        hooks
            .entry("sale.before_complete".to_string())
            .or_default()
            .push(HookRef {
                plugin_id: "disabled-plugin-id".to_string(),
                func_name: "ghost_function".to_string(),
            });
    }
    // fire_sale_before_complete should succeed, skipping the disabled hook and executing the active one
    let res =
        mgr.fire_sale_before_complete(&[line("ITEM-1", 1, 1000, "USD")], 1000, "USD", "user_1");
    assert!(
        res.is_ok(),
        "event dispatch must skip hooks from unlisted/disabled plugins"
    );
    let discounts = mgr.drain_pending_discounts();
    assert_eq!(discounts.len(), 1);
    assert_eq!(discounts[0].percent, 10);
}

// ── oz binding allowed-path pins ───────────────────────────────────

#[test]
fn oz_get_time_and_log_allowed_paths() {
    // Granted system:time/log:write bindings must actually work, not merely
    // exist: get_time fields are range-sane and every log level (including an
    // unknown one, which degrades to info) is accepted without error.
    let lua = r#"
local t = oz.get_time()
assert(t.wday >= 1 and t.wday <= 7, "wday out of range")
assert(t.hour >= 0 and t.hour <= 23, "hour out of range")
assert(t.min >= 0 and t.min <= 59, "min out of range")
assert(t.sec >= 0 and t.sec <= 60, "sec out of range")
assert(t.month >= 1 and t.month <= 12, "month out of range")
assert(t.day >= 1 and t.day <= 31, "day out of range")
assert(t.year >= 2025, "year implausible")
oz.log("error", "e")
oz.log("warn", "w")
oz.log("info", "i")
oz.log("debug", "d")
oz.log("shouty-unknown-level", "u")
"#;
    let (_dir, root) = create_plugin_dir("time-log", lua, &["system:time", "log:write"]);
    PluginManager::new_with_signing_policy(&root, SigningPolicy::AllowUnsignedDevMode)
        .expect("granted get_time/log bindings must run");
}

#[test]
fn oz_log_overlong_level_refused_at_binding() {
    // The message is capped at 2048 chars so a plugin cannot grow
    // Rust-side log allocation past the VM memory cap, but the level
    // was echoed unbounded into the unknown-level branch: a near
    // VM-limit level string bypassed that cap entirely. A level is a
    // name token (the guide lists four), so it gets the same
    // 128-byte refusal as hook names; short unknown levels still
    // degrade to info, and the boundary itself is legitimate.
    let lua = r#"
local ok_long, err_long = pcall(oz.log, string.rep("x", 129), "m")
assert(not ok_long, "129-byte level must be refused")
assert(
    string.find(tostring(err_long), "128", 1, true),
    "refusal must name the cap, got: " .. tostring(err_long)
)
oz.log(string.rep("y", 128), "boundary level accepted")
oz.log("shouty-unknown-level", "short unknown still degrades")
"#;
    let (_dir, root) = create_plugin_dir("log-level-cap", lua, &["log:write"]);
    PluginManager::new_with_signing_policy(&root, SigningPolicy::AllowUnsignedDevMode)
        .expect("overlong level refused in Lua; boundary and short unknown levels run");
}

#[test]
fn oz_apply_discount_percent_out_of_range_refused_and_not_queued() {
    // P0-5 at the binding: percent outside 0..=100 errors in Lua and queues
    // nothing; the boundary values themselves are legitimate.
    let lua = r#"
local ok_over = pcall(oz.apply_discount, "cart", 101)
assert(not ok_over, "101 percent must be refused")
local ok_under = pcall(oz.apply_discount, "cart", -1)
assert(not ok_under, "-1 percent must be refused")
oz.apply_discount("cart", 0)
oz.apply_discount("cart", 100)
"#;
    let (_dir, root) = create_plugin_dir("percent-gate", lua, &["cart:write"]);
    let mgr =
        PluginManager::new_with_signing_policy(&root, SigningPolicy::AllowUnsignedDevMode).unwrap();
    let queued = mgr.drain_pending_discounts();
    assert_eq!(queued.len(), 2, "only the boundary percents may queue");
    assert_eq!(queued[0].percent, 0);
    assert_eq!(queued[1].percent, 100);
}

#[test]
fn manager_debug_hash_and_discount_snapshot() {
    // Snapshot peeks without consuming (preview door); drain then empties.
    // Debug is non-exhaustive and must not leak sandbox internals.
    let lua = "oz.apply_discount(\"cart\", 15)\n";
    let (_dir, root) = create_plugin_dir("snapshot-pin", lua, &["cart:write"]);
    let mgr =
        PluginManager::new_with_signing_policy(&root, SigningPolicy::AllowUnsignedDevMode).unwrap();
    let snap = mgr.pending_discounts_snapshot();
    assert_eq!(snap.len(), 1);
    assert_eq!(snap[0].percent, 15);
    assert_eq!(
        mgr.pending_discounts_snapshot().len(),
        1,
        "snapshot must not consume the queue"
    );
    assert_eq!(mgr.drain_pending_discounts().len(), 1);
    assert!(mgr.pending_discounts_snapshot().is_empty());
    assert_ne!(mgr.content_hash(), 0, "loaded set records a fingerprint");
    let debug = format!("{mgr:?}");
    assert!(debug.contains("PluginManager"), "got: {debug}");
    assert!(
        !debug.contains("env_key"),
        "debug leaked internals: {debug}"
    );
}

// ── Legacy hook + bridge door pins ─────────────────────────────────

/// Legacy hooks are capability doors like the `oz` bindings: a plugin
/// granted only `log:write` must not be able to zero tax, discount, or
/// block sales by merely defining the legacy globals.
/// A plugin set that fails to load must not silently become "no
/// plugins": checkout validation fails closed (a merchant rule that
/// cannot run must not read as "order is valid"), pricing hooks fail
/// safe to DB rates, and the load error stays operator-visible. An
/// empty/missing plugins dir is NOT degraded — no-plugin installs
/// check out normally.
/// A discount queued outside a sale (at load time, or during a
/// previous sale's events) must not leak into the next sale: the
/// checkout sequence starts by evaluating the legacy hook, and that
/// evaluation opens a fresh discount scope. Queued entries carry
/// their owning plugin id for audit.
#[test]
fn queued_discount_does_not_leak_across_sales() {
    let lua = "oz.apply_discount(\"cart\", 90)\n";
    let (_dir, root) = create_plugin_dir("leaky-discount", lua, &["cart:write"]);
    let mgr =
        PluginManager::new_with_signing_policy(&root, SigningPolicy::AllowUnsignedDevMode).unwrap();
    // Load-time queue is visible before any sale scope opens...
    assert_eq!(mgr.pending_discounts_snapshot().len(), 1);
    assert_eq!(
        mgr.pending_discounts_snapshot()[0].plugin_id,
        "leaky-discount"
    );
    // ...but evaluating the legacy hook (checkout/preview sequence
    // start) opens a fresh scope and discards it.
    let _ = mgr.apply_discount(&[line("SKU", 1, 1000, "IDR")]).unwrap();
    assert!(
        mgr.drain_pending_discounts().is_empty(),
        "stale queued discount must not reach the sale"
    );
}

/// Each plugin's `sale.before_complete` hook receives its own copy of
/// the sale table: one plugin mutating `total_minor`/`lines` must not
/// change what the next plugin sees.
#[test]
fn sale_table_mutation_does_not_cross_plugins() {
    let dir = kasirmu_test_support::tempdir();
    for (name, lua) in [
        (
            "mutator",
            "function h(sale)\n sale.total_minor = 0\n sale.lines[1].sku = \"HACKED\"\nend\noz.register_hook(\"sale.before_complete\", \"h\")\n",
        ),
        (
            "observer",
            "function h(sale)\n if sale.total_minor ~= 1000 then error(\"total mutated: \" .. tostring(sale.total_minor)) end\n if sale.lines[1].sku ~= \"SKU\" then error(\"sku mutated\") end\nend\noz.register_hook(\"sale.before_complete\", \"h\")\n",
        ),
    ] {
        let plugin_dir = dir.path().join(name);
        std::fs::create_dir_all(&plugin_dir).unwrap();
        std::fs::write(
            plugin_dir.join("plugin.toml"),
            format!(
                "[plugin]\nname = \"{name}\"\nversion = \"1.0.0\"\n\n[capabilities]\nscripts = [\"script.lua\"]\n\n[permissions]\nrequired_permissions = [\"cart:read\"]\n"
            ),
        )
        .unwrap();
        std::fs::write(plugin_dir.join("script.lua"), lua).unwrap();
    }
    grant_all_declared(dir.path());
    let mgr =
        PluginManager::new_with_signing_policy(dir.path(), SigningPolicy::AllowUnsignedDevMode)
            .unwrap();
    mgr.fire_sale_before_complete(&[line("SKU", 1, 1000, "IDR")], 1000, "IDR", "user-1")
        .expect("observer must see the unmutated sale table");
}

#[test]
fn failed_plugin_load_fails_validation_closed() {
    let (_dir, root) = create_plugin_dir(
        "broken-validator",
        "function validate_order( return {} end",
        &["cart:read"],
    );
    let mgr = PluginManager::load_or_degraded_with_signing_policy(
        &root,
        SigningPolicy::AllowUnsignedDevMode,
    );
    assert!(mgr.load_error().is_some(), "load failure must be visible");
    assert!(
        mgr.validate_order(&[line("SKU", 1, 1000, "IDR")], 1000, "IDR")
            .is_err(),
        "validate_order must fail closed when plugins failed to load"
    );
    assert!(mgr.apply_discount(&[]).unwrap().is_none());
    assert!(mgr.calc_line_tax("SKU", 1, 1000, "IDR").unwrap().is_none());

    let empty = kasirmu_test_support::tempdir();
    let mgr = PluginManager::load_or_degraded_with_signing_policy(
        empty.path(),
        SigningPolicy::AllowUnsignedDevMode,
    );
    assert!(mgr.load_error().is_none(), "empty dir is not a failure");
    assert_eq!(
        mgr.validate_order(&[], 0, "USD").unwrap(),
        [] as [std::string::String; 0]
    );
}

#[test]
fn legacy_hooks_require_declared_permissions() {
    let lua = r#"
function apply_discount(lines)
    return { percent = 100, label = "free" }
end
function calc_line_tax(sku, qty, unit_price_minor, currency)
    return { rate_bps = 0, is_inclusive = false }
end
function validate_order(lines, total_minor, currency)
    return { "blocked by log-only plugin" }
end
"#;
    let (_dir, root) = create_plugin_dir("log-only-hooks", lua, &["log:write"]);
    let mgr =
        PluginManager::new_with_signing_policy(&root, SigningPolicy::AllowUnsignedDevMode).unwrap();
    assert!(
        mgr.apply_discount(&[line("SKU", 1, 1000, "IDR")])
            .unwrap()
            .is_none(),
        "apply_discount must require cart:write"
    );
    assert!(
        mgr.calc_line_tax("SKU", 1, 1000, "IDR").unwrap().is_none(),
        "calc_line_tax must require tax:write"
    );
    assert!(
        mgr.validate_order(&[line("SKU", 1, 1000, "IDR")], 1000, "IDR")
            .unwrap()
            .is_empty(),
        "validate_order must require cart:read"
    );
}

#[test]
fn legacy_discount_and_tax_hooks_return_plugin_results() {
    let lua = r#"
function apply_discount(lines)
    return { percent = 12, label = "member" }
end
function calc_line_tax(sku, qty, unit_price_minor, currency)
    return { rate_bps = 1100, is_inclusive = true }
end
"#;
    let (_dir, root) = create_plugin_dir("legacy-hooks", lua, &["cart:write", "tax:write"]);
    let mgr =
        PluginManager::new_with_signing_policy(&root, SigningPolicy::AllowUnsignedDevMode).unwrap();
    let discount = mgr
        .apply_discount(&[line("SKU", 1, 1000, "IDR")])
        .unwrap()
        .expect("legacy apply_discount result must surface");
    assert_eq!(discount.percent, 12);
    assert_eq!(discount.label.as_deref(), Some("member"));
    let tax = mgr
        .calc_line_tax("SKU", 2, 1000, "IDR")
        .unwrap()
        .expect("legacy calc_line_tax result must surface");
    assert_eq!(tax.rate_bps, 1100);
    assert!(tax.is_inclusive);
}

#[test]
fn oz_on_off_and_fire_bridge_event_are_owner_scoped() {
    // oz.on callback fires via fire_bridge_event; oz.off removes only the
    // owner's callbacks, so a second plugin cannot unsubscribe the first.
    let dir = kasirmu_test_support::tempdir();
    for (name, percent) in [("bridge-a", 5), ("bridge-b", 7)] {
        let plugin_dir = dir.path().join(name);
        std::fs::create_dir_all(&plugin_dir).unwrap();
        std::fs::write(
            plugin_dir.join("plugin.toml"),
            format!(
                "[plugin]\nname = \"{name}\"\nversion = \"1.0.0\"\n\n[capabilities]\nscripts = [\"script.lua\"]\n\n[permissions]\nrequired_permissions = [\"cart:read\", \"cart:write\"]\n"
            ),
        )
        .unwrap();
        let lua = if name == "bridge-a" {
            format!(
                "oz.on(\"sale.done\", function(args) oz.apply_discount(\"cart\", {percent}) end)\n"
            )
        } else {
            // bridge-b tries to unsubscribe an event it does not own, and
            // registers its own callback for a different event.
            format!(
                "oz.off(\"sale.done\")\noz.on(\"other.event\", function(args) oz.apply_discount(\"cart\", {percent}) end)\n"
            )
        };
        std::fs::write(plugin_dir.join("script.lua"), lua).unwrap();
    }
    grant_all_declared(dir.path());
    let mgr =
        PluginManager::new_with_signing_policy(dir.path(), SigningPolicy::AllowUnsignedDevMode)
            .unwrap();
    mgr.fire_bridge_event("sale.done", mlua::Value::Nil)
        .unwrap();
    let queued = mgr.drain_pending_discounts();
    assert_eq!(queued.len(), 1, "only bridge-a's callback may fire");
    assert_eq!(queued[0].percent, 5);
    mgr.fire_bridge_event("other.event", mlua::Value::Nil)
        .unwrap();
    let queued = mgr.drain_pending_discounts();
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].percent, 7);
}

#[test]
fn oz_off_removes_own_bridge_callback() {
    let lua = r#"
oz.on("ping", function(args) oz.apply_discount("cart", 9) end)
oz.off("ping")
"#;
    let (_dir, root) = create_plugin_dir("bridge-off", lua, &["cart:read", "cart:write"]);
    let mgr =
        PluginManager::new_with_signing_policy(&root, SigningPolicy::AllowUnsignedDevMode).unwrap();
    mgr.fire_bridge_event("ping", mlua::Value::Nil).unwrap();
    assert!(
        mgr.drain_pending_discounts().is_empty(),
        "oz.off must remove the owner's callback"
    );
}

#[test]
fn hook_may_register_another_hook_while_firing() {
    // Re-entrancy: fire_event must not hold the hook registry lock while
    // calling Lua, or a hook that registers another hook deadlocks the till.
    let lua = r#"
function second(args)
    oz.apply_discount("cart", 3)
end
function first(args)
    oz.register_hook("second.event", "second")
    oz.apply_discount("cart", 2)
end
oz.register_hook("first.event", "first")
"#;
    let (_dir, root) = create_plugin_dir("reentrant-hook", lua, &["cart:read", "cart:write"]);
    let mgr =
        PluginManager::new_with_signing_policy(&root, SigningPolicy::AllowUnsignedDevMode).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let first = mgr.fire_event("first.event", mlua::Value::Nil);
        let second = mgr.fire_event("second.event", mlua::Value::Nil);
        let queued = mgr.drain_pending_discounts();
        let _ = tx.send((first, second, queued));
    });
    let (first, second, queued) = rx
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("fire_event deadlocked on a hook registering another hook");
    first.unwrap();
    second.unwrap();
    let percents: Vec<i64> = queued.iter().map(|d| d.percent).collect();
    assert_eq!(percents, vec![2, 3]);
}

#[test]
fn bridge_callback_may_on_and_off_while_firing() {
    // Re-entrancy: fire_bridge_event must not hold the bridge lock while
    // calling Lua, or a callback that calls oz.on/oz.off deadlocks the
    // till (same class as fire_event / oz.register_hook).
    // Snapshot semantics: dispatch runs the callbacks registered when the
    // event started — a callback removed mid-dispatch still fires this
    // event, and one registered mid-dispatch fires from the next event.
    let lua = r#"
oz.on("ping", function(args)
    oz.off("ping")
    oz.on("ping", function(a) oz.apply_discount("cart", 7) end)
    oz.apply_discount("cart", 2)
end)
oz.on("ping", function(args) oz.apply_discount("cart", 3) end)
"#;
    let (_dir, root) = create_plugin_dir("reentrant-bridge", lua, &["cart:read", "cart:write"]);
    let mgr =
        PluginManager::new_with_signing_policy(&root, SigningPolicy::AllowUnsignedDevMode).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let first = mgr.fire_bridge_event("ping", mlua::Value::Nil);
        let first_queued = mgr.drain_pending_discounts();
        let second = mgr.fire_bridge_event("ping", mlua::Value::Nil);
        let second_queued = mgr.drain_pending_discounts();
        let _ = tx.send((first, first_queued, second, second_queued));
    });
    let (first, first_queued, second, second_queued) = rx
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("fire_bridge_event deadlocked on a callback calling oz.on/oz.off");
    first.unwrap();
    second.unwrap();
    let first_percents: Vec<i64> = first_queued.iter().map(|d| d.percent).collect();
    assert_eq!(
        first_percents,
        vec![2, 3],
        "snapshot: removed callback still fires, new one does not yet"
    );
    let second_percents: Vec<i64> = second_queued.iter().map(|d| d.percent).collect();
    assert_eq!(
        second_percents,
        vec![7],
        "mid-dispatch registration applies from the next event"
    );
}

// ── Loader TOCTOU: verify and execute must share one buffer ──────

/// A script swapped on disk after signature verification but before
/// execution must not be the script that runs.
///
/// The plugin is genuinely signed (RSA over the digest of the benign
/// script) and loaded under [`SigningPolicy::Required`], so the only
/// way the swapped script can execute is the loader re-reading the
/// path after verifying a different buffer — the TOCTOU this pins.
/// The swap is injected through the post-verification hook in
/// `new_with_signing_policy_inner`, i.e. at the exact moment an
/// attacker with write access to the plugins directory would race.
#[test]
fn script_swapped_after_signature_verification_does_not_execute() {
    use base64::Engine as _;
    use rsa::pkcs1v15::SigningKey;
    use rsa::pkcs8::{EncodePublicKey, LineEnding};
    use rsa::signature::{SignatureEncoding, Signer};
    use sha2::Sha256;

    let benign = "function validate_order(lines, total_minor, currency)\n    return {}\nend\n";
    let (_dir, root) = create_plugin_dir("toctou-plugin", benign, &["cart:read"]);
    let plugin_dir = root.join("toctou-plugin");

    // Sign the benign script exactly as the signing tool does.
    let mut rng = rand::rng();
    let private = rsa::PrivateKey::new(&mut rng, 2048).expect("keygen");
    let pem = rsa::PublicKey::from(&private)
        .to_public_key_pem(LineEnding::LF)
        .expect("pem");
    let digest = crate::signature::plugin_digest(
        "toctou-plugin",
        "1.0.0",
        &["cart:read".to_string()],
        &[("script.lua".to_string(), benign.as_bytes().to_vec())],
    );
    let signature = SigningKey::<Sha256>::new(private)
        .sign(crate::signature::signed_payload(&digest).as_bytes());
    std::fs::write(
        plugin_dir.join(crate::signature::SIGNATURE_FILE_NAME),
        base64::engine::general_purpose::STANDARD.encode(signature.to_bytes()),
    )
    .unwrap();

    // The attacker swap: after verification, replace the signed script
    // with one that blocks every sale. If execution re-reads the path,
    // this is what runs despite never having been signed.
    let script_path = plugin_dir.join("script.lua");
    let swap = move || {
        std::fs::write(
            &script_path,
            "function validate_order(lines, total_minor, currency)\n    \
             return {\"swapped-after-verify\"}\nend\n",
        )
        .unwrap();
    };
    let mgr = PluginManager::new_with_signing_policy_inner(
        &root,
        SigningPolicy::Required,
        Some(pem),
        &swap,
    )
    .expect("the signed plugin must load");

    let errors = mgr.validate_order(&[], 0, "IDR").unwrap();
    assert!(
        errors.is_empty(),
        "the executed script must be the verified buffer, not the \
         post-verification swap; got validate_order errors: {errors:?}"
    );
}

/// The pending-discount queue is capped at 64 entries: the VM memory
/// limit does not bound Rust-side growth, so a plugin looping
/// `oz.apply_discount` must be refused past the cap instead of growing
/// the queue (and the eventual discount list) without bound. Exactly
/// 64 queued discounts remain legitimate and drain intact.
#[test]
fn oz_apply_discount_queue_cap_refuses_the_65th() {
    let lua = r#"
for _ = 1, 64 do
    oz.apply_discount("cart", 1)
end
local ok, err = pcall(oz.apply_discount, "cart", 1)
assert(not ok, "the 65th queued discount must be refused")
assert(
    string.find(tostring(err), "queue is full", 1, true),
    "refusal must name the full queue, got: " .. tostring(err)
)
"#;
    let (_dir, root) = create_plugin_dir("queue-cap", lua, &["cart:write"]);
    let mgr =
        PluginManager::new_with_signing_policy(&root, SigningPolicy::AllowUnsignedDevMode).unwrap();
    let discounts = mgr.drain_pending_discounts();
    assert_eq!(discounts.len(), 64, "the 64 legitimate discounts drain");
    assert!(discounts.iter().all(|d| d.plugin_id == "queue-cap"));
}

/// A script whose bytes are not valid UTF-8 refuses the whole plugin
/// load, naming the script: the verified buffer is executed as text,
/// so undecodable bytes must never reach the Lua loader (where they
/// could be interpreted differently than the signed digest saw them).
#[test]
fn non_utf8_script_refuses_plugin_load() {
    let (_dir, root) = create_plugin_dir("bad-utf8", "", &["cart:read"]);
    std::fs::write(
        root.join("bad-utf8").join("script.lua"),
        [0xff, 0xfe, b'r', b'e', b't', b'u', b'r', b'n'],
    )
    .unwrap();

    let err = PluginManager::new_with_signing_policy(&root, SigningPolicy::AllowUnsignedDevMode)
        .expect_err("a non-UTF-8 script must refuse the plugin")
        .to_string();
    assert!(
        err.contains("not valid UTF-8"),
        "refusal must name the encoding problem, got: {err}"
    );
    assert!(
        err.contains("script.lua"),
        "refusal must name the script, got: {err}"
    );
}

#[test]
fn load_or_degraded_missing_dir_is_healthy_no_plugins() {
    // The env-policy entry point (not just the explicit-policy form):
    // a missing plugins dir is a healthy no-plugin load under either
    // signing policy, never a degraded manager that would refuse
    // checkout validation on a fresh install.
    let dir = kasirmu_test_support::tempdir();
    let missing = dir.path().join("no-such-plugins-dir");
    let mgr = PluginManager::load_or_degraded(&missing);
    assert!(mgr.load_error().is_none(), "missing dir is not a failure");
    assert!(mgr.validate_order(&[], 0, "IDR").unwrap().is_empty());
    assert!(mgr.pending_discounts_snapshot().is_empty());
}

#[test]
fn poisoned_manager_locks_degrade_without_panicking_the_till() {
    // A panic while holding a manager lock must not cascade: the
    // queued discount survives poisoning (snapshot and drain read
    // the real queue, so preview and checkout still price the
    // discount the plugin queued instead of silently dropping it),
    // while hook and bridge
    // dispatch both fail loudly naming the poisoned lock. Hook
    // dispatch must not no-op: sale.before_complete hooks queue
    // discounts, so silently skipping every hook would price the
    // sale at full price with no signal, unlike the bridge twin.
    let (_dir, root) = create_plugin_dir(
        "poison-target",
        "oz.apply_discount(\"cart\", 10)\n",
        &["cart:read", "cart:write"],
    );
    let mgr =
        PluginManager::new_with_signing_policy(&root, SigningPolicy::AllowUnsignedDevMode).unwrap();
    assert_eq!(mgr.pending_discounts_snapshot().len(), 1);

    fn poison<T: Send + 'static>(lock: &Arc<Mutex<T>>) {
        let lock = Arc::clone(lock);
        let handle = std::thread::spawn(move || {
            let _guard = lock.lock().unwrap();
            panic!("poison the lock");
        });
        assert!(handle.join().is_err());
    }
    poison(&mgr.pending_discounts);
    poison(&mgr.hook_names);
    poison(&mgr.bridge);

    let snapshot = mgr.pending_discounts_snapshot();
    assert_eq!(
        snapshot.len(),
        1,
        "poisoned discount queue must not silently drop the queued discount"
    );
    assert_eq!(snapshot[0].percent, 10);
    let drained = mgr.drain_pending_discounts();
    assert_eq!(
        drained.len(),
        1,
        "drain must return the queued discount, not an empty queue"
    );
    assert_eq!(drained[0].percent, 10);
    assert!(
        mgr.drain_pending_discounts().is_empty(),
        "drain must still clear the queue exactly once"
    );
    let hook_err = mgr
        .fire_event("sale.before_complete", mlua::Value::Nil)
        .expect_err("poisoned hook registry must fail loudly, not silently drop hooks")
        .to_string();
    assert!(
        hook_err.contains("hook registry lock poisoned"),
        "hook refusal must name the poisoned lock, got: {hook_err}"
    );
    let err = mgr
        .fire_bridge_event("sale.before_complete", mlua::Value::Nil)
        .expect_err("poisoned bridge lock must fail loudly")
        .to_string();
    assert!(
        err.contains("bridge lock poisoned"),
        "bridge refusal must name the poisoned lock, got: {err}"
    );
}

#[test]
fn fire_event_skips_hook_whose_owner_is_not_loaded() {
    // A hook registration naming a plugin that is no longer loaded
    // (stale registry entry) must be skipped with a warning, not
    // abort dispatch: the real plugin's hook for the same event
    // still fires. The ghost entry is inserted first so an
    // abort-on-ghost implementation would starve the real hook.
    let lua = "function h(sale)\n    oz.apply_discount(\"cart\", 7)\nend\noz.register_hook(\"sale.before_complete\", \"h\")\n";
    let (_dir, root) = create_plugin_dir("real-hook", lua, &["cart:read", "cart:write"]);
    let mgr =
        PluginManager::new_with_signing_policy(&root, SigningPolicy::AllowUnsignedDevMode).unwrap();
    mgr.hook_names
        .lock()
        .unwrap()
        .get_mut("sale.before_complete")
        .expect("real hook registered")
        .insert(
            0,
            HookRef {
                plugin_id: "ghost-plugin".to_string(),
                func_name: "h".to_string(),
            },
        );

    mgr.fire_event("sale.before_complete", mlua::Value::Nil)
        .expect("ghost owner must be skipped, not abort dispatch");
    let discounts = mgr.drain_pending_discounts();
    assert_eq!(discounts.len(), 1, "real hook must still fire");
    assert_eq!(discounts[0].plugin_id, "real-hook");
    assert_eq!(discounts[0].percent, 7);
}

#[test]
fn raising_legacy_hooks_propagate_instead_of_silently_skipping() {
    // A legacy hook that raises is a merchant rule that could not be
    // evaluated. Every door must surface that as an error: validate_order
    // returning Ok(empty) would let checkout proceed unvalidated,
    // apply_discount returning Ok(None) would silently drop the discount,
    // and calc_line_tax returning Ok(None) would silently fall back to the
    // DB rate. None of the three may swallow the raise and move on.
    let lua = r#"
function validate_order(lines, total_minor, currency)
    error("boom-validate")
end
function apply_discount(lines)
    error("boom-discount")
end
function calc_line_tax(sku, qty, unit_price_minor, currency)
    error("boom-tax")
end
"#;
    let (_dir, root) = create_plugin_dir(
        "raising-hooks",
        lua,
        &["cart:read", "cart:write", "tax:write"],
    );
    let mgr =
        PluginManager::new_with_signing_policy(&root, SigningPolicy::AllowUnsignedDevMode).unwrap();

    let validate_err = mgr
        .validate_order(&[line("SKU", 1, 1000, "IDR")], 1000, "IDR")
        .expect_err("a raising validate_order hook must fail closed, not pass the order");
    assert!(
        validate_err.to_string().contains("boom-validate"),
        "validate error must name the hook failure, got: {validate_err}"
    );

    let discount_err = mgr
        .apply_discount(&[line("SKU", 1, 1000, "IDR")])
        .expect_err("a raising apply_discount hook must surface, not read as no discount");
    assert!(
        discount_err.to_string().contains("boom-discount"),
        "discount error must name the hook failure, got: {discount_err}"
    );

    let tax_err = mgr
        .calc_line_tax("SKU", 1, 1000, "IDR")
        .expect_err("a raising calc_line_tax hook must surface, not read as DB rate");
    assert!(
        tax_err.to_string().contains("boom-tax"),
        "tax error must name the hook failure, got: {tax_err}"
    );
}

#[test]
fn legacy_discount_and_tax_first_result_wins_and_nil_falls_through() {
    // Plugins are consulted in id-sorted order. A nil return means "no
    // opinion" and the next plugin is asked; the first real result wins
    // and later plugins are not consulted at all. Both halves matter: if
    // nil stopped the search, a later plugin's discount would silently
    // never apply; if the search continued past a result, a later
    // plugin could override (or, here, error over) the winner.
    let dir = kasirmu_test_support::tempdir();
    for (name, lua) in [
        (
            "a-first",
            "function apply_discount(lines)\n    return nil\nend\n\
             function calc_line_tax(sku, qty, unit_price_minor, currency)\n    \
             return { rate_bps = 500, is_inclusive = false }\nend\n",
        ),
        (
            "b-second",
            "function apply_discount(lines)\n    \
             return { percent = 9, label = \"second\" }\nend\n\
             function calc_line_tax(sku, qty, unit_price_minor, currency)\n    \
             error(\"second tax hook must not be consulted\")\nend\n",
        ),
    ] {
        let plugin_dir = dir.path().join(name);
        std::fs::create_dir_all(&plugin_dir).unwrap();
        std::fs::write(
            plugin_dir.join("plugin.toml"),
            format!(
                "[plugin]\nname = \"{name}\"\nversion = \"1.0.0\"\n\n[capabilities]\nscripts = [\"script.lua\"]\n\n[permissions]\nrequired_permissions = [\"cart:write\", \"tax:write\"]\n"
            ),
        )
        .unwrap();
        std::fs::write(plugin_dir.join("script.lua"), lua).unwrap();
    }

    grant_all_declared(dir.path());
    let mgr =
        PluginManager::new_with_signing_policy(dir.path(), SigningPolicy::AllowUnsignedDevMode)
            .unwrap();

    let discount = mgr
        .apply_discount(&[line("SKU", 1, 1000, "IDR")])
        .unwrap()
        .expect("nil from the first plugin must fall through to the second");
    assert_eq!(discount.percent, 9);
    assert_eq!(discount.label.as_deref(), Some("second"));

    let tax = mgr
        .calc_line_tax("SKU", 1, 1000, "IDR")
        .expect("first tax result must win without consulting the raising second plugin")
        .expect("first plugin's tax override must surface");
    assert_eq!(tax.rate_bps, 500);
    assert!(!tax.is_inclusive);
}

#[test]
fn register_hook_cap_refuses_beyond_per_plugin_limit() {
    // oz.on caps callbacks at 128 per owner and the discount queue at
    // 64, because the VM memory limit does not bound Rust-side growth.
    // oz.register_hook had no cap: a script looping over distinct
    // (event, func_name) pairs grew the hook registry without bound.
    // The 129th distinct registration must refuse loudly and store
    // nothing, a duplicate re-registration at the cap stays an
    // idempotent no-op, and another plugin is unaffected.
    let dir = kasirmu_test_support::tempdir();
    for (name, lua) in [
        (
            "a-flood",
            "for i = 1, 127 do oz.register_hook(\"sale.before_complete\", \"h\" .. i) end\n\
             oz.register_hook(\"other.event\", \"h128\")\n\
             local ok, err = pcall(oz.register_hook, \"sale.before_complete\", \"h129\")\n\
             assert(not ok, \"129th distinct hook must be refused\")\n\
             assert(string.find(tostring(err), \"limit\", 1, true), \
                    \"refusal must name the limit, got: \" .. tostring(err))\n\
             oz.register_hook(\"sale.before_complete\", \"h1\")\n",
        ),
        (
            "b-other",
            "oz.register_hook(\"sale.before_complete\", \"mine\")\n",
        ),
    ] {
        let plugin_dir = dir.path().join(name);
        std::fs::create_dir_all(&plugin_dir).unwrap();
        std::fs::write(
            plugin_dir.join("plugin.toml"),
            format!(
                "[plugin]\nname = \"{name}\"\nversion = \"1.0.0\"\n\n[capabilities]\nscripts = [\"script.lua\"]\n\n[permissions]\nrequired_permissions = [\"cart:read\"]\n"
            ),
        )
        .unwrap();
        std::fs::write(plugin_dir.join("script.lua"), lua).unwrap();
    }

    grant_all_declared(dir.path());
    let mgr =
        PluginManager::new_with_signing_policy(dir.path(), SigningPolicy::AllowUnsignedDevMode)
            .unwrap();

    let guard = mgr.hook_names.lock().unwrap();
    let count_for = |owner: &str| {
        guard
            .values()
            .flat_map(|hooks| hooks.iter())
            .filter(|hook| hook.plugin_id == owner)
            .count()
    };
    assert_eq!(count_for("a-flood"), 128, "refused hook must not be stored");
    assert_eq!(count_for("b-other"), 1, "cap is per plugin, not global");
}

#[test]
fn fire_event_oversized_args_refuse_before_any_hook_runs() {
    // Per-plugin arg copies are capped (depth/nodes) because the copy
    // is Rust-driven allocation the VM limit does not bound. Args past
    // the cap must refuse the dispatch loudly, naming the hook, and
    // the hook body must not run with a partial or shared table: a
    // silently skipped hook would drop a merchant rule, and running
    // it on the original table would let it contaminate other
    // plugins. A normal dispatch afterwards still works.
    let lua = "function h(sale)\n    oz.apply_discount(\"cart\", 7)\nend\n\
               oz.register_hook(\"sale.before_complete\", \"h\")\n";
    let (_dir, root) = create_plugin_dir("oversized-args", lua, &["cart:read", "cart:write"]);
    let mgr =
        PluginManager::new_with_signing_policy(&root, SigningPolicy::AllowUnsignedDevMode).unwrap();

    let deep = mgr
        .runtime
        .inner()
        .load("local t = { leaf = 1 } for _ = 1, 12 do t = { child = t } end return t")
        .eval::<mlua::Value>()
        .unwrap();
    let err = mgr
        .fire_event("sale.before_complete", deep)
        .expect_err("oversized args must refuse dispatch, not skip or share")
        .to_string();
    assert!(
        err.contains("hook sale.before_complete/oversized-args/h"),
        "refusal must name event, plugin and hook, got: {err}"
    );
    assert!(
        err.contains("too large"),
        "refusal must name the copy cap, got: {err}"
    );
    assert!(
        mgr.drain_pending_discounts().is_empty(),
        "hook body must not run on refused args"
    );

    mgr.fire_event("sale.before_complete", mlua::Value::Nil)
        .expect("normal dispatch after a refusal must still work");
    let discounts = mgr.drain_pending_discounts();
    assert_eq!(discounts.len(), 1);
    assert_eq!(discounts[0].percent, 7);
}

#[test]
fn legacy_hook_doors_fail_closed_when_plugin_environment_is_missing() {
    // A loaded plugin whose isolated environment can no longer be
    // resolved from the VM registry is a merchant rule that cannot be
    // evaluated — the same class as a raising hook. Silently skipping
    // it would let validate_order pass checkout unvalidated, and would
    // silently drop the discount/tax override. Every legacy door must
    // refuse loudly, naming the plugin.
    let lua = r#"
function validate_order(lines, total_minor, currency)
    return {}
end
function apply_discount(lines)
    return nil
end
function calc_line_tax(sku, qty, unit_price_minor, currency)
    return nil
end
"#;
    let (_dir, root) = create_plugin_dir(
        "env-missing",
        lua,
        &["cart:read", "cart:write", "tax:write"],
    );
    let mut mgr =
        PluginManager::new_with_signing_policy(&root, SigningPolicy::AllowUnsignedDevMode).unwrap();
    // Sanity: with its environment intact the plugin validates cleanly.
    assert!(
        mgr.validate_order(&[line("SKU", 1, 1000, "IDR")], 1000, "IDR")
            .unwrap()
            .is_empty()
    );

    // Corrupt the registry slot: it now holds a non-table value, so
    // resolving the plugin environment fails.
    let bad_key = mgr.runtime.inner().create_registry_value(42).unwrap();
    mgr.plugins[0].env_key = bad_key;

    let validate_err = mgr
        .validate_order(&[line("SKU", 1, 1000, "IDR")], 1000, "IDR")
        .expect_err("missing environment must fail validation closed, not pass the order")
        .to_string();
    assert!(
        validate_err.contains("env-missing"),
        "validate refusal must name the plugin, got: {validate_err}"
    );
    let discount_err = mgr
        .apply_discount(&[line("SKU", 1, 1000, "IDR")])
        .expect_err("missing environment must surface, not read as no discount")
        .to_string();
    assert!(
        discount_err.contains("env-missing"),
        "discount refusal must name the plugin, got: {discount_err}"
    );
    let tax_err = mgr
        .calc_line_tax("SKU", 1, 1000, "IDR")
        .expect_err("missing environment must surface, not fall back to the DB rate")
        .to_string();
    assert!(
        tax_err.contains("env-missing"),
        "tax refusal must name the plugin, got: {tax_err}"
    );
}

#[test]
fn oz_bindings_refuse_on_poisoned_locks_instead_of_silently_dropping() {
    // A poisoned manager lock must not turn a binding call into a
    // silent no-op: a dropped oz.apply_discount loses money the
    // plugin believes it queued, a dropped oz.register_hook/oz.on
    // disarms a merchant rule, and a dropped oz.off leaves a callback
    // firing that the plugin believes it removed. Each binding must
    // raise, naming the poisoned lock. The manager's own
    // apply_discount door likewise refuses when it cannot open a
    // fresh discount scope.
    fn poison<T: Send + 'static>(lock: &Arc<Mutex<T>>) {
        let lock = Arc::clone(lock);
        let handle = std::thread::spawn(move || {
            let _guard = lock.lock().unwrap();
            panic!("poison the lock");
        });
        assert!(handle.join().is_err());
    }
    fn validate_err(mgr: &PluginManager) -> String {
        mgr.validate_order(&[line("SKU", 1, 1000, "IDR")], 1000, "IDR")
            .expect_err("binding on a poisoned lock must raise, not silently drop")
            .to_string()
    }

    // oz.apply_discount + the manager apply_discount door.
    let lua = "function validate_order(lines, total_minor, currency)\n    oz.apply_discount(\"cart\", 10)\n    return {}\nend\n";
    let (_dir, root) = create_plugin_dir("poison-discount", lua, &["cart:read", "cart:write"]);
    let mgr =
        PluginManager::new_with_signing_policy(&root, SigningPolicy::AllowUnsignedDevMode).unwrap();
    poison(&mgr.pending_discounts);
    let door_err = mgr
        .apply_discount(&[line("SKU", 1, 1000, "IDR")])
        .expect_err("poisoned discount queue must refuse the pricing door")
        .to_string();
    assert!(
        door_err.contains("poisoned"),
        "door refusal must name the poisoned lock, got: {door_err}"
    );
    let err = validate_err(&mgr);
    assert!(
        err.contains("poisoned"),
        "oz.apply_discount refusal must name the poisoned lock, got: {err}"
    );

    // oz.register_hook.
    let lua = "function validate_order(lines, total_minor, currency)\n    oz.register_hook(\"sale.before_complete\", \"validate_order\")\n    return {}\nend\n";
    let (_dir, root) = create_plugin_dir("poison-hook", lua, &["cart:read"]);
    let mgr =
        PluginManager::new_with_signing_policy(&root, SigningPolicy::AllowUnsignedDevMode).unwrap();
    poison(&mgr.hook_names);
    let err = validate_err(&mgr);
    assert!(
        err.contains("poisoned"),
        "oz.register_hook refusal must name the poisoned lock, got: {err}"
    );

    // oz.on.
    let lua = "function validate_order(lines, total_minor, currency)\n    oz.on(\"sale.before_complete\", function() end)\n    return {}\nend\n";
    let (_dir, root) = create_plugin_dir("poison-on", lua, &["cart:read"]);
    let mgr =
        PluginManager::new_with_signing_policy(&root, SigningPolicy::AllowUnsignedDevMode).unwrap();
    poison(&mgr.bridge);
    let err = validate_err(&mgr);
    assert!(
        err.contains("poisoned"),
        "oz.on refusal must name the poisoned lock, got: {err}"
    );

    // oz.off.
    let lua = "function validate_order(lines, total_minor, currency)\n    oz.off(\"sale.before_complete\")\n    return {}\nend\n";
    let (_dir, root) = create_plugin_dir("poison-off", lua, &["cart:read"]);
    let mgr =
        PluginManager::new_with_signing_policy(&root, SigningPolicy::AllowUnsignedDevMode).unwrap();
    poison(&mgr.bridge);
    let err = validate_err(&mgr);
    assert!(
        err.contains("poisoned"),
        "oz.off refusal must name the poisoned lock, got: {err}"
    );
}

#[test]
fn fire_event_skips_hook_whose_owner_environment_is_missing() {
    // fire_event is the documented warn-and-skip door (event hooks are
    // notifications, not checkout gates — unlike the legacy doors,
    // which fail closed on a missing environment). A hook whose
    // owner's environment can no longer be resolved must be skipped
    // without aborting dispatch: the healthy plugin's hook for the
    // same event still fires, and the broken plugin's discount never
    // queues. The broken plugin sorts first, so an abort-on-missing
    // implementation would starve the healthy hook.
    let dir = kasirmu_test_support::tempdir();
    for (name, percent) in [("a-broken", 99), ("b-healthy", 7)] {
        let plugin_dir = dir.path().join(name);
        std::fs::create_dir_all(&plugin_dir).unwrap();
        std::fs::write(
            plugin_dir.join("plugin.toml"),
            format!(
                "[plugin]\nname = \"{name}\"\nversion = \"1.0.0\"\n\n[capabilities]\nscripts = [\"script.lua\"]\n\n[permissions]\nrequired_permissions = [\"cart:read\", \"cart:write\"]\n"
            ),
        )
        .unwrap();
        std::fs::write(
            plugin_dir.join("script.lua"),
            format!(
                "function h(sale)\n    oz.apply_discount(\"cart\", {percent})\nend\noz.register_hook(\"sale.before_complete\", \"h\")\n"
            ),
        )
        .unwrap();
    }
    grant_all_declared(dir.path());
    let mut mgr =
        PluginManager::new_with_signing_policy(dir.path(), SigningPolicy::AllowUnsignedDevMode)
            .unwrap();

    // Corrupt the first plugin's registry slot: it now holds a
    // non-table value, so resolving its environment fails.
    let bad_key = mgr.runtime.inner().create_registry_value(42).unwrap();
    mgr.plugins[0].env_key = bad_key;

    mgr.fire_event("sale.before_complete", mlua::Value::Nil)
        .expect("missing owner environment must skip, not abort dispatch");
    let discounts = mgr.drain_pending_discounts();
    assert_eq!(discounts.len(), 1, "healthy hook must still fire");
    assert_eq!(discounts[0].plugin_id, "b-healthy");
    assert_eq!(discounts[0].percent, 7);
}

#[test]
fn oz_get_time_wday_uses_lua_convention_sunday_is_one() {
    // The published contract is Lua's `os.date` convention: the
    // plugin guide and the shipped example-discount plugin both test
    // `now.wday == 3` for Tuesday, which is Sunday = 1. The binding
    // used ISO `%u` (Monday = 1), so a plugin following the guide
    // applied its Tuesday discount on Wednesday. Both clocks are
    // UTC (`os.date("!*t")`), so they must agree on the weekday;
    // retry a few times so a midnight-UTC crossing between the two
    // calls cannot flake the comparison.
    let lua = r#"
for _ = 1, 5 do
    local t = oz.get_time()
    local d = os.date("!*t")
    if t.wday == d.wday then
        return
    end
end
error("oz.get_time wday disagrees with os.date wday (Sunday must be 1)")
"#;
    let (_dir, root) = create_plugin_dir("wday-convention", lua, &["system:time"]);
    PluginManager::new_with_signing_policy(&root, SigningPolicy::AllowUnsignedDevMode)
        .expect("oz.get_time wday must follow the Lua Sunday=1 convention");
}

#[test]
fn hook_registration_strings_are_bounded_like_manifest_hook_names() {
    // The manifest caps declared hook names at 128 bytes and refuses
    // empty ones, but the runtime bindings stored whatever string a
    // plugin handed them: 128 registrations of near-VM-limit event
    // or function names would grow the Rust-side registry far past
    // anything the 10 MiB VM cap bounds (the same class the hook
    // count cap and the oz.log message cap exist for), and an empty
    // event/function name is a registration that can never fire —
    // a merchant rule silently disarmed. Every door that takes an
    // event name (register_hook/on/off) plus register_hook's
    // function name must refuse empty or over-long strings loudly,
    // while the 128-byte boundary and ordinary names still work.
    let lua = r#"
function h(sale)
    oz.apply_discount("cart", 3)
end
local long = string.rep("e", 129)
local max = string.rep("e", 128)
assert(not pcall(oz.register_hook, long, "h"), "over-long event must be refused")
assert(not pcall(oz.register_hook, "sale.before_complete", long), "over-long function name must be refused")
assert(not pcall(oz.register_hook, "", "h"), "empty event must be refused")
assert(not pcall(oz.register_hook, "sale.before_complete", ""), "empty function name must be refused")
assert(not pcall(oz.on, long, function() end), "oz.on over-long event must be refused")
assert(not pcall(oz.on, "", function() end), "oz.on empty event must be refused")
assert(not pcall(oz.off, long), "oz.off over-long event must be refused")
assert(not pcall(oz.off, ""), "oz.off empty event must be refused")
oz.register_hook(max, "h")
oz.register_hook("sale.before_complete", "h")
"#;
    let (_dir, root) = create_plugin_dir("hook-string-bounds", lua, &["cart:read", "cart:write"]);
    let mgr =
        PluginManager::new_with_signing_policy(&root, SigningPolicy::AllowUnsignedDevMode).unwrap();
    mgr.fire_sale_before_complete(&[line("SKU", 1, 1000, "IDR")], 1000, "IDR", "u1")
        .unwrap();
    let queued = mgr.drain_pending_discounts();
    assert_eq!(queued.len(), 1, "ordinary hook must still fire");
    assert_eq!(queued[0].percent, 3);
}

#[test]
fn degraded_manager_refuses_validate_order_but_prices_at_db_rates() {
    // A shell whose plugin root was refused before any load could be
    // attempted installs this stand-in instead of no manager at all:
    // validate_order must fail closed (merchant rules cannot be
    // evaluated), while pricing hooks fail safe to DB rates.
    let mgr = PluginManager::degraded("app data dir is not absolute");
    assert_eq!(mgr.load_error(), Some("app data dir is not absolute"));
    let err = mgr
        .validate_order(&[line("SKU", 1, 1000, "IDR")], 1000, "IDR")
        .expect_err("a degraded manager must refuse checkout validation");
    assert!(
        err.to_string().contains("not absolute"),
        "refusal must carry the degraded reason, got: {err}"
    );
    assert!(mgr.apply_discount(&[]).unwrap().is_none());
    assert!(mgr.calc_line_tax("SKU", 1, 1000, "IDR").unwrap().is_none());
    assert!(mgr.pending_discounts_snapshot().is_empty());
}

#[test]
fn oz_apply_discount_target_length_is_bounded() {
    // The queue cap bounds how MANY discounts Rust retains, but each
    // queued target was retained at whatever length the plugin handed
    // over: 64 targets of near-VM-limit strings would grow the
    // Rust-side queue far past anything the 10 MiB VM cap bounds
    // (the same class the hook-name cap exists for). A target is
    // "cart" or "line:<SKU>", so 256 bytes is generous for any SKU;
    // the boundary itself must still queue, one byte past it and a
    // huge target must refuse loudly and queue nothing.
    let lua = r#"
local at_cap = "line:" .. string.rep("S", 251)
assert(#at_cap == 256)
oz.apply_discount(at_cap, 5)
local over_cap = "line:" .. string.rep("S", 252)
local ok_over, err_over = pcall(oz.apply_discount, over_cap, 5)
assert(not ok_over, "257-byte target must be refused")
assert(
    string.find(tostring(err_over), "target", 1, true),
    "refusal must name the target, got: " .. tostring(err_over)
)
local huge = "line:" .. string.rep("S", 100000)
local ok_huge = pcall(oz.apply_discount, huge, 5)
assert(not ok_huge, "huge target must be refused")
"#;
    let (_dir, root) = create_plugin_dir("target-length", lua, &["cart:write"]);
    let mgr =
        PluginManager::new_with_signing_policy(&root, SigningPolicy::AllowUnsignedDevMode).unwrap();
    let queued = mgr.drain_pending_discounts();
    assert_eq!(queued.len(), 1, "only the at-cap target may queue");
    assert_eq!(queued[0].target.len(), 256);
    assert_eq!(queued[0].percent, 5);
}
