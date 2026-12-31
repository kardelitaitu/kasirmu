use super::*;
use crate::ledger_store::list_accounts;

fn connection() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(include_str!("../migrations/20261230_general_ledger.sql"))
        .unwrap();
    conn
}

#[test]
fn seed_creates_standard_chart_and_is_idempotent() {
    let conn = connection();
    let created = seed_chart_of_accounts(&conn, "tenant-1", "idr").unwrap();
    assert_eq!(created, STANDARD_CHART.len());

    let accounts = list_accounts(&conn, "tenant-1", "IDR").unwrap();
    assert_eq!(accounts.len(), STANDARD_CHART.len());
    assert_eq!(accounts[0].code, "1000");
    assert_eq!(accounts[0].account_type, AccountType::Asset);
    assert!(accounts.iter().all(|account| account.active));
    assert_eq!(accounts[11].code, "4000");
    assert_eq!(accounts[11].account_type, AccountType::Revenue);
    assert_eq!(accounts[13].code, "5000");
    assert_eq!(accounts[13].account_type, AccountType::CostOfGoodsSold);

    let again = seed_chart_of_accounts(&conn, " tenant-1 ", " IDR ").unwrap();
    assert_eq!(again, 0);
    assert_eq!(
        list_accounts(&conn, "tenant-1", "IDR").unwrap().len(),
        STANDARD_CHART.len()
    );
}

#[test]
fn seed_preserves_existing_accounts_and_isolates_scopes() {
    let conn = connection();
    conn.execute_batch(
        "INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency, active)
         VALUES ('custom-cash', 'tenant-1', '1000', 'Petty Cash', 'asset', 'IDR', 0)",
    )
    .unwrap();

    let created = seed_chart_of_accounts(&conn, "tenant-1", "IDR").unwrap();
    assert_eq!(created, STANDARD_CHART.len() - 1);

    let accounts = list_accounts(&conn, "tenant-1", "IDR").unwrap();
    let cash = accounts
        .iter()
        .find(|account| account.code == "1000")
        .unwrap();
    assert_eq!(cash.id, "custom-cash");
    assert_eq!(cash.name, "Petty Cash");
    assert!(
        !cash.active,
        "a re-seed must not reactivate an operator's account"
    );

    assert_eq!(
        seed_chart_of_accounts(&conn, "tenant-2", "IDR").unwrap(),
        STANDARD_CHART.len()
    );
    assert!(
        matches!(
            seed_chart_of_accounts(&conn, "tenant-1", "USD"),
            Err(LedgerStoreError::ConflictingAccountCurrency { .. })
        ),
        "a tenant chart uses one code set, so a second currency must not silently skip"
    );
    assert_eq!(
        list_accounts(&conn, "tenant-2", "IDR").unwrap().len(),
        STANDARD_CHART.len()
    );
    assert_eq!(
        list_accounts(&conn, "tenant-1", "IDR").unwrap().len(),
        STANDARD_CHART.len()
    );
    assert_eq!(
        list_accounts(&conn, "tenant-1", "USD").unwrap().len(),
        0,
        "a refused second-currency seed must write nothing"
    );
    assert_eq!(list_accounts(&conn, "tenant-3", "IDR").unwrap().len(), 0);
    assert!(seed_chart_of_accounts(&conn, "  ", "IDR").is_err());
    assert!(seed_chart_of_accounts(&conn, "tenant-1", " ").is_err());
}
