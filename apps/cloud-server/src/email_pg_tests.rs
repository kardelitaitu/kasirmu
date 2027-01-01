use super::*;
use kasirmu_core::export::email_report::SMTP_CONFIG_SETTINGS_KEY;
use serial_test::serial;

/// Env var name as a const: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const OZ_TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";

/// Create a process-unique throwaway database (the established pattern for
/// tests that mutate global catalog state — roles, FORCE RLS — which would
/// otherwise race the other PG integration tests on a shared dev DB).
///
/// Returns `(db_url, db_name, admin_pool)`; the admin pool stays connected
/// to the base DB so the caller can `DROP DATABASE` on cleanup. Returns
/// `None` (test skips) when Postgres is unreachable or the URL role lacks
/// `CREATE DATABASE`.
async fn throwaway_pg_db(
    url: &str,
    prefix: &str,
) -> Option<(String, String, deadpool_postgres::Pool)> {
    // Admin connection is raw (apply_schema = false): it only sweeps stale
    // DBs and creates the throwaway one, so it must not re-apply PG_INIT
    // to the shared base DB (concurrent catalog DDL across parallel PG
    // test binaries is a flake source).
    let admin_pool = match crate::db::DbPool::connect_postgres(url, false, 20, false).await {
        Ok(crate::db::DbPool::Postgres(p)) => p,
        Ok(_) => unreachable!("connect_postgres with a postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return None;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let admin = admin_pool.get().await.expect("admin client");

    // Sweep any stale throwaway DBs a crashed run left behind (only
    // tests create `{prefix}_%`), so the fixed-name probe role never
    // owns objects in a leftover DB — DROP ROLE would then fail.
    let stale: Vec<String> = admin
        .query(
            "SELECT datname FROM pg_database WHERE datname LIKE $1",
            &[&format!("{prefix}\\_%")],
        )
        .await
        .expect("stale database query")
        .iter()
        .map(|r| r.get::<_, String>(0))
        .collect();
    for d in &stale {
        admin
            .batch_execute(&format!("DROP DATABASE IF EXISTS {d} WITH (FORCE);"))
            .await
            .expect("drop stale test database");
    }

    // A crashed earlier run (before the throwaway-DB refactor) may have
    // left the fixed-name probe roles owning objects in the BASE database.
    // DROP OWNED BY releases those so the role setup's DROP ROLE succeeds.
    // NOTE: `oz_email_discovery` is deliberately NOT dropped here — it is a
    // cluster-wide role that production code (`SET LOCAL ROLE
    // oz_email_discovery`) depends on, and nextest runs each test in its own
    // process, so dropping it from this helper would race a concurrent test
    // that is mid-flight using it (the observed flake). It is created
    // idempotently (`IF NOT EXISTS`) and owns nothing, so it is safe to
    // leave in place across test runs.
    for role in ["oz_email_rls_probe", "oz_email_tenants_probe"] {
        let _ = admin.batch_execute(&format!("DROP OWNED BY {role};")).await;
        let _ = admin
            .batch_execute(&format!("DROP ROLE IF EXISTS {role};"))
            .await;
    }

    let db_name = format!("{prefix}_{}", std::process::id());
    admin
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("drop stale database should succeed");
    if let Err(e) = admin
        .execute(&format!("CREATE DATABASE {db_name}"), &[])
        .await
    {
        eprintln!("PG test skipped: cannot CREATE DATABASE ({e})");
        #[cfg(not(feature = "pg-tests"))]
        return None;
        #[cfg(feature = "pg-tests")]
        panic!("PG test enabled but the resource is unreachable - see the skip message above");
    }

    // URL for the throwaway DB (swap the path segment, keep any query).
    let (base, query) = match url.split_once('?') {
        Some((b, q)) => (b, Some(q)),
        None => (url, None),
    };
    let (head, _old_db) = base
        .rsplit_once('/')
        .expect("URL must have a database path");
    let db_url = match query {
        Some(q) => format!("{head}/{db_name}?{q}"),
        None => format!("{head}/{db_name}"),
    };
    Some((db_url, db_name, admin_pool))
}

/// One seeded stock-alert row: `(id, threshold, product, qty, status,
/// triggered_at, ack_at, ack_by, resolved_at)`. Named because the
/// nine-field tuple trips `clippy::type_complexity` under `-D warnings`,
/// and the name keeps the three optional acknowledgement/resolution
/// fields distinct at the seed table below.
type StockAlertSeed<'a> = (
    &'a str,
    String,
    &'a str,
    i64,
    &'a str,
    &'a str,
    Option<&'a str>,
    Option<&'a str>,
    Option<&'a str>,
);

/// Integration test against a live Postgres instance — seeds a product,
/// a completed sale with lines, stock, and the settings the loop reads,
/// then exercises the whole analytics bundle + settings helpers on the
/// real database. Skips when Postgres is unreachable.
///
/// Uses a throwaway database so the 20-connection pool does not exhaust
/// the shared dev DB's `max_connections` when run concurrently with other
/// PG tests (the pre-existing "PG connection pool contention" flake).
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_email_loop_reads_postgres() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());

    let Some((db_url, db_name, admin_pool)) = throwaway_pg_db(&url, "oz_email_loop").await else {
        return;
    };

    let pool = match crate::db::DbPool::connect_postgres(&db_url, false, 20, true).await {
        Ok(crate::db::DbPool::Postgres(pool)) => pool,
        Ok(_) => unreachable!("connect_postgres with a postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG email-loop integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };

    let ns = format!("pg-email-test-{}", uuid::Uuid::now_v7());
    let product_id = format!("{ns}-product");
    let sku = format!("{ns}-sku");
    let category_id = format!("{ns}-cat");
    let sale_id = format!("{ns}-sale");
    let sale_line_id = format!("{ns}-line");
    // Use a fixed January date so parallel PG tests writing "today"
    // rows (webhooks, REST roundtrip) can never land inside this
    // test's analytics window.
    let now = "2026-01-15T09:00:00.000Z";

    // Clean up any leftovers from previous (failed) runs so assertions
    // count only this run's seeded rows.
    {
        let client = pool.get().await.unwrap();
        for sql in [
            "DELETE FROM sale_lines WHERE id LIKE 'pg-email-test-%'",
            "DELETE FROM sales WHERE id LIKE 'pg-email-test-%'",
            "DELETE FROM stock_summary WHERE item_id LIKE 'pg-email-test-%'",
            "DELETE FROM products WHERE id LIKE 'pg-email-test-%'",
            "DELETE FROM categories WHERE name LIKE 'pg-email-test-%'",
            "DELETE FROM settings WHERE key IN ('store.name', 'smtp_config', 'report_schedule', 'last_report_sent_at') AND value LIKE 'pg-email-test-%'",
        ] {
            client.execute(sql, &[]).await.unwrap();
        }
    }

    // ── Seed ──────────────────────────────────────────────────────
    let mut client = pool.get().await.unwrap();
    let tx = client.transaction().await.unwrap();
    let category_name = format!("{ns} Cat");
    tx.execute(
        "INSERT INTO categories (id, name, colour, icon, created_at, updated_at) VALUES ($1, $2, '#fff', '', $3, $3)",
        &[&category_id, &category_name, &now],
    )
    .await
    .unwrap();
    let barcode = format!("{ns}-barcode");
    tx.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, category_id, barcode, \
         created_at, updated_at, price_updated_at, track_serial, product_type, version, \
         cost_minor, brand, rack_location, notes, unit, is_active, default_supplier_id, tenant_id)
         VALUES ($1, $2, 'Cold Brew', 5000, 'USD', $3, $4, $5, $5, $5, 0, 'retail', 1, 2000, NULL, NULL, NULL, NULL, 1, NULL, 'default')",
        &[&product_id, &sku, &category_id, &barcode, &now],
    )
    .await
    .unwrap();
    tx.execute(
        "INSERT INTO stock_summary (item_id, location_id, qty, updated_at) VALUES ($1, $2, 4, $3)",
        &[
            &product_id,
            &kasirmu_core::inventory::CANONICAL_DEFAULT_LOCATION_UUID,
            &now,
        ],
    )
    .await
    .unwrap();
    tx.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, tendered_minor, \
         discount_percent, discount_label, user_id, created_at, updated_at, subtotal_minor, \
         tax_total_minor, customer_id, version)
         VALUES ($1, 5000, 'USD', 1, 'completed', 'cash', 5000, 0, NULL, NULL, $2, $2, 5000, 0, NULL, 1)",
        &[&sale_id, &now],
    )
    .await
    .unwrap();
    tx.execute(
        "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position, \
         tax_minor, tax_rate_id, serial_number, store_id, course, modifiers_json, tax_breakdown_json, cost_minor)
         VALUES ($1, $2, $3, 1, 5000, 5000, 'USD', 1, 0, NULL, NULL, NULL, NULL, NULL, NULL, 2000)",
        &[&sale_line_id, &sale_id, &sku],
    )
    .await
    .unwrap();
    tx.execute(
        "INSERT INTO settings (key, value, updated_at) VALUES ($1, $2, $3)
         ON CONFLICT (key) DO UPDATE SET value = EXCLUDED.value, updated_at = EXCLUDED.updated_at",
        &[&"store.name", &format!("{ns} Store"), &now],
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();

    // ── Exercise the analytics bundle ─────────────────────────────
    let config = ExportConfig {
        start_date: "2026-01-01".into(),
        end_date: "2026-01-31".into(),
        top_product_limit: 25,
        low_stock_threshold: 10,
    };
    let bundle = export_analytics_bundle_pg(&pool, config, "default", &format!("{ns} Store"))
        .await
        .unwrap();

    // Daily revenue: one completed sale of 5000 minor units.
    assert_eq!(bundle.daily_revenue.len(), 1);
    assert_eq!(bundle.daily_revenue[0].date, "2026-01-15");
    assert_eq!(bundle.daily_revenue[0].total_minor, 5000);
    assert_eq!(bundle.daily_revenue[0].sale_count, 1);
    assert_eq!(bundle.daily_revenue[0].cogs_minor, 2000);
    assert_eq!(bundle.daily_revenue[0].gross_profit_minor, 3000);

    // Weekly revenue: same sale in the week of 2026-01-12 (Monday).
    assert_eq!(bundle.weekly_revenue.len(), 1);
    assert_eq!(bundle.weekly_revenue[0].week_start, "2026-01-12");
    assert_eq!(bundle.weekly_revenue[0].total_minor, 5000);

    // Monthly revenue: 2026-01.
    assert_eq!(bundle.monthly_revenue.len(), 1);
    assert_eq!(bundle.monthly_revenue[0].month, "2026-01");
    assert_eq!(bundle.monthly_revenue[0].total_minor, 5000);

    // Top products: the seeded SKU with qty 1, revenue 5000, COGS 2000.
    assert_eq!(bundle.top_products.len(), 1);
    assert_eq!(bundle.top_products[0].sku, sku);
    assert_eq!(bundle.top_products[0].total_qty, 1);
    assert_eq!(bundle.top_products[0].total_minor, 5000);
    assert_eq!(bundle.top_products[0].cogs_minor, 2000);
    assert_eq!(bundle.top_products[0].gross_profit_minor, 3000);

    // Hourly heatmap: Sunday=0, the sale is at 09:00 UTC on a Thursday.
    assert!(
        bundle
            .hourly_heatmap
            .iter()
            .any(|h| h.day_of_week == 4 && h.hour == 9)
    );

    // Category breakdown: the seeded category, 5000 minor units.
    assert_eq!(bundle.category_breakdown.len(), 1);
    assert_eq!(
        bundle.category_breakdown[0].category_name,
        format!("{ns} Cat")
    );
    assert_eq!(bundle.category_breakdown[0].total_minor, 5000);
    assert_eq!(bundle.category_breakdown[0].percentage, 100.0);

    // Low stock: qty 4 ≤ threshold 10.
    assert!(
        bundle
            .low_stock_alerts
            .iter()
            .any(|a| a.sku == sku && a.current_qty == 4 && a.threshold == 10)
    );

    // Popularity + forecast are computed (may be empty without activity —
    // the typed bundle field is present by construction, so no claim is
    // made about row counts here).

    // ── Settings round-trip (SMTP config + schedule + dedup key) ──
    let smtp = SmtpConfig {
        host: "smtp.test.com".into(),
        port: 587,
        username: Some("u".into()),
        password: Some("pw".into()),
        from: "reports@test.com".into(),
        use_tls: true,
    };
    set_setting_pg(
        &pool,
        SMTP_CONFIG_SETTINGS_KEY,
        &serde_json::to_string(&smtp).unwrap(),
    )
    .await
    .unwrap();
    let loaded = get_smtp_config_pg(&pool, "default").await.unwrap().unwrap();
    assert_eq!(loaded.host, "smtp.test.com");
    assert_eq!(loaded.password, Some("pw".into()));

    let schedule = ReportScheduleConfig {
        enabled: true,
        cadence: "daily".into(),
        report_types: vec!["daily_revenue".into()],
        recipients: vec!["a@b.c".into()],
        send_at_time: "08:00".into(),
        timezone: "UTC".into(),
        lookback_days: 7,
    };
    set_setting_pg(
        &pool,
        REPORT_SCHEDULE_SETTINGS_KEY,
        &serde_json::to_string(&schedule).unwrap(),
    )
    .await
    .unwrap();
    let loaded = get_report_schedule_pg(&pool, "default")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(loaded.cadence, "daily");
    assert_eq!(loaded.recipients, vec!["a@b.c".to_string()]);

    assert_eq!(
        get_store_name_pg(&pool, "default").await.unwrap(),
        format!("{ns} Store")
    );
    assert_eq!(get_setting_pg(&pool, LAST_SENT_KEY).await.unwrap(), None);

    // ── Shared SKU across tenants: joins must resolve within each
    //    sale's tenant, never cross into the other tenant's product ──
    let product_b_id = format!("{ns}-product-b");
    let sale_b_id = format!("{ns}-sale-b");
    let sale_b_line_id = format!("{ns}-line-b");
    let now_b = "2026-01-16T09:00:00.000Z";
    {
        let mut client = pool.get().await.unwrap();
        let tx = client.transaction().await.unwrap();
        // Same SKU as tenant A's product, but owned by tenant-b with a
        // very different cost (9999 vs 2000) — if the COGS/popularity
        // joins were sku-only, A's rows would pick up B's cost.
        tx.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, category_id, barcode, \
             created_at, updated_at, price_updated_at, track_serial, product_type, version, \
             cost_minor, brand, rack_location, notes, unit, is_active, default_supplier_id, tenant_id)
             VALUES ($1, $2, 'Tenant B Cold Brew', 5000, 'USD', NULL, NULL, $3, $3, $3, 0, 'retail', 1, 9999, NULL, NULL, NULL, NULL, 1, NULL, 'tenant-b')",
            &[&product_b_id, &sku, &now_b],
        )
        .await
        .unwrap();
        tx.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, payment_method, tendered_minor, \
             discount_percent, discount_label, user_id, created_at, updated_at, subtotal_minor, \
             tax_total_minor, customer_id, version, tenant_id)
             VALUES ($1, 5000, 'USD', 1, 'completed', 'cash', 5000, 0, NULL, NULL, $2, $2, 5000, 0, NULL, 1, 'tenant-b')",
            &[&sale_b_id, &now_b],
        )
        .await
        .unwrap();
        tx.execute(
            "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position, \
             tax_minor, tax_rate_id, serial_number, store_id, course, modifiers_json, tax_breakdown_json, cost_minor)
             VALUES ($1, $2, $3, 1, 5000, 5000, 'USD', 1, 0, NULL, NULL, NULL, NULL, NULL, NULL, NULL)",
            &[&sale_b_line_id, &sale_b_id, &sku],
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
    }

    // ── Stock alert events: active + acknowledged for default, a
    //    resolved one that must stay out, and an active one owned by
    //    tenant-b that must never leak into default's bundle. The
    //    resolved and tenant-b rows carry the newest triggered_at, so
    //    dropping either the status or the tenant filter changes both
    //    the length and the head of default's list. ──
    let alert_user_id = format!("{ns}-alert-user");
    let alert_active_id = format!("{ns}-alert-active");
    let alert_ack_id = format!("{ns}-alert-ack");
    let alert_b_id = format!("{ns}-alert-b");
    {
        let mut client = pool.get().await.unwrap();
        let tx = client.transaction().await.unwrap();
        tx.execute(
            "INSERT INTO roles (id, name, permissions) VALUES ($1, 'Owner', '[]') \
             ON CONFLICT (id) DO NOTHING",
            &[&kasirmu_core::builtin_roles::OWNER],
        )
        .await
        .unwrap();
        tx.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, tenant_id) \
             VALUES ($1, $1, 'hash', 'Alert Probe', $2, 1, 'default')",
            &[&alert_user_id, &kasirmu_core::builtin_roles::OWNER],
        )
        .await
        .unwrap();
        for (threshold_id, owner_product) in [
            (format!("{ns}-threshold"), &product_id),
            (format!("{ns}-threshold-b"), &product_b_id),
        ] {
            tx.execute(
                "INSERT INTO stock_thresholds (id, product_id, location_id, threshold, enabled, created_at, updated_at) \
                 VALUES ($1, $2, $3, 5, 1, $4, $4)",
                &[
                    &threshold_id,
                    owner_product,
                    &kasirmu_core::inventory::CANONICAL_DEFAULT_LOCATION_UUID,
                    &now,
                ],
            )
            .await
            .unwrap();
        }
        let alerts: [StockAlertSeed<'_>; 4] = [
            (
                &alert_ack_id,
                format!("{ns}-threshold"),
                &product_id,
                3,
                "acknowledged",
                "2026-01-14T09:00:00.000Z",
                Some("2026-01-14T10:00:00.000Z"),
                Some(&alert_user_id),
                None,
            ),
            (
                &alert_active_id,
                format!("{ns}-threshold"),
                &product_id,
                2,
                "active",
                "2026-01-15T09:00:00.000Z",
                None,
                None,
                None,
            ),
            (
                &format!("{ns}-alert-resolved"),
                format!("{ns}-threshold"),
                &product_id,
                1,
                "resolved",
                "2026-01-16T09:00:00.000Z",
                None,
                None,
                Some("2026-01-16T10:00:00.000Z"),
            ),
            (
                &alert_b_id,
                format!("{ns}-threshold-b"),
                &product_b_id,
                1,
                "active",
                "2026-01-17T09:00:00.000Z",
                None,
                None,
                None,
            ),
        ];
        for (id, threshold_id, owner_product, qty, status, triggered, ack_at, ack_by, resolved) in
            &alerts
        {
            tx.execute(
                "INSERT INTO stock_alert_events (id, threshold_id, product_id, location_id, \
                 current_qty, threshold, status, triggered_at, acknowledged_at, acknowledged_by, resolved_at) \
                 VALUES ($1, $2, $3, $4, $5, 5, $6, $7, $8, $9, $10)",
                &[
                    id,
                    threshold_id,
                    owner_product,
                    &kasirmu_core::inventory::CANONICAL_DEFAULT_LOCATION_UUID,
                    qty,
                    status,
                    triggered,
                    ack_at,
                    ack_by,
                    resolved,
                ],
            )
            .await
            .unwrap();
        }
        tx.commit().await.unwrap();
    }

    // ── Tenant-filtered aggregation: each tenant's bundle sees ONLY its
    //    own sales, even when both tenants' sales sit in the same window
    //    and share a SKU (previously tenant_id only labelled metadata) ──
    let config2 = ExportConfig {
        start_date: "2026-01-01".into(),
        end_date: "2026-01-31".into(),
        top_product_limit: 25,
        low_stock_threshold: 10,
    };
    let bundle_default =
        export_analytics_bundle_pg(&pool, config2.clone(), "default", &format!("{ns} Store"))
            .await
            .unwrap();
    assert_eq!(
        bundle_default.daily_revenue.len(),
        1,
        "default must not see tenant-b's sale in its aggregation"
    );
    assert_eq!(
        (
            bundle_default.daily_revenue[0].total_minor,
            bundle_default.daily_revenue[0].cogs_minor
        ),
        (5000, 2000)
    );
    assert_eq!(bundle_default.top_products.len(), 1);
    assert_eq!(bundle_default.top_products[0].cogs_minor, 2000);

    let bundle_b = export_analytics_bundle_pg(&pool, config2, "tenant-b", "Tenant B Store")
        .await
        .unwrap();
    assert_eq!(
        bundle_b.daily_revenue.len(),
        1,
        "tenant-b must not see default's sale in its aggregation"
    );
    // B's day resolves B's product cost (9999) via the sale's tenant —
    // the join AND the WHERE filter both stay inside the tenant.
    assert_eq!(
        (
            bundle_b.daily_revenue[0].total_minor,
            bundle_b.daily_revenue[0].cogs_minor
        ),
        (5000, 9999)
    );
    assert_eq!(bundle_b.top_products.len(), 1);
    assert_eq!(bundle_b.top_products[0].cogs_minor, 9999);

    // Active stock alerts: default sees its active + acknowledged rows
    // newest-first, enriched with its own product's sku/name — never
    // the resolved row, never tenant-b's alert.
    let alerts_default = &bundle_default.active_stock_alerts;
    assert_eq!(
        alerts_default.len(),
        2,
        "resolved and other-tenant alerts must stay out of the bundle"
    );
    assert_eq!(alerts_default[0].id, alert_active_id);
    assert_eq!(alerts_default[0].status, "active");
    assert_eq!(alerts_default[0].product_id, product_id);
    assert_eq!(alerts_default[0].product_sku, sku);
    assert_eq!(alerts_default[0].product_name, "Cold Brew");
    assert_eq!(alerts_default[0].current_qty, 2);
    assert_eq!(alerts_default[0].threshold, 5);
    assert_eq!(alerts_default[0].acknowledged_by, None);
    assert_eq!(alerts_default[1].id, alert_ack_id);
    assert_eq!(alerts_default[1].status, "acknowledged");
    assert_eq!(alerts_default[1].current_qty, 3);
    assert_eq!(
        alerts_default[1].acknowledged_by.as_deref(),
        Some(alert_user_id.as_str())
    );
    assert_eq!(
        alerts_default[1].acknowledged_at.as_deref(),
        Some("2026-01-14T10:00:00.000Z")
    );
    // Tenant-b sees exactly its own active alert, enriched from its
    // own product row despite the shared SKU.
    assert_eq!(bundle_b.active_stock_alerts.len(), 1);
    assert_eq!(bundle_b.active_stock_alerts[0].id, alert_b_id);
    assert_eq!(bundle_b.active_stock_alerts[0].product_id, product_b_id);
    assert_eq!(bundle_b.active_stock_alerts[0].product_sku, sku);
    assert_eq!(
        bundle_b.active_stock_alerts[0].product_name,
        "Tenant B Cold Brew"
    );

    // ── Per-tenant scoped settings (suffix keys, bare-key fallback) ──
    set_setting_scoped_pg(&pool, "store.name", &format!("{ns} B Store"), "tenant-b")
        .await
        .unwrap();
    assert_eq!(
        get_store_name_pg(&pool, "tenant-b").await.unwrap(),
        format!("{ns} B Store"),
        "scoped key must win for tenant-b"
    );
    assert_eq!(
        get_store_name_pg(&pool, "default").await.unwrap(),
        format!("{ns} Store"),
        "default must keep reading the bare key"
    );
    // Remove the scoped key: the read falls back to the bare key.
    {
        let client = pool.get().await.unwrap();
        client
            .execute(
                "DELETE FROM settings WHERE key = $1",
                &[&scoped_key("store.name", "tenant-b")],
            )
            .await
            .unwrap();
    }
    assert_eq!(
        get_store_name_pg(&pool, "tenant-b").await.unwrap(),
        format!("{ns} Store"),
        "missing scoped key must fall back to the bare key"
    );

    // ── Loop decision paths (no SMTP involved) ──────────────────────
    // Tenant enumeration: `default` first, then the data-derived set
    // (offline_queue carries tenant-b).
    {
        let client = pool.get().await.unwrap();
        client
            .execute(
                "INSERT INTO offline_queue (id, action, payload, tenant_id)
                 VALUES ($1, 'test', '{}', 'tenant-b')",
                &[&format!("{ns}-queue")],
            )
            .await
            .unwrap();
    }
    let tenants = active_tenants_pg(&pool).await.unwrap();
    // The shared dev DB legitimately holds data-derived tenants from
    // other tests (e.g. the migration-bin integration test), so assert
    // the ordering properties — `default` first, this test's tenant
    // enumerated — not the exact list.
    assert_eq!(
        tenants.first(),
        Some(&"default".to_string()),
        "default must sort first in the tenant enumeration"
    );
    assert!(
        tenants.contains(&"tenant-b".to_string()),
        "tenant-b (data-derived via offline_queue) must be enumerated"
    );

    // Tenant-b has scoped SMTP + schedule + a future last-sent → not
    // due → the cycle returns Ok without attempting SMTP. `send_at_time`
    // is set 5 minutes ahead so the time-of-day gate is deterministic
    // regardless of when the suite runs.
    let send_at = (Utc::now() + chrono::Duration::minutes(5))
        .format("%H:%M")
        .to_string();
    let schedule_b = ReportScheduleConfig {
        enabled: true,
        cadence: "daily".into(),
        report_types: vec!["daily_revenue".into()],
        recipients: vec!["b@b.c".into()],
        send_at_time: send_at,
        timezone: "UTC".into(),
        lookback_days: 7,
    };
    set_setting_scoped_pg(
        &pool,
        SMTP_CONFIG_SETTINGS_KEY,
        &serde_json::to_string(&smtp).unwrap(),
        "tenant-b",
    )
    .await
    .unwrap();
    set_setting_scoped_pg(
        &pool,
        REPORT_SCHEDULE_SETTINGS_KEY,
        &serde_json::to_string(&schedule_b).unwrap(),
        "tenant-b",
    )
    .await
    .unwrap();
    set_setting_scoped_pg(&pool, LAST_SENT_KEY, "2099-01-01T00:00:00Z", "tenant-b")
        .await
        .unwrap();
    try_send_scheduled_for_tenant_pg(&pool, "tenant-b")
        .await
        .expect("already-sent tenant must short-circuit before SMTP");

    // A tenant with no scoped or bare config is skipped, not errored.
    // The bare SMTP/schedule rows seeded above are every tenant's
    // effective config via bare-key fallback, so they must go first:
    // with them present this call inherited the enabled 08:00 UTC
    // schedule and attempted a real SMTP send inside the scheduler's
    // 2-minute window (the 2026-12-29 Coverage Floors failure).
    {
        let client = pool.get().await.unwrap();
        for key in [SMTP_CONFIG_SETTINGS_KEY, REPORT_SCHEDULE_SETTINGS_KEY] {
            client
                .execute("DELETE FROM settings WHERE key = $1", &[&key])
                .await
                .unwrap();
        }
    }
    assert!(
        get_smtp_config_pg(&pool, "no-such-tenant")
            .await
            .unwrap()
            .is_none(),
        "an unconfigured tenant must resolve no SMTP config"
    );
    assert!(
        get_report_schedule_pg(&pool, "no-such-tenant")
            .await
            .unwrap()
            .is_none(),
        "an unconfigured tenant must resolve no report schedule"
    );
    try_send_scheduled_for_tenant_pg(&pool, "no-such-tenant")
        .await
        .expect("tenant without config must be skipped cleanly");
    assert_eq!(
        sent_reports_count(&pool, "no-such-tenant").await,
        0,
        "a skipped tenant must claim no report period"
    );

    // ── Cleanup ────────────────────────────────────────────────────
    // The throwaway database is dropped wholesale; row-level deletes are
    // unnecessary (the DB is process-unique). DROP DATABASE cannot run
    // inside a transaction — separate statements.
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let admin = admin_pool.get().await.expect("admin client for cleanup");
    admin
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("drop throwaway email-loop DB should succeed");
}

// ── sent_reports dedup (at-most-once send) ─────────────────────

/// The dedup key must be stable per cadence: daily/weekly → the day
/// (weekly on its Monday), monthly → the month — so a crash + retry
/// always recomputes the same key for the same scheduled slot.
#[test]
fn period_for_schedule_buckets_by_cadence() {
    // 2026-01-15 is a Thursday; the Monday of that week is 2026-01-12.
    let now_tz = chrono::DateTime::parse_from_rfc3339("2026-01-15T09:00:00+00:00").unwrap();
    let base = || ReportScheduleConfig {
        enabled: true,
        cadence: "daily".into(),
        report_types: vec!["daily_revenue".into()],
        recipients: vec!["a@b.c".into()],
        send_at_time: "08:00".into(),
        timezone: "UTC".into(),
        lookback_days: 7,
    };

    let mut daily = base();
    daily.cadence = "daily".into();
    assert_eq!(period_for_schedule(&daily, now_tz), "2026-01-15");

    let mut weekly = base();
    weekly.cadence = "weekly".into();
    assert_eq!(period_for_schedule(&weekly, now_tz), "2026-01-12");

    let mut monthly = base();
    monthly.cadence = "monthly".into();
    assert_eq!(period_for_schedule(&monthly, now_tz), "2026-01");
}

/// Claim/release semantics against a live Postgres: the first claim
/// wins, a second claim for the same period loses (that is the
/// crash-recovery dedup), a different period is independent, and
/// releasing a failed claim lets the period retry.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_sent_reports_claim_release() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let pool = match crate::db::DbPool::connect_postgres(&url, false, 20, true).await {
        Ok(crate::db::DbPool::Postgres(pool)) => pool,
        Ok(_) => unreachable!("connect_postgres with a postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG sent_reports integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let tenant = format!("pg-sr-test-{}", uuid::Uuid::now_v7());
    let period = "2026-01-15";
    {
        let client = pool.get().await.unwrap();
        client
            .execute("DELETE FROM sent_reports WHERE tenant_id = $1", &[&tenant])
            .await
            .unwrap();
    }

    // First claim wins.
    assert!(
        claim_period_pg(&pool, &tenant, period, "id-1")
            .await
            .unwrap()
    );
    // The same period is already claimed — a restart or racing
    // instance must skip it.
    assert!(
        !claim_period_pg(&pool, &tenant, period, "id-2")
            .await
            .unwrap()
    );
    // A different period is independent.
    assert!(
        claim_period_pg(&pool, &tenant, "2026-01-16", "id-3")
            .await
            .unwrap()
    );
    // Releasing a failed claim lets the period retry.
    release_period_pg(&pool, &tenant, period).await.unwrap();
    assert!(
        claim_period_pg(&pool, &tenant, period, "id-4")
            .await
            .unwrap()
    );

    let client = pool.get().await.unwrap();
    client
        .execute("DELETE FROM sent_reports WHERE tenant_id = $1", &[&tenant])
        .await
        .unwrap();
}

/// The loop must skip an already-claimed period BEFORE sending: with a
/// due schedule (send_at_time = now) and the period pre-claimed, the
/// inner cycle returns Ok without ever attempting SMTP — proving a
/// crash after a successful send can never re-send the report.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_sent_reports_skips_claimed_period_before_smtp() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let pool = match crate::db::DbPool::connect_postgres(&url, false, 20, true).await {
        Ok(crate::db::DbPool::Postgres(pool)) => pool,
        Ok(_) => unreachable!("connect_postgres with a postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG sent_reports integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let ns = format!("pg-sr-skip-{}", uuid::Uuid::now_v7());
    let tenant = format!("{ns}-t");
    let now = Utc::now();
    // A due schedule: send_at_time is the current minute, so the
    // scheduler's 2-minute time-of-day gate passes deterministically.
    let schedule = ReportScheduleConfig {
        enabled: true,
        cadence: "daily".into(),
        report_types: vec!["daily_revenue".into()],
        recipients: vec!["x@y.z".into()],
        send_at_time: now.format("%H:%M").to_string(),
        timezone: "UTC".into(),
        lookback_days: 7,
    };
    let period = period_for_schedule(&schedule, resolve_now_in_timezone(&schedule.timezone));
    {
        let client = pool.get().await.unwrap();
        client
            .execute("DELETE FROM sent_reports WHERE tenant_id = $1", &[&tenant])
            .await
            .unwrap();
        // Scoped SMTP + schedule, no last-sent, and the period already
        // claimed (as if a crashed earlier attempt had sent it).
        for (key, value) in [
            (
                scoped_key(SMTP_CONFIG_SETTINGS_KEY, &tenant),
                serde_json::to_string(&SmtpConfig {
                    host: "smtp.invalid".into(),
                    port: 25,
                    username: None,
                    password: None,
                    from: "r@x.yz".into(),
                    use_tls: false,
                })
                .unwrap(),
            ),
            (
                scoped_key(REPORT_SCHEDULE_SETTINGS_KEY, &tenant),
                serde_json::to_string(&schedule).unwrap(),
            ),
        ] {
            set_setting_pg(&pool, &key, &value).await.unwrap();
        }
        claim_period_pg(&pool, &tenant, &period, "crashed-attempt")
            .await
            .unwrap();
    }

    // If the dedup fails, this would attempt SMTP to smtp.invalid and
    // return Err — Ok proves the skip happened before any send.
    try_send_scheduled_tenant_inner_pg(&pool, &tenant)
        .await
        .expect("already-claimed period must skip before SMTP");

    // Cleanup.
    let client = pool.get().await.unwrap();
    for (sql, key) in [
        (
            "DELETE FROM settings WHERE key = $1",
            scoped_key(SMTP_CONFIG_SETTINGS_KEY, &tenant),
        ),
        (
            "DELETE FROM settings WHERE key = $1",
            scoped_key(REPORT_SCHEDULE_SETTINGS_KEY, &tenant),
        ),
    ] {
        client.execute(sql, &[&key]).await.unwrap();
    }
    client
        .execute("DELETE FROM sent_reports WHERE tenant_id = $1", &[&tenant])
        .await
        .unwrap();
}

/// The advisory lock must not leak onto a pooled connection (Bug 2).
///
/// `pg_try_advisory_lock` is session-level: if the lock holder's
/// connection is returned to the pool still holding the lock, the next
/// borrower inherits it and that tenant's email cycle is blocked
/// forever. The RAII guard must release on the normal path, and on the
/// panic path must detach/close the connection so the lock dies with
/// the session.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_advisory_lock_released_after_cycle() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let pool = match crate::db::DbPool::connect_postgres(&url, false, 20, true).await {
        Ok(crate::db::DbPool::Postgres(pool)) => pool,
        Ok(_) => unreachable!("connect_postgres with a postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG advisory-lock integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let tenant = format!("pg-adv-lock-{}", uuid::Uuid::now_v7());

    // Simulate the full guard lifecycle WITHOUT running the inner cycle
    // (which would need seeded settings + SMTP): acquire, then release.
    {
        let mut guard = AdvisoryLockGuard::acquire(&pool, &tenant).await.unwrap();
        assert!(
            guard.acquired,
            "fresh tenant must acquire the advisory lock"
        );
        guard.release().await;
    }

    // The lock must be released — a second acquire on a (possibly
    // recycled) pool connection must succeed, proving the lock was not
    // leaked onto the returned connection.
    {
        let mut guard = AdvisoryLockGuard::acquire(&pool, &tenant).await.unwrap();
        assert!(
            guard.acquired,
            "advisory lock must be released after the cycle — a leaked lock would block this tenant forever"
        );
        guard.release().await;
    }
}

/// The panic path: if the inner cycle panics while holding the advisory
/// lock, the guard's Drop must close the connection so the session (and
/// the lock) dies — the tenant must not be blocked forever.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_advisory_lock_guard_detaches_on_drop_without_release() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let pool = match crate::db::DbPool::connect_postgres(&url, false, 20, true).await {
        Ok(crate::db::DbPool::Postgres(pool)) => pool,
        Ok(_) => unreachable!("connect_postgres with a postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG advisory-lock guard integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let tenant = format!("pg-adv-lock-panic-{}", uuid::Uuid::now_v7());

    // Acquire the lock, then drop the guard WITHOUT calling release —
    // this simulates a panic inside the inner cycle (Drop runs during
    // unwinding). The guard must detach the connection, closing the
    // session and releasing the lock.
    {
        let guard = AdvisoryLockGuard::acquire(&pool, &tenant).await.unwrap();
        assert!(
            guard.acquired,
            "fresh tenant must acquire the advisory lock"
        );
        // No `release()` — dropped here, as during panic unwinding.
    }

    // The lock must be gone: a new acquire must succeed.
    {
        let mut guard = AdvisoryLockGuard::acquire(&pool, &tenant).await.unwrap();
        assert!(
            guard.acquired,
            "a dropped-without-release guard must close the connection so the advisory lock dies with the session"
        );
        guard.release().await;
    }
}

/// Defect A (round-3): `release()` must NOT return a lock-holding
/// connection to the pool when the unlock query FAILS. The current code
/// does `let _ = unlock` — on failure the connection goes back to the
/// pool still holding the session-level lock, and Drop cannot detach it
/// (conn already taken). Simulate: acquire the lock, kill the backend,
/// then release() — the unlock fails, and the connection must be
/// detached (pool size drops), not returned holding a lock.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_advisory_lock_release_detaches_on_unlock_failure() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let pool = match crate::db::DbPool::connect_postgres(&url, false, 2, false).await {
        Ok(crate::db::DbPool::Postgres(pool)) => pool,
        Ok(_) => unreachable!("connect_postgres with a postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG advisory-lock release integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let tenant = format!("pg-adv-release-{}", uuid::Uuid::now_v7());

    // Acquire the lock and find the guard connection's backend PID.
    let mut guard = AdvisoryLockGuard::acquire(&pool, &tenant).await.unwrap();
    assert!(guard.acquired);
    let pid: i32 = guard
        .conn
        .as_ref()
        .unwrap()
        .query_one("SELECT pg_backend_pid()", &[])
        .await
        .unwrap()
        .get(0);

    // Kill the backend from a second connection — the unlock query in
    // release() will now fail.
    let killer = pool.get().await.unwrap();
    killer
        .execute("SELECT pg_terminate_backend($1)", &[&pid])
        .await
        .unwrap();
    drop(killer); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    let size_before = pool.status().size;
    guard.release().await;
    let size_after = pool.status().size;

    // The failed unlock must DETACH the dead connection (size drops),
    // not return it to the pool. A returned connection holding (or
    // about to leak) the lock is the exact bug we are guarding against.
    assert!(
        size_after < size_before || size_after == 0,
        "failed unlock must detach the connection (size {size_before} -> {size_after}), not return it to the pool"
    );
}
/// Defect B (round-3): when `pg_try_advisory_lock` returns false (another
/// instance holds the tenant's lock), the guard must return its
/// connection to the pool NORMALLY — NOT detach/destroy it. The current
/// `Drop` detaches unconditionally, so every lock-contention round
/// destroys a pool connection (deadpool `size` drops; the next get()
/// must create a brand-new session — connection churn).
///
/// Observable: with max_size(2), holder takes 1 (size → 1). The
/// non-acquired guard takes the 2nd (size → 2). After it drops:
///   correct:   connection returned → size stays 2
///   buggy:     detached/destroyed → size drops to 1
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_advisory_lock_not_acquired_returns_connection() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let pool = match crate::db::DbPool::connect_postgres(&url, false, 2, false).await {
        Ok(crate::db::DbPool::Postgres(pool)) => pool,
        Ok(_) => unreachable!("connect_postgres with a postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG advisory-lock contention integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let tenant = format!("pg-adv-contend-{}", uuid::Uuid::now_v7());

    // Instance 1 holds the lock → size grows to 1.
    let mut holder = AdvisoryLockGuard::acquire(&pool, &tenant).await.unwrap();
    assert!(holder.acquired);
    assert_eq!(pool.status().size, 1, "holder must use 1 connection");

    // Instance 2 tries the same tenant — takes the 2nd connection,
    // does NOT acquire the lock.
    {
        let guard = AdvisoryLockGuard::acquire(&pool, &tenant).await.unwrap();
        assert!(
            !guard.acquired,
            "second instance must not acquire the held lock"
        );
        assert_eq!(
            pool.status().size,
            2,
            "contender must use the 2nd connection"
        );
    } // guard dropped here

    assert_eq!(
        pool.status().size,
        2,
        "a non-acquired guard must return its connection to the pool, not detach it (churn)"
    );

    holder.release().await;
}

/// RED (TDD): the email report path must be RLS-cutover compatible.
///
/// After `scripts/db/rls-cutover.sql` (FORCE ROW LEVEL SECURITY), every
/// query touching a tenant table must run with `SET LOCAL oz.tenant_id`
/// in a transaction. The webhook path was made oz_app-compatible; the
/// email analytics path was NOT — `daily_revenue_pg` (and the
/// sent_reports claim) run bare queries with no transaction and no GUC.
/// As the restricted role, the seeded sale is invisible → the report is
/// silently empty (bug), and the sent_reports INSERT violates WITH
/// CHECK.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
#[serial(pg_rls_cutover)]
async fn pg_integration_email_analytics_visible_as_restricted_role() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    // Throwaway DB: FORCE RLS on shared tables would race the other PG
    // integration tests (webhooks writes to the same tables). The admin
    // pool stays connected to the base DB for cleanup.
    let Some((db_url, db_name, admin_pool)) = throwaway_pg_db(&url, "oz_email_rls").await else {
        return;
    };
    let pool = match crate::db::DbPool::connect_postgres(&db_url, false, 20, true).await {
        Ok(crate::db::DbPool::Postgres(pool)) => pool,
        Ok(_) => unreachable!("connect_postgres with a postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG email-RLS integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let mut admin = pool.get().await.unwrap();
    let ns = format!("pg-email-rls-{}", std::process::id());
    let tenant = format!("{ns}-tenant");
    let role = "oz_email_rls_probe";

    // Set up the restricted role with FORCEd RLS on the tables the email
    // path touches (mirrors scripts/db/rls-cutover.sql). sale_lines is a
    // non-RLS child table (no tenant_id) — same as the real cutover.
    admin
        .batch_execute(&format!(
            "DO $$ BEGIN
                IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = '{role}') THEN
                    EXECUTE 'DROP OWNED BY {role}';
                    EXECUTE 'DROP ROLE {role}';
                END IF;
             END $$;
             CREATE ROLE {role} LOGIN PASSWORD 'oz_email_rls_probe_pw';
             GRANT USAGE ON SCHEMA public TO {role};
             GRANT SELECT, INSERT, UPDATE, DELETE ON sales, sale_lines, sent_reports, products, refunds, refund_lines TO {role};
             ALTER TABLE sales ENABLE ROW LEVEL SECURITY;
             ALTER TABLE sent_reports ENABLE ROW LEVEL SECURITY;
             ALTER TABLE refunds ENABLE ROW LEVEL SECURITY;
             ALTER TABLE sales FORCE ROW LEVEL SECURITY;
             ALTER TABLE sent_reports FORCE ROW LEVEL SECURITY;
             ALTER TABLE refunds FORCE ROW LEVEL SECURITY;
             DROP POLICY IF EXISTS tenant_isolation ON sales;
             CREATE POLICY tenant_isolation ON sales
                 USING (tenant_id = current_setting('oz.tenant_id', true));
             DROP POLICY IF EXISTS tenant_isolation ON sent_reports;
             CREATE POLICY tenant_isolation ON sent_reports
                 USING (tenant_id = current_setting('oz.tenant_id', true));
             DROP POLICY IF EXISTS tenant_isolation ON refunds;
             CREATE POLICY tenant_isolation ON refunds
                 USING (tenant_id = current_setting('oz.tenant_id', true));"
        ))
        .await
        .expect("email-RLS probe role setup should succeed");

    // Seed as owner — FORCE applies to the owner too, so scope the seed
    // transaction to the tenant GUC (same as the webhook cutover test).
    let seed_tx = admin.transaction().await.unwrap();
    seed_tx
        .execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant])
        .await
        .unwrap();
    seed_tx
        .execute(
            "INSERT INTO sales (id, tenant_id, status, total_minor, currency, created_at, line_count)
             VALUES ($1, $2, 'completed', 100, 'USD', '2026-01-15T09:00:00.000Z', 1)",
            &[&format!("{ns}-sale"), &tenant],
        )
        .await
        .unwrap();
    seed_tx
        .execute(
            "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position)
             VALUES ($1, $2, $3, 1, 100, 100, 'USD', 0)",
            &[&format!("{ns}-line"), &format!("{ns}-sale"), &format!("{ns}-sku")],
        )
        .await
        .unwrap();
    seed_tx.commit().await.unwrap();
    drop(admin); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    // The app pool: connects AS the restricted role (same pattern as the
    // webhook cutover test), to the THROWAWAY database.
    let scheme_end = db_url.find("://").expect("URL has a scheme") + 3;
    let at = db_url.find('@').expect("URL has credentials");
    let app_url = format!(
        "{}oz_email_rls_probe:oz_email_rls_probe_pw@{}",
        &db_url[..scheme_end],
        &db_url[at + 1..]
    );
    let app_pool = {
        use deadpool_postgres::Manager;
        use std::str::FromStr;
        let config = tokio_postgres::Config::from_str(&app_url).expect("valid app URL");
        let manager = Manager::new(config, tokio_postgres::NoTls);
        deadpool_postgres::Pool::builder(manager)
            .max_size(2)
            .build()
            .expect("app pool build")
    };

    // The actual email analytics function, run AS the restricted role.
    // Today it runs a bare query with no GUC → the seeded sale is
    // invisible → the report is empty. The fix must make it visible by
    // setting the tenant GUC in a transaction.
    let rows = daily_revenue_pg(&app_pool, "2026-01-01", "2026-01-31", &tenant).await;
    let rows = match rows {
        Ok(r) => r,
        Err(e) => panic!("daily_revenue_pg failed as restricted role: {e}"),
    };
    assert!(
        !rows.is_empty(),
        "the seeded sale must be visible to the restricted role — \
         daily_revenue_pg must set the tenant GUC (RLS cutover compat)"
    );

    // The sent_reports claim must also work as the restricted role.
    let claimed = claim_period_pg(&app_pool, &tenant, "2026-01", "rpt-1").await;
    assert!(
        claimed.is_ok() && claimed.unwrap(),
        "the sent_reports claim must succeed as the restricted role (WITH CHECK needs the GUC)"
    );

    // Cleanup: drop every handle, then the throwaway database (kills the
    // role's objects), then remove the probe role from the shared cluster.
    // DROP DATABASE cannot run inside a transaction — separate statements.
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let admin = admin_pool.get().await.unwrap();
    admin
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("email-RLS drop throwaway database should succeed");
    admin
        .batch_execute(&format!("DROP ROLE IF EXISTS {role};"))
        .await
        .expect("email-RLS probe role cleanup should succeed");
}

/// RED (TDD): tenant discovery must survive RLS cutover.
///
/// `active_tenants_pg` enumerates every tenant by reading tenant_plans /
/// offline_queue / sync_terminals — all RLS FORCEd tables. As the
/// restricted role with no GUC, RLS hides all rows → the loop discovers
/// 0 tenants and scheduled reports silently stop. The webhook path solved
/// the identical read-before-tenant-known problem with a BYPASSRLS
/// resolver role; the email discovery path needs the same treatment.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
#[serial(pg_rls_cutover)]
async fn pg_integration_active_tenants_survives_rls_cutover() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    // Throwaway DB: FORCE RLS on shared tables (offline_queue etc.) would
    // race the other PG integration tests. Admin pool stays on base DB.
    let Some((db_url, db_name, admin_pool)) = throwaway_pg_db(&url, "oz_email_tenants").await
    else {
        return;
    };
    let pool = match crate::db::DbPool::connect_postgres(&db_url, false, 20, true).await {
        Ok(crate::db::DbPool::Postgres(pool)) => pool,
        Ok(_) => unreachable!("connect_postgres with a postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG active-tenants integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    let mut admin = pool.get().await.unwrap();
    let ns = format!("pg-email-tenants-{}", std::process::id());
    let tenant = format!("{ns}-tenant");
    let role = "oz_email_tenants_probe";

    // Set up the restricted role + FORCE RLS on the discovery tables,
    // mirroring the real cutover.
    admin
        .batch_execute(&format!(
            "DO $$ BEGIN
                IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = '{role}') THEN
                    EXECUTE 'DROP OWNED BY {role}';
                    EXECUTE 'DROP ROLE {role}';
                END IF;
             END $$;
             CREATE ROLE {role} LOGIN PASSWORD 'oz_email_tenants_probe_pw';
             GRANT USAGE ON SCHEMA public TO {role};
             GRANT SELECT ON tenant_plans, offline_queue, sync_terminals TO {role};
             -- The BYPASSRLS discovery role (mirrors rls-cutover.sql 2d):
             -- the code SET LOCAL ROLEs into it to read cross-tenant.
             DO $$ BEGIN
                 IF NOT EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'oz_email_discovery') THEN
                     CREATE ROLE oz_email_discovery NOLOGIN BYPASSRLS;
                 END IF;
             END $$;
             GRANT USAGE ON SCHEMA public TO oz_email_discovery;
             GRANT SELECT ON tenant_plans, offline_queue, sync_terminals TO oz_email_discovery;
             GRANT oz_email_discovery TO {role};
             ALTER TABLE tenant_plans ENABLE ROW LEVEL SECURITY;
             ALTER TABLE offline_queue ENABLE ROW LEVEL SECURITY;
             ALTER TABLE sync_terminals ENABLE ROW LEVEL SECURITY;
             ALTER TABLE tenant_plans FORCE ROW LEVEL SECURITY;
             ALTER TABLE offline_queue FORCE ROW LEVEL SECURITY;
             ALTER TABLE sync_terminals FORCE ROW LEVEL SECURITY;
             DROP POLICY IF EXISTS tenant_isolation ON tenant_plans;
             CREATE POLICY tenant_isolation ON tenant_plans
                 USING (tenant_id = current_setting('oz.tenant_id', true));
             DROP POLICY IF EXISTS tenant_isolation ON offline_queue;
             CREATE POLICY tenant_isolation ON offline_queue
                 USING (tenant_id = current_setting('oz.tenant_id', true));
             DROP POLICY IF EXISTS tenant_isolation ON sync_terminals;
             CREATE POLICY tenant_isolation ON sync_terminals
                 USING (tenant_id = current_setting('oz.tenant_id', true));"
        ))
        .await
        .expect("active-tenants probe role setup should succeed");

    // Seed a tenant_plans row (owner + GUC, since FORCE applies to owner).
    let seed_tx = admin.transaction().await.unwrap();
    seed_tx
        .execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant])
        .await
        .unwrap();
    seed_tx
        .execute(
            "INSERT INTO tenant_plans (tenant_id, plan, updated_at)
             VALUES ($1, 'pro', '2026-01-01T00:00:00Z')
             ON CONFLICT (tenant_id) DO NOTHING",
            &[&tenant],
        )
        .await
        .unwrap();
    seed_tx.commit().await.unwrap();
    drop(admin); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    // The app pool connects AS the restricted role, to the THROWAWAY DB.
    let scheme_end = db_url.find("://").expect("URL has a scheme") + 3;
    let at = db_url.find('@').expect("URL has credentials");
    let app_url = format!(
        "{}oz_email_tenants_probe:oz_email_tenants_probe_pw@{}",
        &db_url[..scheme_end],
        &db_url[at + 1..]
    );
    let app_pool = {
        use deadpool_postgres::Manager;
        use std::str::FromStr;
        let config = tokio_postgres::Config::from_str(&app_url).expect("valid app URL");
        let manager = Manager::new(config, tokio_postgres::NoTls);
        deadpool_postgres::Pool::builder(manager)
            .max_size(2)
            .build()
            .expect("app pool build")
    };

    // The REAL discovery function, as the restricted role. Post-cutover it
    // must still enumerate the seeded tenant — today it returns only
    // 'default' (RLS hides every tenant row without a GUC).
    let tenants = active_tenants_pg(&app_pool).await.unwrap();
    assert!(
        tenants.contains(&tenant),
        "active_tenants_pg must enumerate the seeded tenant post-cutover, got: {tenants:?}"
    );

    // Cleanup: drop every handle, then the throwaway database (kills the
    // roles' objects), then remove the probe + discovery roles.
    // DROP DATABASE cannot run inside a transaction — separate statements.
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let admin = admin_pool.get().await.unwrap();
    admin
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("active-tenants drop throwaway database should succeed");
    admin
        .batch_execute(&format!("DROP ROLE IF EXISTS {role};"))
        .await
        .expect("active-tenants probe role cleanup should succeed");
    // `oz_email_discovery` is deliberately left in place (see the NOTE at
    // the stale-role cleanup in `throwaway_pg_db`): it is cluster-wide,
    // production depends on it, and dropping it here would race concurrent
    // tests that use it. It is idempotently re-created (`IF NOT EXISTS`) by
    // the next run.
}

/// REP-04 cloud parity: daily revenue nets the refund ledger per
/// (date, currency) with FULL OUTER semantics — a refund-only day must
/// produce a row (total 0, negative net) instead of vanishing. Uses a
/// unique tenant id so concurrent PG tests on tenant 'default' can
/// never leak into the window. Skips when Postgres is unreachable.
/// `#[serial]`: like the other PG integration tests here, it shares the
/// base database's catalog state (roles, grants, FORCE RLS) with the
/// restricted-role tests, which mutate it mid-flight.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
#[serial(pg_rls_cutover)]
async fn pg_daily_revenue_nets_refunds_per_date_and_currency() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    // Throwaway database, exactly as the two sibling tests here already do (`:920`,
    // `:1067`) -- this was the last one in the file left on the base DB, and it was
    // measured failing: `E40P01 deadlock detected ... AccessExclusiveLock`, rescued by
    // nextest's retry budget so CI reported `1084 passed (1 flaky)` and exit 0 for a
    // revenue-netting assertion that had actually failed on its first attempt.
    //
    // Every reason this file already documents applies here: `apply_schema = true`
    // below means PG_INIT's catalog DDL runs on connect, and two parallel binaries
    // doing that in `postgres` deadlock (`:17`-`:20`); a 20-connection pool against the
    // shared dev DB exhausts `max_connections` under concurrency (`:101`-`:103`); and
    // `#[serial(pg_rls_cutover)]` above it does not cover nextest, which forks a process
    // per test -- a peer records that at `prune_tests.rs:443`-`:445`.
    let Some((db_url, db_name, admin_pool)) = throwaway_pg_db(&url, "oz_refund_net").await else {
        return;
    };
    let pool = match crate::db::DbPool::connect_postgres(&db_url, false, 20, true).await {
        Ok(crate::db::DbPool::Postgres(pool)) => pool,
        Ok(_) => unreachable!("postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG refund-netting test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };

    let ns = format!("pg-refund-net-{}", uuid::Uuid::now_v7());
    let sale_id = format!("{ns}-sale");
    {
        let client = pool.get().await.unwrap();
        for sql in [
            "DELETE FROM refunds WHERE id LIKE 'pg-refund-net-%'",
            "DELETE FROM sales WHERE id LIKE 'pg-refund-net-%'",
        ] {
            client.execute(sql, &[]).await.unwrap();
        }
    }

    let mut client = pool.get().await.unwrap();
    let tx = client.transaction().await.unwrap();
    tx.execute(
        "INSERT INTO sales (id, tenant_id, total_minor, currency, line_count, status, payment_method,
                            tendered_minor, discount_percent, discount_label, user_id, created_at,
                            updated_at, subtotal_minor, tax_total_minor, customer_id, version)
         VALUES ($1, $2, 10000, 'USD', 0, 'completed', 'cash', 10000, 0, NULL, NULL,
                 '2026-01-10T09:00:00.000Z', '2026-01-10T09:00:00.000Z', 10000, 0, NULL, 1)",
        &[&sale_id, &ns],
    )
    .await
    .unwrap();
    // (date, currency, total) — two USD refunds on different days and one
    // IDR refund sharing a day with a USD refund (currency separation).
    for (rid, day, cur, amount) in [
        (format!("{ns}-r1"), "2026-01-11", "USD", 4000i64),
        (format!("{ns}-r2"), "2026-01-15", "USD", 2000),
        (format!("{ns}-r3"), "2026-01-11", "IDR", 5000),
    ] {
        tx.execute(
            "INSERT INTO refunds (id, tenant_id, sale_id, total_minor, currency, reason, note,
                                  processed_by, created_at)
             VALUES ($1, $2, $3, $4, $5, 'defective', '', 'user-1', $6)",
            &[
                &rid,
                &ns,
                &sale_id,
                &amount,
                &cur,
                &format!("{day}T12:00:00.000Z"),
            ],
        )
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();

    let rows = daily_revenue_pg(&pool, "2026-01-01", "2026-01-31", &ns)
        .await
        .expect("daily_revenue_pg");

    let find = |date: &str, currency: &str| {
        rows.iter()
            .find(|r| r.date.starts_with(date) && r.currency == currency)
    };
    let sale_day = find("2026-01-10", "USD").expect("sale day row");
    assert_eq!(sale_day.total_minor, 10000);
    assert_eq!(sale_day.refund_minor, 0);
    assert_eq!(sale_day.net_revenue_minor, 10000);

    let r1 = find("2026-01-11", "USD").expect("refund-only USD day must produce a row");
    assert_eq!(r1.total_minor, 0);
    assert_eq!(r1.sale_count, 0);
    assert_eq!(r1.refund_minor, 4000);
    assert_eq!(r1.net_revenue_minor, -4000);

    let r_idr = find("2026-01-11", "IDR").expect("IDR refund must not merge into the USD row");
    assert_eq!(r_idr.refund_minor, 5000);
    assert_eq!(r_idr.net_revenue_minor, -5000);

    let r2 = find("2026-01-15", "USD").expect("second refund day row");
    assert_eq!(r2.refund_minor, 2000);
    assert_eq!(r2.net_revenue_minor, -2000);

    // Sweep this run's rows.
    let client = pool.get().await.unwrap();
    client
        .execute("DELETE FROM refunds WHERE id LIKE 'pg-refund-net-%'", &[])
        .await
        .unwrap();
    client
        .execute("DELETE FROM sales WHERE id LIKE 'pg-refund-net-%'", &[])
        .await
        .unwrap();
    // Release the database. The row sweep above is now belt-and-braces -- a throwaway
    // cannot carry rows into a later run -- but it stays so this change is confined to
    // where the test runs rather than what it asserts. Sibling idiom at
    // `:1174`-`:1178`: DROP DATABASE cannot run inside a transaction.
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let admin = admin_pool.get().await.unwrap();
    admin
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .unwrap();
}

/// PINNED DIVERGENCE — `REPORT-DAY-BUCKET-DIVERGENCE-01` (register, 2026-12-23):
/// the cloud report files a sale on the UTC day while the local engine files the
/// same sale on the STORE day.
///
/// `daily_revenue_pg`'s own doc calls it the "Postgres mirror of
/// `kasirmu_core::db::reports::Store::daily_revenue`", and the local engine
/// buckets with the primary location's UTC offset (`tz_modifier`), pinned by
/// `daily_revenue_buckets_by_store_timezone`. The cloud half buckets with
/// `created_at::date`, which reads the instant in the session's zone (UTC), and
/// never resolves the tenant's location timezone — so a sale at
/// `2026-12-01T18:30:00Z` in a `Asia/Jakarta` store belongs to **2026-12-02** in
/// the app and to **2026-12-01** in the emailed report.
///
/// This is pinned, not fixed: the register records that choosing the cloud
/// report's zone (store-local vs UTC vs the viewer's) is an owner decision, and
/// the two engines disagreeing is the fact a ruling has to settle. The test is a
/// tripwire in BOTH directions — if someone silently switches the cloud to
/// store-local (or the local engine to UTC) this reddens, which is the point.
///
/// INVERT, DO NOT DELETE. Once the owner rules store-local, change the last
/// assertion to expect the store day and rename this to
/// `…_files_a_late_night_sale_on_the_store_day`; the fixture (instant, zone and
/// the two candidate dates) stays exactly as measured.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
#[serial(pg_rls_cutover)]
async fn pg_email_report_files_a_late_night_sale_on_the_utc_day_while_the_store_is_on_the_next_day()
{
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let Some((db_url, db_name, admin_pool)) = throwaway_pg_db(&url, "oz_email_tz").await else {
        return;
    };
    let pool = match crate::db::DbPool::connect_postgres(&db_url, false, 20, true).await {
        Ok(crate::db::DbPool::Postgres(pool)) => pool,
        Ok(_) => unreachable!("postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG email-tz test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };

    let ns = format!("pg-email-tz-{}", uuid::Uuid::now_v7());
    let tenant = format!("{ns}-tenant");
    let sale_id = format!("{ns}-sale");
    let line_id = format!("{ns}-line");
    // 2026-12-01T18:30Z is 2026-12-02 01:30 at +07:00 — the two calendars name
    // different days, which is the whole fixture.
    const SALE_AT: &str = "2026-12-01T18:30:00.000Z";

    let mut client = pool.get().await.unwrap();
    let tx = client.transaction().await.unwrap();
    tx.execute(
        "INSERT INTO locations (id, tenant_id, name, address, tax_id, currency, timezone,
                                is_primary, created_at, updated_at)
         VALUES ($1, $2, 'Jakarta Store', '', '', 'IDR', 'Asia/Jakarta', 1, $3, $3)",
        &[&format!("{ns}-loc"), &tenant, &SALE_AT],
    )
    .await
    .unwrap();
    tx.execute(
        "INSERT INTO sales (id, tenant_id, total_minor, currency, line_count, status, payment_method,
                            tendered_minor, discount_percent, discount_label, user_id, created_at,
                            updated_at, subtotal_minor, tax_total_minor, customer_id, version)
         VALUES ($1, $2, 5000, 'IDR', 1, 'completed', 'cash', 5000, 0, NULL, NULL,
                 $3, $3, 5000, 0, NULL, 1)",
        &[&sale_id, &tenant, &SALE_AT],
    )
    .await
    .unwrap();
    tx.execute(
        "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency,
                                 line_position, cost_minor)
         VALUES ($1, $2, $3, 1, 5000, 5000, 'IDR', 0, 2000)",
        &[&line_id, &sale_id, &format!("{ns}-sku")],
    )
    .await
    .unwrap();
    tx.commit().await.unwrap();
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    // The store's day, computed independently of the code under test.
    let store_offset = chrono::FixedOffset::east_opt(7 * 3600).expect("+07:00 is a valid offset");
    let store_day = chrono::DateTime::parse_from_rfc3339(SALE_AT)
        .expect("fixture instant parses")
        .with_timezone(&store_offset)
        .format("%Y-%m-%d")
        .to_string();
    assert_eq!(
        store_day, "2026-12-02",
        "fixture must put the store on the next day"
    );

    let rows = daily_revenue_pg(&pool, "2026-12-01", "2026-12-02", &tenant)
        .await
        .expect("daily_revenue_pg");
    assert_eq!(
        rows.len(),
        1,
        "one sale day must produce one row, got {rows:?}"
    );
    assert_eq!(rows[0].total_minor, 5000);

    // THE PINNED DIVERGENCE: the cloud files it on the UTC day.
    assert_eq!(
        rows[0].date, "2026-12-01",
        "PINNED: today the cloud report buckets by created_at::date (UTC). If this \
         changed to the store day, the owner has ruled — invert this test per the doc comment."
    );
    assert_ne!(
        rows[0].date, store_day,
        "the two engines must still be MEASURABLY divergent while the ruling is open"
    );

    let _ = admin_pool
        .get()
        .await
        .expect("admin client for cleanup")
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE)"))
        .await;
}

/// Per-recipient ledger against live Postgres: rows are tenant-scoped
/// (one tenant's delivery never suppresses another's), pruning only
/// removes the caller's stale periods, and a cycle whose recipients
/// are all ledger-delivered records the sent-timestamp without ever
/// attempting SMTP — even with a crashed attempt's claim standing.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_delivery_ledger_scoping_and_all_delivered_close() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    // Throwaway DB: the shared dev DB's schema state is other lanes'
    // in-flight work; this test needs a clean PG_INIT.
    let Some((db_url, db_name, admin_pool)) = throwaway_pg_db(&url, "oz_email_ledger").await else {
        return;
    };
    let pool = match crate::db::DbPool::connect_postgres(&db_url, false, 20, true).await {
        Ok(crate::db::DbPool::Postgres(pool)) => pool,
        Ok(_) => unreachable!("connect_postgres with a postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG delivery ledger integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };
    // Underscores in the tenant id pin the LIKE escaping in prune:
    // unescaped, `pg_ledger_…` would wildcard-match `pgxledgerx…`.
    let tenant = format!("pg_ledger_{}", uuid::Uuid::now_v7());
    let other_tenant = tenant.replace('_', "x");
    let now = Utc::now();
    let schedule = ReportScheduleConfig {
        enabled: true,
        cadence: "daily".into(),
        report_types: vec!["daily_revenue".into()],
        recipients: vec!["first@example.test".into(), "second@example.test".into()],
        send_at_time: now.format("%H:%M").to_string(),
        timezone: "UTC".into(),
        lookback_days: 7,
    };
    let period = period_for_schedule(&schedule, resolve_now_in_timezone(&schedule.timezone));
    let stale_period = "2000-01-01";

    // Ledger: record both recipients for this tenant/period, plus a
    // stale row for each tenant.
    for recipient in &schedule.recipients {
        record_recipient_delivered_pg(&pool, &tenant, &period, recipient)
            .await
            .unwrap();
        assert!(
            recipient_delivered_pg(&pool, &tenant, &period, recipient)
                .await
                .unwrap()
        );
        assert!(
            !recipient_delivered_pg(&pool, &other_tenant, &period, recipient)
                .await
                .unwrap(),
            "one tenant's delivery must not suppress another tenant's report"
        );
    }
    record_recipient_delivered_pg(&pool, &tenant, stale_period, "first@example.test")
        .await
        .unwrap();
    record_recipient_delivered_pg(&pool, &other_tenant, stale_period, "first@example.test")
        .await
        .unwrap();
    let pruned = prune_stale_deliveries_pg(&pool, &tenant, &period)
        .await
        .unwrap();
    assert_eq!(pruned, 1, "only this tenant's stale row is pruned");
    assert!(
        recipient_delivered_pg(&pool, &other_tenant, stale_period, "first@example.test")
            .await
            .unwrap(),
        "prune must not touch another tenant's rows"
    );
    assert!(
        recipient_delivered_pg(&pool, &tenant, &period, "first@example.test")
            .await
            .unwrap(),
        "prune keeps the current period"
    );

    // All-delivered close: unreachable SMTP + a standing claim (crashed
    // attempt) + full ledger => Ok, timestamp recorded, no SMTP.
    for (key, value) in [
        (
            scoped_key(SMTP_CONFIG_SETTINGS_KEY, &tenant),
            serde_json::to_string(&SmtpConfig {
                host: "smtp.invalid".into(),
                port: 25,
                username: None,
                password: None,
                from: "r@x.yz".into(),
                use_tls: false,
            })
            .unwrap(),
        ),
        (
            scoped_key(REPORT_SCHEDULE_SETTINGS_KEY, &tenant),
            serde_json::to_string(&schedule).unwrap(),
        ),
    ] {
        set_setting_pg(&pool, &key, &value).await.unwrap();
    }
    claim_period_pg(&pool, &tenant, &period, "crashed-attempt")
        .await
        .unwrap();
    try_send_scheduled_tenant_inner_pg(&pool, &tenant)
        .await
        .expect("all-delivered remainder must close without SMTP");
    assert!(
        get_setting_pg(&pool, &scoped_key(LAST_SENT_KEY, &tenant))
            .await
            .unwrap()
            .is_some(),
        "the sent-timestamp is recorded on the all-delivered close"
    );

    // Cleanup: drop the throwaway database wholesale.
    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let admin = admin_pool.get().await.expect("admin client for cleanup");
    admin
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .expect("drop throwaway email-ledger DB should succeed");
}

// ── Scheduled-report send cycle end to end (queue_worker Scope 4) ──
//
// The claimed-period, all-delivered, and advisory-lock arms above prove
// the cycle skips safely; nothing drove a due tenant through an actual
// SMTP delivery on Postgres. The generate → claim → send → ledger →
// stamp path (and its failure twin, claim release) was unexecuted, so a
// PG-only divergence — a claim never released after a definitive SMTP
// failure stranding the period forever, or a delivery never recorded
// in the ledger re-sending next poll — would ship silently.

/// Connect to the test Postgres, or skip (loudly under `pg-tests`).
async fn email_send_test_pool() -> Option<deadpool_postgres::Pool> {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    match crate::db::DbPool::connect_postgres(&url, false, 20, true).await {
        Ok(crate::db::DbPool::Postgres(pool)) => Some(pool),
        Ok(_) => unreachable!("connect_postgres with a postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG email-send integration test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return None;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    }
}

/// One captured SMTP transaction: envelope recipients + DATA body.
#[derive(Clone, Default)]
struct SmtpCapture {
    recipients: Vec<String>,
    bodies: Vec<String>,
}

/// Minimal plaintext SMTP stub on an ephemeral port: accepts every
/// envelope, records recipients and message bodies, never authenticates.
/// Returns the port and the shared capture.
async fn smtp_stub() -> (u16, std::sync::Arc<std::sync::Mutex<SmtpCapture>>) {
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let capture = std::sync::Arc::new(std::sync::Mutex::new(SmtpCapture::default()));
    let shared = std::sync::Arc::clone(&capture);
    tokio::spawn(async move {
        loop {
            let Ok((stream, _)) = listener.accept().await else {
                return;
            };
            let capture = std::sync::Arc::clone(&shared);
            tokio::spawn(async move {
                let (read, mut write) = stream.into_split();
                let mut lines = BufReader::new(read).lines();
                let _ = write.write_all(b"220 stub ESMTP\r\n").await;
                let mut in_data = false;
                let mut body = String::default();
                while let Ok(Some(line)) = lines.next_line().await {
                    if in_data {
                        if line == "." {
                            in_data = false;
                            capture.lock().unwrap().bodies.push(body.clone());
                            body.clear();
                            let _ = write.write_all(b"250 queued\r\n").await;
                        } else {
                            body.push_str(&line);
                            body.push('\n');
                        }
                        continue;
                    }
                    let upper = line.to_ascii_uppercase();
                    let reply: &[u8] = if upper.starts_with("EHLO") || upper.starts_with("HELO") {
                        b"250 stub\r\n"
                    } else if upper.starts_with("MAIL FROM") {
                        b"250 sender ok\r\n"
                    } else if upper.starts_with("RCPT TO") {
                        capture.lock().unwrap().recipients.push(line.clone());
                        b"250 recipient ok\r\n"
                    } else if upper == "DATA" {
                        in_data = true;
                        b"354 end with . on its own line\r\n"
                    } else if upper.starts_with("QUIT") {
                        let _ = write.write_all(b"221 bye\r\n").await;
                        return;
                    } else {
                        b"250 ok\r\n"
                    };
                    if write.write_all(reply).await.is_err() {
                        return;
                    }
                }
            });
        }
    });
    (port, capture)
}

/// Seed a due daily schedule + plaintext SMTP config for `tenant`,
/// pointing at `smtp_port`. Returns the period the cycle will claim.
async fn seed_due_tenant(
    pool: &deadpool_postgres::Pool,
    tenant: &str,
    smtp_port: u16,
    recipients: Vec<String>,
) -> String {
    let schedule = ReportScheduleConfig {
        enabled: true,
        cadence: "daily".into(),
        report_types: vec!["daily_revenue".into()],
        recipients,
        // Current minute: inside the scheduler's 2-minute window.
        send_at_time: Utc::now().format("%H:%M").to_string(),
        timezone: "UTC".into(),
        lookback_days: 7,
    };
    let period = period_for_schedule(&schedule, resolve_now_in_timezone(&schedule.timezone));
    for (key, value) in [
        (
            scoped_key(SMTP_CONFIG_SETTINGS_KEY, tenant),
            serde_json::to_string(&SmtpConfig {
                host: "127.0.0.1".into(),
                port: smtp_port,
                username: None,
                password: None,
                from: "reports@example.test".into(),
                use_tls: false,
            })
            .unwrap(),
        ),
        (
            scoped_key(REPORT_SCHEDULE_SETTINGS_KEY, tenant),
            serde_json::to_string(&schedule).unwrap(),
        ),
    ] {
        set_setting_pg(pool, &key, &value).await.unwrap();
    }
    period
}

async fn sent_reports_count(pool: &deadpool_postgres::Pool, tenant: &str) -> i64 {
    pool.get()
        .await
        .unwrap()
        .query_one(
            "SELECT count(*) FROM sent_reports WHERE tenant_id = $1",
            &[&tenant],
        )
        .await
        .unwrap()
        .get(0)
}

async fn cleanup_send_tenant(pool: &deadpool_postgres::Pool, tenant: &str) {
    let client = pool.get().await.unwrap();
    for key in [
        scoped_key(SMTP_CONFIG_SETTINGS_KEY, tenant),
        scoped_key(REPORT_SCHEDULE_SETTINGS_KEY, tenant),
        scoped_key(LAST_SENT_KEY, tenant),
    ] {
        client
            .execute("DELETE FROM settings WHERE key = $1", &[&key])
            .await
            .unwrap();
    }
    client
        .execute("DELETE FROM sent_reports WHERE tenant_id = $1", &[&tenant])
        .await
        .unwrap();
}

/// A due tenant is delivered exactly once per recipient: duplicates in
/// the configured list collapse, each delivery lands in the ledger, the
/// period claim stands, the sent-timestamp is stamped, and a second
/// poll in the same window sends nothing more.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_due_tenant_delivered_once_and_stamped() {
    let Some(pool) = email_send_test_pool().await else {
        return;
    };
    let tenant = format!("pg-email-send-{}", uuid::Uuid::now_v7());
    let (port, capture) = smtp_stub().await;
    let period = seed_due_tenant(
        &pool,
        &tenant,
        port,
        vec![
            "first@example.test".into(),
            "second@example.test".into(),
            "FIRST@example.test".into(),
        ],
    )
    .await;

    try_send_scheduled_tenant_inner_pg(&pool, &tenant)
        .await
        .expect("due tenant with a reachable SMTP stub must deliver");

    {
        let captured = capture.lock().unwrap();
        assert_eq!(
            captured.bodies.len(),
            2,
            "duplicate recipient must collapse to one delivery each"
        );
        assert_eq!(captured.recipients.len(), 2);
        assert!(
            captured
                .recipients
                .iter()
                .any(|r| r.contains("first@example.test")),
            "first recipient must be enveloped: {:?}",
            captured.recipients
        );
        assert!(
            captured
                .recipients
                .iter()
                .any(|r| r.contains("second@example.test")),
            "second recipient must be enveloped: {:?}",
            captured.recipients
        );
    }
    for recipient in ["first@example.test", "second@example.test"] {
        assert!(
            recipient_delivered_pg(&pool, &tenant, &period, recipient)
                .await
                .unwrap(),
            "delivery to {recipient} must be recorded in the ledger"
        );
    }
    assert_eq!(
        sent_reports_count(&pool, &tenant).await,
        1,
        "the period claim stands after a successful send"
    );
    assert!(
        get_setting_pg(&pool, &scoped_key(LAST_SENT_KEY, &tenant))
            .await
            .unwrap()
            .is_some(),
        "the sent-timestamp is stamped after delivery"
    );

    // Second poll in the same window: nothing more is sent.
    try_send_scheduled_tenant_inner_pg(&pool, &tenant)
        .await
        .expect("second poll must be a clean no-op");
    assert_eq!(
        capture.lock().unwrap().bodies.len(),
        2,
        "a delivered period must never re-send"
    );

    cleanup_send_tenant(&pool, &tenant).await;
}

/// A definitive SMTP failure releases the period claim and records
/// nothing, so the next poll retries the whole remainder — and then
/// delivers exactly once when SMTP is reachable again.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_smtp_failure_releases_claim_then_retry_delivers() {
    let Some(pool) = email_send_test_pool().await else {
        return;
    };
    let tenant = format!("pg-email-retry-{}", uuid::Uuid::now_v7());
    // A port nothing listens on: bind, note the port, drop.
    let closed_port = {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
        port
    };
    let period = seed_due_tenant(
        &pool,
        &tenant,
        closed_port,
        vec!["owner@example.test".into()],
    )
    .await;

    let err = try_send_scheduled_tenant_inner_pg(&pool, &tenant)
        .await
        .expect_err("unreachable SMTP must surface as an error, not a silent skip");
    assert!(
        err.contains("recipient #1"),
        "error names the recipient position, never the address: {err}"
    );
    assert_eq!(
        sent_reports_count(&pool, &tenant).await,
        0,
        "a definitive failure must release the claim so the period retries"
    );
    assert!(
        !recipient_delivered_pg(&pool, &tenant, &period, "owner@example.test")
            .await
            .unwrap(),
        "a failed send must not be recorded as delivered"
    );
    assert!(
        get_setting_pg(&pool, &scoped_key(LAST_SENT_KEY, &tenant))
            .await
            .unwrap()
            .is_none(),
        "no sent-timestamp may be stamped for a failed period"
    );

    // SMTP reachable again: the retry delivers exactly once.
    let (port, capture) = smtp_stub().await;
    seed_due_tenant(&pool, &tenant, port, vec!["owner@example.test".into()]).await;
    try_send_scheduled_tenant_inner_pg(&pool, &tenant)
        .await
        .expect("retry after a released claim must deliver");
    assert_eq!(capture.lock().unwrap().bodies.len(), 1);
    assert_eq!(sent_reports_count(&pool, &tenant).await, 1);
    assert!(
        recipient_delivered_pg(&pool, &tenant, &period, "owner@example.test")
            .await
            .unwrap()
    );

    cleanup_send_tenant(&pool, &tenant).await;
}

/// Tenants with nothing to send are clean no-ops: no SMTP config, and a
/// disabled schedule, both return Ok and claim nothing.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_integration_unconfigured_and_disabled_tenants_are_noops() {
    let Some(pool) = email_send_test_pool().await else {
        return;
    };
    let bare = format!("pg-email-bare-{}", uuid::Uuid::now_v7());
    try_send_scheduled_tenant_inner_pg(&pool, &bare)
        .await
        .expect("a tenant with no SMTP config is a no-op, not an error");
    assert_eq!(sent_reports_count(&pool, &bare).await, 0);

    let disabled = format!("pg-email-disabled-{}", uuid::Uuid::now_v7());
    let (port, capture) = smtp_stub().await;
    seed_due_tenant(&pool, &disabled, port, vec!["owner@example.test".into()]).await;
    // Flip the seeded schedule to disabled.
    let mut schedule: ReportScheduleConfig = serde_json::from_str(
        &get_setting_pg(&pool, &scoped_key(REPORT_SCHEDULE_SETTINGS_KEY, &disabled))
            .await
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    schedule.enabled = false;
    set_setting_pg(
        &pool,
        &scoped_key(REPORT_SCHEDULE_SETTINGS_KEY, &disabled),
        &serde_json::to_string(&schedule).unwrap(),
    )
    .await
    .unwrap();

    try_send_scheduled_tenant_inner_pg(&pool, &disabled)
        .await
        .expect("a disabled schedule is a no-op, not an error");
    assert_eq!(
        capture.lock().unwrap().bodies.len(),
        0,
        "a disabled schedule must never reach SMTP"
    );
    assert_eq!(sent_reports_count(&pool, &disabled).await, 0);

    cleanup_send_tenant(&pool, &disabled).await;
}

/// Popularity standings + trend/forecast on Postgres: ordering, ratios,
/// percentiles, tenant isolation, and historical sale lines whose SKU no
/// longer exists on the product (renamed after the sale). The SQLite twin
/// resolves those lines through the `sale_lines.product_id` snapshot; the
/// Postgres twin must not drop the units from trend/forecast.
#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
#[serial(pg_rls_cutover)]
async fn pg_popularity_standings_and_forecast_keep_renamed_sku_history() {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    let Some((db_url, db_name, admin_pool)) = throwaway_pg_db(&url, "oz_popularity").await else {
        return;
    };
    let pool = match crate::db::DbPool::connect_postgres(&db_url, false, 20, true).await {
        Ok(crate::db::DbPool::Postgres(pool)) => pool,
        Ok(_) => unreachable!("postgres:// URL returns Postgres"),
        Err(e) => {
            eprintln!("PG popularity test skipped: {e}");
            #[cfg(not(feature = "pg-tests"))]
            return;
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
        }
    };

    let ns = format!("pg-pop-{}", uuid::Uuid::now_v7());
    let other = format!("{ns}-other");
    let cat_high = format!("{ns}-z-high");
    let cat_a = format!("{ns}-a-tie");
    let cat_b = format!("{ns}-b-tie");

    let mut client = pool.get().await.unwrap();
    let tx = client.transaction().await.unwrap();
    for (id, name) in [
        (&cat_high, format!("{ns} High")),
        (&cat_a, format!("{ns} A Tie")),
        (&cat_b, format!("{ns} B Tie")),
    ] {
        tx.execute(
            "INSERT INTO categories (id, name) VALUES ($1, $2)",
            &[id, &name],
        )
        .await
        .unwrap();
    }
    // (sku suffix, category, score, tenant) — high mean 60, both ties mean
    // 30, uncategorized 0; catalog mean for the tenant is 270/7. The
    // other-tenant product sits in the high category with a huge score and
    // must not move any of this tenant's numbers.
    let products: [(&str, Option<&str>, f64, &str); 8] = [
        ("h1", Some(&cat_high), 90.0, &ns),
        ("h2", Some(&cat_high), 60.0, &ns),
        ("h3", Some(&cat_high), 30.0, &ns),
        ("a1", Some(&cat_a), 50.0, &ns),
        ("a2", Some(&cat_a), 10.0, &ns),
        ("b1", Some(&cat_b), 30.0, &ns),
        ("u1", None, 0.0, &ns),
        ("o1", Some(&cat_high), 10000.0, &other),
    ];
    for (suffix, category, score, tenant) in products {
        tx.execute(
            "INSERT INTO products (id, sku, name, price_minor, currency, category_id, \
             popularity_score, tenant_id) VALUES ($1, $2, $3, 1000, 'USD', $4, $5, $6)",
            &[
                &format!("{ns}-{suffix}"),
                &format!("{ns}-{suffix}-sku"),
                &format!("{ns} {suffix}"),
                &category,
                &score,
                &tenant,
            ],
        )
        .await
        .unwrap();
    }

    // Eight daily completed sales for h1, qty 2,4,...,16, plus the arms
    // that must not leak in: a voided sale, another tenant's sale, a
    // lower-ranked category's sale, and a renamed-SKU line whose
    // product_id snapshot still names h1 (qty 8 on the last day).
    for day in 1..=8i64 {
        let sale_id = format!("{ns}-sale-{day}");
        let created = format!("2026-01-{day:02}T09:00:00.000Z");
        tx.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, tenant_id) \
             VALUES ($1, 1000, 'USD', 1, 'completed', $2, $3)",
            &[&sale_id, &created, &ns],
        )
        .await
        .unwrap();
        tx.execute(
            "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, \
             line_position, tenant_id, product_id) \
             VALUES ($1, $2, $3, $4, 1000, 1000, 'USD', 1, $5, $6)",
            &[
                &format!("{ns}-line-{day}"),
                &sale_id,
                &format!("{ns}-h1-sku"),
                &(day * 2),
                &ns,
                &format!("{ns}-h1"),
            ],
        )
        .await
        .unwrap();
    }
    for (suffix, status, tenant, sku_suffix, product_suffix, qty) in [
        // Renamed SKU: no product carries this SKU any more; only the
        // product_id snapshot ties the line to h1.
        ("renamed", "completed", &ns, "old-sku", "h1", 8i64),
        ("voided", "voided", &ns, "h1-sku", "h1", 500),
        ("foreign", "completed", &other, "h1-sku", "h1", 500),
        ("tiecat", "completed", &ns, "a1-sku", "a1", 100),
    ] {
        let sale_id = format!("{ns}-sale-{suffix}");
        tx.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, tenant_id) \
             VALUES ($1, 1000, 'USD', 1, $2, '2026-01-08T10:00:00.000Z', $3)",
            &[&sale_id, &status, tenant],
        )
        .await
        .unwrap();
        tx.execute(
            "INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, \
             line_position, tenant_id, product_id) \
             VALUES ($1, $2, $3, $4, 1000, 1000, 'USD', 1, $5, $6)",
            &[
                &format!("{ns}-line-{suffix}"),
                &sale_id,
                &format!("{ns}-{sku_suffix}"),
                &qty,
                tenant,
                &format!("{ns}-{product_suffix}"),
            ],
        )
        .await
        .unwrap();
    }
    for (suffix, sku_suffix, event, tenant) in [
        ("s1", "h1-sku", "search", &ns),
        ("s2", "h1-sku", "search", &ns),
        ("s3", "h1-sku", "search", &ns),
        ("e1", "h1-sku", "edit", &ns),
        ("e2", "h1-sku", "edit", &ns),
        ("tie", "a1-sku", "search", &ns),
    ] {
        tx.execute(
            "INSERT INTO product_activity (id, sku, event_type, created_at, tenant_id) \
             VALUES ($1, $2, $3, '2026-01-05T09:00:00.000Z', $4)",
            &[
                &format!("{ns}-act-{suffix}"),
                &format!("{ns}-{sku_suffix}"),
                &event,
                tenant,
            ],
        )
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();
    drop(client); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    // Cached smoothing means for the trend blend (scoped settings row).
    set_setting_scoped_pg(
        &pool,
        "popularity.category_means",
        &format!(
            "{{\"{cat_high}\": {{\"sales\": 5, \"search\": 2, \"edits\": 1}}, \
             \"\": {{\"sales\": 4, \"search\": 1, \"edits\": 1}}}}"
        ),
        &ns,
    )
    .await
    .unwrap();

    let close = |a: f64, b: f64| (a - b).abs() < 1e-9;

    // ── Standings ────────────────────────────────────────────────────
    let rows = category_popularity_pg(&pool, 2, &ns).await.unwrap();
    let order: Vec<&str> = rows.iter().map(|r| r.category_id.as_str()).collect();
    assert_eq!(
        order,
        vec![cat_high.as_str(), cat_a.as_str(), cat_b.as_str(), ""],
        "mean desc, category_id asc on the 30.0 tie, uncategorized last"
    );
    let high = &rows[0];
    assert_eq!(
        high.category_name.as_deref(),
        Some(format!("{ns} High").as_str())
    );
    assert_eq!(
        high.product_count, 3,
        "other tenant's product must not count"
    );
    assert!(close(high.mean_score, 60.0), "mean {}", high.mean_score);
    assert!(
        close(high.catalog_ratio, 60.0 / (270.0 / 7.0)),
        "ratio {} against catalog mean 270/7",
        high.catalog_ratio
    );
    assert_eq!(high.top_products.len(), 2, "top_per_category caps the list");
    assert_eq!(high.top_products[0].sku, format!("{ns}-h1-sku"));
    assert_eq!(high.top_products[0].rank, 1);
    assert!(close(high.top_products[0].percentile, 1.0));
    assert_eq!(high.top_products[1].sku, format!("{ns}-h2-sku"));
    assert_eq!(high.top_products[1].rank, 2);
    assert!(
        close(high.top_products[1].percentile, 0.5),
        "middle of three sits at the 50th percentile"
    );
    let tie_a = &rows[1];
    assert!(close(tie_a.mean_score, 30.0));
    assert_eq!(tie_a.top_products.len(), 2);
    assert!(
        close(tie_a.top_products[1].percentile, 0.0),
        "last of two sits at percentile 0"
    );
    assert_eq!(rows[2].top_products.len(), 1);
    assert!(close(rows[2].top_products[0].percentile, 1.0));
    assert_eq!(rows[3].category_name, None, "uncategorized has no name");
    assert!(close(rows[3].catalog_ratio, 0.0));

    // A negative cap reads as zero top products, not a panic or a wrap.
    let capped = category_popularity_pg(&pool, -1, &ns).await.unwrap();
    assert_eq!(capped.len(), 4);
    assert!(capped.iter().all(|r| r.top_products.is_empty()));

    // Unknown tenant: empty standings and forecast, not an error.
    let nobody = format!("{ns}-nobody");
    assert!(
        category_popularity_pg(&pool, 3, &nobody)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        category_forecast_pg(&pool, "2026-01-01", "2026-01-31", "daily", 10, &nobody)
            .await
            .unwrap()
            .is_empty()
    );

    // ── Trend (top category only) ────────────────────────────────────
    let points = category_popularity_trend_pg(&pool, "2026-01-01", "2026-01-31", "daily", 1, &ns)
        .await
        .unwrap();
    assert_eq!(
        points.len(),
        8,
        "one point per day for the top category only"
    );
    assert!(points.iter().all(|p| p.category_id == cat_high));
    let day5 = points
        .iter()
        .find(|p| p.period_start == "2026-01-05")
        .unwrap();
    assert_eq!(day5.units_sold, 10);
    assert_eq!(day5.searches, 3);
    assert_eq!(day5.edits, 2, "edit events are not searches");
    assert!(day5.score.is_finite() && day5.score > 0.0);
    let day8 = points
        .iter()
        .find(|p| p.period_start == "2026-01-08")
        .unwrap();
    assert_eq!(
        day8.units_sold, 24,
        "16 by current SKU + 8 by renamed-SKU product_id snapshot; \
         voided and other-tenant sales excluded"
    );
    assert_eq!(day8.distinct_transactions, 2);

    // ── Forecast ─────────────────────────────────────────────────────
    let daily = category_forecast_pg(&pool, "2026-01-01", "2026-01-31", "daily", 1, &ns)
        .await
        .unwrap();
    assert_eq!(daily.len(), 1);
    assert_eq!(daily[0].category_id, cat_high);
    assert!(
        close(daily[0].recent_avg_units, 10.0),
        "mean of 2,4,6,8,10,12,14,24 is 10, got {}",
        daily[0].recent_avg_units
    );
    assert!(daily[0].forecast_units > 0);
    assert!(daily[0].trend_per_period > 0.0);

    // Weekly buckets are Sunday-start: Dec 28 holds Jan 1-3 (12 units),
    // Jan 4 holds Jan 4-8 (68 units).
    let weekly = category_forecast_pg(&pool, "2026-01-01", "2026-01-31", "weekly", 1, &ns)
        .await
        .unwrap();
    assert_eq!(weekly.len(), 1);
    assert!(
        close(weekly[0].recent_avg_units, 40.0),
        "weekly mean of 12 and 68 is 40, got {}",
        weekly[0].recent_avg_units
    );

    // Monthly, every category: the tie category's single 100-unit sale
    // out-forecasts the high category's 80 January units.
    let monthly = category_forecast_pg(&pool, "2026-01-01", "2026-01-31", "monthly", 10, &ns)
        .await
        .unwrap();
    assert_eq!(monthly.len(), 2, "only categories with activity forecast");
    assert_eq!(monthly[0].category_id, cat_a);
    assert_eq!(monthly[0].forecast_units, 100);
    assert_eq!(monthly[1].category_id, cat_high);
    assert_eq!(monthly[1].forecast_units, 80);

    // A malformed range bound refuses by name instead of forecasting
    // against a silently widened window.
    let err = category_forecast_pg(&pool, "2026-13-01", "2026-01-31", "daily", 1, &ns)
        .await
        .expect_err("month 13 must refuse");
    assert!(
        err.contains("invalid date"),
        "error names the defect: {err}"
    );

    drop(pool); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    let admin = admin_pool.get().await.unwrap();
    admin
        .batch_execute(&format!("DROP DATABASE IF EXISTS {db_name} WITH (FORCE);"))
        .await
        .unwrap();
}
