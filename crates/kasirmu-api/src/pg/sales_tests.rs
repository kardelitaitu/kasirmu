//! `pg::sales` tests that need no live database.
//!
//! PgError::Validation paths run BEFORE the pool is touched, so a lazily-built
//! pool pointed at an unreachable port is enough to prove the server refuses a
//! payload the local ledger also refuses. The connection-dependent tests live in
//! `crates/kasirmu-api/src/pg_tests.rs`.

use kasirmu_core::{Currency, Money, Sale, SaleLine, SaleStatus};

use super::*;

/// A lazily-built pool: nothing connects until `get()`, which the validation
/// paths must never reach.
async fn unreachable_pool() -> Pool {
    use deadpool_postgres::Manager;
    use std::str::FromStr;
    let config = tokio_postgres::Config::from_str("postgres://nobody@127.0.0.1:1/none")
        .expect("valid postgres URL");
    let manager = Manager::new(config, tokio_postgres::NoTls);
    deadpool_postgres::Pool::builder(manager)
        .max_size(1)
        .build()
        .expect("pool build")
}

fn idr_money(minor: i64) -> Money {
    Money {
        minor_units: minor,
        currency: "IDR".parse::<Currency>().unwrap(),
    }
}

fn sale_with_charges(tip_minor: i64, service_charge_minor: i64) -> Sale {
    let line_id = uuid::Uuid::now_v7().to_string();
    let sale_id = uuid::Uuid::now_v7().to_string();
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    Sale {
        id: sale_id.clone(),
        total: idr_money(10_000),
        currency: "IDR".parse::<Currency>().unwrap(),
        line_count: 1,
        status: SaleStatus::Completed,
        payment_method: Some("cash".into()),
        tendered_minor: Some(10_000),
        discount_percent: 0,
        discount_label: None,
        user_id: None,
        created_at: now.clone(),
        updated_at: now,
        subtotal: idr_money(10_000),
        tax_total: idr_money(0),
        customer_id: None,
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor,
        service_charge_minor,
        version: 1,
        lines: vec![SaleLine {
            id: line_id,
            sale_id,
            sku: "COFFEE".into(),
            qty: 1,
            unit_price: idr_money(10_000),
            line_total: idr_money(10_000),
            line_position: 1,
            tax_amount: idr_money(0),
            tax_rate_id: None,
            tax_breakdown_json: None,
            serial_number: None,
            course: None,
            modifiers_json: None,
        }],
    }
}

/// NEGATIVE-CHARGE-UNDERCHARGE-01, cloud half. The local ledger refuses a
/// negative tip/service charge outright (`validate_sale_charges`, shared by
/// every settlement door since round 29); the Postgres writer used to accept
/// them and store a total the store had never charged. A signed-off direct
/// client could therefore book an underpaid sale that no local door would
/// produce, and reconciliation would trust it.
#[tokio::test]
async fn a_negative_tip_is_refused_before_the_pool_is_touched() {
    let pool = unreachable_pool().await;
    let sale = sale_with_charges(-500, 0);

    match create_sale(&pool, "tenant-test", &sale).await {
        Err(PgError::Validation(message)) => {
            assert!(
                message.to_lowercase().contains("tip"),
                "the refusal must name the tip, got: {message}"
            );
        }
        Err(other) => panic!("expected a validation refusal, got: {other:?}"),
        Ok(()) => panic!("a negative tip must never be written to the cloud ledger"),
    }
}

/// Same rule, same door: a negative service charge is a discount the cashier
/// never granted.
#[tokio::test]
async fn a_negative_service_charge_is_refused_before_the_pool_is_touched() {
    let pool = unreachable_pool().await;
    let sale = sale_with_charges(0, -300);

    match create_sale(&pool, "tenant-test", &sale).await {
        Err(PgError::Validation(message)) => {
            assert!(
                message.to_lowercase().contains("service"),
                "the refusal must name the service charge, got: {message}"
            );
        }
        Err(other) => panic!("expected a validation refusal, got: {other:?}"),
        Ok(()) => panic!("a negative service charge must never reach the cloud ledger"),
    }
}
