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
