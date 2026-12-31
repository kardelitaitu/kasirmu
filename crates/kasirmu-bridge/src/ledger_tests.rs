//! Journal-door and mapping-purpose tests for the general-ledger bridge.
//!
//! Mounted at the foot of `ledger.rs` with `#[cfg(test)] #[path]`, so
//! `use super::*` resolves the scoped doors and DTOs directly. The journal
//! list/get/reverse doors and the cogs/inventory/tax mapping purposes landed
//! without bridge-level tests; these pin their wire shapes, pagination
//! clamps, idempotent reversal, error arms, and permission gates against a
//! real migrated store database seeded through the harness store manager
//! (the `store-pin` store `TestBridge::token_granting` sessions resolve to).

use super::*;

use crate::testing::TestBridge;
use kasirmu_core::ledger::{EntryDirection, Journal, JournalLine};
use kasirmu_core::ledger_store::post_journal;

fn sale_journal(source_id: &str, amount_minor: i64) -> Journal {
    Journal {
        id: format!("sale:{source_id}"),
        tenant_id: DEFAULT_TENANT_ID.into(),
        source_type: "sale".into(),
        source_id: source_id.into(),
        description: format!("Sale {source_id}"),
        lines: vec![
            JournalLine {
                account_id: "cash".into(),
                currency: "IDR".into(),
                amount_minor,
                direction: EntryDirection::Debit,
            },
            JournalLine {
                account_id: "sales".into(),
                currency: "IDR".into(),
                amount_minor,
                direction: EntryDirection::Credit,
            },
        ],
    }
}

/// Seed the session store with a small chart and two committed sale journals.
fn seed_store(bridge: &TestBridge) {
    let conn = bridge.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    db.execute_batch(
        "INSERT INTO ledger_accounts (id, tenant_id, code, name, account_type, currency) VALUES
            ('cash', 'default', '1000', 'Cash', 'asset', 'IDR'),
            ('sales', 'default', '4000', 'Sales', 'revenue', 'IDR'),
            ('cogs-acct', 'default', '5000', 'Cost of goods sold', 'cost_of_goods_sold', 'IDR'),
            ('inventory-acct', 'default', '1200', 'Inventory', 'asset', 'IDR'),
            ('tax-acct', 'default', '2100', 'Tax payable', 'liability', 'IDR')",
    )
    .unwrap();
    post_journal(&db, &sale_journal("sale-1", 1_000)).unwrap();
    post_journal(&db, &sale_journal("sale-2", 2_500)).unwrap();
}

#[tokio::test]
async fn journal_list_paginates_and_detail_resolves_lines() {
    let bridge = TestBridge::new();
    let read = bridge.token_granting(permissions::SETTINGS_READ).await;
    seed_store(&bridge);
    let ctx = bridge.ctx();

    let all = list_ledger_journals_scoped(
        &ctx,
        ListLedgerJournalsArgs {
            limit: None,
            offset: None,
        },
        &read,
    )
    .await
    .unwrap();
    assert_eq!(all.len(), 2);
    assert!(all.iter().all(|journal| journal.currency == "IDR"));
    assert!(all.iter().all(|journal| journal.source_type == "sale"));
    assert!(all.iter().all(|journal| !journal.posted_at.is_empty()));
    let mut ids: Vec<&str> = all.iter().map(|journal| journal.id.as_str()).collect();
    ids.sort_unstable();
    assert_eq!(ids, ["sale:sale-1", "sale:sale-2"]);
    assert!(
        all.iter()
            .any(|journal| journal.description == "Sale sale-1" && journal.source_id == "sale-1")
    );

    // A zero page size clamps up to one row rather than listing nothing.
    let clamped = list_ledger_journals_scoped(
        &ctx,
        ListLedgerJournalsArgs {
            limit: Some(0),
            offset: None,
        },
        &read,
    )
    .await
    .unwrap();
    assert_eq!(clamped.len(), 1);

    // The second page holds the other journal, and an offset past the end
    // is an empty page, not an error.
    let second_page = list_ledger_journals_scoped(
        &ctx,
        ListLedgerJournalsArgs {
            limit: Some(1),
            offset: Some(1),
        },
        &read,
    )
    .await
    .unwrap();
    assert_eq!(second_page.len(), 1);
    assert_ne!(second_page[0].id, clamped[0].id);
    let past_end = list_ledger_journals_scoped(
        &ctx,
        ListLedgerJournalsArgs {
            limit: Some(999),
            offset: Some(50),
        },
        &read,
    )
    .await
    .unwrap();
    assert!(past_end.is_empty());

    let detail = get_ledger_journal_scoped(&ctx, "sale:sale-1".into(), &read)
        .await
        .unwrap()
        .expect("seeded journal resolves");
    assert_eq!(detail.tenant_id, DEFAULT_TENANT_ID);
    assert_eq!(detail.source_type, "sale");
    assert_eq!(detail.source_id, "sale-1");
    assert_eq!(detail.description, "Sale sale-1");
    assert_eq!(detail.currency, "IDR");
    assert_eq!(detail.lines.len(), 2);
    let debit = &detail.lines[0];
    assert_eq!(debit.account_id, "cash");
    assert_eq!(debit.account_code, "1000");
    assert_eq!(debit.account_name, "Cash");
    assert_eq!(debit.direction, "debit");
    assert_eq!(debit.amount_minor, 1_000);
    assert_eq!(debit.currency, "IDR");
    let credit = &detail.lines[1];
    assert_eq!(credit.account_id, "sales");
    assert_eq!(credit.account_code, "4000");
    assert_eq!(credit.account_name, "Sales");
    assert_eq!(credit.direction, "credit");
    assert_eq!(credit.amount_minor, 1_000);

    let missing = get_ledger_journal_scoped(&ctx, "sale:nope".into(), &read)
        .await
        .unwrap();
    assert!(missing.is_none(), "unknown journal is None, not an error");
}

#[tokio::test]
async fn journal_reversal_is_idempotent_and_refuses_bad_targets() {
    let bridge = TestBridge::new();
    let read = bridge.token_granting(permissions::SETTINGS_READ).await;
    let edit = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    seed_store(&bridge);
    let ctx = bridge.ctx();

    // Reversal is an edit: a read-only token is denied and posts nothing.
    let denied = reverse_ledger_journal_scoped(
        &ctx,
        ReverseLedgerJournalArgs {
            journal_id: "sale:sale-1".into(),
            reason: None,
        },
        &read,
    )
    .await;
    assert!(
        matches!(denied, Err(BridgeError::PermissionDenied(_))),
        "settings:read must not reverse a journal: {denied:?}"
    );

    let posted = reverse_ledger_journal_scoped(
        &ctx,
        ReverseLedgerJournalArgs {
            journal_id: "sale:sale-1".into(),
            reason: Some("wrong tender".into()),
        },
        &edit,
    )
    .await
    .unwrap();
    assert!(posted, "first reversal posts");

    // A retried click reports already-posted instead of double-posting.
    let retried = reverse_ledger_journal_scoped(
        &ctx,
        ReverseLedgerJournalArgs {
            journal_id: "sale:sale-1".into(),
            reason: Some("wrong tender".into()),
        },
        &edit,
    )
    .await
    .unwrap();
    assert!(!retried, "second reversal is idempotent");

    let reversal = get_ledger_journal_scoped(&ctx, "reversal:sale:sale-1".into(), &read)
        .await
        .unwrap()
        .expect("reversal journal resolves");
    assert_eq!(reversal.source_type, "reversal");
    assert_eq!(reversal.source_id, "sale:sale-1");
    assert!(reversal.description.contains("wrong tender"));
    assert_eq!(reversal.lines.len(), 2);
    assert!(
        reversal.lines.iter().any(|line| line.account_id == "cash"
            && line.direction == "credit"
            && line.amount_minor == 1_000),
        "cash leg mirrors to a credit: {:?}",
        reversal.lines
    );
    assert!(
        reversal.lines.iter().any(|line| line.account_id == "sales"
            && line.direction == "debit"
            && line.amount_minor == 1_000),
        "sales leg mirrors to a debit: {:?}",
        reversal.lines
    );

    let all = list_ledger_journals_scoped(
        &ctx,
        ListLedgerJournalsArgs {
            limit: None,
            offset: None,
        },
        &read,
    )
    .await
    .unwrap();
    assert_eq!(all.len(), 3, "two sales plus exactly one reversal");

    // A reversal cannot itself be reversed, and an unknown journal errors
    // rather than reporting a phantom already-posted.
    let double = reverse_ledger_journal_scoped(
        &ctx,
        ReverseLedgerJournalArgs {
            journal_id: "reversal:sale:sale-1".into(),
            reason: None,
        },
        &edit,
    )
    .await;
    assert!(
        matches!(&double, Err(BridgeError::Invalid(msg))
            if msg.contains("cannot be reversed again")),
        "reversal of a reversal must refuse: {double:?}"
    );
    let unknown = reverse_ledger_journal_scoped(
        &ctx,
        ReverseLedgerJournalArgs {
            journal_id: "sale:nope".into(),
            reason: None,
        },
        &edit,
    )
    .await;
    assert!(
        matches!(unknown, Err(BridgeError::Invalid(_))),
        "unknown journal must error: {unknown:?}"
    );

    // Without a reason the reversal description names only its source.
    let posted = reverse_ledger_journal_scoped(
        &ctx,
        ReverseLedgerJournalArgs {
            journal_id: "sale:sale-2".into(),
            reason: None,
        },
        &edit,
    )
    .await
    .unwrap();
    assert!(posted);
    let reversal = get_ledger_journal_scoped(&ctx, "reversal:sale:sale-2".into(), &read)
        .await
        .unwrap()
        .expect("second reversal resolves");
    assert_eq!(reversal.description, "Reversal of sale sale-2");
}

#[tokio::test]
async fn cogs_inventory_and_tax_mapping_purposes_round_trip() {
    let bridge = TestBridge::new();
    let read = bridge.token_granting(permissions::SETTINGS_READ).await;
    let edit = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    seed_store(&bridge);
    let ctx = bridge.ctx();

    for (purpose, account_id) in [
        ("cogs", "cogs-acct"),
        ("inventory", "inventory-acct"),
        ("tax", "tax-acct"),
    ] {
        let mapping = upsert_ledger_mapping_scoped(
            &ctx,
            UpsertLedgerMappingArgs {
                purpose: purpose.into(),
                method: None,
                account_id: account_id.into(),
            },
            &edit,
        )
        .await
        .unwrap();
        assert_eq!(mapping.purpose, purpose);
        assert_eq!(mapping.method, "");
        assert_eq!(mapping.account_id, account_id);
        assert_eq!(mapping.currency, "IDR");
        assert!(mapping.active);
        assert!(mapping.id.contains(purpose), "{}", mapping.id);
    }

    let mappings = list_ledger_mappings_scoped(&ctx, &read).await.unwrap();
    let mut purposes: Vec<&str> = mappings
        .iter()
        .map(|mapping| mapping.purpose.as_str())
        .collect();
    purposes.sort_unstable();
    assert_eq!(purposes, ["cogs", "inventory", "tax"]);

    // Deactivating one purpose leaves the others active.
    let changed = set_ledger_mapping_active_scoped(
        &ctx,
        SetLedgerMappingActiveArgs {
            purpose: "tax".into(),
            method: None,
            active: false,
        },
        &edit,
    )
    .await
    .unwrap();
    assert!(changed);
    let mappings = list_ledger_mappings_scoped(&ctx, &read).await.unwrap();
    assert!(
        mappings
            .iter()
            .any(|mapping| mapping.purpose == "tax" && !mapping.active)
    );
    assert!(
        mappings
            .iter()
            .any(|mapping| mapping.purpose == "cogs" && mapping.active)
    );

    // The new purposes take no tender method, an unknown purpose names the
    // full expected set, and tender still requires its method.
    let with_method = upsert_ledger_mapping_scoped(
        &ctx,
        UpsertLedgerMappingArgs {
            purpose: "cogs".into(),
            method: Some("cash".into()),
            account_id: "cogs-acct".into(),
        },
        &edit,
    )
    .await;
    assert!(
        matches!(&with_method, Err(BridgeError::Invalid(msg))
            if msg.contains("does not take a tender method")),
        "{with_method:?}"
    );
    let unknown = upsert_ledger_mapping_scoped(
        &ctx,
        UpsertLedgerMappingArgs {
            purpose: "bogus".into(),
            method: None,
            account_id: "cogs-acct".into(),
        },
        &edit,
    )
    .await;
    assert!(
        matches!(&unknown, Err(BridgeError::Invalid(msg))
            if msg.contains("cogs, inventory, or tax")),
        "{unknown:?}"
    );
    let tender_without_method = upsert_ledger_mapping_scoped(
        &ctx,
        UpsertLedgerMappingArgs {
            purpose: "tender".into(),
            method: None,
            account_id: "cash".into(),
        },
        &edit,
    )
    .await;
    assert!(
        matches!(&tender_without_method, Err(BridgeError::Invalid(msg))
            if msg.contains("requires a payment method")),
        "{tender_without_method:?}"
    );
}
