use super::*;

fn journal(lines: Vec<JournalLine>) -> Journal {
    Journal {
        id: "journal-1".into(),
        tenant_id: "tenant-1".into(),
        source_type: "sale".into(),
        source_id: "sale-1".into(),
        description: "Sale".into(),
        lines,
    }
}

fn line(account_id: &str, direction: EntryDirection, amount_minor: i64) -> JournalLine {
    JournalLine {
        account_id: account_id.into(),
        currency: "IDR".into(),
        amount_minor,
        direction,
    }
}

#[test]
fn stored_keys_round_trip_and_refuse_unknown_values() {
    for account_type in [
        AccountType::Asset,
        AccountType::Liability,
        AccountType::Equity,
        AccountType::Revenue,
        AccountType::CostOfGoodsSold,
        AccountType::Expense,
    ] {
        assert_eq!(
            AccountType::from_stored(account_type.as_str()),
            Some(account_type)
        );
    }
    assert_eq!(AccountType::from_stored("ASSET"), None);
    assert_eq!(AccountType::from_stored(""), None);
    for direction in [EntryDirection::Debit, EntryDirection::Credit] {
        assert_eq!(
            EntryDirection::from_stored(direction.as_str()),
            Some(direction)
        );
    }
    assert_eq!(EntryDirection::from_stored("Debit"), None);
    assert_eq!(EntryDirection::from_stored(""), None);
}

#[test]
fn account_validation_rejects_self_parent_and_blank_code() {
    let mut account = Account {
        id: "cash".into(),
        tenant_id: "tenant-1".into(),
        code: "1000".into(),
        name: "Cash".into(),
        account_type: AccountType::Asset,
        currency: "IDR".into(),
        parent_id: Some("cash".into()),
        active: true,
    };
    assert_eq!(validate_account(&account), Err(LedgerError::SelfParent));
    account.parent_id = None;
    account.code.clear();
    assert_eq!(
        validate_account(&account),
        Err(LedgerError::EmptyAccountField { field: "code" })
    );
}

#[test]
fn account_validation_accepts_tenant_scoped_entry() {
    let account = Account {
        id: "cash".into(),
        tenant_id: "tenant-1".into(),
        code: "1000".into(),
        name: "Cash".into(),
        account_type: AccountType::Asset,
        currency: "IDR".into(),
        parent_id: None,
        active: true,
    };
    assert_eq!(validate_account(&account), Ok(()));
}

#[test]
fn sale_journal_uses_explicit_tender_accounts() {
    let tenders = vec![
        SaleTender {
            method: "cash".into(),
            amount_minor: 700,
        },
        SaleTender {
            method: "card".into(),
            amount_minor: 300,
        },
    ];
    let accounts = std::collections::BTreeMap::from([
        ("cash".into(), "cash-account".into()),
        ("card".into(), "card-account".into()),
    ]);

    let journal = sale_journal(SaleJournalParams {
        tenant_id: "tenant-1",
        sale_id: "sale-1",
        currency: "IDR",
        sale_total_minor: 1_000,
        tenders: &tenders,
        revenue_account_id: "sales-account",
        tender_accounts: &accounts,
    })
    .unwrap();

    assert_eq!(journal.id, "sale:sale-1");
    assert_eq!(journal.source_type, "sale");
    assert_eq!(journal.source_id, "sale-1");
    assert_eq!(journal.lines.len(), 3);
    assert_eq!(journal.lines[0].account_id, "cash-account");
    assert_eq!(journal.lines[0].direction, EntryDirection::Debit);
    assert_eq!(journal.lines[0].amount_minor, 700);
    assert_eq!(journal.lines[1].account_id, "card-account");
    assert_eq!(journal.lines[1].amount_minor, 300);
    assert_eq!(journal.lines[2].account_id, "sales-account");
    assert_eq!(journal.lines[2].direction, EntryDirection::Credit);
    assert_eq!(journal.lines[2].amount_minor, 1_000);
    assert_eq!(journal.validate(), Ok(()));
}

#[test]
fn sale_journal_rejects_missing_mapping_and_total_mismatch() {
    let tenders = vec![SaleTender {
        method: "cash".into(),
        amount_minor: 1_000,
    }];
    let empty = std::collections::BTreeMap::new();
    assert_eq!(
        sale_journal(SaleJournalParams {
            tenant_id: "tenant-1",
            sale_id: "sale-1",
            currency: "IDR",
            sale_total_minor: 1_000,
            tenders: &tenders,
            revenue_account_id: "sales-account",
            tender_accounts: &empty,
        })
        .unwrap_err(),
        LedgerError::MissingTenderAccount {
            method: "cash".into()
        }
    );

    let accounts = std::collections::BTreeMap::from([("cash".into(), "cash-account".into())]);
    assert_eq!(
        sale_journal(SaleJournalParams {
            tenant_id: "tenant-1",
            sale_id: "sale-1",
            currency: "IDR",
            sale_total_minor: 999,
            tenders: &tenders,
            revenue_account_id: "sales-account",
            tender_accounts: &accounts,
        })
        .unwrap_err(),
        LedgerError::SaleTotalMismatch {
            expected: 999,
            tendered: 1_000
        }
    );
}

#[test]
fn balanced_journal_is_valid() {
    let journal = journal(vec![
        line("cash", EntryDirection::Debit, 10_000),
        line("sales", EntryDirection::Credit, 10_000),
    ]);
    assert_eq!(journal.validate(), Ok(()));
}

#[test]
fn account_type_storage_keys_are_stable() {
    assert_eq!(AccountType::Asset.as_str(), "asset");
    assert_eq!(AccountType::CostOfGoodsSold.as_str(), "cost_of_goods_sold");
}

#[test]
fn account_types_have_expected_normal_directions() {
    for account_type in [
        AccountType::Asset,
        AccountType::CostOfGoodsSold,
        AccountType::Expense,
    ] {
        assert_eq!(account_type.normal_direction(), EntryDirection::Debit);
    }
    for account_type in [
        AccountType::Liability,
        AccountType::Equity,
        AccountType::Revenue,
    ] {
        assert_eq!(account_type.normal_direction(), EntryDirection::Credit);
    }
}

#[test]
fn empty_journal_is_rejected() {
    let error = journal(Vec::new()).validate().unwrap_err();
    assert_eq!(error, LedgerError::TooFewLines);
}

#[test]
fn non_positive_line_is_rejected() {
    let error = journal(vec![
        line("cash", EntryDirection::Debit, 0),
        line("sales", EntryDirection::Credit, 0),
    ])
    .validate()
    .unwrap_err();
    assert_eq!(error, LedgerError::NonPositiveAmount { index: 0 });
}

#[test]
fn mixed_currencies_are_rejected() {
    let mut credit = line("sales", EntryDirection::Credit, 10_000);
    credit.currency = "USD".into();
    let error = journal(vec![line("cash", EntryDirection::Debit, 10_000), credit])
        .validate()
        .unwrap_err();
    assert_eq!(error, LedgerError::MixedCurrencies);
}

#[test]
fn unbalanced_journal_is_rejected() {
    let error = journal(vec![
        line("cash", EntryDirection::Debit, 10_000),
        line("sales", EntryDirection::Credit, 9_999),
    ])
    .validate()
    .unwrap_err();
    assert_eq!(
        error,
        LedgerError::Unbalanced {
            debits: 10_000,
            credits: 9_999
        }
    );
}

#[test]
fn journal_amount_totals_reject_integer_overflow() {
    let error = journal(vec![
        line("cash", EntryDirection::Debit, i64::MAX),
        line("expense", EntryDirection::Debit, 1),
        line("sales", EntryDirection::Credit, i64::MAX),
    ])
    .validate()
    .unwrap_err();
    assert_eq!(error, LedgerError::AmountOverflow { index: 1 });

    let error = journal(vec![
        line("cash", EntryDirection::Debit, i64::MAX),
        line("sales", EntryDirection::Credit, i64::MAX),
        line("tax", EntryDirection::Credit, 1),
    ])
    .validate()
    .unwrap_err();
    assert_eq!(error, LedgerError::AmountOverflow { index: 2 });
}

#[test]
fn refund_journal_credits_explicit_tenders_and_debits_returns() {
    let tenders = vec![
        SaleTender {
            method: " CASH ".into(),
            amount_minor: 600,
        },
        SaleTender {
            method: "card".into(),
            amount_minor: 400,
        },
    ];
    let accounts = std::collections::BTreeMap::from([
        ("cash".into(), "cash-account".into()),
        ("card".into(), "card-account".into()),
    ]);
    let journal = refund_journal(RefundJournalParams {
        tenant_id: "tenant-1",
        refund_id: "refund-1",
        sale_id: "sale-1",
        currency: "IDR",
        refund_total_minor: 1_000,
        tenders: &tenders,
        returns_account_id: "sales-returns",
        tender_accounts: &accounts,
    })
    .unwrap();
    assert_eq!(journal.id, "refund:refund-1");
    assert_eq!(journal.source_type, "refund");
    assert_eq!(journal.source_id, "refund-1");
    assert_eq!(journal.lines[0].account_id, "sales-returns");
    assert_eq!(journal.lines[0].direction, EntryDirection::Debit);
    assert_eq!(journal.lines[0].amount_minor, 1_000);
    assert_eq!(journal.lines[1].account_id, "cash-account");
    assert_eq!(journal.lines[1].direction, EntryDirection::Credit);
    assert_eq!(journal.lines[1].amount_minor, 600);
    assert_eq!(journal.lines[2].account_id, "card-account");
    assert_eq!(journal.lines[2].direction, EntryDirection::Credit);
    assert_eq!(journal.lines[2].amount_minor, 400);
    assert_eq!(journal.validate(), Ok(()));
}

#[test]
fn refund_journal_rejects_missing_mapping_and_total_mismatch() {
    let tenders = vec![SaleTender {
        method: "cash".into(),
        amount_minor: 1_000,
    }];
    let empty = std::collections::BTreeMap::new();
    assert_eq!(
        refund_journal(RefundJournalParams {
            tenant_id: "tenant-1",
            refund_id: "refund-1",
            sale_id: "sale-1",
            currency: "IDR",
            refund_total_minor: 1_000,
            tenders: &tenders,
            returns_account_id: "returns",
            tender_accounts: &empty,
        })
        .unwrap_err(),
        LedgerError::MissingTenderAccount {
            method: "cash".into()
        }
    );
    let accounts = std::collections::BTreeMap::from([("cash".into(), "cash-account".into())]);
    assert_eq!(
        refund_journal(RefundJournalParams {
            tenant_id: "tenant-1",
            refund_id: "refund-1",
            sale_id: "sale-1",
            currency: "IDR",
            refund_total_minor: 999,
            tenders: &tenders,
            returns_account_id: "returns",
            tender_accounts: &accounts,
        })
        .unwrap_err(),
        LedgerError::SaleTotalMismatch {
            expected: 999,
            tendered: 1_000
        }
    );
}

#[test]
fn reversal_inverts_directions_and_remains_balanced() {
    let original = journal(vec![
        line("cash", EntryDirection::Debit, 10_000),
        line("sales", EntryDirection::Credit, 10_000),
    ]);
    let reversal = original
        .reversal(
            "journal-2".into(),
            "sale_reversal".into(),
            "sale-1".into(),
            "Reverse sale".into(),
        )
        .unwrap();
    assert_eq!(reversal.lines[0].direction, EntryDirection::Credit);
    assert_eq!(reversal.lines[1].direction, EntryDirection::Debit);
    assert_eq!(reversal.validate(), Ok(()));
}

#[test]
fn source_identity_is_required_for_idempotency() {
    let mut journal = journal(vec![
        line("cash", EntryDirection::Debit, 10_000),
        line("sales", EntryDirection::Credit, 10_000),
    ]);
    journal.source_id.clear();
    assert_eq!(
        journal.validate().unwrap_err(),
        LedgerError::EmptyJournalField { field: "source_id" }
    );
}

#[test]
fn sale_journal_with_adjustments_posts_cost_and_tax_pairs() {
    let cost = JournalCost {
        cost_minor: 600,
        cogs_account_id: "cogs".into(),
        inventory_account_id: "inventory".into(),
    };
    let tax = JournalTax {
        tax_minor: 100,
        tax_account_id: "tax".into(),
    };
    let journal = sale_journal_with_adjustments(
        "tenant-1",
        "sale-9",
        "IDR",
        1_100,
        &[SaleTender {
            method: "cash".into(),
            amount_minor: 1_100,
        }],
        "sales",
        &std::collections::BTreeMap::from([("cash".to_string(), "cash".to_string())]),
        Some(&cost),
        Some(&tax),
    )
    .unwrap();
    assert_eq!(journal.validate(), Ok(()));
    let debits: i64 = journal
        .lines
        .iter()
        .filter(|line| line.direction == EntryDirection::Debit)
        .map(|line| line.amount_minor)
        .sum();
    let credits: i64 = journal
        .lines
        .iter()
        .filter(|line| line.direction == EntryDirection::Credit)
        .map(|line| line.amount_minor)
        .sum();
    assert_eq!((debits, credits), (1_700, 1_700));
    assert!(
        journal
            .lines
            .iter()
            .any(|line| line.account_id == "sales" && line.amount_minor == 1_000)
    );
    assert!(
        journal
            .lines
            .iter()
            .any(|line| line.account_id == "tax" && line.amount_minor == 100)
    );
    assert!(journal.lines.iter().any(|line| line.account_id == "cogs"
        && line.direction == EntryDirection::Debit
        && line.amount_minor == 600));
    assert!(
        journal
            .lines
            .iter()
            .any(|line| line.account_id == "inventory"
                && line.direction == EntryDirection::Credit
                && line.amount_minor == 600)
    );
}

#[test]
fn refund_journal_with_cost_returns_goods_to_inventory() {
    let cost = JournalCost {
        cost_minor: 300,
        cogs_account_id: "cogs".into(),
        inventory_account_id: "inventory".into(),
    };
    let journal = refund_journal_with_cost(
        "tenant-1",
        "refund-1",
        "sale-9",
        "IDR",
        1_000,
        &[SaleTender {
            method: "cash".into(),
            amount_minor: 1_000,
        }],
        "returns",
        &std::collections::BTreeMap::from([("cash".to_string(), "cash".to_string())]),
        Some(&cost),
    )
    .unwrap();
    assert_eq!(journal.validate(), Ok(()));
    assert!(
        journal
            .lines
            .iter()
            .any(|line| line.account_id == "inventory"
                && line.direction == EntryDirection::Debit
                && line.amount_minor == 300)
    );
    assert!(journal.lines.iter().any(|line| line.account_id == "cogs"
        && line.direction == EntryDirection::Credit
        && line.amount_minor == 300));
}
