//! ADR-87 Phase 1+2 final verification: one end-to-end flow over the
//! REAL local mount — a TCP loopback listener, real global + store
//! SQLite files, keys minted through the IPC door service layer
//! (`api_key_doors`, the layer the desktop commands call; no Tauri
//! runtime), and every assertion made over HTTP with its status and
//! error code. The cloud-mount contrast at the end serves the shared
//! router on the cloud surface with no key verifier, also over
//! real TCP.
//!
//! Seeded store (tenant `default`, the tenant a tenant-less key claim
//! resolves to): three sales on 2026-12-29 (two completed, one active
//! for the ecommerce status flip), one refund, one product with
//! per-location stock. Dates sit inside the EXTENDING.md accounting
//! recipe's watermark window so the documented recipe reads the same
//! rows this test seeds.

use super::*;
use serde_json::Value;

const STORE_ID: &str = "store-a";
const OTHER_STORE_ID: &str = "store-b";
const SKU: &str = "E2E-001";

/// One HTTP call against a running mount, returning status + parsed
/// JSON body (`Null` when the body is not JSON, e.g. a bare 404).
async fn call(
    client: &reqwest::Client,
    method: reqwest::Method,
    url: String,
    bearer: Option<&str>,
    admin_key: Option<&str>,
    body: Option<Value>,
) -> (reqwest::StatusCode, Value) {
    let mut req = client.request(method, url);
    if let Some(token) = bearer {
        req = req.header("Authorization", format!("Bearer {token}"));
    }
    if let Some(key) = admin_key {
        req = req.header("X-Admin-Key", key);
    }
    if let Some(body) = body {
        req = req.json(&body);
    }
    let resp = req.send().await.unwrap();
    let status = resp.status();
    let text = resp.text().await.unwrap();
    let json: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    (status, json)
}

fn assert_error(body: &Value, code: &str) {
    assert_eq!(body["error"].as_str(), Some(code), "body: {body}");
}

fn ids(page: &Value, key: &str) -> Vec<String> {
    page[key]
        .as_array()
        .unwrap_or_else(|| panic!("{key} must be an array: {page}"))
        .iter()
        .map(|row| row["id"].as_str().unwrap_or_default().to_string())
        .collect()
}

/// Seed the served store DB: primary location at UTC+7 (the daily
/// summary buckets store-local), sales/refund/product/stock.
fn seed_store(db: &Connection) {
    // Exactly one primary, at UTC+7: the manager may seed its own
    // store location row, and tz resolution takes the first primary.
    db.execute("UPDATE locations SET is_primary = 0", [])
        .unwrap();
    db.execute(
        "INSERT INTO locations (id, name, timezone, is_primary)
         VALUES ('default', 'Main Store', '+07:00', 1)
         ON CONFLICT(id) DO UPDATE SET timezone = excluded.timezone, is_primary = 1",
        [],
    )
    .unwrap();

    // Two completed sales (daily-summary revenue) and one active sale
    // (the ecommerce-sync status flip target), ascending updated_at
    // so limit=1 paging walks them in id order.
    for (id, status, total, at) in [
        (
            "sale-e2e-1",
            "completed",
            100_000_i64,
            "2026-12-29T01:00:00.000Z",
        ),
        (
            "sale-e2e-2",
            "completed",
            50_000,
            "2026-12-29T02:00:00.000Z",
        ),
        ("sale-e2e-3", "active", 25_000, "2026-12-29T03:00:00.000Z"),
    ] {
        db.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method,
                                tendered_minor, discount_percent, discount_label, user_id,
                                created_at, updated_at, subtotal_minor, tax_total_minor,
                                customer_id, version, tenant_id, tip_minor, service_charge_minor)
             VALUES (?1, ?2, 'IDR', 1, ?3, 'cash', ?2, 0, NULL, 'cashier-1',
                     ?4, ?4, ?2, 0, NULL, 1, 'default', 0, 0)",
            rusqlite::params![id, total, status, at],
        )
        .unwrap();
        db.execute(
            "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency,
                                     line_position, tax_minor, tenant_id)
             VALUES (?1, ?2, ?3, 1, ?4, ?4, 'IDR', 1, 0, 'default')",
            rusqlite::params![format!("{id}-line"), id, SKU, total],
        )
        .unwrap();
    }
    for (id, sale_id, amount, at) in [
        (
            "pay-e2e-1",
            "sale-e2e-1",
            100_000_i64,
            "2026-12-29T01:00:00.000Z",
        ),
        (
            "pay-e2e-2",
            "sale-e2e-2",
            50_000,
            "2026-12-29T02:00:00.000Z",
        ),
    ] {
        db.execute(
            "INSERT INTO payments (id, sale_id, method, amount_minor, currency, created_at)
             VALUES (?1, ?2, 'cash', ?3, 'IDR', ?4)",
            rusqlite::params![id, sale_id, amount, at],
        )
        .unwrap();
    }

    db.execute(
        "INSERT INTO refunds (id, sale_id, total_minor, currency, reason, note,
                              processed_by, created_at, tenant_id)
         VALUES ('refund-e2e-1', 'sale-e2e-1', 20000, 'IDR', 'damaged', 'note',
                 'cashier-1', '2026-12-29T04:00:00.000Z', 'default')",
        [],
    )
    .unwrap();
    db.execute(
        "INSERT INTO refund_lines (id, refund_id, sale_line_id, sku, qty, unit_minor,
                                   line_minor, currency, created_at)
         VALUES ('refund-e2e-1-line', 'refund-e2e-1', 'sale-e2e-1-line', ?1, 1, 20000,
                 20000, 'IDR', '2026-12-29T04:00:00.000Z')",
        rusqlite::params![SKU],
    )
    .unwrap();

    // Product with per-location stock at the canonical default
    // location (the row the stock-adjust writer moves), legacy
    // aggregate agreeing at 10.
    db.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, tenant_id)
         VALUES ('prod-e2e', ?1, 'E2E Widget', 10000, 'IDR', 'default')",
        rusqlite::params![SKU],
    )
    .unwrap();
    // The canonical default location row is migration-seeded; name it
    // for the snapshot assertion instead of inserting a duplicate.
    db.execute(
        "INSERT INTO inventory_locations (id, name, type, is_active)
         VALUES (?1, 'Main Store', 'store', 1)
         ON CONFLICT(id) DO UPDATE SET name = excluded.name, is_active = 1",
        rusqlite::params![kasirmu_core::CANONICAL_DEFAULT_LOCATION_UUID],
    )
    .unwrap();
    db.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty, updated_at)
         VALUES ('prod-e2e', ?1, 10, '2026-12-29T00:00:00.000Z')",
        rusqlite::params![kasirmu_core::CANONICAL_DEFAULT_LOCATION_UUID],
    )
    .unwrap();
    db.execute(
        "INSERT INTO inventory (product_id, qty) VALUES ('prod-e2e', 10)",
        [],
    )
    .unwrap();
}

#[tokio::test]
async fn adr87_phase1_phase2_end_to_end_on_the_real_local_mount() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-local-api-e2e-adr87");
    let dir = scratch.path().to_path_buf();

    // ── Real global DB file: enable, choose the store, load secret ──
    let global_path = dir.join("global.sqlite");
    let mut global = Connection::open(&global_path).unwrap();
    kasirmu_core::migrations::run(&mut global).unwrap();
    global.pragma_update(None, "journal_mode", "WAL").unwrap();
    global
        .busy_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    global
        .execute("UPDATE locations SET is_primary = 0", [])
        .unwrap();
    for (id, name, primary) in [(STORE_ID, "Store A", 1_i64), (OTHER_STORE_ID, "Store B", 0)] {
        global
            .execute(
                "INSERT INTO locations (id, name, timezone, is_primary)
                 VALUES (?1, ?2, '+07:00', ?3)",
                rusqlite::params![id, name, primary],
            )
            .unwrap();
    }
    kasirmu_core::Settings::set(&global, SETTINGS_ENABLED, "1").unwrap();
    kasirmu_core::Settings::set(&global, SETTINGS_STORE, STORE_ID).unwrap();
    assert!(is_enabled(&global).unwrap(), "enabled setting reads back");
    let store_id = resolve_store_id(&global);
    assert_eq!(store_id, STORE_ID);
    let secret = load_or_create_secret(&global).unwrap();
    assert!(!secret.is_empty());

    // ── Real store DB file via the manager, seeded ──────────────────
    let manager =
        platform_core::StoreDatabaseManager::new(dir.clone(), kasirmu_core::migrations::ALL);
    let (api_db, api_path) = open_api_store_connection(&manager, &store_id).unwrap();
    assert!(api_path.is_file(), "store DB is a real file: {api_path:?}");
    {
        let db = api_db.lock().await;
        seed_store(&db);
    }

    // ── Start the audited, key-accepting mount on loopback ──────────
    let sink = StoreAuditSink::new(api_db.clone(), store_id.clone());
    let handle = start_with_audit_and_keys(
        api_db,
        api_path,
        dir.join("images"),
        secret.clone(),
        0, // OS-assigned port; the listener is real TCP loopback.
        Some(Arc::new(sink)),
        ApiKeyMount::new(global_path.clone(), &store_id),
    )
    .await
    .unwrap();
    let base = handle.base_url.clone(); // http://127.0.0.1:<port>/api/v1
    let client = reqwest::Client::new();

    let (status, _) = call(
        &client,
        reqwest::Method::GET,
        format!("{base}/health"),
        None,
        None,
        None,
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "health on the real mount");

    // ── Keys through the IPC door service layer ─────────────────────
    let now = chrono::Utc::now();
    let mk_key = |name: &str, bound_store: &str, preset: &str| {
        api_key_doors::create_key(
            &global,
            name,
            bound_store,
            Some(preset),
            None,
            false,
            None,
            "user-e2e",
            now,
        )
        .unwrap()
    };
    let accounting = mk_key("accounting-e2e", STORE_ID, "accounting");
    let inventory = mk_key("inventory-e2e", STORE_ID, "inventory-sync");
    let ecommerce = mk_key("ecommerce-e2e", STORE_ID, "ecommerce-sync");
    let wrong_store = mk_key("wrong-store-e2e", OTHER_STORE_ID, "accounting");
    assert!(accounting.plaintext.starts_with("kasir_"));
    assert_eq!(
        accounting.key.permissions,
        ["sales:view", "inventory:view", "reports:view"]
    );

    // ── Accounting reads: sales cursor paging, refunds, stock, daily ─
    let (status, page1) = call(
        &client,
        reqwest::Method::GET,
        format!("{base}/sales?limit=1"),
        Some(&accounting.plaintext),
        None,
        None,
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{page1}");
    assert_eq!(ids(&page1, "sales"), ["sale-e2e-1"]);
    assert_eq!(page1["sales"][0]["status"], "completed", "{page1}");
    assert_eq!(page1["sales"][0]["lines"][0]["sku"], SKU, "{page1}");
    assert_eq!(page1["has_more"], true, "{page1}");
    let cursor = page1["next_after"].as_str().expect("cursor").to_string();

    let (status, page2) = call(
        &client,
        reqwest::Method::GET,
        format!("{base}/sales?limit=1&after={cursor}"),
        Some(&accounting.plaintext),
        None,
        None,
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{page2}");
    assert_eq!(ids(&page2, "sales"), ["sale-e2e-2"]);
    assert_eq!(page2["has_more"], true, "{page2}");
    let cursor = page2["next_after"].as_str().expect("cursor").to_string();

    let (status, page3) = call(
        &client,
        reqwest::Method::GET,
        format!("{base}/sales?limit=1&after={cursor}"),
        Some(&accounting.plaintext),
        None,
        None,
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{page3}");
    assert_eq!(ids(&page3, "sales"), ["sale-e2e-3"]);
    assert_eq!(page3["has_more"], false, "{page3}");
    assert!(page3["next_after"].is_null(), "{page3}");

    let (status, refunds) = call(
        &client,
        reqwest::Method::GET,
        format!("{base}/refunds"),
        Some(&accounting.plaintext),
        None,
        None,
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{refunds}");
    assert_eq!(ids(&refunds, "refunds"), ["refund-e2e-1"]);
    assert_eq!(refunds["refunds"][0]["sale_id"], "sale-e2e-1", "{refunds}");

    let (status, stock) = call(
        &client,
        reqwest::Method::GET,
        format!("{base}/inventory/stock"),
        Some(&accounting.plaintext),
        None,
        None,
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{stock}");
    let entry = stock["stock"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["sku"] == SKU)
        .unwrap_or_else(|| panic!("{SKU} missing from snapshot: {stock}"));
    assert_eq!(entry["stock_qty"], 10, "{stock}");
    assert_eq!(entry["locations"][0]["qty"], 10, "{stock}");
    assert_eq!(
        entry["locations"][0]["location_name"], "Main Store",
        "{stock}"
    );

    let daily_url = format!("{base}/reports/daily?from=2026-12-29&to=2026-12-29");
    let (status, daily) = call(
        &client,
        reqwest::Method::GET,
        daily_url.clone(),
        Some(&accounting.plaintext),
        None,
        None,
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{daily}");
    assert_eq!(daily["utc_offset"], "+07:00", "{daily}");
    assert_eq!(daily["days"][0]["date"], "2026-12-29", "{daily}");
    assert_eq!(daily["days"][0]["total_minor"], 150_000, "{daily}");
    assert_eq!(daily["days"][0]["sale_count"], 2, "{daily}");
    assert_eq!(daily["days"][0]["refund_minor"], 20_000, "{daily}");
    assert_eq!(daily["days"][0]["net_revenue_minor"], 130_000, "{daily}");
    assert_eq!(
        daily["payment_methods"][0]["payment_method"], "cash",
        "{daily}"
    );
    assert_eq!(
        daily["payment_methods"][0]["total_minor"], 150_000,
        "{daily}"
    );

    // ── Write scopes replace the admin factor; accounting cannot ────
    let stock_url = format!("{base}/products/{SKU}/stock");
    let (status, body) = call(
        &client,
        reqwest::Method::PATCH,
        stock_url.clone(),
        Some(&accounting.plaintext),
        None,
        Some(serde_json::json!({ "delta": 1 })),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::FORBIDDEN, "{body}");
    assert_error(&body, "insufficient_scope");
    assert_eq!(
        body["required"],
        serde_json::json!(["inventory:adjust"]),
        "{body}"
    );

    // inventory-sync adjusts with NO X-Admin-Key: scope is the factor.
    let (status, body) = call(
        &client,
        reqwest::Method::PATCH,
        stock_url.clone(),
        Some(&inventory.plaintext),
        None,
        Some(serde_json::json!({ "delta": 5 })),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert_eq!(body["sku"], SKU, "{body}");
    assert_eq!(body["previous_qty"], 10, "{body}");
    assert_eq!(body["new_qty"], 15, "{body}");

    // ecommerce-sync flips the active sale to completed, no admin key.
    let (status, body) = call(
        &client,
        reqwest::Method::PATCH,
        format!("{base}/sales/sale-e2e-3/status"),
        Some(&ecommerce.plaintext),
        None,
        Some(serde_json::json!({ "status": "completed" })),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert_eq!(body["id"], "sale-e2e-3", "{body}");
    assert_eq!(body["status"], "completed", "{body}");

    // ── Scopeless mint defaults to the dashboard preset (D9 Stage A) ─
    let (status, body) = call(
        &client,
        reqwest::Method::POST,
        format!("{base}/tokens"),
        None,
        Some(&secret),
        Some(serde_json::json!({ "label": "e2e-dashboard", "expiry_hours": 1 })),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    let dashboard_token = body["token"]["token"].as_str().expect("token").to_string();
    let claims = kasirmu_api::auth::validate_token_with_secret(&dashboard_token, Some(&secret))
        .await
        .unwrap();
    let dashboard_keys: Vec<String> = kasirmu_api::read_tiers::DASHBOARD_PRESET
        .iter()
        .map(|k| k.to_string())
        .collect();
    assert_eq!(
        claims.permissions.as_ref(),
        Some(&dashboard_keys),
        "scopeless mint must carry the dashboard preset, not legacy"
    );
    // Dashboard carries reports:view but not sales:view.
    let (status, _) = call(
        &client,
        reqwest::Method::GET,
        daily_url.clone(),
        Some(&dashboard_token),
        None,
        None,
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "dashboard daily");
    let (status, body) = call(
        &client,
        reqwest::Method::GET,
        format!("{base}/sales"),
        Some(&dashboard_token),
        None,
        None,
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::FORBIDDEN, "{body}");
    assert_error(&body, "insufficient_scope");
    assert_eq!(
        body["required"],
        serde_json::json!(["sales:view"]),
        "{body}"
    );

    // ── Legacy full_access keeps the install-secret admin factor ────
    let (status, body) = call(
        &client,
        reqwest::Method::POST,
        format!("{base}/tokens"),
        None,
        Some(&secret),
        Some(serde_json::json!({
            "label": "e2e-legacy", "expiry_hours": 1, "full_access": true
        })),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    let legacy_token = body["token"]["token"].as_str().expect("token").to_string();
    let claims = kasirmu_api::auth::validate_token_with_secret(&legacy_token, Some(&secret))
        .await
        .unwrap();
    assert_eq!(
        claims.permissions, None,
        "full_access mints the legacy claim"
    );

    let (status, body) = call(
        &client,
        reqwest::Method::PATCH,
        stock_url.clone(),
        Some(&legacy_token),
        None,
        Some(serde_json::json!({ "delta": 2 })),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::UNAUTHORIZED, "{body}");
    assert_error(&body, "invalid_admin_key");

    let (status, body) = call(
        &client,
        reqwest::Method::PATCH,
        stock_url,
        Some(&legacy_token),
        Some(&secret),
        Some(serde_json::json!({ "delta": 2 })),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "{body}");
    assert_eq!(body["previous_qty"], 15, "{body}");
    assert_eq!(body["new_qty"], 17, "{body}");

    // ── Wrong-store key: invalid_token, no binding oracle ───────────
    let (status, body) = call(
        &client,
        reqwest::Method::GET,
        format!("{base}/sales"),
        Some(&wrong_store.plaintext),
        None,
        None,
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::UNAUTHORIZED, "{body}");
    assert_error(&body, "invalid_token");

    // ── Cloud surface: no key verifier ─────────────────────────────
    let cloud_state = kasirmu_api::AppState {
        db: Arc::new(Mutex::new(kasirmu_core::migrations::fresh_db())),
        pg: None,
        admin_key: Some(secret.clone()),
        api_secret: secret.clone(),
        allow_terminal_credentials: true,
        surface: kasirmu_api::mount::MountSurface::Cloud,
        db_path: dir.join("cloud.sqlite").display().to_string(),
        port: 0,
        cors_origins: Vec::new(),
        image_dir: dir.join("cloud-images"),
    };
    let cloud_app = kasirmu_api::router(cloud_state);
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let cloud_base = format!("http://{}/api/v1", listener.local_addr().unwrap());
    let cloud_task = tokio::spawn(async move {
        let _ = axum::serve(listener, cloud_app).await;
    });

    // A live local key is not a cloud credential.
    let (status, body) = call(
        &client,
        reqwest::Method::GET,
        format!("{cloud_base}/sales"),
        Some(&inventory.plaintext),
        None,
        None,
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::UNAUTHORIZED, "{body}");
    assert_error(&body, "invalid_token");

    // Daily summary is local-only: absent on cloud even for a
    // reports:view token. The local dashboard token is tenant-less
    // and the cloud mount refuses those before routing
    // (403 tenant_claim_required), so mint the cloud equivalent
    // with a tenant claim through the cloud mint door.
    let (status, body) = call(
        &client,
        reqwest::Method::POST,
        format!("{cloud_base}/tokens"),
        None,
        Some(&secret),
        Some(serde_json::json!({
            "label": "e2e-cloud-dashboard", "expiry_hours": 1,
            "tenant_id": "org-a", "preset": "dashboard"
        })),
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::OK, "cloud mint: {body}");
    let cloud_dashboard_token = body["token"]["token"].as_str().expect("token").to_string();
    let (status, body) = call(
        &client,
        reqwest::Method::GET,
        format!("{cloud_base}/reports/daily?from=2026-12-29&to=2026-12-29"),
        Some(&cloud_dashboard_token),
        None,
        None,
    )
    .await;
    assert_eq!(
        status,
        reqwest::StatusCode::NOT_FOUND,
        "cloud daily: {body}"
    );
    cloud_task.abort();

    // ── Revoke lands on the next request (no positive cache) ────────
    assert!(
        api_key_doors::revoke_key(&global, &accounting.key.id, chrono::Utc::now()).unwrap(),
        "revoke transitions the live accounting key"
    );
    let (status, body) = call(
        &client,
        reqwest::Method::GET,
        format!("{base}/sales"),
        Some(&accounting.plaintext),
        None,
        None,
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::UNAUTHORIZED, "{body}");
    assert_error(&body, "token_revoked");

    // ── Rotation revokes every remaining live key (D5) ──────────────
    let rotated = rotate_secret(&global).unwrap();
    assert_ne!(rotated.secret, secret, "rotation mints a fresh secret");
    assert_eq!(
        rotated.revoked_api_keys, 3,
        "inventory + ecommerce + wrong-store were still live; accounting was already revoked"
    );
    let (status, body) = call(
        &client,
        reqwest::Method::GET,
        format!("{base}/inventory/stock"),
        Some(&inventory.plaintext),
        None,
        None,
    )
    .await;
    assert_eq!(status, reqwest::StatusCode::UNAUTHORIZED, "{body}");
    assert_error(&body, "token_revoked");

    handle.stop_async().await;
}
