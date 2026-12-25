use super::*;
use rusqlite::{Connection, params};

fn setup_in_memory_db() -> Connection {
    kasirmu_core::migrations::fresh_db()
}

fn make_store(conn: &Connection) -> Store<'_> {
    Store::new(conn)
}

fn seed_active_sale_for_void(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency)
             VALUES ('p1','COFFEE','Coffee',350,'USD');
         INSERT INTO inventory (product_id, qty, updated_at)
             VALUES ('p1', 2, '2026-12-22T11:00:00.000Z');
         INSERT INTO sales (id, user_id, status, total_minor, payment_method, currency,
                            line_count, subtotal_minor, tax_total_minor, created_at, updated_at)
             VALUES ('sale-1','u1','active',1050,'cash','USD',1,1050,0,
                     '2026-12-22T11:00:00.000Z','2026-12-22T11:00:00.000Z');
         INSERT INTO sale_lines (id, sale_id, sku, qty, unit_minor, line_minor, currency, line_position)
             VALUES ('l1','sale-1','COFFEE',3,350,1050,'USD',0);",
    )
    .unwrap();
}

/// A missing `get` row must surface as a typed not-found (exit 3), not as a
/// successful print of "not found".
fn assert_not_found(result: anyhow::Result<()>, entity: &str) {
    let error = result.expect_err("a missing row must fail");
    let cli = error
        .downcast::<CliError>()
        .expect("the not-found must stay a typed CliError");
    match &cli {
        CliError::NotFound { .. } => {}
        other => panic!("expected NotFound, got {other:?}"),
    }
    assert_eq!(cli.exit_code(), 3);
    assert!(
        cli.to_string().to_ascii_lowercase().contains(entity),
        "error must name {entity}: {cli}"
    );
}

fn seed_role(conn: &Connection, id: &str, name: &str) {
    conn.execute(
        "INSERT OR IGNORE INTO roles (id, name, description, permissions) VALUES (?1, ?2, '', '[]')",
        params![id, name],
    ).unwrap();
}

fn command_label(command: &Command) -> &'static str {
    match command {
        Command::Product(_) => "product",
        Command::Category(_) => "category",
        Command::Inventory(_) => "inventory",
        Command::Sale(_) => "sale",
        Command::Customer(_) => "customer",
        Command::User(_) => "user",
        Command::ExportCsv { .. } => "export-csv",
        Command::Backup { .. } => "backup",
        Command::Export { .. } => "export",
        Command::StockVariance(_) => "stock-variance",
        _ => "other",
    }
}

fn make_user(store: &Store<'_>) -> kasirmu_core::User {
    store
        .seed_default_roles()
        .expect("seed built-in roles for the user lane");
    store
        .create_user(
            "jdoe",
            &kasirmu_core::auth::hash_pin("4321").unwrap(),
            "John Doe",
            "role-staff",
        )
        .expect("create the fixture user")
}

fn seed_audit_rows(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO audit_log (id, user_id, action, target_type, target_id, details, outcome, created_at) VALUES
            ('aud-1', 'user-1', 'sale.create',   'sale',   'sale-1', '{\"total\":1000}', 'success', '2025-01-01T12:00:00.000Z'),
            ('aud-2', 'user-2', 'sale.void',     'sale',   'sale-2', '{}', 'success', '2025-01-01T12:05:00.000Z'),
            ('aud-3', 'user-1', 'product.create','product','prod-1', '{}', 'success', '2025-01-01T13:00:00.000Z'),
            ('aud-4', 'system', 'user.login',    'user',   'user-1', '{}', 'failure', '2025-01-01T14:00:00.000Z');",
    )
    .unwrap();
}

mod catalog;
mod db_and_guards;
mod sales_and_export;
mod users_settings_audit;
