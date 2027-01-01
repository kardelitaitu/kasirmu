use super::*;
use crate::ledger::{
    EntryDirection, JournalLine, RefundJournalParams, SaleJournalParams, SaleTender,
};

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
fn post_sale_journal_from_payments_in_tx_loads_sale_and_tenders() {
    let conn = connection();
    conn.execute_batch(
        "CREATE TABLE sales (id TEXT PRIMARY KEY, tenant_id TEXT NOT NULL, total_minor INTEGER NOT NULL, currency TEXT NOT NULL);
         CREATE TABLE payments (id TEXT PRIMARY KEY, sale_id TEXT NOT NULL, method TEXT NOT NULL, amount_minor INTEGER NOT NULL, currency TEXT NOT NULL);
         INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency) VALUES ('card', 'tenant-1', '1100', 'Card', 'asset', 'IDR');
         INSERT INTO sales (id, tenant_id, total_minor, currency) VALUES ('sale-payments', 'tenant-1', 1000, 'IDR');
         INSERT INTO payments (id, sale_id, method, amount_minor, currency) VALUES ('p1', 'sale-payments', 'cash', 600, 'IDR'), ('p2', 'sale-payments', 'card', 400, 'IDR');"
    )
    .unwrap();
    let tx = conn.unchecked_transaction().unwrap();
    let accounts = std::collections::BTreeMap::from([
        ("cash".into(), "cash".into()),
        ("card".into(), "card".into()),
    ]);
    let status =
        post_sale_journal_from_payments_in_tx(&tx, "sale-payments", "sales", &accounts).unwrap();
    assert_eq!(status, PostStatus::Posted);
    tx.commit().unwrap();
    assert_eq!(
        conn.query_row(
            "SELECT COUNT(*) FROM ledger_lines WHERE direction = 'debit'",
            [],
            |row| row.get::<_, i64>(0)
        )
        .unwrap(),
        2
    );
    assert_eq!(
        conn.query_row(
            "SELECT SUM(amount_minor) FROM ledger_lines WHERE direction = 'debit'",
            [],
            |row| row.get::<_, i64>(0)
        )
        .unwrap(),
        1000
    );
}

#[test]
fn post_sale_journal_from_payments_rejects_missing_mapping_atomically() {
    let conn = connection();
    conn.execute_batch(
        "CREATE TABLE sales (id TEXT PRIMARY KEY, tenant_id TEXT NOT NULL, total_minor INTEGER NOT NULL, currency TEXT NOT NULL);
         CREATE TABLE payments (id TEXT PRIMARY KEY, sale_id TEXT NOT NULL, method TEXT NOT NULL, amount_minor INTEGER NOT NULL, currency TEXT NOT NULL);
         INSERT INTO sales (id, tenant_id, total_minor, currency) VALUES ('sale-missing-map', 'tenant-1', 1000, 'IDR');
         INSERT INTO payments (id, sale_id, method, amount_minor, currency) VALUES ('p1', 'sale-missing-map', 'cash', 1000, 'IDR');"
    )
    .unwrap();
    let tx = conn.unchecked_transaction().unwrap();
    let error = post_sale_journal_from_payments_in_tx(
        &tx,
        "sale-missing-map",
        "sales",
        &std::collections::BTreeMap::new(),
    )
    .unwrap_err();
    assert!(
        matches!(error, LedgerStoreError::InvalidJournal(LedgerError::MissingTenderAccount { method }) if method == "cash")
    );
    drop(tx);
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM ledger_journals", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM ledger_lines", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn post_sale_journal_from_payments_rejects_currency_mismatch_atomically() {
    let conn = connection();
    conn.execute_batch(
        "CREATE TABLE sales (id TEXT PRIMARY KEY, tenant_id TEXT NOT NULL, total_minor INTEGER NOT NULL, currency TEXT NOT NULL);
         CREATE TABLE payments (id TEXT PRIMARY KEY, sale_id TEXT NOT NULL, method TEXT NOT NULL, amount_minor INTEGER NOT NULL, currency TEXT NOT NULL);
         INSERT INTO sales (id, tenant_id, total_minor, currency) VALUES ('sale-currency', 'tenant-1', 1000, 'IDR');
         INSERT INTO payments (id, sale_id, method, amount_minor, currency) VALUES ('p1', 'sale-currency', 'cash', 1000, 'USD');"
    )
    .unwrap();
    let tx = conn.unchecked_transaction().unwrap();
    let error = post_sale_journal_from_payments_in_tx(
        &tx,
        "sale-currency",
        "sales",
        &std::collections::BTreeMap::from([("cash".into(), "cash".into())]),
    )
    .unwrap_err();
    assert!(
        matches!(error, LedgerStoreError::InvalidJournal(LedgerError::TenderCurrencyMismatch { currency, expected }) if currency == "USD" && expected == "IDR")
    );
    drop(tx);
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM ledger_journals", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn post_sale_journal_in_tx_composes_builder_and_caller_transaction() {
    let conn = connection();
    let tx = conn.unchecked_transaction().unwrap();
    let tenders = vec![SaleTender {
        method: " CASH ".into(),
        amount_minor: 1_000,
    }];
    let accounts = std::collections::BTreeMap::from([("cash".into(), "cash".into())]);
    let status = post_sale_journal_in_tx(
        &tx,
        SaleJournalParams {
            tenant_id: "tenant-1",
            sale_id: "sale-posted",
            currency: "IDR",
            sale_total_minor: 1_000,
            tenders: &tenders,
            revenue_account_id: "sales",
            tender_accounts: &accounts,
        },
    )
    .unwrap();
    assert_eq!(status, PostStatus::Posted);
    tx.commit().unwrap();
    assert_eq!(
        conn.query_row(
            "SELECT source_type, source_id FROM ledger_journals",
            [],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        )
        .unwrap(),
        ("sale".to_owned(), "sale-posted".to_owned())
    );
    assert_eq!(conn.query_row("SELECT account_id, direction, amount_minor FROM ledger_lines WHERE direction = 'debit'", [], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?))).unwrap(), ("cash".to_owned(), "debit".to_owned(), 1_000));
}

#[test]
fn post_refund_journal_in_tx_composes_builder_and_caller_transaction() {
    let conn = connection();
    let tx = conn.unchecked_transaction().unwrap();
    let tenders = vec![SaleTender {
        method: "cash".into(),
        amount_minor: 1_000,
    }];
    let accounts = std::collections::BTreeMap::from([("cash".into(), "cash".into())]);
    let status = post_refund_journal_in_tx(
        &tx,
        RefundJournalParams {
            tenant_id: "tenant-1",
            refund_id: "refund-1",
            sale_id: "sale-1",
            currency: "IDR",
            refund_total_minor: 1_000,
            tenders: &tenders,
            returns_account_id: "sales",
            tender_accounts: &accounts,
        },
    )
    .unwrap();
    assert_eq!(status, PostStatus::Posted);
    tx.commit().unwrap();
    assert_eq!(
        conn.query_row(
            "SELECT source_type, source_id FROM ledger_journals",
            [],
            |row| { Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)) }
        )
        .unwrap(),
        ("refund".to_owned(), "refund-1".to_owned())
    );
    assert_eq!(
        conn.query_row("SELECT account_id, direction, amount_minor FROM ledger_lines WHERE direction = 'credit'", [], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, i64>(2)?))
        })
        .unwrap(),
        ("cash".to_owned(), "credit".to_owned(), 1_000)
    );
}

#[test]
fn post_journal_in_tx_commits_with_caller_transaction() {
    let conn = connection();
    let tx = conn.unchecked_transaction().unwrap();

    post_journal_in_tx(&tx, &journal("journal-in-tx", "sale-in-tx")).unwrap();
    tx.commit().unwrap();

    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM ledger_journals", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM ledger_lines", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        2
    );
}

#[test]
fn lists_accounts_with_scope_order_and_lifecycle_fidelity() {
    let conn = connection();
    let parent = Account {
        id: "expenses".into(),
        tenant_id: "tenant-1".into(),
        code: "5000".into(),
        name: "Operating expenses".into(),
        account_type: crate::ledger::AccountType::Expense,
        currency: "IDR".into(),
        parent_id: None,
        active: false,
    };
    create_account(&conn, &parent).unwrap();
    let child = Account {
        id: "rent".into(),
        tenant_id: "tenant-1".into(),
        code: "5100".into(),
        name: "Rent expense".into(),
        account_type: crate::ledger::AccountType::Expense,
        currency: "IDR".into(),
        parent_id: Some(parent.id.clone()),
        active: true,
    };
    create_account(&conn, &child).unwrap();
    conn.execute(
        "INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency) VALUES ('foreign', 'tenant-2', '0001', 'Foreign', 'asset', 'IDR')",
        [],
    )
    .unwrap();

    let rows = list_accounts(&conn, "tenant-1", "IDR").unwrap();
    assert_eq!(
        rows.iter()
            .map(|account| account.id.as_str())
            .collect::<Vec<_>>(),
        ["cash", "sales", "expenses", "rent"]
    );
    assert_eq!(rows[2], parent);
    assert_eq!(rows[3], child);
    assert!(!rows[2].active);
    assert!(
        list_accounts(&conn, "tenant-2", "IDR")
            .unwrap()
            .iter()
            .all(|account| account.id == "foreign")
    );
    assert_eq!(list_accounts(&conn, "tenant-1", "USD").unwrap(), []);
}

#[test]
fn account_balances_use_normal_direction_and_include_zero_accounts() {
    let conn = connection();
    let accounts = [
        Account {
            id: "payable".into(),
            tenant_id: "tenant-1".into(),
            code: "2000".into(),
            name: "Payables".into(),
            account_type: crate::ledger::AccountType::Liability,
            currency: "IDR".into(),
            parent_id: None,
            active: true,
        },
        Account {
            id: "equity".into(),
            tenant_id: "tenant-1".into(),
            code: "3000".into(),
            name: "Owner equity".into(),
            account_type: crate::ledger::AccountType::Equity,
            currency: "IDR".into(),
            parent_id: None,
            active: true,
        },
        Account {
            id: "rent".into(),
            tenant_id: "tenant-1".into(),
            code: "6000".into(),
            name: "Rent expense".into(),
            account_type: crate::ledger::AccountType::Expense,
            currency: "IDR".into(),
            parent_id: None,
            active: true,
        },
    ];
    for account in &accounts {
        create_account(&conn, account).unwrap();
    }
    let mut expense = journal("journal-1", "expense-1");
    expense.lines[0].account_id = "rent".into();
    expense.lines[0].amount_minor = 700;
    expense.lines[1].account_id = "payable".into();
    expense.lines[1].amount_minor = 700;
    post_journal(&conn, &expense).unwrap();

    let rows = account_balances(&conn, "tenant-1", "IDR").unwrap();
    assert_eq!(
        rows,
        vec![
            AccountBalanceRow {
                account_id: "cash".into(),
                account_code: "1000".into(),
                account_name: "Cash".into(),
                account_type: crate::ledger::AccountType::Asset,
                currency: "IDR".into(),
                balance_minor: 0,
            },
            AccountBalanceRow {
                account_id: "payable".into(),
                account_code: "2000".into(),
                account_name: "Payables".into(),
                account_type: crate::ledger::AccountType::Liability,
                currency: "IDR".into(),
                balance_minor: 700,
            },
            AccountBalanceRow {
                account_id: "equity".into(),
                account_code: "3000".into(),
                account_name: "Owner equity".into(),
                account_type: crate::ledger::AccountType::Equity,
                currency: "IDR".into(),
                balance_minor: 0,
            },
            AccountBalanceRow {
                account_id: "sales".into(),
                account_code: "4000".into(),
                account_name: "Sales".into(),
                account_type: crate::ledger::AccountType::Revenue,
                currency: "IDR".into(),
                balance_minor: 0,
            },
            AccountBalanceRow {
                account_id: "rent".into(),
                account_code: "6000".into(),
                account_name: "Rent expense".into(),
                account_type: crate::ledger::AccountType::Expense,
                currency: "IDR".into(),
                balance_minor: 700,
            },
        ]
    );
    assert_eq!(account_balances(&conn, "tenant-2", "IDR").unwrap(), []);
    assert_eq!(account_balances(&conn, "tenant-1", "USD").unwrap(), []);
}

#[test]
fn account_balances_does_not_duplicate_zero_accounts() {
    let conn = connection();
    post_journal(&conn, &journal("balance-1", "balance-1")).unwrap();
    post_journal(&conn, &journal("balance-2", "balance-2")).unwrap();

    let rows = account_balances(&conn, "tenant-1", "IDR").unwrap();
    assert_eq!(
        rows.iter().filter(|row| row.account_id == "cash").count(),
        1
    );
    assert_eq!(
        rows.iter().filter(|row| row.account_id == "sales").count(),
        1
    );
}

#[test]
fn account_balances_rejects_balance_overflow() {
    let conn = connection();
    let second_cash = Account {
        id: "cash-2".into(),
        tenant_id: "tenant-1".into(),
        code: "1001".into(),
        name: "Second cash".into(),
        account_type: crate::ledger::AccountType::Asset,
        currency: "IDR".into(),
        parent_id: None,
        active: true,
    };
    create_account(&conn, &second_cash).unwrap();

    let mut first = journal("balance-max-1", "balance-max-1");
    first.lines[0].amount_minor = i64::MAX;
    first.lines[1].amount_minor = i64::MAX;
    post_journal(&conn, &first).unwrap();

    let mut second = journal("balance-max-2", "balance-max-2");
    second.lines[0].account_id = "cash".into();
    second.lines[0].amount_minor = i64::MAX;
    second.lines[1].account_id = "cash-2".into();
    second.lines[1].direction = EntryDirection::Credit;
    second.lines[1].amount_minor = i64::MAX;
    post_journal(&conn, &second).unwrap();

    let error = account_balances(&conn, "tenant-1", "IDR").unwrap_err();
    assert!(matches!(
        error,
        LedgerStoreError::ReportOverflow { report, field }
            if report == "account_balances" && field == "balance_minor"
    ));
}

#[test]
fn income_statement_scopes_period_and_computes_net_income() {
    let conn = connection();
    let cogs = Account {
        id: "cogs".into(),
        tenant_id: "tenant-1".into(),
        code: "5000".into(),
        name: "Cost of goods sold".into(),
        account_type: crate::ledger::AccountType::CostOfGoodsSold,
        currency: "IDR".into(),
        parent_id: None,
        active: true,
    };
    let expense = Account {
        id: "rent".into(),
        tenant_id: "tenant-1".into(),
        code: "6000".into(),
        name: "Rent expense".into(),
        account_type: crate::ledger::AccountType::Expense,
        currency: "IDR".into(),
        parent_id: None,
        active: true,
    };
    create_account(&conn, &cogs).unwrap();
    create_account(&conn, &expense).unwrap();

    let sale = journal("sale-journal", "sale-1");
    post_journal(&conn, &sale).unwrap();
    let mut cogs_journal = journal("cogs-journal", "cogs-1");
    cogs_journal.lines[0].account_id = "cogs".into();
    cogs_journal.lines[0].amount_minor = 400;
    cogs_journal.lines[1].account_id = "cash".into();
    cogs_journal.lines[1].amount_minor = 400;
    post_journal(&conn, &cogs_journal).unwrap();
    let mut expense_journal = journal("expense-journal", "expense-1");
    expense_journal.lines[0].account_id = "rent".into();
    expense_journal.lines[0].amount_minor = 100;
    expense_journal.lines[1].account_id = "cash".into();
    expense_journal.lines[1].amount_minor = 100;
    post_journal(&conn, &expense_journal).unwrap();
    conn.execute(
        "UPDATE ledger_journals SET posted_at = CASE id WHEN 'sale-journal' THEN '2026-01-15T00:00:00Z' WHEN 'cogs-journal' THEN '2026-01-20T00:00:00Z' ELSE '2026-02-01T00:00:00Z' END",
        [],
    ).unwrap();

    let statement = income_statement(
        &conn,
        "tenant-1",
        "IDR",
        "2026-01-01T00:00:00Z",
        "2026-02-01T00:00:00Z",
    )
    .unwrap();
    assert_eq!(
        statement.rows,
        vec![
            IncomeStatementRow {
                account_id: "sales".into(),
                account_code: "4000".into(),
                account_name: "Sales".into(),
                account_type: crate::ledger::AccountType::Revenue,
                currency: "IDR".into(),
                balance_minor: 10_000
            },
            IncomeStatementRow {
                account_id: "cogs".into(),
                account_code: "5000".into(),
                account_name: "Cost of goods sold".into(),
                account_type: crate::ledger::AccountType::CostOfGoodsSold,
                currency: "IDR".into(),
                balance_minor: 400
            },
        ]
    );
    assert_eq!(statement.total_revenue_minor, 10_000);
    assert_eq!(statement.total_cost_of_goods_sold_minor, 400);
    assert_eq!(statement.total_expense_minor, 0);
    assert_eq!(statement.net_income_minor, 9_600);

    let full_year = income_statement(
        &conn,
        "tenant-1",
        "IDR",
        "2026-01-01T00:00:00Z",
        "2027-01-01T00:00:00Z",
    )
    .unwrap();
    assert_eq!(full_year.total_expense_minor, 100);
    assert_eq!(full_year.net_income_minor, 9_500);
    assert_eq!(
        income_statement(
            &conn,
            "tenant-2",
            "IDR",
            "2026-01-01T00:00:00Z",
            "2027-01-01T00:00:00Z"
        )
        .unwrap()
        .rows,
        []
    );
}

#[test]
fn income_statement_rejects_total_overflow() {
    let conn = connection();
    let second_revenue = Account {
        id: "sales-2".into(),
        tenant_id: "tenant-1".into(),
        code: "4001".into(),
        name: "Second sales".into(),
        account_type: crate::ledger::AccountType::Revenue,
        currency: "IDR".into(),
        parent_id: None,
        active: true,
    };
    create_account(&conn, &second_revenue).unwrap();

    let mut first = journal("max-sale-1", "max-sale-1");
    first.lines[0].amount_minor = i64::MAX;
    first.lines[1].amount_minor = i64::MAX;
    post_journal(&conn, &first).unwrap();

    let mut second = journal("max-sale-2", "max-sale-2");
    second.lines[0].account_id = "sales-2".into();
    second.lines[0].direction = EntryDirection::Credit;
    second.lines[0].amount_minor = i64::MAX;
    second.lines[1].account_id = "cash".into();
    second.lines[1].direction = EntryDirection::Debit;
    second.lines[1].amount_minor = i64::MAX;
    post_journal(&conn, &second).unwrap();

    let error = income_statement(&conn, "tenant-1", "IDR", "", "9999-12-31T00:00:00Z").unwrap_err();
    assert!(matches!(
        error,
        LedgerStoreError::ReportOverflow { report, field }
            if report == "income_statement" && field == "total_revenue_minor"
    ));
}

#[test]
fn balance_sheet_rejects_account_balance_overflow() {
    let conn = connection();
    let mut first = journal("sheet-max-1", "sheet-max-1");
    first.lines[0].amount_minor = i64::MAX;
    first.lines[1].amount_minor = i64::MAX;
    post_journal(&conn, &first).unwrap();

    let mut second = journal("sheet-max-2", "sheet-max-2");
    second.lines[0].amount_minor = i64::MAX;
    second.lines[1].amount_minor = i64::MAX;
    post_journal(&conn, &second).unwrap();

    let error = balance_sheet(&conn, "tenant-1", "IDR", "9999-12-31T00:00:00Z").unwrap_err();
    assert!(matches!(
        error,
        LedgerStoreError::ReportOverflow { report, field }
            if report == "balance_sheet" && field == "account_balance_minor"
    ));
}

#[test]
fn balance_sheet_scopes_as_of_date_and_balances_equation() {
    let conn = connection();
    let payable = Account {
        id: "payable".into(),
        tenant_id: "tenant-1".into(),
        code: "2000".into(),
        name: "Payables".into(),
        account_type: crate::ledger::AccountType::Liability,
        currency: "IDR".into(),
        parent_id: None,
        active: true,
    };
    let equity = Account {
        id: "equity".into(),
        tenant_id: "tenant-1".into(),
        code: "3000".into(),
        name: "Owner equity".into(),
        account_type: crate::ledger::AccountType::Equity,
        currency: "IDR".into(),
        parent_id: None,
        active: true,
    };
    create_account(&conn, &payable).unwrap();
    create_account(&conn, &equity).unwrap();

    let sale = journal("sale-journal", "sale-1");
    post_journal(&conn, &sale).unwrap();
    let mut funding = journal("funding-journal", "funding-1");
    funding.lines[0].account_id = "cash".into();
    funding.lines[0].amount_minor = 2_000;
    funding.lines[1].account_id = "equity".into();
    funding.lines[1].amount_minor = 2_000;
    post_journal(&conn, &funding).unwrap();
    let mut purchase = journal("purchase-journal", "purchase-1");
    purchase.lines[0].account_id = "cash".into();
    purchase.lines[0].amount_minor = 500;
    purchase.lines[1].account_id = "payable".into();
    purchase.lines[1].amount_minor = 500;
    post_journal(&conn, &purchase).unwrap();
    conn.execute(
        "UPDATE ledger_journals SET posted_at = CASE id WHEN 'sale-journal' THEN '2026-01-15T00:00:00Z' WHEN 'funding-journal' THEN '2026-01-20T00:00:00Z' ELSE '2026-02-01T00:00:00Z' END",
        [],
    ).unwrap();

    let before_purchase = balance_sheet(&conn, "tenant-1", "IDR", "2026-02-01T00:00:00Z").unwrap();
    assert_eq!(before_purchase.total_assets_minor, 12_000);
    assert_eq!(before_purchase.total_liabilities_minor, 0);
    assert_eq!(before_purchase.total_equity_minor, 2_000);
    assert_eq!(before_purchase.current_net_income_minor, 10_000);
    assert_eq!(before_purchase.total_liabilities_and_equity_minor, 12_000);
    assert_eq!(
        before_purchase
            .rows
            .iter()
            .map(|row| row.account_id.as_str())
            .collect::<Vec<_>>(),
        vec!["cash", "payable", "equity"]
    );

    let after_purchase = balance_sheet(&conn, "tenant-1", "IDR", "2026-03-01T00:00:00Z").unwrap();
    assert_eq!(after_purchase.total_assets_minor, 12_500);
    assert_eq!(after_purchase.total_liabilities_minor, 500);
    assert_eq!(after_purchase.total_equity_minor, 2_000);
    assert_eq!(after_purchase.current_net_income_minor, 10_000);
    assert_eq!(after_purchase.total_liabilities_and_equity_minor, 12_500);
}

#[test]
fn balance_sheet_rejects_total_overflow() {
    let conn = connection();
    let inventory = Account {
        id: "inventory".into(),
        tenant_id: "tenant-1".into(),
        code: "1001".into(),
        name: "Inventory".into(),
        account_type: crate::ledger::AccountType::Asset,
        currency: "IDR".into(),
        parent_id: None,
        active: true,
    };
    let payable = Account {
        id: "payable".into(),
        tenant_id: "tenant-1".into(),
        code: "2000".into(),
        name: "Payable".into(),
        account_type: crate::ledger::AccountType::Liability,
        currency: "IDR".into(),
        parent_id: None,
        active: true,
    };
    let payable_two = Account {
        id: "payable-2".into(),
        tenant_id: "tenant-1".into(),
        code: "2001".into(),
        name: "Payable two".into(),
        account_type: crate::ledger::AccountType::Liability,
        currency: "IDR".into(),
        parent_id: None,
        active: true,
    };
    create_account(&conn, &inventory).unwrap();
    create_account(&conn, &payable).unwrap();
    create_account(&conn, &payable_two).unwrap();

    let mut first = journal("asset-max-1", "asset-max-1");
    first.lines[0].account_id = "cash".into();
    first.lines[0].amount_minor = i64::MAX;
    first.lines[1].account_id = "payable".into();
    first.lines[1].amount_minor = i64::MAX;
    post_journal(&conn, &first).unwrap();

    let mut second = journal("asset-max-2", "asset-max-2");
    second.lines[0].account_id = "inventory".into();
    second.lines[0].amount_minor = i64::MAX;
    second.lines[1].account_id = "payable-2".into();
    second.lines[1].amount_minor = i64::MAX;
    post_journal(&conn, &second).unwrap();

    let error = balance_sheet(&conn, "tenant-1", "IDR", "9999-12-31T00:00:00Z").unwrap_err();
    assert!(matches!(
        error,
        LedgerStoreError::ReportOverflow { report, field }
            if report == "balance_sheet" && field == "total_assets_minor"
    ));
}

#[test]
fn cash_flow_scopes_accounts_and_period_and_sums_direct_movements() {
    let conn = connection();
    let mut payment = journal("payment-journal", "payment-1");
    payment.lines[0].amount_minor = 2_000;
    payment.lines[1].amount_minor = 2_000;
    post_journal(&conn, &payment).unwrap();
    let mut refund = journal("refund-journal", "refund-1");
    refund.lines[0].direction = EntryDirection::Credit;
    refund.lines[1].direction = EntryDirection::Debit;
    refund.lines[0].amount_minor = 500;
    refund.lines[1].amount_minor = 500;
    post_journal(&conn, &refund).unwrap();
    conn.execute(
        "UPDATE ledger_journals SET posted_at = CASE id WHEN 'payment-journal' THEN '2026-01-15T00:00:00Z' ELSE '2026-02-01T00:00:00Z' END",
        [],
    ).unwrap();

    let cash_accounts = vec!["cash".to_owned()];
    let january = cash_flow(
        &conn,
        "tenant-1",
        "IDR",
        &cash_accounts,
        "2026-01-01T00:00:00Z",
        "2026-02-01T00:00:00Z",
    )
    .unwrap();
    assert_eq!(january.rows.len(), 1);
    assert_eq!(january.rows[0].journal_id, "payment-journal");
    assert_eq!(january.rows[0].net_change_minor, 2_000);
    assert_eq!(january.total_net_change_minor, 2_000);
    assert_eq!(
        cash_flow(&conn, "tenant-1", "IDR", &[], "", "")
            .unwrap()
            .total_net_change_minor,
        0
    );

    let full = cash_flow(
        &conn,
        "tenant-1",
        "IDR",
        &cash_accounts,
        "2026-01-01T00:00:00Z",
        "2026-03-01T00:00:00Z",
    )
    .unwrap();
    assert_eq!(full.rows.len(), 2);
    assert_eq!(full.rows[1].net_change_minor, -500);
    assert_eq!(full.total_net_change_minor, 1_500);
    assert_eq!(
        cash_flow(&conn, "tenant-2", "IDR", &cash_accounts, "", "9999")
            .unwrap()
            .rows,
        []
    );
}

#[test]
fn cash_flow_rejects_total_overflow() {
    let conn = connection();
    for (id, source_id) in [("cash-max-1", "cash-max-1"), ("cash-max-2", "cash-max-2")] {
        let mut entry = journal(id, source_id);
        entry.lines[0].amount_minor = i64::MAX;
        entry.lines[1].amount_minor = i64::MAX;
        post_journal(&conn, &entry).unwrap();
    }

    let cash_accounts = vec!["cash".to_owned()];
    let error = cash_flow(
        &conn,
        "tenant-1",
        "IDR",
        &cash_accounts,
        "",
        "9999-12-31T00:00:00Z",
    )
    .unwrap_err();
    assert!(matches!(
        error,
        LedgerStoreError::ReportOverflow { report, field }
            if report == "cash_flow" && field == "total_net_change_minor"
    ));
}

#[test]
fn account_statement_scopes_period_and_tracks_normal_balance() {
    let conn = connection();
    let opening = journal("opening-journal", "opening-1");
    post_journal(&conn, &opening).unwrap();
    let mut refund = journal("refund-journal", "refund-1");
    refund.lines[0].direction = EntryDirection::Credit;
    refund.lines[1].direction = EntryDirection::Debit;
    refund.lines[0].amount_minor = 500;
    refund.lines[1].amount_minor = 500;
    post_journal(&conn, &refund).unwrap();
    conn.execute(
        "UPDATE ledger_journals SET posted_at = CASE id WHEN 'opening-journal' THEN '2026-01-15T00:00:00Z' ELSE '2026-02-01T00:00:00Z' END",
        [],
    )
    .unwrap();

    let january = account_statement(
        &conn,
        "tenant-1",
        "cash",
        "IDR",
        "2026-01-01T00:00:00Z",
        "2026-02-01T00:00:00Z",
    )
    .unwrap();
    assert_eq!(january.len(), 1);
    assert_eq!(january[0].journal_id, "opening-journal");
    assert_eq!(january[0].direction, EntryDirection::Debit);
    assert_eq!(january[0].amount_minor, 10_000);
    assert_eq!(january[0].balance_minor, 10_000);

    let full = account_statement(
        &conn,
        "tenant-1",
        "cash",
        "IDR",
        "2026-01-01T00:00:00Z",
        "2026-03-01T00:00:00Z",
    )
    .unwrap();
    assert_eq!(full.len(), 2);
    assert_eq!(full[1].direction, EntryDirection::Credit);
    assert_eq!(full[1].balance_minor, 9_500);
    assert_eq!(
        account_statement(&conn, "tenant-2", "cash", "IDR", "", "9999").unwrap(),
        []
    );
    assert_eq!(
        account_statement(&conn, "tenant-1", "cash", "USD", "", "9999").unwrap(),
        []
    );
}

#[test]
fn account_statement_rejects_running_balance_overflow() {
    let conn = connection();
    let mut first = journal("journal-max", "sale-max");
    first.lines[0].amount_minor = i64::MAX;
    first.lines[1].amount_minor = i64::MAX;
    post_journal(&conn, &first).unwrap();

    let mut second = journal("journal-one", "sale-one");
    second.lines[0].amount_minor = 1;
    second.lines[1].amount_minor = 1;
    post_journal(&conn, &second).unwrap();

    assert!(matches!(
        account_statement(&conn, "tenant-1", "cash", "IDR", "", "9999"),
        Err(LedgerStoreError::BalanceOverflow { account_id, journal_id })
            if account_id == "cash" && journal_id == "journal-one"
    ));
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
fn different_source_cannot_reuse_journal_id() {
    let conn = connection();
    post_journal(&conn, &journal("journal-1", "sale-1")).unwrap();
    let error = post_journal(&conn, &journal("journal-1", "sale-2")).unwrap_err();
    assert!(matches!(
        error,
        LedgerStoreError::ConflictingJournal {
            journal_id,
            existing_source_type,
            existing_source_id
        } if journal_id == "journal-1"
            && existing_source_type == "sale"
            && existing_source_id == "sale-1"
    ));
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
fn different_journal_cannot_reuse_source_key() {
    let conn = connection();
    post_journal(&conn, &journal("journal-1", "sale-1")).unwrap();
    let error = post_journal(&conn, &journal("journal-2", "sale-1")).unwrap_err();
    assert!(matches!(error, LedgerStoreError::ConflictingSource { .. }));
}

#[test]
fn same_journal_identity_rejects_changed_payload() {
    let conn = connection();
    post_journal(&conn, &journal("journal-1", "sale-1")).unwrap();

    let mut changed_description = journal("journal-1", "sale-1");
    changed_description.description = "Changed sale".into();
    assert!(matches!(
        post_journal(&conn, &changed_description),
        Err(LedgerStoreError::JournalPayloadMismatch { journal_id })
            if journal_id == "journal-1"
    ));

    let mut changed_line = journal("journal-1", "sale-1");
    changed_line.lines[0].amount_minor = 9_000;
    changed_line.lines[1].amount_minor = 9_000;
    assert!(matches!(
        post_journal(&conn, &changed_line),
        Err(LedgerStoreError::JournalPayloadMismatch { journal_id })
            if journal_id == "journal-1"
    ));

    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM ledger_journals", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM ledger_lines", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        2
    );
}

#[test]
fn journal_id_cannot_cross_tenant_boundary() {
    let conn = connection();
    post_journal(&conn, &journal("journal-1", "sale-1")).unwrap();

    let mut other_tenant = journal("journal-1", "sale-2");
    other_tenant.tenant_id = "tenant-2".into();
    let error = post_journal(&conn, &other_tenant).unwrap_err();
    assert!(matches!(
        error,
        LedgerStoreError::ConflictingJournalTenant {
            journal_id,
            existing_tenant_id
        } if journal_id == "journal-1" && existing_tenant_id == "tenant-1"
    ));
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM ledger_journals", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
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

#[test]
fn creates_account_and_preserves_parent_relationship() {
    let conn = connection();
    let parent = Account {
        id: "receivables".into(),
        tenant_id: "tenant-1".into(),
        code: "1100".into(),
        name: "Receivables".into(),
        account_type: crate::ledger::AccountType::Asset,
        currency: "IDR".into(),
        parent_id: None,
        active: true,
    };
    create_account(&conn, &parent).unwrap();
    let child = Account {
        id: "receivables-customer".into(),
        tenant_id: "tenant-1".into(),
        code: "1110".into(),
        name: "Customer receivables".into(),
        account_type: crate::ledger::AccountType::Asset,
        currency: "IDR".into(),
        parent_id: Some(parent.id.clone()),
        active: true,
    };
    create_account(&conn, &child).unwrap();
    let stored: (String, String, i64) = conn
        .query_row(
            "SELECT code, parent_id, active FROM ledger_accounts WHERE id = 'receivables-customer'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    assert_eq!(stored, ("1110".into(), "receivables".into(), 1));
}

#[test]
fn rejects_parent_from_another_tenant_without_partial_write() {
    let conn = connection();
    let account = Account {
        id: "foreign-child".into(),
        tenant_id: "tenant-1".into(),
        code: "1200".into(),
        name: "Foreign child".into(),
        account_type: crate::ledger::AccountType::Asset,
        currency: "IDR".into(),
        parent_id: Some("foreign-parent".into()),
        active: true,
    };
    let error = create_account(&conn, &account).unwrap_err();
    assert!(matches!(error, LedgerStoreError::MissingAccount { .. }));
    assert_eq!(
        conn.query_row(
            "SELECT COUNT(*) FROM ledger_accounts WHERE id = 'foreign-child'",
            [],
            |row| row.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
}

#[test]
fn rejects_cross_tenant_account_id_reuse_without_partial_write() {
    let conn = connection();
    let account = Account {
        id: "cash".into(),
        tenant_id: "tenant-2".into(),
        code: "1000".into(),
        name: "Other cash".into(),
        account_type: crate::ledger::AccountType::Asset,
        currency: "IDR".into(),
        parent_id: None,
        active: true,
    };
    assert!(matches!(
        create_account(&conn, &account),
        Err(LedgerStoreError::ConflictingAccountTenant {
            account_id,
            existing_tenant_id
        }) if account_id == "cash" && existing_tenant_id == "tenant-1"
    ));
    assert_eq!(
        conn.query_row(
            "SELECT COUNT(*) FROM ledger_accounts WHERE tenant_id = 'tenant-2' AND id = 'cash'",
            [],
            |row| row.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
}

#[test]
fn rejects_duplicate_account_code_without_partial_write() {
    let conn = connection();
    let account = Account {
        id: "duplicate-cash".into(),
        tenant_id: "tenant-1".into(),
        code: "1000".into(),
        name: "Duplicate cash".into(),
        account_type: crate::ledger::AccountType::Asset,
        currency: "IDR".into(),
        parent_id: None,
        active: true,
    };
    assert!(matches!(
        create_account(&conn, &account),
        Err(LedgerStoreError::ConflictingAccountCode {
            tenant_id,
            code,
            existing_id
        }) if tenant_id == "tenant-1" && code == "1000" && existing_id == "cash"
    ));
    assert_eq!(
        conn.query_row(
            "SELECT COUNT(*) FROM ledger_accounts WHERE id = 'duplicate-cash'",
            [],
            |row| row.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
}

#[test]
fn loads_journal_and_posts_balanced_reversal_idempotently() {
    let conn = connection();
    let original = journal("journal-1", "sale-1");
    post_journal(&conn, &original).unwrap();
    let loaded = load_journal(&conn, "journal-1").unwrap().unwrap();
    assert_eq!(loaded, original);
    assert_eq!(
        post_reversal(
            &conn,
            "journal-1",
            "reversal-1".into(),
            "sale_reversal".into(),
            "sale-1-reversal".into(),
            "Reverse sale".into()
        )
        .unwrap(),
        PostStatus::Posted
    );
    let reversal = load_journal(&conn, "reversal-1").unwrap().unwrap();
    assert_eq!(reversal.lines[0].direction, EntryDirection::Credit);
    assert_eq!(reversal.lines[1].direction, EntryDirection::Debit);
    assert_eq!(
        post_reversal(
            &conn,
            "journal-1",
            "reversal-1".into(),
            "sale_reversal".into(),
            "sale-1-reversal".into(),
            "Reverse sale".into()
        )
        .unwrap(),
        PostStatus::AlreadyPosted
    );
}

#[test]
fn reversal_of_missing_journal_is_rejected_without_rows() {
    let conn = connection();
    let error = post_reversal(
        &conn,
        "missing",
        "reversal-1".into(),
        "sale_reversal".into(),
        "sale-1-reversal".into(),
        "Reverse sale".into(),
    )
    .unwrap_err();
    assert!(matches!(
        error,
        LedgerStoreError::Database(rusqlite::Error::QueryReturnedNoRows)
    ));
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM ledger_journals", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn rejects_corrupt_persisted_journal_before_reversal() {
    let conn = connection();
    post_journal(&conn, &journal("journal-1", "sale-1")).unwrap();
    conn.execute("DELETE FROM ledger_lines WHERE id = 'journal-1:1'", [])
        .unwrap();

    let error = load_journal(&conn, "journal-1").unwrap_err();
    assert!(matches!(
        error,
        LedgerStoreError::InvalidJournal(LedgerError::TooFewLines)
    ));
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM ledger_journals", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert!(matches!(
        post_reversal(
            &conn,
            "journal-1",
            "reversal-1".into(),
            "sale_reversal".into(),
            "sale-1-reversal".into(),
            "Reverse sale".into(),
        ),
        Err(LedgerStoreError::InvalidJournal(LedgerError::TooFewLines))
    ));
}

#[test]
fn rejects_journal_header_currency_mismatch_before_reversal() {
    let conn = connection();
    post_journal(&conn, &journal("journal-1", "sale-1")).unwrap();
    conn.execute(
        "UPDATE ledger_journals SET currency = 'USD' WHERE id = 'journal-1'",
        [],
    )
    .unwrap();

    let error = load_journal(&conn, "journal-1").unwrap_err();
    assert!(matches!(
        error,
        LedgerStoreError::JournalCurrencyMismatch {
            journal_id,
            header_currency,
            line_currency
        } if journal_id == "journal-1" && header_currency == "USD" && line_currency == "IDR"
    ));
    assert!(matches!(
        post_reversal(
            &conn,
            "journal-1",
            "reversal-1".into(),
            "sale_reversal".into(),
            "sale-1-reversal".into(),
            "Reverse sale".into(),
        ),
        Err(LedgerStoreError::JournalCurrencyMismatch { .. })
    ));
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM ledger_journals", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
}

#[test]
fn rejects_journal_line_account_mismatch_before_reversal() {
    let conn = connection();
    post_journal(&conn, &journal("journal-1", "sale-1")).unwrap();
    conn.execute(
        "INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency) VALUES ('foreign-account', 'tenant-2', '1000', 'Foreign cash', 'asset', 'IDR')",
        [],
    )
    .unwrap();
    conn.execute(
        "UPDATE ledger_lines SET account_id = 'foreign-account' WHERE id = 'journal-1:0'",
        [],
    )
    .unwrap();

    assert!(matches!(
        load_journal(&conn, "journal-1"),
        Err(LedgerStoreError::JournalAccountMismatch {
            journal_id,
            account_id,
            tenant_id,
            currency
        }) if journal_id == "journal-1"
            && account_id == "foreign-account"
            && tenant_id == "tenant-1"
            && currency == "IDR"
    ));
    assert!(matches!(
        post_reversal(
            &conn,
            "journal-1",
            "reversal-1".into(),
            "sale_reversal".into(),
            "sale-1-reversal".into(),
            "Reverse sale".into(),
        ),
        Err(LedgerStoreError::JournalAccountMismatch { .. })
    ));
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM ledger_journals", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        1
    );
}

#[test]
fn trial_balance_is_tenant_and_currency_scoped_and_deterministic() {
    let conn = connection();
    post_journal(&conn, &journal("journal-1", "sale-1")).unwrap();
    let mut other = journal("journal-2", "sale-2");
    other.tenant_id = "tenant-2".into();
    other
        .lines
        .iter_mut()
        .for_each(|line| line.currency = "USD".into());
    assert!(matches!(
        post_journal(&conn, &other),
        Err(LedgerStoreError::MissingAccount { .. })
    ));
    let rows = trial_balance(&conn, "tenant-1", "IDR").unwrap();
    assert_eq!(
        rows,
        vec![
            TrialBalanceRow {
                account_id: "cash".into(),
                account_code: "1000".into(),
                account_name: "Cash".into(),
                currency: "IDR".into(),
                debit_minor: 10_000,
                credit_minor: 0
            },
            TrialBalanceRow {
                account_id: "sales".into(),
                account_code: "4000".into(),
                account_name: "Sales".into(),
                currency: "IDR".into(),
                debit_minor: 0,
                credit_minor: 10_000
            },
        ]
    );
    assert_eq!(trial_balance(&conn, "tenant-1", "USD").unwrap(), []);
    assert_eq!(trial_balance(&conn, "tenant-2", "IDR").unwrap(), []);
}

#[test]
fn trial_balance_rejects_total_overflow() {
    let conn = connection();
    for (id, source_id) in [
        ("trial-max-1", "trial-max-1"),
        ("trial-max-2", "trial-max-2"),
    ] {
        let mut entry = journal(id, source_id);
        entry.lines[0].amount_minor = i64::MAX;
        entry.lines[1].amount_minor = i64::MAX;
        post_journal(&conn, &entry).unwrap();
    }

    let error = trial_balance(&conn, "tenant-1", "IDR").unwrap_err();
    assert!(matches!(
        error,
        LedgerStoreError::ReportOverflow { report, field }
            if report == "trial_balance" && field == "debit_minor"
    ));
}

#[test]
fn account_ledger_is_tenant_and_currency_scoped() {
    let conn = connection();
    post_journal(&conn, &journal("journal-1", "sale-1")).unwrap();
    let rows = account_ledger(&conn, "tenant-1", "cash", "IDR").unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].journal_id, "journal-1");
    assert_eq!(rows[0].source_type, "sale");
    assert_eq!(rows[0].source_id, "sale-1");
    assert_eq!(rows[0].direction, EntryDirection::Debit);
    assert_eq!(rows[0].amount_minor, 10_000);
    assert_eq!(
        account_ledger(&conn, "tenant-1", "cash", "USD").unwrap(),
        []
    );
    assert_eq!(
        account_ledger(&conn, "tenant-2", "cash", "IDR").unwrap(),
        []
    );
    assert_eq!(
        account_ledger(&conn, "tenant-1", "sales", "IDR").unwrap()[0].direction,
        EntryDirection::Credit
    );
}

#[test]
fn lists_journals_with_tenant_currency_scope_and_offset_pagination() {
    let conn = connection();
    for (id, source_id) in [
        ("journal-1", "sale-1"),
        ("journal-2", "sale-2"),
        ("journal-3", "sale-3"),
    ] {
        post_journal(&conn, &journal(id, source_id)).unwrap();
    }

    let all = list_journals(&conn, "tenant-1", "IDR", 10, 0).unwrap();
    assert_eq!(all.len(), 3);
    assert_eq!(all[0].source_type, "sale");
    assert_eq!(all[0].currency, "IDR");
    assert_eq!(all[0].description, "Sale");

    let page = list_journals(&conn, "tenant-1", "IDR", 2, 1).unwrap();
    assert_eq!(page, all[1..3].to_vec());
    assert_eq!(list_journals(&conn, "tenant-2", "IDR", 10, 0).unwrap(), []);
    assert_eq!(list_journals(&conn, "tenant-1", "USD", 10, 0).unwrap(), []);
}

#[test]
fn inactive_account_rejects_new_postings_but_keeps_history() {
    let conn = connection();
    post_journal(&conn, &journal("journal-1", "sale-1")).unwrap();
    assert!(set_account_active(&conn, "tenant-1", "cash", false).unwrap());
    assert!(!set_account_active(&conn, "tenant-2", "cash", false).unwrap());
    let error = post_journal(&conn, &journal("journal-2", "sale-2")).unwrap_err();
    assert!(
        matches!(error, LedgerStoreError::MissingAccount { account_id, .. } if account_id == "cash")
    );
    assert_eq!(
        account_ledger(&conn, "tenant-1", "cash", "IDR")
            .unwrap()
            .len(),
        1
    );
    assert!(set_account_active(&conn, "tenant-1", "cash", true).unwrap());
    assert_eq!(
        post_journal(&conn, &journal("journal-2", "sale-2")).unwrap(),
        PostStatus::Posted
    );
}

#[test]
fn account_statement_with_opening_balance_carries_prior_rows_and_boundaries() {
    let conn = connection();
    let opening = journal("opening-journal", "opening-1");
    post_journal(&conn, &opening).unwrap();
    let mut boundary = journal("boundary-journal", "boundary-1");
    boundary.lines[0].amount_minor = 200;
    boundary.lines[1].amount_minor = 200;
    post_journal(&conn, &boundary).unwrap();
    let mut in_period = journal("period-journal", "period-1");
    in_period.lines[0].direction = EntryDirection::Credit;
    in_period.lines[1].direction = EntryDirection::Debit;
    in_period.lines[0].amount_minor = 500;
    in_period.lines[1].amount_minor = 500;
    post_journal(&conn, &in_period).unwrap();
    conn.execute(
        "UPDATE ledger_journals SET posted_at = CASE id
            WHEN 'opening-journal' THEN '2026-01-15T00:00:00Z'
            WHEN 'boundary-journal' THEN '2026-02-01T00:00:00Z'
            ELSE '2026-02-10T00:00:00Z' END",
        [],
    )
    .unwrap();

    let statement = account_statement_with_opening_balance(
        &conn,
        "tenant-1",
        "cash",
        "IDR",
        "2026-02-01T00:00:00Z",
        "2026-03-01T00:00:00Z",
    )
    .unwrap();
    assert_eq!(statement.opening_balance_minor, 10_000);
    assert_eq!(statement.rows.len(), 2);
    assert_eq!(statement.rows[0].journal_id, "boundary-journal");
    assert_eq!(statement.rows[0].balance_minor, 10_200);
    assert_eq!(statement.rows[1].journal_id, "period-journal");
    assert_eq!(statement.rows[1].balance_minor, 9_700);

    let before_boundary = account_statement_with_opening_balance(
        &conn,
        "tenant-1",
        "cash",
        "IDR",
        "2026-02-01T00:00:00Z",
        "2026-02-02T00:00:00Z",
    )
    .unwrap();
    assert_eq!(before_boundary.rows.len(), 1);
    assert_eq!(before_boundary.rows[0].journal_id, "boundary-journal");
    assert_eq!(
        account_statement_with_opening_balance(&conn, "tenant-2", "cash", "IDR", "", "9999",)
            .unwrap()
            .rows,
        []
    );
    assert_eq!(
        account_statement_with_opening_balance(&conn, "tenant-1", "cash", "USD", "", "9999",)
            .unwrap()
            .rows,
        []
    );
}

#[test]
fn account_statement_with_opening_balance_reports_opening_overflow() {
    let conn = connection();
    let mut first = journal("opening-max", "opening-max");
    first.lines[0].amount_minor = i64::MAX;
    first.lines[1].amount_minor = i64::MAX;
    post_journal(&conn, &first).unwrap();
    let mut second = journal("opening-one", "opening-one");
    second.lines[0].amount_minor = 1;
    second.lines[1].amount_minor = 1;
    post_journal(&conn, &second).unwrap();
    conn.execute(
        "UPDATE ledger_journals SET posted_at = CASE id
            WHEN 'opening-max' THEN '2026-01-01T00:00:00Z'
            ELSE '2026-01-02T00:00:00Z' END",
        [],
    )
    .unwrap();

    let error = account_statement_with_opening_balance(
        &conn,
        "tenant-1",
        "cash",
        "IDR",
        "2026-02-01T00:00:00Z",
        "2026-03-01T00:00:00Z",
    )
    .unwrap_err();
    assert!(matches!(
        error,
        LedgerStoreError::BalanceOverflow { account_id, journal_id }
            if account_id == "cash" && journal_id == "opening-one"
    ));
}

#[test]
fn updates_account_parent_with_scope_and_cycle_guards() {
    let conn = connection();
    let parent = Account {
        id: "parent".into(),
        tenant_id: "tenant-1".into(),
        code: "5000".into(),
        name: "Expenses".into(),
        account_type: crate::ledger::AccountType::Expense,
        currency: "IDR".into(),
        parent_id: None,
        active: true,
    };
    let child = Account {
        id: "child".into(),
        tenant_id: "tenant-1".into(),
        code: "5100".into(),
        name: "Rent".into(),
        account_type: crate::ledger::AccountType::Expense,
        currency: "IDR".into(),
        parent_id: None,
        active: true,
    };
    let foreign = Account {
        id: "foreign-parent".into(),
        tenant_id: "tenant-2".into(),
        code: "5000".into(),
        name: "Foreign expenses".into(),
        account_type: crate::ledger::AccountType::Expense,
        currency: "IDR".into(),
        parent_id: None,
        active: true,
    };
    create_account(&conn, &parent).unwrap();
    create_account(&conn, &child).unwrap();
    create_account(&conn, &foreign).unwrap();

    assert!(set_account_parent(&conn, "tenant-1", "child", Some("parent")).unwrap());
    let stored: Option<String> = conn
        .query_row(
            "SELECT parent_id FROM ledger_accounts WHERE id = 'child'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(stored.as_deref(), Some("parent"));
    assert!(matches!(
        set_account_parent(&conn, "tenant-1", "parent", Some("child")),
        Err(LedgerStoreError::AccountHierarchyCycle { account_id, parent_id })
            if account_id == "parent" && parent_id == "child"
    ));
    assert!(matches!(
        set_account_parent(&conn, "tenant-1", "child", Some("foreign-parent")),
        Err(LedgerStoreError::MissingAccount { account_id, tenant_id, .. })
            if account_id == "foreign-parent" && tenant_id == "tenant-1"
    ));
    assert!(!set_account_parent(&conn, "tenant-2", "missing", Some("foreign-parent")).unwrap());
    assert!(set_account_parent(&conn, "tenant-1", "child", None).unwrap());
    let cleared: Option<String> = conn
        .query_row(
            "SELECT parent_id FROM ledger_accounts WHERE id = 'child'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(cleared, None);
}

#[test]
fn reports_ignore_persisted_cross_currency_account_lines() {
    let conn = connection();
    let usd_account = Account {
        id: "usd-cash".into(),
        tenant_id: "tenant-1".into(),
        code: "9000".into(),
        name: "USD cash".into(),
        account_type: crate::ledger::AccountType::Asset,
        currency: "USD".into(),
        parent_id: None,
        active: true,
    };
    create_account(&conn, &usd_account).unwrap();
    conn.execute(
        "INSERT INTO ledger_journals (id, tenant_id, source_type, source_id, description, currency) VALUES ('cross-currency', 'tenant-1', 'manual', 'cross-currency', 'Corrupt row', 'IDR')",
        [],
    )
    .unwrap();
    conn.execute_batch(
        "INSERT INTO ledger_lines (id, journal_id, account_id, direction, amount_minor, currency) VALUES
         ('cross-currency:0', 'cross-currency', 'cash', 'debit', 100, 'IDR'),
         ('cross-currency:1', 'cross-currency', 'usd-cash', 'credit', 100, 'IDR')",
    )
    .unwrap();

    let trial = trial_balance(&conn, "tenant-1", "IDR").unwrap();
    assert_eq!(trial.len(), 1);
    assert_eq!(trial[0].account_id, "cash");
    assert_eq!(trial[0].debit_minor, 100);
    assert_eq!(
        account_ledger(&conn, "tenant-1", "usd-cash", "IDR").unwrap(),
        []
    );
    assert_eq!(
        account_ledger(&conn, "tenant-1", "cash", "IDR")
            .unwrap()
            .len(),
        1
    );
}

fn mapped_connection() -> Connection {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(include_str!("../migrations/20261230_general_ledger.sql"))
        .unwrap();
    conn.execute_batch(include_str!(
        "../migrations/20261230_ledger_account_mappings.sql"
    ))
    .unwrap();
    conn.execute_batch(include_str!(
        "../migrations/20261231_ledger_payout_mappings.sql"
    ))
    .unwrap();
    conn.execute_batch(include_str!(
        "../migrations/20261231_ledger_settlement_mappings.sql"
    ))
    .unwrap();
    conn.execute_batch(include_str!(
        "../migrations/20261232_ledger_cogs_mappings.sql"
    ))
    .unwrap();
    conn.execute_batch(
        "INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency) VALUES
            ('cash', 'tenant-1', '1000', 'Cash', 'asset', 'IDR'),
            ('sales', 'tenant-1', '4000', 'Sales', 'revenue', 'IDR'),
            ('cogs', 'tenant-1', '5000', 'COGS', 'cost_of_goods_sold', 'IDR'),
            ('inventory', 'tenant-1', '1200', 'Inventory', 'asset', 'IDR'),
            ('tax', 'tenant-1', '2100', 'Tax Payable', 'liability', 'IDR'),
            ('returns', 'tenant-1', '4900', 'Returns', 'revenue', 'IDR')",
    )
    .unwrap();
    conn
}

fn sale_cost_schema() -> &'static str {
    "CREATE TABLE sales (id TEXT PRIMARY KEY, tenant_id TEXT NOT NULL, total_minor INTEGER NOT NULL, tax_total_minor INTEGER NOT NULL DEFAULT 0, currency TEXT NOT NULL);
     CREATE TABLE payments (id TEXT PRIMARY KEY, sale_id TEXT NOT NULL, method TEXT NOT NULL, amount_minor INTEGER NOT NULL, currency TEXT NOT NULL);
     CREATE TABLE sale_lines (id TEXT PRIMARY KEY, sale_id TEXT NOT NULL, sku TEXT NOT NULL, qty INTEGER NOT NULL, cost_minor INTEGER);
     CREATE TABLE products (id TEXT PRIMARY KEY, sku TEXT NOT NULL, tenant_id TEXT NOT NULL, cost_minor INTEGER);"
}

#[test]
fn mapped_sale_posts_cost_and_tax_pairs_when_configured() {
    let conn = mapped_connection();
    conn.execute_batch(sale_cost_schema()).unwrap();
    conn.execute_batch(
        "INSERT INTO ledger_account_mappings (id, tenant_id, currency, purpose, method, account_id) VALUES
            ('m1', 'tenant-1', 'IDR', 'revenue', '', 'sales'),
            ('m2', 'tenant-1', 'IDR', 'tender', 'cash', 'cash'),
            ('m3', 'tenant-1', 'IDR', 'cogs', '', 'cogs'),
            ('m4', 'tenant-1', 'IDR', 'inventory', '', 'inventory'),
            ('m5', 'tenant-1', 'IDR', 'tax', '', 'tax');
         INSERT INTO sales (id, tenant_id, total_minor, tax_total_minor, currency)
            VALUES ('sale-cost', 'tenant-1', 1100, 100, 'IDR');
         INSERT INTO payments (id, sale_id, method, amount_minor, currency)
            VALUES ('p1', 'sale-cost', 'cash', 1100, 'IDR');
         INSERT INTO sale_lines (id, sale_id, sku, qty, cost_minor) VALUES ('sl1', 'sale-cost', 'SKU-1', 2, 300);
         INSERT INTO products (id, sku, tenant_id, cost_minor) VALUES ('prod1', 'SKU-1', 'tenant-1', 250);",
    )
    .unwrap();
    let tx = conn.unchecked_transaction().unwrap();
    let status = post_sale_journal_from_mappings_in_tx(&tx, "sale-cost").unwrap();
    tx.commit().unwrap();
    assert_eq!(status, PostStatus::Posted);
    let debit: i64 = conn
        .query_row(
            "SELECT SUM(amount_minor) FROM ledger_lines WHERE direction = 'debit'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    let credit: i64 = conn
        .query_row(
            "SELECT SUM(amount_minor) FROM ledger_lines WHERE direction = 'credit'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!((debit, credit), (1_700, 1_700));
    assert_eq!(
        conn.query_row(
            "SELECT COUNT(*) FROM ledger_lines WHERE account_id IN ('cogs', 'inventory', 'tax')",
            [],
            |row| row.get::<_, i64>(0)
        )
        .unwrap(),
        3
    );
}

#[test]
fn mapped_sale_refuses_half_configured_cost_pair() {
    let conn = mapped_connection();
    conn.execute_batch(sale_cost_schema()).unwrap();
    conn.execute_batch(
        "INSERT INTO ledger_account_mappings (id, tenant_id, currency, purpose, method, account_id) VALUES
            ('m1', 'tenant-1', 'IDR', 'revenue', '', 'sales'),
            ('m2', 'tenant-1', 'IDR', 'tender', 'cash', 'cash'),
            ('m3', 'tenant-1', 'IDR', 'cogs', '', 'cogs');
         INSERT INTO sales (id, tenant_id, total_minor, tax_total_minor, currency)
            VALUES ('sale-half', 'tenant-1', 1100, 0, 'IDR');
         INSERT INTO payments (id, sale_id, method, amount_minor, currency)
            VALUES ('p1', 'sale-half', 'cash', 1100, 'IDR');",
    )
    .unwrap();
    let tx = conn.unchecked_transaction().unwrap();
    let error = post_sale_journal_from_mappings_in_tx(&tx, "sale-half").unwrap_err();
    assert!(matches!(
        error,
        LedgerStoreError::Mapping(crate::ledger_mapping::LedgerMappingError::Missing { purpose, .. })
            if purpose == "inventory"
    ));
    drop(tx);
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM ledger_journals", [], |row| row
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[test]
fn mapped_refund_returns_goods_to_inventory() {
    let conn = mapped_connection();
    conn.execute_batch(
        "CREATE TABLE refunds (id TEXT PRIMARY KEY, tenant_id TEXT NOT NULL, currency TEXT NOT NULL);
         CREATE TABLE refund_lines (id TEXT PRIMARY KEY, refund_id TEXT NOT NULL, sale_line_id TEXT, qty INTEGER NOT NULL);
         CREATE TABLE sale_lines (id TEXT PRIMARY KEY, sale_id TEXT NOT NULL, sku TEXT NOT NULL, qty INTEGER NOT NULL, cost_minor INTEGER);
         CREATE TABLE products (id TEXT PRIMARY KEY, sku TEXT NOT NULL, tenant_id TEXT NOT NULL, cost_minor INTEGER);
         INSERT INTO ledger_account_mappings (id, tenant_id, currency, purpose, method, account_id) VALUES
            ('m1', 'tenant-1', 'IDR', 'returns', '', 'returns'),
            ('m2', 'tenant-1', 'IDR', 'tender', 'cash', 'cash'),
            ('m3', 'tenant-1', 'IDR', 'cogs', '', 'cogs'),
            ('m4', 'tenant-1', 'IDR', 'inventory', '', 'inventory');
         INSERT INTO refunds (id, tenant_id, currency) VALUES ('refund-1', 'tenant-1', 'IDR');
         INSERT INTO sale_lines (id, sale_id, sku, qty, cost_minor) VALUES ('sl1', 'sale-1', 'SKU-1', 2, 300);
         INSERT INTO products (id, sku, tenant_id, cost_minor) VALUES ('prod1', 'SKU-1', 'tenant-1', 250);
         INSERT INTO refund_lines (id, refund_id, sale_line_id, qty) VALUES ('rl1', 'refund-1', 'sl1', 1);",
    )
    .unwrap();
    let tx = conn.unchecked_transaction().unwrap();
    let status = post_refund_journal_from_mappings_in_tx(
        &tx,
        "tenant-1",
        "refund-1",
        "sale-1",
        "IDR",
        1_000,
        &[SaleTender {
            method: "cash".into(),
            amount_minor: 1_000,
        }],
    )
    .unwrap();
    tx.commit().unwrap();
    assert_eq!(status, PostStatus::Posted);
    assert_eq!(
        conn.query_row(
            "SELECT amount_minor FROM ledger_lines WHERE account_id = 'inventory' AND direction = 'debit'",
            [],
            |row| row.get::<_, i64>(0)
        )
        .unwrap(),
        300
    );
    assert_eq!(
        conn.query_row(
            "SELECT amount_minor FROM ledger_lines WHERE account_id = 'cogs' AND direction = 'credit'",
            [],
            |row| row.get::<_, i64>(0)
        )
        .unwrap(),
        300
    );
}
