//! Tests for the bridge's setup / first-run provisioning surface (ADR #56).
//!
//! This file REPLACED a suite built around `complete_setup` and the two setup
//! booleans. Those are retired (§2.2), so their tests could not survive — but
//! the properties they pinned did not all belong to the command, and the ones
//! that did not are kept below.
//!
//! What is deliberately NOT re-tested here: the provisioning transaction. It
//! is covered by 21 tests in `kasirmu_core::db::provisioning` — the guard, the
//! replay, the rollback, both schema CHECKs and the workspace topology.
//! Re-asserting it through this shim would be the mirrored-copy failure mode
//! this module's own history warns about.

use super::*;
use crate::testing::TestBridge;

fn fresh_conn() -> rusqlite::Connection {
    crate::testing::temp_conn()
}

/// Seed the two rows `provisioning` carries foreign keys to.
///
/// `provisioning.location_id` REFERENCES `locations(id)` and
/// `owner_user_id` REFERENCES `users(id)`, so a fixture naming an unseeded id
/// is refused by SQLite — which is the constraint working, not an obstacle to
/// route around.
fn seed_refs(conn: &rusqlite::Connection) {
    conn.execute_batch(
        "INSERT INTO locations (id, name) VALUES ('loc-1', 'Main');
         INSERT INTO roles (id, name) VALUES ('owner', 'Owner');
         INSERT INTO users (id, username, pin_hash, display_name, role_id) VALUES ('user-1', 'owner', 'x', 'Owner', 'owner');",
    )
    .unwrap();
}

// ── The derived first-run state (ADR #56 §2.1) ──────────────────────

#[tokio::test]
async fn first_run_state_is_unprovisioned_with_no_row() {
    // The replacement for "get_setup_status returns not completed when the key
    // is absent". Note what this CANNOT be fooled by: no row and no legacy
    // dismissal key, which is a fresh install exactly.
    let tb = TestBridge::new();
    let state = get_first_run_state(&tb.ctx(), "dev-1").await.unwrap();
    assert!(matches!(state, FirstRunStateDto::Unprovisioned));
}

#[tokio::test]
async fn the_retired_setup_keys_cannot_forge_a_provisioned_terminal() {
    // The counter-example that makes the test above worth having. `SETUP_COMPLETE`
    // is the retired wizard's other boolean and must move nothing; the legacy
    // dismissal key is NOT set here, so this is also the "the key is absent"
    // leg — see `a_terminal_with_no_legacy_signal_is_never_backfilled`.
    let tb = TestBridge::new();
    {
        let ctx = tb.ctx();
        let db = ctx.lock_global().await;
        Settings::set(&db, kasirmu_core::settings::keys::SETUP_COMPLETE, "1").unwrap();
    }

    let state = get_first_run_state(&tb.ctx(), "dev-1").await.unwrap();
    assert!(
        matches!(state, FirstRunStateDto::Unprovisioned),
        "ADR #56 §2.1: the row is the gate, so no legacy key may forge a provisioned terminal"
    );
}

// ── The runtime legacy backfill ─────────────────────────────────────
//
// The SQL migration 20261008 does the same job from SQL, keyed on
// `terminals.device_id`. It cannot help a legacy install that never registered a
// terminal row — which is exactly the device that reported this bug — because
// SQL cannot read the hostname the shell gates on. `get_first_run_state` is
// handed that hostname, so the backfill runs there. The three legs below mirror
// the migration's own tests (`migrations_tests.rs`):
//   legacy_setup_backfills_a_provisioning_row_only_for_terminals_the_wizard_set_up
//   a_terminal_without_the_legacy_signal_is_never_backfilled

/// Plant the legacy-only signal the two retired commands wrote.
async fn plant_legacy_dismissal(tb: &TestBridge) {
    let ctx = tb.ctx();
    let db = ctx.lock_global().await;
    Settings::set(
        &db,
        kasirmu_core::settings::keys::SHOW_SETUP_WIZARD,
        "false",
    )
    .unwrap();
}

/// Count the provisioning rows for one terminal, straight from the table.
async fn provisioning_rows(tb: &TestBridge, terminal_id: &str) -> i64 {
    let ctx = tb.ctx();
    let db = ctx.lock_global().await;
    db.query_row(
        "SELECT COUNT(*) FROM provisioning WHERE terminal_id = ?1",
        [terminal_id],
        |r| r.get(0),
    )
    .unwrap()
}

#[tokio::test]
async fn a_legacy_setup_device_is_backfilled_and_reads_as_provisioned() {
    // The bug this closes, in the shape the real device has: a fully set-up,
    // signed-in legacy install with NO `terminals` row at all, so the SQL
    // migration has nothing to key on and inserts nothing for it.
    let tb = TestBridge::new();
    plant_legacy_dismissal(&tb).await;

    let state = get_first_run_state(&tb.ctx(), "legacy-host").await.unwrap();
    match state {
        FirstRunStateDto::Provisioned {
            location_id,
            owner_user_id,
            mode,
            home_region,
            tenant_id,
        } => {
            // Exactly the migration's row shape for its legacy case: `local`,
            // residency `global`, and NULL tenant/owner/location because the
            // legacy install had none of those facts to claim.
            assert_eq!(mode, "local");
            assert_eq!(home_region, "global");
            assert_eq!(tenant_id, None);
            assert_eq!(owner_user_id, None);
            assert_eq!(location_id, None);
        }
        FirstRunStateDto::Unprovisioned => {
            panic!("a legacy device whose wizard completed must not re-enter onboarding")
        }
    }

    assert_eq!(
        provisioning_rows(&tb, "legacy-host").await,
        1,
        "the row is what the next boot reads; the state alone would not persist"
    );
}

#[tokio::test]
async fn a_terminal_with_no_legacy_signal_is_never_backfilled() {
    // The leg that protects a GENUINELY NEW install: no key at all, which is
    // what a fresh ADR-#56 database looks like (`provision_device` never writes
    // this key and no migration seeds one). A forged row here would silently
    // skip onboarding — strictly worse than the bug being fixed.
    let tb = TestBridge::new();
    assert!(matches!(
        get_first_run_state(&tb.ctx(), "new-host").await.unwrap(),
        FirstRunStateDto::Unprovisioned
    ));
    assert_eq!(provisioning_rows(&tb, "new-host").await, 0);

    // A present-but-not-`"false"` value is the wizard's "show me" state, not a
    // completion. `store.setup_complete` is the CLI's DIFFERENT key and is not
    // the dismissal either.
    {
        let ctx = tb.ctx();
        let db = ctx.lock_global().await;
        Settings::set(&db, kasirmu_core::settings::keys::SHOW_SETUP_WIZARD, "true").unwrap();
        Settings::set(&db, kasirmu_core::settings::keys::SETUP_COMPLETE, "true").unwrap();
    }
    assert!(
        matches!(
            get_first_run_state(&tb.ctx(), "new-host").await.unwrap(),
            FirstRunStateDto::Unprovisioned
        ),
        "only 'false' is the dismissal the retired commands wrote"
    );
    assert_eq!(provisioning_rows(&tb, "new-host").await, 0);
}

#[tokio::test]
async fn the_legacy_backfill_is_idempotent_and_never_overwrites() {
    // Boot happens many times per device, so the backfill must be a no-op after
    // the first write. A duplicate is impossible (`terminal_id` is the PRIMARY
    // KEY) and an overwrite is what this pins: the row a real provisioning run
    // wrote must survive a legacy-keyed re-read untouched.
    let tb = TestBridge::new();
    plant_legacy_dismissal(&tb).await;

    get_first_run_state(&tb.ctx(), "legacy-host").await.unwrap();
    let first = {
        let ctx = tb.ctx();
        let db = ctx.lock_global().await;
        db.query_row(
            "SELECT provisioned_at FROM provisioning WHERE terminal_id = 'legacy-host'",
            [],
            |r| r.get::<_, String>(0),
        )
        .unwrap()
    };

    let second = get_first_run_state(&tb.ctx(), "legacy-host").await.unwrap();
    assert!(matches!(second, FirstRunStateDto::Provisioned { .. }));
    assert_eq!(
        provisioning_rows(&tb, "legacy-host").await,
        1,
        "a second boot must not duplicate the row"
    );
    let again = {
        let ctx = tb.ctx();
        let db = ctx.lock_global().await;
        db.query_row(
            "SELECT provisioned_at FROM provisioning WHERE terminal_id = 'legacy-host'",
            [],
            |r| r.get::<_, String>(0),
        )
        .unwrap()
    };
    assert_eq!(
        first, again,
        "the existing row must be replayed, not rewritten"
    );

    // And the other direction: a terminal a REAL provisioning run already set up
    // keeps its tenant/owner even though the legacy key is also present.
    let conn = fresh_conn();
    seed_refs(&conn);
    Store::new(&conn)
        .provision_terminal(&kasirmu_core::db::provisioning::ProvisioningRecord {
            terminal_id: "dev-1".into(),
            tenant_id: None,
            location_id: Some("loc-1".into()),
            owner_user_id: Some("user-1".into()),
            device_id: None,
            mode: kasirmu_core::db::provisioning::ProvisioningMode::Local,
            home_region: "global".into(),
            provisioned_at: String::default(),
        })
        .unwrap();
    let tb = TestBridge::new().with_conn(conn);
    plant_legacy_dismissal(&tb).await;
    match get_first_run_state(&tb.ctx(), "dev-1").await.unwrap() {
        FirstRunStateDto::Provisioned {
            owner_user_id,
            location_id,
            ..
        } => {
            assert_eq!(owner_user_id.as_deref(), Some("user-1"));
            assert_eq!(location_id.as_deref(), Some("loc-1"));
        }
        FirstRunStateDto::Unprovisioned => panic!("an existing row must read as provisioned"),
    }
}

#[tokio::test]
async fn a_provisioning_row_is_what_makes_a_terminal_provisioned() {
    // The positive leg, and the only one that can produce `Provisioned`: the
    // gate reads a real row through the same accessor the shell's command uses.
    let conn = fresh_conn();
    seed_refs(&conn);
    let store = Store::new(&conn);
    store
        .provision_terminal(&kasirmu_core::db::provisioning::ProvisioningRecord {
            terminal_id: "dev-1".into(),
            tenant_id: None,
            location_id: Some("loc-1".into()),
            owner_user_id: Some("user-1".into()),
            device_id: None,
            mode: kasirmu_core::db::provisioning::ProvisioningMode::Local,
            home_region: "global".into(),
            provisioned_at: String::default(),
        })
        .unwrap();

    let tb = TestBridge::new().with_conn(conn);
    let state = get_first_run_state(&tb.ctx(), "dev-1").await.unwrap();
    match state {
        FirstRunStateDto::Provisioned {
            location_id,
            owner_user_id,
            mode,
            home_region,
            tenant_id,
        } => {
            assert_eq!(location_id.as_deref(), Some("loc-1"));
            assert_eq!(owner_user_id.as_deref(), Some("user-1"));
            assert_eq!(mode, "local");
            assert_eq!(home_region, "global");
            assert_eq!(tenant_id, None);
        }
        FirstRunStateDto::Unprovisioned => panic!("a stored row must read as provisioned"),
    }
}

#[tokio::test]
async fn the_gate_is_keyed_per_terminal() {
    // §5 Q4: a tablet can be replaced independently of the store, so the
    // question is per-device. Provisioning one must not answer for its
    // neighbour — the failure this prevents is a second terminal silently
    // inheriting the first one's setup.
    let conn = fresh_conn();
    seed_refs(&conn);
    Store::new(&conn)
        .provision_terminal(&kasirmu_core::db::provisioning::ProvisioningRecord {
            terminal_id: "dev-1".into(),
            tenant_id: None,
            location_id: Some("loc-1".into()),
            owner_user_id: None,
            device_id: None,
            mode: kasirmu_core::db::provisioning::ProvisioningMode::Local,
            home_region: "global".into(),
            provisioned_at: String::default(),
        })
        .unwrap();

    let tb = TestBridge::new().with_conn(conn);
    assert!(matches!(
        get_first_run_state(&tb.ctx(), "dev-1").await.unwrap(),
        FirstRunStateDto::Provisioned { .. }
    ));
    assert!(matches!(
        get_first_run_state(&tb.ctx(), "dev-2").await.unwrap(),
        FirstRunStateDto::Unprovisioned
    ));
}

// ── Enabled features (unchanged surface) ────────────────────────────

#[tokio::test]
async fn enabled_features_reads_the_feature_registry() {
    let conn = fresh_conn();
    let tb = TestBridge::new().with_conn(conn);
    // A fresh store has no enabled features; the read must answer, not fail.
    let result = get_enabled_features(&tb.ctx()).await.unwrap();
    assert_eq!(result.features, [] as [std::string::String; 0]);
}

// ── Pilot Merchant Provisioning Simulation (Day 2 · ADR #56 §2 / docs/operations/pilot-merchant-onboarding.md) ──

#[tokio::test]
async fn pilot_merchant_first_run_provisioning_simulation_end_to_end() {
    // Operational guide: docs/operations/pilot-merchant-onboarding.md §2
    // 5-minute onboarding flow:
    // [Step 1: Device Link] -> [Step 2: Store Profile] -> [Step 3: Tax Preset] -> [Step 4: Hardware Check] -> [Step 5: First Sale]
    // + End of Day (EOD) Reconciliation & Shift Closure
    let tb = TestBridge::new();
    let terminal_id = "pilot-tablet-01";

    // Pre-condition: fresh installation is unprovisioned
    let initial_state = get_first_run_state(&tb.ctx(), terminal_id).await.unwrap();
    assert!(matches!(initial_state, FirstRunStateDto::Unprovisioned));

    // ── Step 1 & 2: Local Standalone Provisioning & Store Profile ──
    // Merchant: Warung Kopi Nusantara, Asia/Jakarta, IDR locked
    let args = ProvisionDeviceArgs {
        terminal_id: terminal_id.into(),
        location_name: "Warung Kopi Nusantara".into(),
        currency: "IDR".into(),
        timezone: "Asia/Jakarta".into(),
        owner_username: "budi".into(),
        owner_display_name: "Budi Santoso".into(),
        owner_pin: "8888".into(),
        preset: "restaurant".into(),
        features: kasirmu_core::features::preset_feature_keys("restaurant").unwrap(),
        location_kind: LocationKind::Restaurant,
        mode: ProvisioningMode::Local,
        tenant_id: None,
        device_credential_id: None,
        tax_preset: Some("ppn11_service5".into()),
        seed_sample_products: Some(true),
    };

    let result = provision_device(&tb.ctx(), None, args).await.unwrap();
    assert_eq!(result.terminal_id, terminal_id);
    let location_id = result.location_id;
    assert_ne!(location_id, "");
    assert_ne!(result.owner_user_id, "");

    // Verify first-run state is now provisioned
    let state = get_first_run_state(&tb.ctx(), terminal_id).await.unwrap();
    match state {
        FirstRunStateDto::Provisioned {
            location_id: loc,
            mode,
            home_region,
            owner_user_id,
            tenant_id,
        } => {
            assert_eq!(loc.as_deref(), Some(location_id.as_str()));
            assert_eq!(mode, "local");
            assert_eq!(home_region, "global");
            assert_eq!(
                owner_user_id.as_deref(),
                Some(result.owner_user_id.as_str())
            );
            assert_eq!(tenant_id, None);
        }
        FirstRunStateDto::Unprovisioned => panic!("must be provisioned after provision_device"),
    }

    // ── Step 3: Tax Preset & Seeded Sample Catalog ──
    {
        let ctx = tb.ctx();
        let db = ctx.lock_global().await;

        // Assert location profile matches Warung Kopi Nusantara
        let (loc_name, loc_curr, loc_tz, is_primary): (String, String, String, i32) = db
            .query_row(
                "SELECT name, currency, timezone, is_primary FROM locations WHERE id = ?1",
                [&location_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!(loc_name, "Warung Kopi Nusantara");
        assert_eq!(loc_curr, "IDR");
        assert_eq!(loc_tz, "Asia/Jakarta");
        // The merchant's location IS the install's primary. This assertion used to read
        // `assert_eq!(is_primary, 0)` with the note "is_primary is 0 when a primary
        // location already exists in the baseline DB" — which pinned the defect rather
        // than a requirement: the baseline's 'default'/'Default Store' row is a
        // PLACEHOLDER, so demoting the merchant for it left boot resolving to a
        // location with no workspaces, no session token, and silently dead
        // session-scoped screens ("add role is not working", 2026-12-14).
        assert_eq!(is_primary, 1);

        // Assert tax presets: PPN 11% (1100 bps, default) + Service Charge 5% (500 bps)
        let tax_rates: Vec<(String, i64, i32)> = db
            .prepare("SELECT name, rate_bps, is_default FROM tax_rates ORDER BY rate_bps DESC")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert_eq!(tax_rates.len(), 2);
        assert_eq!(tax_rates[0].0, "PPN 11%");
        assert_eq!(tax_rates[0].1, 1100);
        assert_eq!(tax_rates[0].2, 1); // default
        assert_eq!(tax_rates[1].0, "Service Charge 5%");
        assert_eq!(tax_rates[1].1, 500);
        assert_eq!(tax_rates[1].2, 0);

        // Assert seeded starter catalog has 5 items
        let count: i64 = db
            .query_row("SELECT COUNT(*) FROM products", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 5);

        // Assert workspace topology created for restaurant (restaurant-pos, warehouse, admin, kds)
        let workspaces: Vec<String> = db
            .prepare(
                "SELECT type_key FROM workspace_instances WHERE location_id = ?1 ORDER BY type_key",
            )
            .unwrap()
            .query_map([&location_id], |r| r.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect();
        assert!(workspaces.contains(&"restaurant-pos".to_string()));
        assert!(workspaces.contains(&"warehouse".to_string()));
        assert!(workspaces.contains(&"admin".to_string()));
        assert!(workspaces.contains(&"kds".to_string()));

        // Assert Free subscription bootstrapped
        let tier: String = db
            .query_row(
                "SELECT tier_key FROM tenant_subscription WHERE tenant_id = 'default'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(tier, "free");
    }

    // Also verify the alternate tax preset 'ppn11' standalone seeding on a separate DB
    {
        let conn2 = fresh_conn();
        let tb2 = TestBridge::new().with_conn(conn2);
        let args2 = ProvisionDeviceArgs {
            terminal_id: "pilot-pos-retail".into(),
            location_name: "Toko Sembako Nusantara".into(),
            currency: "IDR".into(),
            timezone: "Asia/Jakarta".into(),
            owner_username: "siti".into(),
            owner_display_name: "Siti Rahma".into(),
            owner_pin: "9999".into(),
            preset: "simple-retail".into(),
            features: kasirmu_core::features::preset_feature_keys("simple-retail").unwrap(),
            location_kind: LocationKind::Retail,
            mode: ProvisioningMode::Local,
            tenant_id: None,
            device_credential_id: None,
            tax_preset: Some("ppn11".into()),
            seed_sample_products: Some(false),
        };
        provision_device(&tb2.ctx(), None, args2).await.unwrap();
        let ctx2 = tb2.ctx();
        let db2 = ctx2.lock_global().await;
        let count: i64 = db2
            .query_row(
                "SELECT COUNT(*) FROM tax_rates WHERE name = 'PPN 11%' AND rate_bps = 1100 AND is_default = 1",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(count, 1);
    }

    // ── Step 4: Hardware Pairing & Thermal Printer Test Chit ──
    // Format sales receipt with Indonesian currency glyph (Rp) and dot grouping
    let cur_idr: kasirmu_core::Currency = "IDR".parse().unwrap();
    let money_idr = |amt: i64| kasirmu_core::Money {
        minor_units: amt,
        currency: cur_idr,
    };

    let receipt_cfg = kasirmu_hal::drivers::receipt::ReceiptConfig {
        paper_width: kasirmu_hal::drivers::receipt::PaperWidth::Standard,
        show_currency: true,
        grouping: kasirmu_hal::drivers::receipt::ThousandSeparator::Dot,
        footer: Some("Terima Kasih atas Kunjungan Anda".into()),
        ..kasirmu_hal::drivers::receipt::ReceiptConfig::default()
    };
    let test_receipt = kasirmu_hal::drivers::receipt::SalesReceipt {
        receipt_number: "PILOT-REC-001".into(),
        store: kasirmu_hal::drivers::receipt::StoreInfo {
            name: "Warung Kopi Nusantara".into(),
            address: "Jl. Malioboro No. 42, Yogyakarta".into(),
            tax_id: Some("01.234.567.8-901.000".into()),
            tax_id_label: Some("NPWP".into()),
        },
        date: "18 Nov 2026".into(),
        table_number: Some("Meja 04".into()),
        customer_name: Some("Pak Joko".into()),
        items: vec![
            kasirmu_hal::drivers::receipt::LineItem {
                name: "Nasi Goreng Spesial".into(),
                quantity: 1,
                unit_price: money_idr(35_000),
                total_price: money_idr(35_000),
                tax_amount: Some(money_idr(3_850)),
                note: Some("pedas sedang".into()),
            },
            kasirmu_hal::drivers::receipt::LineItem {
                name: "Es Teh Manis".into(),
                quantity: 2,
                unit_price: money_idr(8_000),
                total_price: money_idr(16_000),
                tax_amount: Some(money_idr(1_760)),
                note: None,
            },
        ],
        subtotal: money_idr(51_000),
        discount: None,
        service_charge: None,
        tip: None,
        tax: Some(money_idr(5_610)),
        total: money_idr(56_610),
        payments: vec![
            kasirmu_hal::drivers::receipt::PaymentInfo::new("CASH", money_idr(50_000), None),
            kasirmu_hal::drivers::receipt::PaymentInfo::new("QRIS", money_idr(6_610), None),
        ],
        credit_terms: None,
        balance_due: None,
        faktur_pajak: None,
        document_kind: None,
        reprint_stamp: None,
        tenders_unavailable_note: None,
    };
    let raw_chit = kasirmu_hal::drivers::receipt::format_sales_receipt(&test_receipt, &receipt_cfg);
    assert_ne!(raw_chit, [] as [u8; 0]);
    let chit_text = String::from_utf8_lossy(&raw_chit);
    assert!(chit_text.contains("Warung Kopi Nusantara"));
    assert!(chit_text.contains("PILOT-REC-001"));
    assert!(chit_text.contains("Rp"));
    // Assert paper feed / cut command in ESC/POS buffer (0x1D 0x56 or 0x1B 0x64)
    assert!(
        raw_chit
            .windows(2)
            .any(|w| w == [0x1D, 0x56] || w == [0x1B, 0x64])
    );

    // ── Step 5: Test Sale & Multi-Tender Payment (Split Cash + QRIS 0% MDR) ──
    let store_conn = tb.db_manager().open_store("default").unwrap();
    let guard = store_conn.lock().unwrap();
    let store = Store::new(&guard);

    store.seed_default_roles().unwrap();
    guard
        .execute(
            "INSERT OR REPLACE INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
             VALUES ('user-budi', 'budi', 'hash', 'Budi Santoso', 'role-owner', 1, '2026-11-18T00:00:00Z', '2026-11-18T00:00:00Z')",
            [],
        )
        .unwrap();
    guard
        .execute(
            "INSERT OR REPLACE INTO products (id, sku, name, price_minor, currency, product_type)
             VALUES ('prod-americano', 'SMPL-REST-01', 'Americano (Hot/Iced)', 25000, 'IDR', 'restaurant')",
            [],
        )
        .unwrap();
    guard
        .execute(
            "INSERT OR REPLACE INTO stock_summary (item_id, location_id, qty)
             VALUES ('prod-americano', '01926b3a-0000-7000-8000-000000000001', 100)",
            [],
        )
        .unwrap();

    // Cashier opens shift with 100.000 IDR opening float
    let shift = store
        .open_shift("user-budi", Some(terminal_id), 100_000)
        .unwrap();
    assert_eq!(shift.opening_balance_minor, 100_000);
    assert_eq!(shift.status, "open");

    // Ring up 2 Americanos: 2 x 25.000 = 50.000 IDR
    let total_due = 50_000;
    let sale_id = uuid::Uuid::now_v7().to_string();
    let sale_time = shift.opened_at.clone();
    let currency_idr: kasirmu_core::Currency = "IDR".parse().unwrap();
    let sale = kasirmu_core::Sale {
        id: sale_id.clone(),
        total: money_idr(total_due),
        currency: currency_idr,
        line_count: 1,
        status: kasirmu_core::SaleStatus::Pending,
        payment_method: Some("split".into()),
        tendered_minor: Some(total_due),
        discount_percent: 0,
        discount_label: None,
        user_id: Some("user-budi".into()),
        created_at: sale_time.clone(),
        updated_at: sale_time,
        subtotal: money_idr(total_due),
        tax_total: money_idr(0),
        customer_id: None,
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: 0,
        service_charge_minor: 0,
        version: 1,
        lines: vec![kasirmu_core::SaleLine {
            id: uuid::Uuid::now_v7().to_string(),
            sale_id: sale_id.clone(),
            sku: "SMPL-REST-01".into(),
            qty: 2,
            unit_price: money_idr(25000),
            line_total: money_idr(total_due),
            line_position: 1,
            tax_amount: money_idr(0),
            tax_rate_id: None,
            tax_breakdown_json: None,
            serial_number: None,
            course: None,
            modifiers_json: None,
        }],
    };

    // Multi-tender split: 30.000 Cash + 20.000 QRIS
    let cash_part = 30_000;
    let qris_part = 20_000;
    let splits = vec![
        kasirmu_core::payment::PaymentSplitArg {
            method: "cash".into(),
            amount_minor: cash_part,
            gateway_reference: None,
            gateway_status: Some("settled".into()),
            gateway_response: None,
            idempotency_key: Some("idem-split-cash-01".into()),
        },
        kasirmu_core::payment::PaymentSplitArg {
            method: "qris".into(),
            amount_minor: qris_part,
            gateway_reference: Some("QRIS-REF-001".into()),
            gateway_status: Some("confirmed".into()),
            // 0% MDR validation: gross amount equals net minor units
            gateway_response: Some(
                r#"{"gross_amount":20000,"net_amount":20000,"mdr_bps":0,"status":"PAID"}"#.into(),
            ),
            idempotency_key: Some("idem-split-qris-01".into()),
        },
    ];

    let deduction = store
        .complete_sale_deduction(&sale, None, &splits, "user-budi", None)
        .unwrap();
    assert_eq!(deduction.status, kasirmu_core::SaleStatus::Pending);

    // Finalize sale: transitions to Completed, updates shift totals and cash expectations
    store.finalize_sale(&sale.id).unwrap();

    // Verify payments recorded in payments table
    let payments: Vec<(String, i64, Option<String>)> = guard
        .prepare("SELECT method, amount_minor, gateway_status FROM payments WHERE sale_id = ?1 ORDER BY amount_minor DESC")
        .unwrap()
        .query_map([&sale_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(payments.len(), 2);
    assert_eq!(payments[0].0, "cash");
    assert_eq!(payments[0].1, cash_part);
    assert_eq!(payments[0].2.as_deref(), Some("settled"));
    assert_eq!(payments[1].0, "qris");
    assert_eq!(payments[1].1, qris_part);
    assert_eq!(payments[1].2.as_deref(), Some("confirmed"));

    // ── End of Day (EOD) Reconciliation & Shift Closure ──
    // Cash count matches opening float + cash sales
    let expected_cash = 100_000 + cash_part;
    let closed = store
        .close_shift(
            &shift.id,
            expected_cash,
            Some("Pilot merchant day 1 end of shift"),
        )
        .unwrap();
    assert_eq!(closed.status, "closed");
    assert_eq!(closed.expected_cash_minor, Some(expected_cash));
    assert_eq!(closed.closing_balance_minor, Some(expected_cash));
    assert_eq!(closed.cash_difference_minor, Some(0)); // Zero cash discrepancy!
    assert_eq!(closed.total_cash_minor, cash_part);
    assert_eq!(closed.total_other_minor, qris_part);

    // Verify Z-report totals
    let report = store.get_shift_report(&shift.id).unwrap();
    assert_eq!(report.shift.total_cash_minor, cash_part);
    assert_eq!(report.shift.cash_difference_minor, Some(0));
}

// ── The install a real desktop reaches: placeholder primary, then provision ──

/// The regression pin for "add role is not working" (measured 2026-12-14).
///
/// The desktop shell seeds a placeholder primary location (`apps/desktop-tauri/src/state.rs`
/// `seed_primary_store`: id `'default'`, name `'Main Store'`) BEFORE the first-run wizard, so
/// the install has a store to open and nothing to open it with. `provision_device` then used to
/// ask only "does SOME primary row exist?" and answer yes, writing the merchant's own location
/// as `is_primary = 0`.
///
/// Every consequence was silent, which is why it reached a user:
/// - `terminals` is empty after provisioning, so `resolve_boot_store` has no binding and falls
///   back to the primary row — the placeholder, which owns no `workspace_instances`;
/// - `list_workspaces` for that id returns nothing, so the UI never sees an admin instance and
///   never calls `create_session`;
/// - no session token exists for the life of the app, so every session-scoped screen degrades
///   instead of erroring: the Role panel sits on its loading skeleton and Save is a no-op, and
///   the operator reports "add role is not working".
///
/// So this drives the whole chain the way boot does — placeholder, provision, resolve, list,
/// mint a session, author a role — and asserts the role actually lands. The core test pins the
/// `is_primary` flag; this one pins that the flag is what makes the app work.
#[tokio::test]
async fn a_role_can_be_authored_after_provisioning_over_the_install_placeholder() {
    use crate::auth::now_unix_secs;
    use crate::auth::{CreateSessionArgs, create_session};
    use crate::picker;
    use crate::staff::CreateRoleArgs;
    use crate::workspaces::{list_workspaces, resolve_boot_store};

    const PICKER_SECRET: &[u8] = b"test-picker-ticket-secret";
    const DEVICE_ID: &str = "dev-first-run-01";

    // The shell's pre-wizard state: a placeholder primary and NOTHING else.
    // `fresh_db` rather than `temp_conn`: the harness baseline seeds the same
    // id WITH its workspaces, which is the consistent state production never has.
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(
        "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary)
         VALUES ('default', 'Main Store', '', '', 'USD', 'UTC', 1);",
    )
    .unwrap();

    let tb = TestBridge::new()
        .with_conn(conn)
        .with_picker_ticket_secret(PICKER_SECRET.to_vec());

    let provisioned = provision_device(
        &tb.ctx(),
        None,
        ProvisionDeviceArgs {
            terminal_id: DEVICE_ID.into(),
            location_name: "Atmaja Creative Store".into(),
            currency: "IDR".into(),
            timezone: "Asia/Jakarta".into(),
            owner_username: "owner".into(),
            owner_display_name: "Owner".into(),
            owner_pin: "123456".into(),
            preset: "simple-retail".into(),
            features: kasirmu_core::features::preset_feature_keys("simple-retail").unwrap(),
            location_kind: LocationKind::Retail,
            mode: ProvisioningMode::Local,
            tenant_id: None,
            device_credential_id: None,
            tax_preset: None,
            seed_sample_products: None,
        },
    )
    .await
    .expect("provisioning must succeed");
    assert!(provisioned.created);

    // 1. Boot resolves to the MERCHANT's location, not the placeholder. This is the
    //    assertion the whole defect reduces to: `store_id` here becomes the id the
    //    next three steps query.
    let boot = resolve_boot_store(&tb.ctx(), Some(DEVICE_ID.into()))
        .await
        .expect("boot resolution must not fail");
    assert_eq!(
        boot.store_id, provisioned.location_id,
        "boot must resolve to the location that owns workspaces, not the shell's placeholder"
    );

    // 2. That location must have an admin workspace to open.
    let ticket = picker::sign_picker_ticket(
        PICKER_SECRET,
        &provisioned.owner_user_id,
        now_unix_secs().unwrap() + 300,
    );
    let workspaces = list_workspaces(&tb.ctx(), ticket.clone(), boot.store_id.clone())
        .await
        .expect("listing workspaces in the resolved location must succeed");
    assert!(
        !workspaces.is_empty(),
        "the resolved location must have workspaces; zero here is what blanked the UI"
    );
    let admin = workspaces
        .iter()
        .find(|w| w.type_key == "admin")
        .expect("provisioning must create an admin workspace");

    // 3. A session must mint against it. A null token is the state in which Save
    //    is a silent no-op, so this is the step that makes role authoring possible.
    let session = create_session(
        &tb.ctx(),
        &CreateSessionArgs {
            user_id: provisioned.owner_user_id.clone(),
            role_id: "role-owner".into(),
            store_id: boot.store_id.clone(),
            instance_id: admin.instance_id.clone(),
            type_key: admin.type_key.clone(),
            terminal_id: DEVICE_ID.into(),
            picker_ticket: ticket,
            org_id: None,
        },
    )
    .await
    .expect("an owner session must mint on a provisioned install");

    // 4. And the role the user was trying to add is actually created.
    let created = crate::staff::create_role_scoped(
        &tb.ctx(),
        &session.session_token,
        &CreateRoleArgs {
            name: "Night Manager".into(),
            description: "Evening shift".into(),
            permissions: vec!["sales:view".to_owned()],
        },
        r#"["sales:view"]"#,
    )
    .await
    .expect("authoring a role is the operation the user reported as not working");
    assert_eq!(created.name, "Night Manager");
}

#[tokio::test]
async fn legacy_backfill_propagates_a_location_read_failure() {
    // The backfill's location guard must distinguish "the row is gone" (NULL
    // binding, as the migration's correlated subquery yields) from "the read
    // failed". Old code used `.ok().flatten().is_some()`, so a broken
    // `locations` read looked exactly like a vanished location and the
    // backfill then persisted `location_id = NULL` for good — the row is
    // written once and never overwritten, so the device is silently detached.
    let tb = TestBridge::new();
    plant_legacy_dismissal(&tb).await;
    {
        let ctx = tb.ctx();
        let db = ctx.lock_global().await;
        db.execute_batch(
            "INSERT INTO locations (id, name) VALUES ('loc-1', 'Main');
             INSERT INTO terminals (id, name, device_id, bound_location_id)
                 VALUES ('term-legacy', 'Legacy till', 'legacy-host', 'loc-1');
             ALTER TABLE locations RENAME COLUMN address TO address_unreadable;",
        )
        .unwrap();
    }

    let err = get_first_run_state(&tb.ctx(), "legacy-host")
        .await
        .expect_err("a failed location read must not become a NULL location binding");
    let text = format!("{err:?}");
    assert!(
        text.contains("address_unreadable") || text.contains("locations"),
        "unexpected error: {text}"
    );

    assert_eq!(
        provisioning_rows(&tb, "legacy-host").await,
        0,
        "no provisioning row may be written while the location read is failing"
    );
}

// ── Second-Owner mint gate (Wave 1 security) ────────────────────────

fn provision_args(terminal_id: &str, owner_username: &str) -> ProvisionDeviceArgs {
    ProvisionDeviceArgs {
        terminal_id: terminal_id.into(),
        location_name: "Gate Store".into(),
        currency: "IDR".into(),
        timezone: "Asia/Jakarta".into(),
        owner_username: owner_username.into(),
        owner_display_name: "Gate Owner".into(),
        owner_pin: "123456".into(),
        preset: "simple-retail".into(),
        features: kasirmu_core::features::preset_feature_keys("simple-retail").unwrap(),
        location_kind: LocationKind::Retail,
        mode: ProvisioningMode::Local,
        tenant_id: None,
        device_credential_id: None,
        tax_preset: None,
        seed_sample_products: None,
    }
}

#[tokio::test]
async fn provisioning_a_fresh_terminal_on_a_populated_install_is_refused_without_owner_session() {
    let tb = TestBridge::new();
    let first = provision_device(&tb.ctx(), None, provision_args("dev-gate-01", "owner"))
        .await
        .expect("first-run provisioning on an empty install must succeed");
    assert!(first.created);

    let (users_before, preset_before) = {
        let ctx = tb.ctx();
        let db = ctx.lock_global().await;
        let users: i64 = db
            .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
            .unwrap();
        let preset = Settings::get(&db, kasirmu_core::settings::keys::STORE_PRESET)
            .unwrap()
            .unwrap_or_default();
        (users, preset)
    };

    // A fresh terminal_id defeats the idempotency guard; with users already
    // on the install this must not mint a second Owner or rewrite settings.
    let mut attack = provision_args("dev-gate-02", "second-owner");
    attack.preset = "restaurant".into();
    attack.currency = "USD".into();
    let result = provision_device(&tb.ctx(), None, attack).await;
    assert!(
        result.is_err(),
        "provisioning a fresh terminal on a populated install without an owner session must be refused"
    );

    let ctx = tb.ctx();
    let db = ctx.lock_global().await;
    let users_after: i64 = db
        .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
        .unwrap();
    assert_eq!(users_after, users_before, "no second owner may be minted");
    assert_eq!(
        Settings::get(&db, kasirmu_core::settings::keys::STORE_PRESET)
            .unwrap()
            .unwrap_or_default(),
        preset_before,
        "store preset must be unchanged by a refused provision"
    );
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    assert_eq!(provisioning_rows(&tb, "dev-gate-02").await, 0);
}

#[tokio::test]
async fn provisioning_another_terminal_requires_a_live_owner_session() {
    let tb = TestBridge::new();
    let first = provision_device(&tb.ctx(), None, provision_args("dev-gate-11", "owner"))
        .await
        .expect("first-run provisioning must succeed");

    // Replay of the same terminal stays session-free and creates nothing:
    // the first-run retry after a lost response has no session yet.
    let replay = provision_device(&tb.ctx(), None, provision_args("dev-gate-11", "owner"))
        .await
        .expect("replay of a provisioned terminal must stay session-free");
    assert!(!replay.created);
    assert_eq!(replay.owner_user_id, first.owner_user_id);

    // An unknown token is refused, not treated as first run.
    let unknown = provision_device(
        &tb.ctx(),
        Some("not-a-session"),
        provision_args("dev-gate-12", "second-owner"),
    )
    .await;
    assert!(
        matches!(unknown, Err(BridgeError::InvalidSession)),
        "unknown session token must be refused: {unknown:?}"
    );

    // A live non-owner session is refused even though it resolves: seed a
    // manager account + session directly (the gate re-reads role from DB).
    {
        let ctx = tb.ctx();
        let db = ctx.lock_global().await;
        db.execute_batch(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active)
             VALUES ('user-manager', 'manager', 'x', 'Manager', 'role-manager', 1);",
        )
        .unwrap();
    }
    tb.sessions().write().unwrap().insert(
        "manager-token".into(),
        kasirmu_core::session::SessionContext::new(
            "user-manager".into(),
            "role-manager".into(),
            "dev-gate-11".into(),
            first.location_id.clone(),
            "ws-1".into(),
            "store-pos".into(),
            None,
            0,
        ),
    );
    let manager = provision_device(
        &tb.ctx(),
        Some("manager-token"),
        provision_args("dev-gate-12", "second-owner"),
    )
    .await;
    assert!(
        matches!(manager, Err(BridgeError::PermissionDenied(_))),
        "non-owner session must be refused: {manager:?}"
    );
    assert_eq!(provisioning_rows(&tb, "dev-gate-12").await, 0);

    // The Owner session provisions the second terminal.
    tb.sessions().write().unwrap().insert(
        "owner-token".into(),
        kasirmu_core::session::SessionContext::new(
            first.owner_user_id.clone(),
            "role-owner".into(),
            "dev-gate-11".into(),
            first.location_id.clone(),
            "ws-1".into(),
            "store-pos".into(),
            None,
            0,
        ),
    );
    let second = provision_device(
        &tb.ctx(),
        Some("owner-token"),
        provision_args("dev-gate-12", "second-owner"),
    )
    .await
    .expect("owner session must provision another terminal");
    assert!(second.created);
    assert_ne!(second.owner_user_id, first.owner_user_id);
}

// ── term15: preset table, role seeding, backfill binding, gate edges ─

#[tokio::test]
async fn term15_preset_features_known_and_unknown() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let retail = get_preset_features(&ctx, "simple-retail".into())
        .await
        .unwrap();
    assert_ne!(retail.features, [] as [std::string::String; 0]);
    assert!(
        retail.features.iter().any(|f| f == "cash-payment"),
        "simple-retail must enable cash payment: {:?}",
        retail.features
    );
    // The bridge answer is the core table, not a second copy.
    assert_eq!(
        retail.features,
        kasirmu_core::features::preset_feature_keys("simple-retail").unwrap()
    );
    for unknown in ["banana", "", "SIMPLE-RETAIL"] {
        let err = get_preset_features(&ctx, unknown.into()).await.unwrap_err();
        assert!(
            matches!(&err, BridgeError::Invalid(m) if m.contains("unknown store preset")),
            "{unknown:?}: {err:?}"
        );
    }
}

#[tokio::test]
async fn term15_seed_default_roles_scoped_gate_and_idempotence() {
    let tb = TestBridge::new();
    let manage = tb
        .token_granting(kasirmu_core::permissions::STAFF_MANAGE_ROLES)
        .await;
    let read = tb
        .token_granting(kasirmu_core::permissions::SETTINGS_READ)
        .await;
    let ctx = tb.ctx();

    assert!(matches!(
        seed_default_roles_scoped(&ctx, "bogus").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        seed_default_roles_scoped(&ctx, &read).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    // The authorised door seeds (or confirms) the default roles; a second
    // run is a no-op success, never a duplicate-role error.
    let _first = seed_default_roles_scoped(&ctx, &manage).await.unwrap();
    let _second = seed_default_roles_scoped(&ctx, &manage).await.unwrap();
    let conn = tb.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    let owners: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM roles WHERE id = 'role-owner'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(owners, 1, "seeding twice must not duplicate the owner role");
}

#[tokio::test]
async fn term15_legacy_backfill_carries_a_resolving_location_binding() {
    let tb = TestBridge::new();
    plant_legacy_dismissal(&tb).await;
    {
        let ctx = tb.ctx();
        let db = ctx.lock_global().await;
        db.execute_batch(
            "INSERT INTO locations (id, name) VALUES ('loc-15', 'Bound Store');
             INSERT INTO terminals (id, name, device_id, bound_location_id)
                 VALUES ('term-15', 'Legacy till', 'legacy-bound-15', 'loc-15');",
        )
        .unwrap();
    }
    match get_first_run_state(&tb.ctx(), "legacy-bound-15")
        .await
        .unwrap()
    {
        FirstRunStateDto::Provisioned {
            location_id, mode, ..
        } => {
            assert_eq!(location_id.as_deref(), Some("loc-15"));
            assert_eq!(mode, "local");
        }
        other => panic!("expected provisioned, got {other:?}"),
    }
}

#[tokio::test]
async fn term15_legacy_backfill_drops_a_stale_location_binding() {
    let tb = TestBridge::new();
    plant_legacy_dismissal(&tb).await;
    {
        let ctx = tb.ctx();
        let db = ctx.lock_global().await;
        // A binding whose location row is gone (planted with FK checks off,
        // the shape a restored legacy backup can carry) must backfill with
        // a NULL location, never a dangling id.
        db.execute_batch(
            "PRAGMA foreign_keys = OFF;
             INSERT INTO terminals (id, name, device_id, bound_location_id)
                 VALUES ('term-stale-15', 'Legacy till', 'legacy-stale-15', 'loc-gone-15');
             PRAGMA foreign_keys = ON;",
        )
        .unwrap();
    }
    match get_first_run_state(&tb.ctx(), "legacy-stale-15")
        .await
        .unwrap()
    {
        FirstRunStateDto::Provisioned { location_id, .. } => {
            assert_eq!(location_id, None);
        }
        other => panic!("expected provisioned, got {other:?}"),
    }
    assert_eq!(provisioning_rows(&tb, "legacy-stale-15").await, 1);
}

#[tokio::test]
async fn term15_populated_install_refuses_empty_token_and_inactive_owner() {
    let tb = TestBridge::new();
    let first = provision_device(&tb.ctx(), None, provision_args("dev-term15-01", "owner"))
        .await
        .expect("first-run provisioning must succeed");
    assert!(first.created);

    // An empty token is no token: PermissionDenied, and nothing created.
    let empty = provision_device(
        &tb.ctx(),
        Some(""),
        provision_args("dev-term15-02", "second-owner"),
    )
    .await;
    assert!(
        matches!(empty, Err(BridgeError::PermissionDenied(_))),
        "{empty:?}"
    );
    assert_eq!(provisioning_rows(&tb, "dev-term15-02").await, 0);

    // The owner's own session stops working once the account is inactive:
    // the gate re-reads role + activity from the identity DB.
    tb.sessions().write().unwrap().insert(
        "owner-token-15".into(),
        kasirmu_core::session::SessionContext::new(
            first.owner_user_id.clone(),
            "role-owner".into(),
            "dev-term15-01".into(),
            first.location_id.clone(),
            "ws-1".into(),
            "store-pos".into(),
            None,
            0,
        ),
    );
    {
        let ctx = tb.ctx();
        let db = ctx.lock_global().await;
        db.execute(
            "UPDATE users SET is_active = 0 WHERE id = ?1",
            rusqlite::params![first.owner_user_id],
        )
        .unwrap();
    }
    let inactive = provision_device(
        &tb.ctx(),
        Some("owner-token-15"),
        provision_args("dev-term15-02", "second-owner"),
    )
    .await;
    assert!(
        matches!(inactive, Err(BridgeError::PermissionDenied(_))),
        "{inactive:?}"
    );
    assert_eq!(provisioning_rows(&tb, "dev-term15-02").await, 0);
}

#[test]
fn term15_setup_wire_defaults_and_tags() {
    // CompleteSetupArgs: currency defaults to IDR when omitted.
    let args: CompleteSetupArgs =
        serde_json::from_str(r#"{"preset":"simple-retail","features":["cash-payment"]}"#).unwrap();
    assert_eq!(args.default_currency, "IDR");
    assert_eq!(args.features, vec!["cash-payment".to_string()]);
    let args: CompleteSetupArgs =
        serde_json::from_str(r#"{"preset":"restaurant","features":[],"default_currency":"USD"}"#)
            .unwrap();
    assert_eq!(args.default_currency, "USD");

    let status = SetupStatus {
        completed: true,
        preset: Some("simple-retail".into()),
    };
    let json = serde_json::to_value(&status).unwrap();
    assert_eq!(json["completed"], true);
    assert_eq!(json["preset"], "simple-retail");

    let json = serde_json::to_value(FirstRunStateDto::unprovisioned()).unwrap();
    assert_eq!(json["state"], "unprovisioned");

    // ProvisionDeviceArgs: optional fields default when the shell omits them.
    let args: ProvisionDeviceArgs = serde_json::from_str(
        r#"{"terminal_id":"dev-1","location_name":"Store","currency":"IDR",
            "timezone":"Asia/Jakarta","owner_username":"owner",
            "owner_display_name":"Owner","owner_pin":"123456",
            "preset":"simple-retail","location_kind":"retail","mode":"local"}"#,
    )
    .unwrap();
    assert_eq!(args.features, [] as [std::string::String; 0]);
    assert!(args.tenant_id.is_none());
    assert!(args.device_credential_id.is_none());
    assert!(args.tax_preset.is_none());
    assert!(args.seed_sample_products.is_none());
    let core: kasirmu_core::db::provisioning::ProvisionDeviceArgs = args.into();
    assert_eq!(core.terminal_id, "dev-1");
    assert_eq!(core.location_name, "Store");
}

// ── Slice 25c: setup doors — faults, gate truth, wire shape ─────────

#[test]
fn s25c_provision_args_debug_never_prints_the_owner_pin() {
    // Provisioning args are exactly the shape a log line reaches for
    // on failure; the PIN must be redacted while the routing fields
    // stay visible enough to debug a refused first run.
    let mut args = provision_args("dev-debug-25c", "owner");
    args.owner_pin = "987654".into();
    args.tenant_id = Some("tenant-25c".into());
    args.device_credential_id = Some("cred-25c".into());
    args.tax_preset = Some("ppn11".into());
    args.seed_sample_products = Some(true);
    for rendered in [format!("{args:?}"), format!("{args:#?}")] {
        assert!(
            !rendered.contains("987654"),
            "owner PIN leaked into Debug output: {rendered}"
        );
        assert!(rendered.contains("<redacted>"), "{rendered}");
        assert!(rendered.contains("dev-debug-25c"), "{rendered}");
        assert!(rendered.contains("tenant-25c"), "{rendered}");
        assert!(rendered.contains("ppn11"), "{rendered}");
    }
}

#[test]
fn s25c_provision_wire_args_convert_field_for_field() {
    // Every wire field lands in the core field of the same meaning —
    // a swapped tenant/credential or tax/seed pair would provision a
    // terminal against the wrong tenant with the wrong tax preset.
    let mut args = provision_args("dev-convert-25c", "owner-convert");
    args.location_name = "Convert Store".into();
    args.currency = "USD".into();
    args.timezone = "Asia/Makassar".into();
    args.owner_display_name = "Convert Owner".into();
    args.owner_pin = "135790".into();
    args.preset = "restaurant".into();
    args.features = vec!["cash-payment".into(), "table-management".into()];
    args.location_kind = LocationKind::Restaurant;
    args.mode = ProvisioningMode::Linked;
    args.tenant_id = Some("tenant-convert".into());
    args.device_credential_id = Some("cred-convert".into());
    args.tax_preset = Some("ppn11_service5".into());
    args.seed_sample_products = Some(true);
    let core: kasirmu_core::db::provisioning::ProvisionDeviceArgs = args.into();
    assert_eq!(core.terminal_id, "dev-convert-25c");
    assert_eq!(core.location_name, "Convert Store");
    assert_eq!(core.currency, "USD");
    assert_eq!(core.timezone, "Asia/Makassar");
    assert_eq!(core.owner_username, "owner-convert");
    assert_eq!(core.owner_display_name, "Convert Owner");
    assert_eq!(core.owner_pin, "135790");
    assert_eq!(core.preset, "restaurant");
    assert_eq!(core.features, ["cash-payment", "table-management"]);
    assert_eq!(core.location_kind, LocationKind::Restaurant);
    assert_eq!(core.mode, ProvisioningMode::Linked);
    assert_eq!(core.tenant_id.as_deref(), Some("tenant-convert"));
    assert_eq!(core.device_credential_id.as_deref(), Some("cred-convert"));
    assert_eq!(core.tax_preset.as_deref(), Some("ppn11_service5"));
    assert_eq!(core.seed_sample_products, Some(true));

    // The result DTO carries the record's routing facts, not the
    // caller's: mode/region come from the stored record.
    let result = kasirmu_core::db::provisioning::ProvisionDeviceResult {
        record: ProvisioningRecord {
            terminal_id: "dev-convert-25c".into(),
            tenant_id: Some("tenant-convert".into()),
            location_id: Some("loc-convert".into()),
            owner_user_id: Some("user-convert".into()),
            device_id: Some("cred-convert".into()),
            mode: ProvisioningMode::Linked,
            home_region: "region-convert".into(),
            provisioned_at: "2026-12-26T00:00:00.000Z".into(),
        },
        location_id: "loc-convert".into(),
        owner_user_id: "user-convert".into(),
        created: true,
    };
    let dto = ProvisionDeviceResultDto::from(&result);
    assert_eq!(dto.terminal_id, "dev-convert-25c");
    assert_eq!(dto.location_id, "loc-convert");
    assert_eq!(dto.owner_user_id, "user-convert");
    assert!(dto.created);
    assert_eq!(dto.mode, "linked");
    assert_eq!(dto.home_region, "region-convert");
}

#[tokio::test]
async fn s25c_enabled_features_answers_the_enabled_set_and_faults_loudly() {
    let tb = TestBridge::new();
    {
        let ctx = tb.ctx();
        let db = ctx.lock_global().await;
        Settings::set(&db, "feature.cash-payment", "1").unwrap();
        Settings::set(&db, "feature.table-management", "1").unwrap();
        // Disabled, unknown and non-feature rows enable nothing.
        Settings::set(&db, "feature.card-payment", "0").unwrap();
        Settings::set(&db, "feature.no-such-feature", "1").unwrap();
        Settings::set(&db, "store.preset", "restaurant").unwrap();
    }
    let mut features = get_enabled_features(&tb.ctx()).await.unwrap().features;
    features.sort();
    assert_eq!(features, ["cash-payment", "table-management"]);

    // A broken settings table faults — it must not read as "no
    // features enabled" and strip the UI down to nothing.
    let tb = TestBridge::new();
    {
        let ctx = tb.ctx();
        let db = ctx.lock_global().await;
        db.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE settings;")
            .unwrap();
    }
    let result = get_enabled_features(&tb.ctx()).await;
    assert!(
        matches!(result, Err(BridgeError::Core { .. })),
        "broken settings must fault as Core: {result:?}"
    );
}

#[tokio::test]
async fn s25c_preset_features_covers_every_preset_sorted() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    for preset in [
        "simple-retail",
        "restaurant",
        "full-store",
        "cafe",
        "franchise",
        "custom",
    ] {
        let result = get_preset_features(&ctx, preset.into()).await.unwrap();
        assert_eq!(
            result.features,
            kasirmu_core::features::preset_feature_keys(preset).unwrap(),
            "{preset} must answer the core table"
        );
        let mut sorted = result.features.clone();
        sorted.sort();
        assert_eq!(result.features, sorted, "{preset} keys must be sorted");
        if preset == "custom" {
            assert!(result.features.is_empty(), "custom starts empty");
        } else {
            assert!(!result.features.is_empty(), "{preset} enables features");
        }
    }
    // Whitespace is not trimmed into a known preset.
    assert!(matches!(
        get_preset_features(&ctx, " restaurant".into()).await,
        Err(BridgeError::Invalid(_))
    ));
}

#[tokio::test]
async fn s25c_first_run_and_provision_faults_are_not_unprovisioned() {
    // An unreadable provisioning table is a fault, never a fresh
    // install: answering Unprovisioned here would send a live till
    // back through onboarding.
    let tb = TestBridge::new();
    {
        let ctx = tb.ctx();
        let db = ctx.lock_global().await;
        db.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE provisioning;")
            .unwrap();
    }
    assert!(matches!(
        get_first_run_state(&tb.ctx(), "dev-fault-25c").await,
        Err(BridgeError::Core { .. })
    ));
    assert!(matches!(
        provision_device(&tb.ctx(), None, provision_args("dev-fault-25c", "owner")).await,
        Err(BridgeError::Core { .. })
    ));

    // The legacy backfill's settings read faults the same way rather
    // than guessing the wizard never completed.
    let tb = TestBridge::new();
    {
        let ctx = tb.ctx();
        let db = ctx.lock_global().await;
        db.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE settings;")
            .unwrap();
    }
    assert!(
        get_first_run_state(&tb.ctx(), "dev-fault-25c")
            .await
            .is_err()
    );
    assert_eq!(provisioning_rows(&tb, "dev-fault-25c").await, 0);

    // A broken users table faults the populated-install gate instead
    // of reading as an empty install open to first-run minting.
    let tb = TestBridge::new();
    {
        let ctx = tb.ctx();
        let db = ctx.lock_global().await;
        db.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE users;")
            .unwrap();
    }
    let result = provision_device(&tb.ctx(), None, provision_args("dev-fault-25c", "owner")).await;
    assert!(
        result.is_err() && !matches!(result, Err(BridgeError::PermissionDenied(_))),
        "broken users must fault, not deny or mint: {result:?}"
    );
    assert_eq!(provisioning_rows(&tb, "dev-fault-25c").await, 0);
}

#[tokio::test]
async fn s25c_invalid_provision_args_refuse_and_create_nothing() {
    // Each malformed first-run payload refuses through the bridge and
    // leaves the install empty, so the corrected retry is still a
    // first run rather than a populated-install fight.
    let tb = TestBridge::new();
    let mut variants: Vec<(&str, ProvisionDeviceArgs)> = Vec::new();
    let mut args = provision_args("dev-invalid-25c", "owner");
    args.location_name = "  ".into();
    variants.push(("empty location", args));
    let mut args = provision_args("dev-invalid-25c", "  ");
    args.owner_username = "  ".into();
    variants.push(("empty username", args));
    let mut args = provision_args("dev-invalid-25c", "owner");
    args.owner_pin = "123".into();
    variants.push(("short pin", args));
    let mut args = provision_args("dev-invalid-25c", "owner");
    args.timezone = "Europe/London".into();
    variants.push(("unpreset timezone", args));
    let mut args = provision_args("dev-invalid-25c", "owner");
    args.currency = "ID".into();
    variants.push(("malformed currency", args));
    let args = provision_args("  ", "owner");
    variants.push(("empty terminal", args));
    let mut args = provision_args("dev-invalid-25c", "owner");
    args.mode = ProvisioningMode::Linked;
    variants.push(("linked without tenant", args));
    let mut args = provision_args("dev-invalid-25c", "owner");
    args.mode = ProvisioningMode::Linked;
    args.tenant_id = Some("tenant-25c".into());
    variants.push(("linked without credential", args));

    for (label, args) in variants {
        let result = provision_device(&tb.ctx(), None, args).await;
        assert!(
            matches!(result, Err(BridgeError::Core { .. })),
            "{label} must refuse as Core: {result:?}"
        );
    }
    {
        let ctx = tb.ctx();
        let db = ctx.lock_global().await;
        let users: i64 = db
            .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
            .unwrap();
        assert_eq!(users, 0, "a refused provision must mint nobody");
    }
    assert_eq!(provisioning_rows(&tb, "dev-invalid-25c").await, 0);

    // The corrected payload still provisions as a first run.
    let created = provision_device(&tb.ctx(), None, provision_args("dev-invalid-25c", "owner"))
        .await
        .unwrap();
    assert!(created.created);
}

#[tokio::test]
async fn s25c_hostile_replay_of_a_provisioned_terminal_creates_nothing() {
    // Idempotency is keyed on the terminal, so a session-free replay
    // carrying a different owner, preset and currency must return the
    // existing routing facts and change nothing — it is a retry
    // channel, not a re-provisioning door.
    let tb = TestBridge::new();
    let first = provision_device(&tb.ctx(), None, provision_args("dev-replay-25c", "owner"))
        .await
        .unwrap();
    let mut hostile = provision_args("dev-replay-25c", "attacker");
    hostile.preset = "restaurant".into();
    hostile.currency = "USD".into();
    hostile.owner_pin = "000000".into();
    hostile.location_name = "Attacker Store".into();
    let replay = provision_device(&tb.ctx(), None, hostile).await.unwrap();
    assert!(!replay.created);
    assert_eq!(replay.location_id, first.location_id);
    assert_eq!(replay.owner_user_id, first.owner_user_id);
    {
        let ctx = tb.ctx();
        let db = ctx.lock_global().await;
        let users: i64 = db
            .query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))
            .unwrap();
        assert_eq!(users, 1, "replay must not mint a second owner");
        assert_eq!(
            Settings::get(&db, kasirmu_core::settings::keys::STORE_PRESET)
                .unwrap()
                .unwrap_or_default(),
            "simple-retail",
            "replay must not rewrite the preset"
        );
    }
}

#[tokio::test]
async fn s25c_provision_gate_reads_the_database_not_the_session_role() {
    // The gate re-reads role and permission from the identity DB: a
    // session claiming the owner role for a manager account is
    // refused, a ghost account is refused, the real owner provisions
    // even when the session snapshot says staff, and revoking
    // staff:manage_roles from the owner role closes the door again.
    let tb = TestBridge::new();
    let first = provision_device(&tb.ctx(), None, provision_args("dev-gate-25c-01", "owner"))
        .await
        .unwrap();
    {
        let ctx = tb.ctx();
        let db = ctx.lock_global().await;
        db.execute_batch(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active)
             VALUES ('user-manager-25c', 'manager25c', 'x', 'Manager', 'role-manager', 1);",
        )
        .unwrap();
    }
    let insert_session = |token: &str, user_id: &str, role_id: &str| {
        tb.sessions().write().unwrap().insert(
            token.into(),
            kasirmu_core::session::SessionContext::new(
                user_id.into(),
                role_id.into(),
                "dev-gate-25c-01".into(),
                first.location_id.clone(),
                "ws-1".into(),
                "store-pos".into(),
                None,
                0,
            ),
        );
    };
    insert_session("forged-owner", "user-manager-25c", "role-owner");
    insert_session("ghost-owner", "user-ghost-25c", "role-owner");
    for token in ["forged-owner", "ghost-owner"] {
        let result = provision_device(
            &tb.ctx(),
            Some(token),
            provision_args("dev-gate-25c-02", "second-owner"),
        )
        .await;
        assert!(
            matches!(result, Err(BridgeError::PermissionDenied(_))),
            "{token} must be refused: {result:?}"
        );
    }
    assert_eq!(provisioning_rows(&tb, "dev-gate-25c-02").await, 0);

    insert_session("owner-as-staff", &first.owner_user_id, "role-staff");
    let second = provision_device(
        &tb.ctx(),
        Some("owner-as-staff"),
        provision_args("dev-gate-25c-02", "second-owner"),
    )
    .await
    .expect("the database owner provisions whatever the snapshot claims");
    assert!(second.created);

    {
        let ctx = tb.ctx();
        let db = ctx.lock_global().await;
        db.execute(
            "UPDATE roles SET permissions = '[]' WHERE id = 'role-owner'",
            [],
        )
        .unwrap();
    }
    let revoked = provision_device(
        &tb.ctx(),
        Some("owner-as-staff"),
        provision_args("dev-gate-25c-03", "third-owner"),
    )
    .await;
    assert!(
        matches!(revoked, Err(BridgeError::PermissionDenied(_))),
        "owner without staff:manage_roles must be refused: {revoked:?}"
    );
    assert_eq!(provisioning_rows(&tb, "dev-gate-25c-03").await, 0);
}

#[tokio::test]
async fn s25c_seed_default_roles_fault_doors_and_store_scope() {
    // Unsafe store id and poisoned lock are Internal faults naming
    // the arm; a broken store roles table is a Core fault. None of
    // them may read as a permission denial or a silent zero.
    let tb = TestBridge::new();
    let manage = tb
        .token_granting(kasirmu_core::permissions::STAFF_MANAGE_ROLES)
        .await;
    let first = seed_default_roles_scoped(&tb.ctx(), &manage).await.unwrap();
    assert!(first > 0, "seeding reports the roles it wrote");
    let second = seed_default_roles_scoped(&tb.ctx(), &manage).await.unwrap();
    assert_eq!(second, first, "re-seeding resyncs the same preset set");

    // The write lands in the STORE db: corrupting the store's staff
    // role is repaired by the door, while a global-DB marker row is
    // left exactly as it was.
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute(
            "UPDATE roles SET permissions = '[]' WHERE id = 'role-staff'",
            [],
        )
        .unwrap();
    }
    {
        let ctx = tb.ctx();
        let db = ctx.lock_global().await;
        db.execute_batch(
            "INSERT OR REPLACE INTO roles (id, name, permissions)
             VALUES ('role-staff', 'Staff', '[\"marker:global\"]');",
        )
        .unwrap();
    }
    seed_default_roles_scoped(&tb.ctx(), &manage).await.unwrap();
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        let permissions: String = db
            .query_row(
                "SELECT permissions FROM roles WHERE id = 'role-staff'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(
            permissions.contains("tables:assign"),
            "store staff role must be resynced: {permissions}"
        );
    }
    {
        let ctx = tb.ctx();
        let db = ctx.lock_global().await;
        let permissions: String = db
            .query_row(
                "SELECT permissions FROM roles WHERE id = 'role-staff'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(permissions, "[\"marker:global\"]", "global roles untouched");
    }

    // Unsafe store id on the session.
    tb.sessions()
        .write()
        .unwrap()
        .get_mut(&manage)
        .unwrap()
        .store_id = "../s25c-escape".into();
    let result = seed_default_roles_scoped(&tb.ctx(), &manage).await;
    assert!(
        matches!(&result, Err(BridgeError::Internal(msg)) if msg.contains("opening store db")),
        "unsafe store id must refuse Internal: {result:?}"
    );

    // Poisoned store lock.
    let tb = TestBridge::new();
    let manage = tb
        .token_granting(kasirmu_core::permissions::STAFF_MANAGE_ROLES)
        .await;
    seed_default_roles_scoped(&tb.ctx(), &manage).await.unwrap();
    let store_conn = tb.db_manager().open_store("store-pin").unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = store_conn.lock().unwrap();
        panic!("poison the store lock for the test");
    });
    assert!(poisoner.join().is_err());
    let result = seed_default_roles_scoped(&tb.ctx(), &manage).await;
    assert!(
        matches!(&result, Err(BridgeError::Internal(msg)) if msg.contains("store db lock")),
        "poisoned lock must refuse Internal: {result:?}"
    );

    // Broken store roles table.
    let tb = TestBridge::new();
    let manage = tb
        .token_granting(kasirmu_core::permissions::STAFF_MANAGE_ROLES)
        .await;
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE roles;")
            .unwrap();
    }
    let result = seed_default_roles_scoped(&tb.ctx(), &manage).await;
    assert!(
        matches!(result, Err(BridgeError::Core { .. })),
        "broken store roles must fault as Core: {result:?}"
    );
}

#[tokio::test]
async fn s25c_linked_first_run_state_carries_tenant_mode_and_region() {
    let conn = fresh_conn();
    seed_refs(&conn);
    Store::new(&conn)
        .provision_terminal(&ProvisioningRecord {
            terminal_id: "dev-linked-25c".into(),
            tenant_id: Some("tenant-25c".into()),
            location_id: Some("loc-1".into()),
            owner_user_id: Some("user-1".into()),
            device_id: Some("cred-25c".into()),
            mode: ProvisioningMode::Linked,
            home_region: "region-25c".into(),
            provisioned_at: String::default(),
        })
        .unwrap();
    let tb = TestBridge::new().with_conn(conn);
    let state = get_first_run_state(&tb.ctx(), "dev-linked-25c")
        .await
        .unwrap();
    let json = serde_json::to_value(&state).unwrap();
    assert_eq!(json["state"], "provisioned");
    assert_eq!(json["location_id"], "loc-1");
    assert_eq!(json["owner_user_id"], "user-1");
    assert_eq!(json["mode"], "linked");
    assert_eq!(json["home_region"], "region-25c");
    assert_eq!(json["tenant_id"], "tenant-25c");
}

#[tokio::test]
async fn s25c_legacy_backfill_returns_an_existing_row_unchanged() {
    // The race the backfill's write guards: a row landed between the
    // first-run read and the backfill write. The existing row — with
    // its tenant — is returned as-is, never overwritten by the legacy
    // local/global shape.
    let tb = TestBridge::new();
    plant_legacy_dismissal(&tb).await;
    let ctx = tb.ctx();
    let db = ctx.lock_global().await;
    let store = Store::new(&db);
    store
        .provision_terminal(&ProvisioningRecord {
            terminal_id: "legacy-race-25c".into(),
            tenant_id: Some("tenant-race".into()),
            location_id: None,
            owner_user_id: None,
            device_id: Some("cred-race".into()),
            mode: ProvisioningMode::Linked,
            home_region: "region-race".into(),
            provisioned_at: String::default(),
        })
        .unwrap();
    let record = backfill_legacy_provisioning(&store, "legacy-race-25c")
        .unwrap()
        .expect("an existing row reads as provisioned");
    assert_eq!(record.tenant_id.as_deref(), Some("tenant-race"));
    assert_eq!(record.mode, ProvisioningMode::Linked);
    assert_eq!(record.home_region, "region-race");
    drop(db);
    assert_eq!(provisioning_rows(&tb, "legacy-race-25c").await, 1);

    // And with no legacy signal the backfill itself answers None and
    // writes nothing.
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let db = ctx.lock_global().await;
    let store = Store::new(&db);
    assert!(
        backfill_legacy_provisioning(&store, "fresh-25c")
            .unwrap()
            .is_none()
    );
    drop(db);
    assert_eq!(provisioning_rows(&tb, "fresh-25c").await, 0);
}
