use super::*;
use crate::ledger::{EntryDirection, Journal, JournalLine};
use crate::ledger_store::post_journal;

fn connection() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(include_str!("../migrations/20261230_general_ledger.sql"))
        .unwrap();
    conn.execute_batch(
        "INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency) VALUES
            ('cash', 'tenant-1', '1000', 'Cash', 'asset', 'IDR'),
            ('sales', 'tenant-1', '4000', 'Sales', 'revenue', 'IDR')",
    )
    .unwrap();
    conn
}

fn journal() -> Journal {
    Journal {
        id: "sale:sale-1".into(),
        tenant_id: "tenant-1".into(),
        source_type: "sale".into(),
        source_id: "sale-1".into(),
        description: "Sale sale-1".into(),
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

#[test]
fn reversal_posts_mirrored_journal_once() {
    let conn = connection();
    post_journal(&conn, &journal()).unwrap();
    assert_eq!(
        reverse_journal(&conn, "sale:sale-1", Some("wrong tender")).unwrap(),
        PostStatus::Posted
    );
    assert_eq!(
        reverse_journal(&conn, "sale:sale-1", Some("wrong tender")).unwrap(),
        PostStatus::AlreadyPosted
    );
    let detail = journal_detail(&conn, "reversal:sale:sale-1")
        .unwrap()
        .expect("reversal exists");
    assert_eq!(detail.source_type, "reversal");
    assert_eq!(detail.source_id, "sale:sale-1");
    assert!(detail.description.contains("wrong tender"));
    assert!(detail.lines.iter().any(|line| line.account_id == "cash"
        && line.direction == EntryDirection::Credit
        && line.amount_minor == 1_000));
}

#[test]
fn reversal_of_a_reversal_is_refused() {
    let conn = connection();
    post_journal(&conn, &journal()).unwrap();
    reverse_journal(&conn, "sale:sale-1", None).unwrap();
    let error = reverse_journal(&conn, "reversal:sale:sale-1", None).unwrap_err();
    assert!(matches!(
        error,
        LedgerStoreError::ReversalOfReversal { journal_id } if journal_id == "reversal:sale:sale-1"
    ));
}

#[test]
fn journal_detail_resolves_account_codes() {
    let conn = connection();
    post_journal(&conn, &journal()).unwrap();
    let detail = journal_detail(&conn, "sale:sale-1").unwrap().unwrap();
    assert_eq!(detail.currency, "IDR");
    assert_eq!(detail.lines.len(), 2);
    assert_eq!(detail.lines[0].account_code, "1000");
    assert_eq!(detail.lines[0].account_name, "Cash");
    assert_eq!(detail.lines[1].account_code, "4000");
}

#[test]
fn unknown_journal_detail_is_none() {
    let conn = connection();
    assert!(journal_detail(&conn, "missing").unwrap().is_none());
}
