use super::*;
use crate::ledger::{EntryDirection, JournalLine};

fn connection() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(include_str!("../migrations/20261230_general_ledger.sql"))
        .unwrap();
    conn.execute_batch("INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency) VALUES ('cash', 'tenant-1', '1000', 'Cash', 'asset', 'IDR'), ('sales', 'tenant-1', '4000', 'Sales', 'revenue', 'IDR')").unwrap();
    conn
}

fn journal(id: &str, source_id: &str) -> Journal {
    Journal {
        id: id.into(),
        tenant_id: "tenant-1".into(),
        source_type: "sale".into(),
        source_id: source_id.into(),
        description: "Sale".into(),
        lines: vec![
            JournalLine {
                account_id: "cash".into(),
                currency: "IDR".into(),
                amount_minor: 10_000,
                direction: EntryDirection::Debit,
            },
            JournalLine {
                account_id: "sales".into(),
                currency: "IDR".into(),
                amount_minor: 10_000,
                direction: EntryDirection::Credit,
            },
        ],
    }
}

#[test]
fn posts_header_and_lines_atomically() {
    let conn = connection();
    assert_eq!(
        post_journal(&conn, &journal("journal-1", "sale-1")).unwrap(),
        PostStatus::Posted
    );
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM ledger_journals", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM ledger_lines", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        2
    );
}

#[test]
fn retry_is_idempotent() {
    let conn = connection();
    let journal = journal("journal-1", "sale-1");
    assert_eq!(post_journal(&conn, &journal).unwrap(), PostStatus::Posted);
    assert_eq!(
        post_journal(&conn, &journal).unwrap(),
        PostStatus::AlreadyPosted
    );
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM ledger_lines", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        2
    );
}

#[test]
fn different_journal_cannot_reuse_source_key() {
    let conn = connection();
    post_journal(&conn, &journal("journal-1", "sale-1")).unwrap();
    let error = post_journal(&conn, &journal("journal-2", "sale-1")).unwrap_err();
    assert!(matches!(error, LedgerStoreError::ConflictingSource { .. }));
}

#[test]
fn missing_account_leaves_database_unchanged() {
    let conn = connection();
    let mut journal = journal("journal-1", "sale-1");
    journal.lines[1].account_id = "missing".into();
    let error = post_journal(&conn, &journal).unwrap_err();
    assert!(matches!(error, LedgerStoreError::MissingAccount { .. }));
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM ledger_journals", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM ledger_lines", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}
