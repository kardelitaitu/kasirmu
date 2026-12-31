use super::*;
use crate::migrations;
use rusqlite::Connection;

fn connection() -> Connection {
    let conn = migrations::fresh_db();
    conn.execute_batch(include_str!("../migrations/20261230_general_ledger.sql"))
        .unwrap();
    conn.execute_batch(
        "INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency) VALUES
            ('cash', 'tenant-1', '1000', 'Cash', 'asset', 'USD'),
            ('sales', 'tenant-1', '4000', 'Sales', 'revenue', 'USD'),
            ('other-cash', 'tenant-2', '1000', 'Other cash', 'asset', 'USD');",
    )
    .unwrap();
    conn
}

fn mapping(key: LedgerMappingKey, account_id: &str) -> LedgerAccountMapping {
    LedgerAccountMapping {
        id: format!("map-{account_id}"),
        tenant_id: "tenant-1".into(),
        currency: "usd".into(),
        key,
        account_id: account_id.into(),
        active: true,
    }
}

#[test]
fn upsert_normalizes_and_resolves_tender_mapping() {
    let conn = connection();
    upsert_ledger_account_mapping(
        &conn,
        &mapping(LedgerMappingKey::Tender(" CASH ".into()), "cash"),
    )
    .unwrap();
    let tx = conn.unchecked_transaction().unwrap();
    assert_eq!(
        resolve_ledger_account_mapping(
            &tx,
            "tenant-1",
            "USD",
            &LedgerMappingKey::Tender("cash".into())
        )
        .unwrap(),
        "cash"
    );
    tx.commit().unwrap();
    let stored: (String, String, String) = conn
        .query_row(
            "SELECT currency, purpose, method FROM ledger_account_mappings",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(stored, ("USD".into(), "tender".into(), "cash".into()));
}

#[test]
fn resolver_fails_closed_for_missing_inactive_and_cross_tenant_accounts() {
    let conn = connection();
    upsert_ledger_account_mapping(&conn, &mapping(LedgerMappingKey::Revenue, "sales")).unwrap();
    let tx = conn.unchecked_transaction().unwrap();
    assert!(matches!(
        resolve_ledger_account_mapping(&tx, "tenant-2", "USD", &LedgerMappingKey::Revenue),
        Err(LedgerMappingError::Missing { .. })
    ));
    tx.commit().unwrap();

    conn.execute(
        "UPDATE ledger_accounts SET active = 0 WHERE id = 'sales'",
        [],
    )
    .unwrap();
    let tx = conn.unchecked_transaction().unwrap();
    assert!(matches!(
        resolve_ledger_account_mapping(&tx, "tenant-1", "USD", &LedgerMappingKey::Revenue),
        Err(LedgerMappingError::Missing { .. })
    ));
    tx.commit().unwrap();

    let error = upsert_ledger_account_mapping(
        &conn,
        &mapping(LedgerMappingKey::Tender("cash".into()), "other-cash"),
    )
    .unwrap_err();
    assert!(matches!(error, LedgerMappingError::AccountMismatch { .. }));
}

#[test]
fn list_update_and_deactivate_mapping_lifecycle() {
    let conn = connection();
    upsert_ledger_account_mapping(&conn, &mapping(LedgerMappingKey::Revenue, "sales")).unwrap();
    let mut replacement = mapping(LedgerMappingKey::Revenue, "cash");
    replacement.id = "map-revenue-cash".into();
    upsert_ledger_account_mapping(&conn, &replacement).unwrap();

    let rows = list_ledger_account_mappings(&conn, " tenant-1 ", " usd ").unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].account_id, "cash");
    assert!(rows[0].active);

    assert!(
        set_ledger_account_mapping_active(
            &conn,
            "tenant-1",
            "USD",
            &LedgerMappingKey::Revenue,
            false,
        )
        .unwrap()
    );
    let rows = list_ledger_account_mappings(&conn, "tenant-1", "USD").unwrap();
    assert!(!rows[0].active);
    let tx = conn.unchecked_transaction().unwrap();
    assert!(matches!(
        resolve_ledger_account_mapping(&tx, "tenant-1", "USD", &LedgerMappingKey::Revenue),
        Err(LedgerMappingError::Missing { .. })
    ));
    tx.commit().unwrap();
    assert!(
        !set_ledger_account_mapping_active(
            &conn,
            "tenant-1",
            "USD",
            &LedgerMappingKey::Tender("cash".into()),
            false,
        )
        .unwrap()
    );
}

#[test]
fn mapping_management_rejects_blank_scope_and_isolates_tenant_currency() {
    let conn = connection();
    assert_eq!(
        list_ledger_account_mappings(&conn, "  ", "USD").unwrap_err(),
        LedgerMappingError::EmptyField { field: "tenant_id" }
    );
    assert_eq!(
        list_ledger_account_mappings(&conn, "tenant-1", "  ").unwrap_err(),
        LedgerMappingError::EmptyField { field: "currency" }
    );
    upsert_ledger_account_mapping(&conn, &mapping(LedgerMappingKey::Revenue, "sales")).unwrap();
    assert!(
        list_ledger_account_mappings(&conn, "tenant-2", "USD")
            .unwrap()
            .is_empty()
    );
    assert!(
        list_ledger_account_mappings(&conn, "tenant-1", "EUR")
            .unwrap()
            .is_empty()
    );
    assert!(
        !set_ledger_account_mapping_active(
            &conn,
            "tenant-2",
            "USD",
            &LedgerMappingKey::Revenue,
            false,
        )
        .unwrap()
    );
}

#[test]
fn invalid_mapping_does_not_write_a_row() {
    let conn = connection();
    let error = upsert_ledger_account_mapping(
        &conn,
        &mapping(LedgerMappingKey::Tender("   ".into()), "cash"),
    )
    .unwrap_err();
    assert_eq!(error, LedgerMappingError::EmptyTenderMethod);
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM ledger_account_mappings", [], |row| {
            row.get::<_, i64>(0)
        })
        .unwrap(),
        0
    );
}
