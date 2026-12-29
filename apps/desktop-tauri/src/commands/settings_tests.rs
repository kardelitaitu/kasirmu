//! Desktop-lane settings command tests — the READ door.
//!
//! Every command in `settings.rs` is a shim over `kasirmu_bridge::settings`, so the
//! desktop lane performs no read of its own: `get_setting` reaches
//! `kasirmu_bridge::settings::get_setting`, which calls `run_get_setting`
//! (`crates/kasirmu-bridge/src/settings.rs`). These tests pin that door for the one
//! key a renderer actually asks for, and pin that the shim adds no bypass.
//!
//! Why the row is seeded through `Settings::set` and never through the write
//! funnel: since `0f26a4b29` `Settings::set_tracked` refuses a deny-listed
//! credential stored in cleartext, so a funnel seed leaves the row ABSENT and
//! turns every refusal asserted on it into a vacuous pass. The row-exists
//! assertion under each refusal is what keeps the pin honest.

// No `use super::*` on purpose: this shell's `settings.rs` holds only
// `#[tauri::command]` shims and re-exported wire DTOs, and every item asserted
// here is named by its owner instead — `kasirmu_core::Settings`,
// `platform_core::settings::keys`, `kasirmu_bridge::settings`.
use kasirmu_core::Settings;
use kasirmu_core::migrations;
use rusqlite::Connection;

/// The exact spelling the caller in `ui/src/hooks/useGatewayStatus.ts:23`
/// sends, and the exact spelling of the `keys::STRIPE_API_KEY` constant.
const STRIPE_API_KEY: &str = "stripe.api_key";

/// A sentinel value, not a credential. Shaped like a Stripe test key so a
/// reader recognises the field, and carrying a word no real key contains, so
/// nothing can mistake it for live material or try to rotate it.
const SENTINEL: &str = "sk_test_SENTINEL_NOT_A_REAL_KEY_deadbeef";

fn fresh_conn() -> Connection {
    migrations::fresh_db()
}

/// Extract one function's body, through its closing brace, from a source
/// string, so a test can name the door a command actually reaches.
fn fn_body(src: &str, signature: &str) -> String {
    let start = src
        .find(signature)
        .unwrap_or_else(|| panic!("signature `{signature}` no longer exists in this source"));
    let rest = &src[start..];
    let open = rest.find('{').expect("function body opens with a brace");
    let mut depth = 0usize;
    let mut body = String::default();
    for ch in rest[open..].chars() {
        body.push(ch);
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
    }
    body
}

/// DECISION PIN — the read door refuses `stripe.api_key`.
///
/// What this measures, for the record, against the claim that
/// `ui/src/hooks/useGatewayStatus.ts:23` leaks a deny-listed credential
/// through the ungated `get_setting` command because the credential refusal
/// sits on the WRITE path (`set_tracked`) and on the egress and ingest
/// policies: it does not. The refusal is ALSO on the read path.
/// `kasirmu_bridge::settings::run_get_setting` asks `is_secret_key(key)` before it
/// reads anything and answers `Ok(None)` for a deny-listed name, and this
/// shell's `get_setting` command is a shim over exactly that function. The
/// predicate chain is `is_secret_setting_key` -> `credential_base` ->
/// whole-key equality against `SECRET_KEY_DENY_LIST`; the bare spelling above
/// is inside that domain, unlike `smtp_config:tenant-a`, which the
/// suffix-blind projection misses and `keys_tests.rs` pins separately.
///
/// Two facts are pinned together on purpose:
///  * the DOOR refuses, so the renderer gets `null`; and
///  * the ROW is still there and is handed over verbatim one level down
///    (`Settings::get` is a plain SELECT — no decrypt step, no crypto), so the
///    name test is the only thing between a stored credential and the IPC
///    surface. Deleting the refusal does not tighten a ratchet row; it opens
///    the leak this pin exists to keep shut.
#[test]
fn decision_pin_get_setting_refuses_stripe_api_key_at_the_read_door() {
    let conn = fresh_conn();
    // Premise, measured rather than assumed: the caller's bare spelling
    // resolves to a deny-listed credential base.
    assert_eq!(
        platform_core::settings::keys::credential_base(STRIPE_API_KEY),
        Some(STRIPE_API_KEY),
        "`{STRIPE_API_KEY}` must resolve to its own deny-list entry, or this pin          is asserting a refusal over a key nothing owns"
    );
    assert!(
        platform_core::settings::keys::is_secret_setting_key(STRIPE_API_KEY),
        "the shared read predicate no longer denies `{STRIPE_API_KEY}`"
    );

    // Seed door: the untracked `Settings::set`. See the module header.
    Settings::set(&conn, STRIPE_API_KEY, SENTINEL).unwrap();

    // The row exists, in cleartext, and the read path one level below the door
    // returns it byte for byte: nothing decrypts, nothing re-encodes. That is
    // the answer to "does the read half hand it over" — it hands over whatever
    // is stored, which is why the refusal above is load-bearing.
    assert_eq!(
        Settings::get(&conn, STRIPE_API_KEY).unwrap().as_deref(),
        Some(SENTINEL),
        "the row must exist for the refusal below to mean anything"
    );

    // The door the hook actually calls: Ok(None), not the value and not an
    // error — the renderer sees "never written".
    assert_eq!(
        kasirmu_bridge::settings::run_get_setting(&conn, STRIPE_API_KEY).unwrap(),
        None,
        "`{STRIPE_API_KEY}` is deny-listed and must never reach the renderer          through `get_setting` — this is a refusal, not a value"
    );
    // The fold belongs to the door: the settings key is TEXT under BINARY
    // collation, so a case- or whitespace-exact match would admit a near-miss
    // spelling as its own readable row.
    assert_eq!(
        kasirmu_bridge::settings::run_get_setting(&conn, " Stripe.API_KEY ").unwrap(),
        None,
        "the fold in `credential_base` must cover the caller's sloppiest spelling"
    );
    // A control: the same door still answers an ordinary key, so the refusal
    // above is the name test and not a broken read.
    Settings::set(&conn, "store.name", "Counter Store").unwrap();
    assert_eq!(
        kasirmu_bridge::settings::run_get_setting(&conn, "store.name")
            .unwrap()
            .as_deref(),
        Some("Counter Store"),
        "an ordinary key must still read back"
    );
}

/// DECISION PIN — neither desktop shim holds a read of its own.
///
/// The scoped command must reach the refused function. A
/// scoped twin that re-read the table directly would put the credential back on
/// the wire behind a `settings:read` check, which is a permission, not a
/// credential rule. This fails if either shim grows its own `Settings::get` or
/// drops the delegation — how a bypass would actually arrive here.
#[test]
fn decision_pin_desktop_shims_reach_the_one_refused_door() {
    let src = include_str!("settings.rs");
    {
        let signature = "pub async fn get_setting_scoped(";
        let body = fn_body(src, signature);
        assert!(
            body.contains("kasirmu_bridge::settings::get_setting"),
            "`{signature}` must delegate to the bridge door, found: {body}"
        );
        assert!(
            !body.contains("Settings::get"),
            "`{signature}` grew its own read of the settings table — the              credential refusal lives in `run_get_setting`, so a local read              bypasses it"
        );
    }
}

/// Security pin: the caller-named-user `set_setting` door must not be
/// registered; `set_setting_scoped` derives the actor from the session.
#[test]
fn unscoped_set_setting_is_not_registered() {
    let builder = include_str!("../app_builder.rs");
    assert!(
        !builder.contains("commands::settings::set_setting,"),
        "set_setting trusts a caller-supplied user_id; use set_setting_scoped"
    );
}

// ── Round 260: the write doors, through a mock app ──────────────────
//
// The three pins above guard the READ side. The other sixteen doors — the
// receipt/store/credit/hardware writers, user preferences, the generic
// key-value pair and the gateway/deployment reads — had no test at all, so the
// module measured 0 / 216 lines. These four cases drive the REAL commands
// through a mock Tauri app against a provisioned store, so the wiring each shim
// owns (session resolution, permission gate, argument order, the hardware
// registry reload) runs end to end rather than by inspection.

use super::*;
use kasirmu_core::session::SessionContext;
use kasirmu_test_support::tempdir;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

const SETTINGS_TOKEN: &str = "tok-settings-shim";
const SETTINGS_STORE: &str = "store-a";

/// A provisioned global db whose caller is the Owner preset (the settings gates
/// are plain permission checks, but the owner keeps every door reachable), plus
/// one provisioned store db.
fn settings_state() -> (AppState, tempfile::TempDir) {
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    {
        let store = kasirmu_core::Store::new(&conn);
        store.seed_default_roles().unwrap();
    }
    conn.execute_batch(
        r#"INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
           VALUES ('user-settings', 'settings', 'hash-not-a-real-pin', 'Settings',
                   'role-owner', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');"#,
    )
    .unwrap();
    let temp_dir = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(temp_dir.path().to_path_buf(), migrations::ALL);
    {
        let store_conn = state.db_manager.open_store(SETTINGS_STORE).unwrap();
        let db = store_conn.lock().unwrap();
        migrations::seed_provisioned_baseline(&db);
    }
    state.session_store.write().unwrap().insert(
        SETTINGS_TOKEN.into(),
        SessionContext::new(
            "user-settings".into(),
            "role-owner".into(),
            "terminal-1".into(),
            SETTINGS_STORE.into(),
            "ws-a-1".into(),
            "store-pos".into(),
            None,
            0,
        ),
    );
    (state, temp_dir)
}

fn settings_mock_app(state: AppState) -> tauri::App<tauri::test::MockRuntime> {
    tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

fn settings_ok<T: std::fmt::Debug>(door: &str, result: Result<T, AppError>) -> T {
    match result {
        Ok(value) => value,
        Err(error) => panic!("{door} refused a permitted session: {error:?}"),
    }
}

#[tokio::test]
async fn receipt_and_store_settings_round_trip_through_the_shims() {
    let (state, _temp_dir) = settings_state();
    let app = settings_mock_app(state);
    let t = SETTINGS_TOKEN.to_string();

    let mut receipt = settings_ok(
        "get_receipt_settings_scoped",
        get_receipt_settings_scoped(t.clone(), app.state()).await,
    );
    receipt.footer = "Thank you from the shim".into();
    receipt.show_tax = !receipt.show_tax;
    receipt.margin_top = 7;
    let wanted_show_tax = receipt.show_tax;
    settings_ok(
        "set_receipt_settings_scoped",
        set_receipt_settings_scoped(t.clone(), receipt, app.state()).await,
    );
    let reread = settings_ok(
        "get_receipt_settings_scoped (after set)",
        get_receipt_settings_scoped(t.clone(), app.state()).await,
    );
    assert_eq!(reread.footer, "Thank you from the shim");
    assert_eq!(reread.show_tax, wanted_show_tax);
    assert_eq!(reread.margin_top, 7);

    let mut store = settings_ok(
        "get_store_settings_scoped",
        get_store_settings_scoped(t.clone(), app.state()).await,
    );
    store.name = "Shim Store".into();
    store.address = "1 Test Lane".into();
    store.currency = "IDR".into();
    settings_ok(
        "set_store_settings_scoped",
        set_store_settings_scoped(t.clone(), store, app.state()).await,
    );
    let reread = settings_ok(
        "get_store_settings_scoped (after set)",
        get_store_settings_scoped(t, app.state()).await,
    );
    assert_eq!(reread.name, "Shim Store");
    assert_eq!(reread.address, "1 Test Lane");
}

#[tokio::test]
async fn key_value_gateway_and_deployment_doors_delegate() {
    let (state, _temp_dir) = settings_state();
    let app = settings_mock_app(state);
    let t = SETTINGS_TOKEN.to_string();

    settings_ok(
        "set_setting_scoped",
        set_setting_scoped(
            t.clone(),
            "store.name".into(),
            "Shim Store".into(),
            app.state(),
        )
        .await,
    );
    let single = settings_ok(
        "get_setting_scoped",
        get_setting_scoped("store.name".into(), t.clone(), app.state()).await,
    );
    assert_eq!(single.as_deref(), Some("Shim Store"));
    let absent = settings_ok(
        "get_setting_scoped (absent)",
        get_setting_scoped("shim.absent".into(), t.clone(), app.state()).await,
    );
    assert!(absent.is_none(), "an unwritten key must read as None");

    let entries: HashMap<String, String> = [
        ("shim.one".to_string(), "1".to_string()),
        ("shim.two".to_string(), "2".to_string()),
    ]
    .into_iter()
    .collect();
    settings_ok(
        "set_settings_scoped",
        set_settings_scoped(t.clone(), entries, app.state()).await,
    );
    for (key, value) in [("shim.one", "1"), ("shim.two", "2")] {
        let read = settings_ok(
            "get_setting_scoped (batch)",
            get_setting_scoped(key.into(), t.clone(), app.state()).await,
        );
        assert_eq!(read.as_deref(), Some(value), "{key} must round-trip");
    }

    let gateways = settings_ok("gateway_status", gateway_status(app.state()).await);
    assert_eq!(gateways.len(), 3, "the three known gateways: {gateways:?}");
    assert!(
        gateways
            .iter()
            .all(|entry| !entry.configured && !entry.online),
        "no credential is stored, so every gateway reads unconfigured: {gateways:?}"
    );

    let deployment = settings_ok(
        "get_deployment_info",
        get_deployment_info(t, app.state()).await,
    );
    assert!(
        deployment.app_version.starts_with("0."),
        "the deployment read answers the running build version: {}",
        deployment.app_version
    );
}

#[tokio::test]
async fn preferences_and_credit_doors_delegate() {
    let (state, _temp_dir) = settings_state();
    let app = settings_mock_app(state);
    let t = SETTINGS_TOKEN.to_string();

    settings_ok(
        "set_user_preferences_scoped",
        set_user_preferences_scoped(
            t.clone(),
            vec![
                UserPrefEntry {
                    key: "card-size".into(),
                    value: "large".into(),
                },
                UserPrefEntry {
                    key: "font-size".into(),
                    value: "4".into(),
                },
            ],
            app.state(),
        )
        .await,
    );
    let prefs = settings_ok(
        "get_user_preferences_scoped",
        get_user_preferences_scoped(t.clone(), app.state()).await,
    );
    assert_eq!(prefs.get("card-size").map(String::as_str), Some("large"));
    assert_eq!(prefs.get("font-size").map(String::as_str), Some("4"));

    let mut credit = settings_ok(
        "get_credit_settings_scoped",
        get_credit_settings_scoped(t.clone(), app.state()).await,
    );
    credit.enabled = true;
    credit.reminder_interval_hours = 24;
    credit.max_limit_minor = 1_000_000;
    settings_ok(
        "set_credit_settings_scoped",
        set_credit_settings_scoped(t.clone(), credit, app.state()).await,
    );
    let reread = settings_ok(
        "get_credit_settings_scoped (after set)",
        get_credit_settings_scoped(t.clone(), app.state()).await,
    );
    assert!(reread.enabled);
    assert_eq!(reread.reminder_interval_hours, 24);
    assert_eq!(reread.max_limit_minor, 1_000_000);

    let credit_sales = settings_ok(
        "list_credit_sales_scoped",
        list_credit_sales_scoped(t.clone(), app.state()).await,
    );
    assert!(
        credit_sales.is_empty(),
        "no sale was recorded on credit: {credit_sales:?}"
    );
    assert!(
        settle_credit_scoped(t, "sale-ghost".into(), app.state())
            .await
            .is_err(),
        "settling an unknown sale must refuse"
    );
}

#[tokio::test]
async fn hardware_settings_round_trip_and_reload_the_registry() {
    let (state, _temp_dir) = settings_state();
    let app = settings_mock_app(state);
    let t = SETTINGS_TOKEN.to_string();

    let mut hardware = settings_ok(
        "get_hardware_settings_scoped",
        get_hardware_settings_scoped(t.clone(), app.state()).await,
    );
    hardware.printer_connection = "none".into();
    hardware.sound_volume = 33;
    hardware.dark_mode = !hardware.dark_mode;
    settings_ok(
        "set_hardware_settings_scoped",
        set_hardware_settings_scoped(t.clone(), hardware.clone(), app.state()).await,
    );
    let reread = settings_ok(
        "get_hardware_settings_scoped (after set)",
        get_hardware_settings_scoped(t, app.state()).await,
    );
    assert_eq!(reread.sound_volume, 33);
    assert_eq!(reread.dark_mode, hardware.dark_mode);
    assert_eq!(
        reread.printer_connection, "none",
        "the writer persists the connection it was handed"
    );
}

/// Live-reload arm pin: an accepted hardware write rebinds the registry
/// immediately, and a refused write rebinds nothing.
///
/// The round-trip test above names the reload in its title but asserts only
/// persistence, so deleting the `register_hardware` call from
/// `set_hardware_settings_scoped` would have left the whole suite green
/// while test prints and the cash-drawer kick kept resolving whatever
/// printer startup bound. This drives the real command and reads the
/// registry back: the configured address rides in `device_info().serial`
/// (see `configured_info` in platform-startup), so each assertion names
/// WHICH printer is bound, not merely that one is.
///
/// The refusal half is the security edge of the same arm: the reload sits
/// after the bridge call's `?`, so a caller whose session does not resolve
/// must not be able to repoint the register's printer (and its companion
/// drawer) at an address of their choosing by handing the command a
/// profile it then refuses to persist.
///
/// The disable arm is asserted too: switching a printer to
/// "none"/"disabled" must unbind it and its companion drawer live, while
/// the sibling kitchen binding survives.
#[tokio::test]
async fn hardware_live_reload_registers_only_on_an_accepted_write() {
    let (state, _temp_dir) = settings_state();
    let app = settings_mock_app(state);
    let t = SETTINGS_TOKEN.to_string();

    let bound_serial = |id: &'static str| {
        let registry = app.state::<AppState>().registry.clone();
        async move {
            registry
                .printer(id)
                .await
                .map(|printer| printer.device_info().serial)
        }
    };

    assert_eq!(
        bound_serial("default").await,
        None,
        "premise: nothing is bound before the first accepted write"
    );

    let mut hardware = settings_ok(
        "get_hardware_settings_scoped",
        get_hardware_settings_scoped(t.clone(), app.state()).await,
    );
    hardware.printer_connection = "network".into();
    hardware.printer_device_path = "192.0.2.10:9100".into();
    hardware.kitchen_printer_connection = "network".into();
    hardware.kitchen_printer_device_path = "192.0.2.11:9100".into();
    settings_ok(
        "set_hardware_settings_scoped",
        set_hardware_settings_scoped(t.clone(), hardware.clone(), app.state()).await,
    );
    assert_eq!(
        bound_serial("default").await.as_deref(),
        Some("192.0.2.10:9100"),
        "the accepted write must bind the configured printer under `default` \
         without a restart"
    );
    assert_eq!(
        bound_serial("kitchen").await.as_deref(),
        Some("192.0.2.11:9100"),
        "the kitchen printer reloads in the same arm"
    );
    assert!(
        app.state::<AppState>()
            .registry
            .cash_drawer("default")
            .await
            .is_some(),
        "the companion drawer kick rides the reloaded printer"
    );

    // Refused write: an unresolvable session must not repoint anything.
    let mut hostile = hardware.clone();
    hostile.printer_device_path = "192.0.2.99:9100".into();
    assert!(
        set_hardware_settings_scoped("bogus-token".into(), hostile, app.state())
            .await
            .is_err(),
        "an unresolvable session must refuse the write"
    );
    assert_eq!(
        bound_serial("default").await.as_deref(),
        Some("192.0.2.10:9100"),
        "a refused write must leave the bound printer where it was"
    );

    // Accepted repoint: the new address overwrites the old binding.
    hardware.printer_device_path = "192.0.2.12:9100".into();
    settings_ok(
        "set_hardware_settings_scoped (repoint)",
        set_hardware_settings_scoped(t.clone(), hardware.clone(), app.state()).await,
    );
    assert_eq!(
        bound_serial("default").await.as_deref(),
        Some("192.0.2.12:9100"),
        "an accepted repoint must overwrite the previous binding"
    );

    // Accepted disable: the main printer and its drawer kick unbind live;
    // the kitchen printer stays bound.
    hardware.printer_connection = "disabled".into();
    settings_ok(
        "set_hardware_settings_scoped (disable)",
        set_hardware_settings_scoped(t, hardware, app.state()).await,
    );
    assert_eq!(
        bound_serial("default").await,
        None,
        "a disabled printer must not stay bound until restart"
    );
    assert!(
        app.state::<AppState>()
            .registry
            .cash_drawer("default")
            .await
            .is_none(),
        "the companion drawer kick unbinds with its printer"
    );
    assert_eq!(
        bound_serial("kitchen").await.as_deref(),
        Some("192.0.2.11:9100"),
        "disabling the main printer must not unbind the kitchen printer"
    );
}
