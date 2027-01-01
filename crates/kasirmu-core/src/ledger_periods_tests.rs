use super::*;
use crate::ledger::{EntryDirection, Journal, JournalLine};
use crate::ledger_store::{PostStatus, post_journal};

fn connection() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(include_str!("../migrations/20261230_general_ledger.sql"))
        .unwrap();
    conn.execute_batch(include_str!("../migrations/20261233_ledger_periods.sql"))
        .unwrap();
    conn.execute_batch(
        "INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency) VALUES
            ('cash', 'tenant-1', '1000', 'Cash', 'asset', 'IDR'),
            ('sales', 'tenant-1', '4000', 'Sales', 'revenue', 'IDR')",
    )
    .unwrap();
    conn
}

fn journal(id: &str) -> Journal {
    Journal {
        id: format!("sale:{id}"),
        tenant_id: "tenant-1".into(),
        source_type: "sale".into(),
        source_id: id.into(),
        description: format!("Sale {id}"),
        lines: vec![
            JournalLine {
                account_id: "cash".into(),
                currency: "IDR".into(),
                amount_minor: 1_000,
                direction: EntryDirection::Debit,
            },
            JournalLine {
                account_id: "sales".into(),
                currency: "IDR".into(),
                amount_minor: 1_000,
                direction: EntryDirection::Credit,
            },
        ],
    }
}

fn today() -> String {
    let now = chrono::Utc::now();
    now.format("%Y-%m-%d").to_string()
}

#[test]
fn closing_a_period_is_idempotent_and_lists() {
    let conn = connection();
    let day = today();
    let first = close_period(&conn, "tenant-1", "IDR", &day, &day, Some("owner")).unwrap();
    assert!(first.closed_at.is_some());
    let second = close_period(&conn, "tenant-1", "IDR", &day, &day, Some("owner")).unwrap();
    assert_eq!(first.id, second.id);
    let periods = list_periods(&conn, "tenant-1", "IDR").unwrap();
    assert_eq!(periods.len(), 1);
    assert_eq!(periods[0].closed_by.as_deref(), Some("owner"));
}

#[test]
fn closed_period_blocks_a_new_posting() {
    let conn = connection();
    let day = today();
    close_period(&conn, "tenant-1", "IDR", &day, &day, None).unwrap();
    let error = post_journal(&conn, &journal("sale-1")).unwrap_err();
    assert!(
        matches!(&error, LedgerStoreError::PeriodClosed { journal_id, .. }
            if journal_id == "sale:sale-1"),
        "unexpected error: {error:?}"
    );
    assert!(error.to_string().contains("tenant-1"));
    assert!(
        list_periods(&conn, "tenant-1", "IDR").unwrap()[0]
            .closed_at
            .is_some()
    );
}

#[test]
fn reopening_allows_posting_again() {
    let conn = connection();
    let day = today();
    close_period(&conn, "tenant-1", "IDR", &day, &day, None).unwrap();
    assert!(reopen_period(&conn, "tenant-1", "IDR", &day).unwrap());
    assert_eq!(
        post_journal(&conn, &journal("sale-1")).unwrap(),
        PostStatus::Posted
    );
    assert!(!reopen_period(&conn, "tenant-1", "IDR", &day).unwrap());
}

#[test]
fn invalid_period_range_is_refused() {
    let conn = connection();
    let error =
        close_period(&conn, "tenant-1", "IDR", "2026-02-10", "2026-02-01", None).unwrap_err();
    assert!(matches!(error, LedgerStoreError::InvalidPeriodRange { .. }));
    let error =
        close_period(&conn, "tenant-1", "IDR", "not-a-date", "2026-02-28", None).unwrap_err();
    assert!(matches!(error, LedgerStoreError::InvalidPeriodRange { .. }));
}
