//! Tests for the gift-cards module stub lifecycle.

use super::*;
use platform_kernel::Kernel;

/// Minimal stand-in for a dependency the kernel must resolve.
#[derive(Debug)]
struct StubModule(&'static str);

impl Module for StubModule {
    fn id(&self) -> ModuleId {
        self.0
    }
}

fn kernel_with_deps() -> Kernel {
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(StubModule("sales")))
        .expect("register sales stub");
    kernel
}

#[test]
fn module_id_matches_manifest() {
    assert_eq!(GiftCardsModule::new().id(), "giftcards");
    assert_eq!(MODULE_ID, "giftcards");
}

#[test]
fn declares_sales_dependency() {
    assert_eq!(GiftCardsModule::new().dependencies(), &["sales"]);
}

#[test]
fn manifest_json_matches_module_declaration() {
    let manifest = include_str!("../manifest.json");
    let parsed: serde_json::Value =
        serde_json::from_str(manifest).expect("manifest.json must be valid JSON");
    assert_eq!(parsed["id"], "giftcards");

    let declared: Vec<&str> = parsed["dependencies"]
        .as_array()
        .expect("dependencies must be an array")
        .iter()
        .map(|v| v.as_str().expect("dependency must be a string"))
        .collect();
    assert_eq!(declared, GiftCardsModule::new().dependencies().to_vec());
}

#[test]
fn full_lifecycle_through_kernel() {
    let mut kernel = kernel_with_deps();
    kernel
        .register(Box::new(GiftCardsModule::new()))
        .expect("register giftcards");
    assert!(kernel.is_registered("giftcards"));

    kernel.load_all().expect("load_all");
    kernel.start_all().expect("start_all");
    kernel.stop_all().expect("stop_all");

    assert!(kernel.is_registered("giftcards"));
}

#[test]
fn missing_dependency_is_rejected() {
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(GiftCardsModule::new()))
        .expect("register giftcards");
    assert!(kernel.load_all().is_err());
}

#[test]
fn duplicate_registration_fails() {
    use platform_kernel::{KernelError, ModuleStatus};

    let mut kernel = kernel_with_deps();
    kernel
        .register(Box::new(GiftCardsModule::new()))
        .expect("first registration");
    let err = kernel
        .register(Box::new(GiftCardsModule::new()))
        .expect_err("duplicate registration must refuse");
    assert!(
        matches!(err, KernelError::DuplicateModule(id) if id == "giftcards"),
        "expected DuplicateModule naming giftcards, got {err:?}"
    );
    // The refusal must not replace or wedge the original registration:
    // the first module still loads, starts, and stops under its id.
    assert_eq!(kernel.module_count(), 2);
    assert!(kernel.is_registered("giftcards"));
    kernel.load_all().expect("load_all after refused duplicate");
    kernel
        .start_all()
        .expect("start_all after refused duplicate");
    assert_eq!(
        kernel.module_status("giftcards"),
        Some(ModuleStatus::Started),
        "the original registration must survive a refused duplicate"
    );
    kernel.stop_all().expect("stop_all after refused duplicate");
}

#[test]
fn lifecycle_hooks_are_individually_ok() {
    let mut module = GiftCardsModule::new();
    assert!(module.on_load().is_ok());
    assert!(module.on_start().is_ok());
    assert!(module.on_stop().is_ok());
}

#[test]
fn validation_error_carries_field_and_message() {
    let err = GiftCardsError::validation("balance_minor", "must not be negative");
    assert!(err.to_string().contains("balance_minor"));
    assert!(err.to_string().contains("negative"));
}

#[test]
fn models_surface_reexports_types_and_pure_rules() {
    // The owning vertical names the types and rules; the definitions sit
    // in foundation so core can use them without an upward dependency.
    let input = IssueGiftCardInput {
        card_number: "GC-1".into(),
        initial_amount_minor: 5_000,
        currency: " IDR ".into(),
        issued_to: None,
        created_by: "staff-1".into(),
        expiry_date: None,
    };
    assert_eq!(models::validate_issue_input(&input).unwrap(), "IDR");
    let query = models::gift_card_list_query(&GiftCardFilter::default());
    assert!(query.params.is_empty());
    assert!(matches!(
        models::standalone_redemption_refusal(),
        GiftCardRefusal::Validation {
            field: "sale_id",
            ..
        }
    ));
}

fn gift_card(balance_minor: i64, status: &str, expiry_date: Option<&str>) -> GiftCard {
    GiftCard {
        id: "card-1".into(),
        card_number: "GC-1".into(),
        initial_balance_minor: balance_minor,
        current_balance_minor: balance_minor,
        currency: "IDR".into(),
        status: status.into(),
        issued_to: String::default(),
        issue_date: "2026-01-01T00:00:00.000Z".into(),
        expiry_date: expiry_date.map(str::to_owned),
        created_by: None,
        updated_at: "2026-01-01T00:00:00.000Z".into(),
    }
}

fn settlement_row(total_minor: i64) -> models::SaleSettlementRow {
    models::SaleSettlementRow {
        status: "pending".into(),
        tenant_id: models::LOCAL_TENANT_ID.into(),
        store_id: None,
        total_minor,
        tip_minor: 0,
        service_charge_minor: 0,
        currency: "IDR".into(),
    }
}

/// One redemption attempt through the doors exactly as checkout
/// composes them: positive amount, card state/balance, then the
/// sale's amount due. `Ok` means stored value may leave the card.
fn attempt_redemption(
    card: &GiftCard,
    amount_minor: i64,
    currency: Option<&str>,
    sale: &models::SaleSettlementRow,
    already_tendered: i64,
) -> Result<(), GiftCardRefusal> {
    models::validate_redeem_amount(amount_minor)?;
    models::validate_card_for_redemption(card, amount_minor, currency)?;
    models::validate_redemption_due(amount_minor, sale, "sale-1", 0, 0, 0, already_tendered)?;
    Ok(())
}

#[test]
fn split_redemptions_conserve_balance_and_sale_ceiling_under_failure_injection() {
    // Money conservation at this vertical's public surface: however a
    // card's stored value is split across redemption attempts against
    // one sale, the parts that leave the card never exceed the
    // opening balance or the sale ceiling, the balance never goes
    // negative, and refused attempts (non-positive amounts, frozen or
    // expired cards, wrong denomination, over-balance, over-due)
    // debit nothing. Deterministic LCG; no proptest dev-dependency
    // in this package.
    let opening_balance = 50_000_i64;
    let sale_ceiling = 30_000_i64;
    let sale = settlement_row(sale_ceiling);
    let mut remaining = opening_balance;
    let mut redeemed = 0_i64;
    let mut accepted = 0_u32;
    let mut refused = 0_u32;
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;

    for attempt in 0..512_u32 {
        // SplitMix64 step, then map onto a signed amount domain that
        // straddles zero, the balance, and the ceiling.
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        let amount = if attempt == 0 {
            100
        } else {
            (z % 70_001) as i64 - 10_000
        };

        // Failure injection on a fixed cadence: a frozen card, an
        // expired card, and a wrong-denomination tender must refuse
        // and leave every counter untouched, whatever the amount.
        let (card, currency) = if attempt % 7 == 3 {
            (gift_card(remaining, "frozen", None), Some("IDR"))
        } else if attempt % 11 == 5 {
            (
                gift_card(remaining, "active", Some("2020-01-01T00:00:00Z")),
                Some("IDR"),
            )
        } else if attempt % 13 == 6 {
            (gift_card(remaining, "active", None), Some("USD"))
        } else {
            (gift_card(remaining, "active", None), Some("IDR"))
        };
        let injected = attempt % 7 == 3 || attempt % 11 == 5 || attempt % 13 == 6;

        let before = (remaining, redeemed);
        match attempt_redemption(&card, amount, currency, &sale, redeemed) {
            Ok(()) => {
                assert!(
                    !injected,
                    "injected failure must refuse (attempt {attempt})"
                );
                assert!(amount > 0, "accepted amount must be positive");
                assert!(amount <= before.0, "accepted amount within balance");
                assert!(
                    amount <= sale_ceiling - before.1,
                    "accepted amount within amount due"
                );
                remaining -= amount;
                redeemed += amount;
                accepted += 1;
            }
            Err(_) => {
                assert_eq!(
                    (remaining, redeemed),
                    before,
                    "refused attempt {attempt} must debit nothing"
                );
                refused += 1;
            }
        }

        assert!(remaining >= 0, "balance never negative");
        assert!(redeemed <= opening_balance.min(sale_ceiling));
        assert_eq!(remaining + redeemed, opening_balance);
    }

    assert!(accepted > 0, "sequence must accept some redemptions");
    assert!(refused > 0, "sequence must refuse some attempts");

    // Exact split drain: parts summing to the whole leave zero, and
    // the next minor unit refuses at the balance door.
    let drain_sale = settlement_row(1_000);
    let mut drain_remaining = 1_000_i64;
    let mut drain_redeemed = 0_i64;
    for part in [333, 333, 334] {
        let card = gift_card(drain_remaining, "active", None);
        attempt_redemption(&card, part, Some("IDR"), &drain_sale, drain_redeemed)
            .expect("split part within balance and due");
        drain_remaining -= part;
        drain_redeemed += part;
    }
    assert_eq!(drain_remaining, 0);
    assert_eq!(drain_redeemed, 1_000);
    let empty = gift_card(drain_remaining, "active", None);
    assert!(attempt_redemption(&empty, 1, Some("IDR"), &drain_sale, drain_redeemed).is_err());
}

#[test]
fn missing_dependency_names_exact_dep_and_load_recovers_after_registration() {
    // Failure injection: `sales` absent at first load. The refusal
    // must name the exact module/dep pair (not just fail), and the
    // failed load must not poison the kernel — registering the
    // missing dependency and retrying loads cleanly.
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(GiftCardsModule::new()))
        .expect("register giftcards");

    match kernel.load_all() {
        Err(platform_kernel::KernelError::MissingDependency { module, dep }) => {
            assert_eq!(module, "giftcards");
            assert_eq!(dep, "sales");
        }
        other => panic!("expected MissingDependency, got {other:?}"),
    }
    assert!(!kernel.is_loaded());

    kernel
        .register(Box::new(StubModule("sales")))
        .expect("register sales stub late");
    kernel.load_all().expect("retry load_all after recovery");
    kernel.start_all().expect("start_all after recovery");
    kernel.stop_all().expect("stop_all after recovery");
}

#[test]
fn lifecycle_replay_refuses_double_start_and_restarts_after_stop() {
    // Replay discipline under the kernel's retry semantics: a retried
    // start_all after a FULL start is refused (only a retry after a
    // partial start resumes), and the property that matters is that
    // no lifecycle hook re-runs on
    // replay -- once issuance/redemption handlers register in on_load
    // or on_start, a replay that re-ran them could double-register a
    // redemption handler and debit a card twice for one sale. A stray
    // load_all while started must neither re-run on_load nor demote
    // the module, stop must be replayable without re-running on_stop,
    // and a stopped module must restart through a fresh load/start
    // cycle with each hook running exactly once more. Registration
    // order is giftcards-first to pin that dependency order, not
    // registration order, drives the lifecycle.
    //
    // The recording sales dependency is the observable: giftcards'
    // own hooks are log-only stubs with no counter to read, and a
    // status check alone cannot distinguish a skipped replay from a
    // re-run that landed back on Started.
    #[derive(Debug, Default)]
    struct HookCounts {
        loads: std::sync::atomic::AtomicUsize,
        starts: std::sync::atomic::AtomicUsize,
        stops: std::sync::atomic::AtomicUsize,
    }

    #[derive(Debug)]
    struct RecordingSales(std::sync::Arc<HookCounts>);

    impl Module for RecordingSales {
        fn id(&self) -> ModuleId {
            "sales"
        }

        fn on_load(&mut self) -> ModuleResult {
            self.0
                .loads
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }

        fn on_start(&mut self) -> ModuleResult {
            self.0
                .starts
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }

        fn on_stop(&mut self) -> ModuleResult {
            self.0
                .stops
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }
    }

    fn counts(hooks: &HookCounts) -> (usize, usize, usize) {
        use std::sync::atomic::Ordering::SeqCst;
        (
            hooks.loads.load(SeqCst),
            hooks.starts.load(SeqCst),
            hooks.stops.load(SeqCst),
        )
    }

    let hooks = std::sync::Arc::new(HookCounts::default());
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(GiftCardsModule::new()))
        .expect("register giftcards first");
    kernel
        .register(Box::new(RecordingSales(std::sync::Arc::clone(&hooks))))
        .expect("register sales stub");

    kernel.load_all().expect("first load_all");
    kernel.load_all().expect("replayed load_all is idempotent");
    assert_eq!(
        counts(&hooks),
        (1, 0, 0),
        "replayed load_all must not re-run on_load"
    );

    kernel.start_all().expect("first start_all");
    assert!(kernel.is_started());
    assert_eq!(counts(&hooks), (1, 1, 0));

    kernel
        .load_all()
        .expect("load_all while started is a no-op");
    assert!(kernel.is_started(), "stray load must not demote");
    assert_eq!(
        kernel.all_statuses().get("giftcards"),
        Some(&platform_kernel::ModuleStatus::Started)
    );
    assert_eq!(
        counts(&hooks),
        (1, 1, 0),
        "stray load_all while started must not re-run on_load"
    );

    // Replay: the retried start_all after a full start is refused,
    // without re-running any on_start.
    let err = kernel
        .start_all()
        .expect_err("replayed start_all after a full start is refused");
    assert!(
        matches!(
            err,
            platform_kernel::KernelError::Internal(ref msg)
                if msg == "kernel is already started; stop_all before starting again"
        ),
        "unexpected replay refusal: {err:?}"
    );
    let err = kernel
        .start_all()
        .expect_err("second replayed start_all is refused the same way");
    assert!(
        matches!(
            err,
            platform_kernel::KernelError::Internal(ref msg)
                if msg == "kernel is already started; stop_all before starting again"
        ),
        "unexpected replay refusal: {err:?}"
    );
    assert!(kernel.is_started());
    assert_eq!(
        kernel.all_statuses().get("giftcards"),
        Some(&platform_kernel::ModuleStatus::Started)
    );
    assert_eq!(
        counts(&hooks),
        (1, 1, 0),
        "replayed start_all must not re-run on_start"
    );

    kernel.stop_all().expect("first stop_all");
    assert!(!kernel.is_started());
    kernel.stop_all().expect("replayed stop_all is tolerated");
    assert_eq!(
        counts(&hooks),
        (1, 1, 1),
        "replayed stop_all must not re-run on_stop"
    );

    kernel.start_all().expect("restart after stop");
    assert!(kernel.is_started());
    assert_eq!(
        kernel.all_statuses().get("giftcards"),
        Some(&platform_kernel::ModuleStatus::Started)
    );
    assert_eq!(
        counts(&hooks),
        (2, 2, 1),
        "restart after stop must re-run on_load and on_start exactly once"
    );

    kernel.stop_all().expect("stop after restart");
    assert_eq!(counts(&hooks), (2, 2, 2));
}

#[test]
fn error_variants_carry_exact_fields() {
    // Exact variant/field pins: callers match on these shapes, and a
    // field/message swap in `validation` would survive a
    // substring-only assertion.
    match GiftCardsError::validation("balance_minor", "must not be negative") {
        GiftCardsError::Validation { field, message } => {
            assert_eq!(field, "balance_minor");
            assert_eq!(message, "must not be negative");
        }
        other => panic!("expected Validation, got {other:?}"),
    }

    match (GiftCardsError::NotFound {
        entity: "gift_card",
        id: "card-42".into(),
    }) {
        GiftCardsError::NotFound { entity, id } => {
            assert_eq!(entity, "gift_card");
            assert_eq!(id, "card-42");
        }
        other => panic!("expected NotFound, got {other:?}"),
    }

    // A missing-row database error converts through `#[from]` into
    // the Db variant, keeping the rusqlite error as its source.
    let err = GiftCardsError::from(rusqlite::Error::QueryReturnedNoRows);
    assert!(matches!(err, GiftCardsError::Db(_)));
    assert!(std::error::Error::source(&err).is_some());
}

#[test]
fn redemption_replay_honours_only_the_exact_original_amount() {
    // Idempotent-replay door at this vertical's public surface (the
    // GIFT-CARD-REDEEM-AMOUNT-REPLAY-01 class): the replay key is
    // (card, sale) and the stored ledger delta is negative, so only
    // a replay of the exact original amount may answer Ok. A
    // different amount must refuse on `amount_minor` — answering Ok
    // would book a tender that never left the card — and a corrupt
    // `i64::MIN` delta must refuse, never panic on negation.
    models::validate_replay_amount(-5_000, 5_000, "sale-1", "IDR")
        .expect("exact replay is honoured");

    for replayed in [4_999, 5_001] {
        match models::validate_replay_amount(-5_000, replayed, "sale-1", "IDR") {
            Err(GiftCardRefusal::Validation { field, .. }) => {
                assert_eq!(field, "amount_minor");
            }
            other => panic!("expected amount_minor refusal for {replayed}, got {other:?}"),
        }
    }

    for replayed in [0, -5_000] {
        match models::validate_replay_amount(-5_000, replayed, "sale-1", "IDR") {
            Err(GiftCardRefusal::Validation { field, .. }) => {
                assert_eq!(field, "amount_minor");
            }
            other => panic!("expected amount_minor refusal for {replayed}, got {other:?}"),
        }
    }

    match models::validate_replay_amount(i64::MIN, 5_000, "sale-1", "IDR") {
        Err(GiftCardRefusal::Validation { field, .. }) => {
            assert_eq!(field, "amount_minor");
        }
        other => panic!("expected amount_minor refusal for corrupt delta, got {other:?}"),
    }
}

fn refusal_field<T: std::fmt::Debug>(result: Result<T, GiftCardRefusal>) -> &'static str {
    match result {
        Err(GiftCardRefusal::Validation { field, .. }) => field,
        other => panic!("expected Validation refusal, got {other:?}"),
    }
}

#[test]
fn error_display_formats_are_exact() {
    // Display is the operator-facing contract of this error type; a
    // swapped field/message or entity/id would survive substring
    // assertions, so pin the whole rendering.
    assert_eq!(
        GiftCardsError::validation("balance_minor", "must not be negative").to_string(),
        "validation error on balance_minor: must not be negative"
    );
    assert_eq!(
        GiftCardsError::NotFound {
            entity: "gift_card",
            id: "card-42".into(),
        }
        .to_string(),
        "not found: gift_card card-42"
    );
    assert_eq!(
        GiftCardsError::from(rusqlite::Error::QueryReturnedNoRows).to_string(),
        format!("database error: {}", rusqlite::Error::QueryReturnedNoRows)
    );
}

#[test]
fn issue_and_top_up_amount_boundaries() {
    // Minting doors: zero/negative stored value must never be created,
    // and the money ceiling (1e12 minor units) is inclusive at the top.
    let issue = |amount: i64, number: &str, currency: &str| IssueGiftCardInput {
        card_number: number.into(),
        initial_amount_minor: amount,
        currency: currency.into(),
        issued_to: None,
        created_by: "staff-1".into(),
        expiry_date: None,
    };
    for amount in [0, -1, i64::MIN] {
        match models::validate_issue_input(&issue(amount, "GC-1", "IDR")) {
            Err(GiftCardRefusal::Validation { field, .. }) => {
                assert_eq!(field, "initial_amount_minor", "amount {amount}");
            }
            other => panic!("expected refusal for issue amount {amount}, got {other:?}"),
        }
    }
    assert_eq!(
        models::validate_issue_input(&issue(1, "GC-1", "idr")).unwrap(),
        "IDR"
    );
    assert!(models::validate_issue_input(&issue(1_000_000_000_000, "GC-1", "IDR")).is_ok());
    match models::validate_issue_input(&issue(1_000_000_000_001, "GC-1", "IDR")) {
        Err(GiftCardRefusal::Validation { field, .. }) => {
            assert_eq!(field, "initial_amount_minor");
        }
        other => panic!("expected ceiling refusal, got {other:?}"),
    }
    match models::validate_issue_input(&issue(100, "  ", "IDR")) {
        Err(GiftCardRefusal::Validation { field, .. }) => assert_eq!(field, "card_number"),
        other => panic!("expected card_number refusal, got {other:?}"),
    }
    match models::validate_issue_input(&issue(100, "GC-1", "ID")) {
        Err(GiftCardRefusal::Validation { field, .. }) => assert_eq!(field, "currency"),
        other => panic!("expected currency refusal, got {other:?}"),
    }

    for amount in [0, -1] {
        assert_eq!(
            refusal_field(models::validate_top_up_amount(amount)),
            "amount_minor"
        );
    }
    assert!(models::validate_top_up_amount(1).is_ok());
    assert!(models::validate_top_up_amount(1_000_000_000_000).is_ok());
    assert_eq!(
        refusal_field(models::validate_top_up_amount(1_000_000_000_001)),
        "amount_minor"
    );
    assert_eq!(
        refusal_field(models::validate_top_up_amount(i64::MAX)),
        "amount_minor"
    );
}

#[test]
fn freeze_unfreeze_transition_matrix() {
    assert!(models::validate_freeze_status("active").is_ok());
    for status in ["frozen", "expired", "redeemed", ""] {
        assert_eq!(
            refusal_field(models::validate_freeze_status(status)),
            "status",
            "freeze from {status:?}"
        );
    }
    assert!(models::validate_unfreeze_status("frozen").is_ok());
    for status in ["active", "expired", "redeemed", ""] {
        assert_eq!(
            refusal_field(models::validate_unfreeze_status(status)),
            "status",
            "unfreeze from {status:?}"
        );
    }
}

#[test]
fn top_up_card_door_order_expiry_and_currency() {
    // A frozen card may top up (it reactivates), but expiry and
    // denomination still refuse, in status -> expiry -> currency order:
    // crediting an expired card would mint value redemption can never
    // release (GIFT-CARD-TOPUP-IGNORES-EXPIRY-01 class).
    let frozen = gift_card(5_000, "frozen", None);
    assert!(models::validate_card_for_top_up(&frozen, Some("IDR")).is_ok());
    assert!(models::validate_card_for_top_up(&frozen, None).is_ok());

    let frozen_expired = gift_card(5_000, "frozen", Some("2020-01-01T00:00:00Z"));
    assert_eq!(
        refusal_field(models::validate_card_for_top_up(
            &frozen_expired,
            Some("USD")
        )),
        "expiry_date",
        "expiry is reported before currency"
    );

    let active = gift_card(5_000, "active", None);
    assert_eq!(
        models::validate_card_for_top_up(&active, Some("USD")).unwrap_err(),
        GiftCardRefusal::CurrencyMismatch("IDR".into(), "USD".into())
    );

    let redeemed_expired = gift_card(0, "redeemed", Some("2020-01-01T00:00:00Z"));
    assert_eq!(
        refusal_field(models::validate_card_for_top_up(
            &redeemed_expired,
            Some("USD")
        )),
        "status",
        "status is reported before expiry and currency"
    );
}

#[test]
fn sale_for_redemption_scope_doors() {
    let mut sale = settlement_row(10_000);
    assert!(models::validate_sale_for_redemption(&sale, "sale-1", "IDR", None).is_ok());
    sale.status = "active".into();
    assert!(models::validate_sale_for_redemption(&sale, "sale-1", "IDR", None).is_ok());

    sale.tenant_id = "other-tenant".into();
    assert_eq!(
        refusal_field(models::validate_sale_for_redemption(
            &sale, "sale-1", "IDR", None
        )),
        "tenant_id"
    );
    sale.tenant_id = models::LOCAL_TENANT_ID.into();

    sale.store_id = Some("store-2".into());
    assert_eq!(
        refusal_field(models::validate_sale_for_redemption(
            &sale,
            "sale-1",
            "IDR",
            Some("store-1")
        )),
        "store_id"
    );
    assert_eq!(
        refusal_field(models::validate_sale_for_redemption(
            &sale, "sale-1", "IDR", None
        )),
        "store_id",
        "a stamped sale with no primary store to verify against refuses"
    );
    assert!(models::validate_sale_for_redemption(&sale, "sale-1", "IDR", Some("store-2")).is_ok());
    sale.store_id = None;

    for status in ["completed", "voided", "refunded"] {
        sale.status = status.into();
        assert_eq!(
            refusal_field(models::validate_sale_for_redemption(
                &sale, "sale-1", "IDR", None
            )),
            "sale_id",
            "closed sale status {status}"
        );
    }
    sale.status = "pending".into();
    assert_eq!(
        models::validate_sale_for_redemption(&sale, "sale-1", "USD", None).unwrap_err(),
        GiftCardRefusal::CurrencyMismatch("USD".into(), "IDR".into()),
        "mismatch names card denomination first, sale currency second"
    );
}

#[test]
fn sale_for_redemption_door_order_multi_fault() {
    // Door order is tenant -> store -> open status -> denomination.
    // Single-fault pins cannot kill a door-reorder mutant, so stack
    // every fault at once and peel them off one at a time: the
    // refusal must name the first remaining fault at each step, and
    // no step may fall through to a later door (or to Ok) while an
    // earlier scope fault stands.
    let mut sale = settlement_row(10_000);
    sale.tenant_id = "other-tenant".into();
    sale.store_id = Some("store-2".into());
    sale.status = "completed".into();
    // Card currency "USD" also mismatches the sale's "IDR".
    assert_eq!(
        refusal_field(models::validate_sale_for_redemption(
            &sale,
            "sale-1",
            "USD",
            Some("store-1")
        )),
        "tenant_id",
        "tenant scope is reported before store, status, and currency"
    );

    sale.tenant_id = models::LOCAL_TENANT_ID.into();
    assert_eq!(
        refusal_field(models::validate_sale_for_redemption(
            &sale,
            "sale-1",
            "USD",
            Some("store-1")
        )),
        "store_id",
        "store scope is reported before status and currency"
    );
    assert_eq!(
        refusal_field(models::validate_sale_for_redemption(
            &sale, "sale-1", "USD", None
        )),
        "store_id",
        "unverifiable store stamp still wins over status and currency"
    );

    assert_eq!(
        refusal_field(models::validate_sale_for_redemption(
            &sale,
            "sale-1",
            "USD",
            Some("store-2")
        )),
        "sale_id",
        "closed status is reported before currency"
    );

    sale.status = "pending".into();
    assert_eq!(
        models::validate_sale_for_redemption(&sale, "sale-1", "USD", Some("store-2")).unwrap_err(),
        GiftCardRefusal::CurrencyMismatch("USD".into(), "IDR".into()),
        "denomination is the last door"
    );
    assert!(
        models::validate_sale_for_redemption(&sale, "sale-1", "IDR", Some("store-2")).is_ok(),
        "peeling every fault admits the sale"
    );
}

#[test]
fn currency_and_expiry_refusal_doors() {
    assert!(models::refuse_currency_mismatch(None, "IDR").is_ok());
    assert!(models::refuse_currency_mismatch(Some("IDR"), "IDR").is_ok());
    assert_eq!(
        models::refuse_currency_mismatch(Some("USD"), "IDR").unwrap_err(),
        GiftCardRefusal::CurrencyMismatch("IDR".into(), "USD".into())
    );

    assert!(models::refuse_expired_card(None).is_ok());
    assert!(models::refuse_expired_card(Some("2999-01-01T00:00:00Z")).is_ok());
    assert_eq!(
        refusal_field(models::refuse_expired_card(Some("2020-01-01T00:00:00Z"))),
        "expiry_date"
    );
    // An unparseable stored expiry fails safe as expired, never open.
    assert_eq!(
        refusal_field(models::refuse_expired_card(Some("not-a-date"))),
        "expiry_date"
    );
    // The at-a-given-instant door is part of this surface; its exact
    // boundary is pinned in foundation, where chrono is available.
    let _at_door = models::refuse_expired_card_at;
}

#[test]
fn ledger_notes_carry_amount_and_currency_fallback() {
    assert_eq!(models::parse_currency_or_usd("IDR").to_string(), "IDR");
    assert_eq!(models::parse_currency_or_usd("garbage!").to_string(), "USD");
    assert_eq!(models::parse_currency_or_usd("").to_string(), "USD");

    let issue = models::issue_ledger_note(5_000, "IDR");
    assert!(issue.starts_with("Issued gift card with "), "{issue}");
    assert_ne!(
        issue,
        models::issue_ledger_note(6_000, "IDR"),
        "note must carry the issued amount"
    );
    let redeem = models::redeem_ledger_note(5_000, "IDR", "sale-1");
    assert!(redeem.starts_with("Redeemed "), "{redeem}");
    assert!(redeem.ends_with(" on sale sale-1"), "{redeem}");
    assert_ne!(redeem, models::redeem_ledger_note(6_000, "IDR", "sale-1"));
    let top_up = models::top_up_ledger_note(5_000, "IDR");
    assert!(top_up.starts_with("Top-up of "), "{top_up}");
    assert_eq!(top_up, "Top-up of 5000");
    assert_ne!(top_up, models::top_up_ledger_note(6_000, "IDR"));
}

#[test]
fn list_query_full_filter_params_and_escaping() {
    let full: models::GiftCardListQuery = models::gift_card_list_query(&GiftCardFilter {
        search: Some("50%_\\".into()),
        status: Some("active".into()),
        issued_to: Some("cust".into()),
        min_balance: Some(5_000),
    });
    assert!(full.sql.contains("g.card_number LIKE ?1"), "{}", full.sql);
    assert!(full.sql.contains("g.status = ?2"), "{}", full.sql);
    assert!(full.sql.contains("g.issued_to LIKE ?3"), "{}", full.sql);
    assert!(
        full.sql.contains("g.current_balance_minor >= ?4"),
        "{}",
        full.sql
    );
    assert_eq!(
        full.params,
        vec![
            models::GiftCardListParam::Text("%50\\%\\_\\\\%".into()),
            models::GiftCardListParam::Text("active".into()),
            models::GiftCardListParam::Text("%cust%".into()),
            models::GiftCardListParam::MinBalance(5_000),
        ],
        "LIKE wildcards in user input are escaped, params in placeholder order"
    );

    // A lone balance floor is placeholder ?1 and a lower bound.
    let floor_only = models::gift_card_list_query(&GiftCardFilter {
        min_balance: Some(0),
        ..GiftCardFilter::default()
    });
    assert!(
        floor_only.sql.contains("g.current_balance_minor >= ?1"),
        "{}",
        floor_only.sql
    );
    assert_eq!(
        floor_only.params,
        vec![models::GiftCardListParam::MinBalance(0)]
    );
}

#[test]
fn redemption_result_types_carry_balance_after() {
    let card = gift_card(3_000, "active", None);
    let transaction = GiftCardTransaction {
        id: "txn-1".into(),
        gift_card_id: card.id.clone(),
        sale_id: Some("sale-1".into()),
        txn_type: "redeem".into(),
        amount_minor: -2_000,
        balance_after_minor: 3_000,
        notes: models::redeem_ledger_note(2_000, "IDR", "sale-1"),
        created_at: "2026-01-01T00:00:00.000Z".into(),
    };
    let result = RedeemGiftCardResult {
        card: card.clone(),
        transaction: transaction.clone(),
    };
    assert_eq!(result.card.current_balance_minor, 3_000);
    assert_eq!(
        result.transaction.balance_after_minor,
        5_000 + result.transaction.amount_minor,
        "balance-after is opening balance plus the signed delta"
    );
    assert_eq!(result.transaction.sale_id.as_deref(), Some("sale-1"));

    let with_transactions = GiftCardWithTransactions {
        card,
        transactions: vec![transaction],
    };
    assert_eq!(with_transactions.transactions.len(), 1);
    assert_eq!(with_transactions.transactions[0].txn_type, "redeem");
}

#[test]
fn nested_debug_never_prints_the_bearer_card_number() {
    // Twin/parity with the foundation redaction (73e721cc6): since the
    // PIN was removed the card number is the sole bearer credential
    // for the balance. `GiftCard` and `IssueGiftCardInput` redact it
    // in their hand-written `Debug`, but the wrappers this vertical
    // re-exports (`RedeemGiftCardResult`, `GiftCardWithTransactions`)
    // DERIVE `Debug` — a derive that ever stopped delegating to the
    // card's redacting impl, or a new field carrying the number,
    // would hand a redeemable card to any stray `{:?}` log line.
    // Pin the whole nested rendering at this owning surface, with
    // the log-safe handles (id, balance, status) still visible.
    const BEARER: &str = "GC-BEARER-987654321";
    let mut card = gift_card(3_000, "active", None);
    card.card_number = BEARER.into();
    let transaction = GiftCardTransaction {
        id: "txn-1".into(),
        gift_card_id: card.id.clone(),
        sale_id: Some("sale-1".into()),
        txn_type: "redeem".into(),
        amount_minor: -2_000,
        balance_after_minor: 3_000,
        notes: models::redeem_ledger_note(2_000, "IDR", "sale-1"),
        created_at: "2026-01-01T00:00:00.000Z".into(),
    };

    let result = RedeemGiftCardResult {
        card: card.clone(),
        transaction: transaction.clone(),
    };
    let dbg = format!("{result:?}");
    assert!(
        !dbg.contains(BEARER),
        "RedeemGiftCardResult Debug leaked card_number: {dbg}"
    );
    assert!(dbg.contains("<redacted>"), "{dbg}");
    assert!(
        dbg.contains("card-1"),
        "id stays the log-safe handle: {dbg}"
    );
    assert!(dbg.contains("3000"), "balance stays visible: {dbg}");

    let with_transactions = GiftCardWithTransactions {
        card: card.clone(),
        transactions: vec![transaction],
    };
    let dbg = format!("{with_transactions:?}");
    assert!(
        !dbg.contains(BEARER),
        "GiftCardWithTransactions Debug leaked card_number: {dbg}"
    );
    assert!(dbg.contains("<redacted>"), "{dbg}");

    let issue = IssueGiftCardInput {
        card_number: BEARER.into(),
        initial_amount_minor: 5_000,
        currency: "IDR".into(),
        issued_to: None,
        created_by: "staff-1".into(),
        expiry_date: None,
    };
    let dbg = format!("{issue:?}");
    assert!(
        !dbg.contains(BEARER),
        "IssueGiftCardInput Debug leaked card_number: {dbg}"
    );
    assert!(dbg.contains("<redacted>"), "{dbg}");
    assert!(dbg.contains("5000"), "issued amount stays visible: {dbg}");
}

#[test]
fn redemption_due_ceiling_arithmetic_at_this_surface() {
    // The amount-due ceiling is the money bound on redemption: stored
    // value may leave the card only up to what the sale actually owes.
    // Pin the whole derivation at this vertical's public surface — a
    // dropped tip/service term, a max() for min(), or a negative
    // tendered sum read as headroom each let a card pay more than the
    // sale is worth.
    let mut sale = settlement_row(10_000);
    sale.tip_minor = 300;
    sale.service_charge_minor = 200;

    // Line-derived ceiling (6000 + 500 tax + 300 tip + 200 service)
    // is smaller than the stored total, so it caps the due; the exact
    // due is redeemable, one minor unit more refuses.
    assert_eq!(
        models::validate_redemption_due(7_000, &sale, "sale-1", 2, 6_000, 500, 0).unwrap(),
        7_000
    );
    assert_eq!(
        refusal_field(models::validate_redemption_due(
            7_001, &sale, "sale-1", 2, 6_000, 500, 0
        )),
        "amount_minor"
    );

    // A stored total smaller than the lines caps instead: the ceiling
    // is the smaller of the two, never the larger.
    sale.total_minor = 5_000;
    assert_eq!(
        models::validate_redemption_due(5_000, &sale, "sale-1", 2, 9_000, 0, 0).unwrap(),
        5_000
    );
    assert_eq!(
        refusal_field(models::validate_redemption_due(
            5_001, &sale, "sale-1", 2, 9_000, 0, 0
        )),
        "amount_minor"
    );

    // No line rows (legacy/manual sale): the stored total is the
    // ceiling and the line sums are not consulted at all, however
    // corrupt.
    sale.total_minor = 10_000;
    assert_eq!(
        models::validate_redemption_due(10_000, &sale, "sale-1", 0, i64::MAX, i64::MAX, 0).unwrap(),
        10_000
    );

    // Partial tender reduces the due exactly; a fully tendered sale
    // has nothing due and refuses on the sale, not the amount.
    assert_eq!(
        models::validate_redemption_due(4_000, &sale, "sale-1", 0, 0, 0, 6_000).unwrap(),
        4_000
    );
    assert_eq!(
        refusal_field(models::validate_redemption_due(
            1, &sale, "sale-1", 0, 0, 0, 10_000
        )),
        "sale_id"
    );
    assert_eq!(
        refusal_field(models::validate_redemption_due(
            1, &sale, "sale-1", 0, 0, 0, 10_001
        )),
        "sale_id"
    );

    // A negative tendered sum (corrupt/synced payment rows) counts as
    // nothing tendered, never as headroom above the ceiling.
    assert_eq!(
        models::validate_redemption_due(10_000, &sale, "sale-1", 0, 0, 0, -5_000).unwrap(),
        10_000
    );
    assert_eq!(
        refusal_field(models::validate_redemption_due(
            10_001, &sale, "sale-1", 0, 0, 0, -5_000
        )),
        "amount_minor"
    );

    // Ceiling arithmetic overflow refuses as MoneyOverflow with the
    // exact operands, whether the tax term or the tip term overflows;
    // it never wraps into a small or negative ceiling.
    assert_eq!(
        models::validate_redemption_due(1, &sale, "sale-1", 1, i64::MAX, 1, 0).unwrap_err(),
        GiftCardRefusal::MoneyOverflow {
            left: i64::MAX,
            right: 1,
            currency: "IDR".into(),
        }
    );
    sale.tip_minor = 1;
    sale.service_charge_minor = 0;
    assert!(matches!(
        models::validate_redemption_due(1, &sale, "sale-1", 1, i64::MAX, 0, 0),
        Err(GiftCardRefusal::MoneyOverflow { .. })
    ));
    sale.tip_minor = 300;
    sale.service_charge_minor = 200;

    // A non-positive stored total owes nothing; an extreme
    // ceiling/tendered pair refuses as nothing due instead of
    // panicking on the subtraction.
    sale.total_minor = 0;
    assert_eq!(
        refusal_field(models::validate_redemption_due(
            1, &sale, "sale-1", 0, 0, 0, 0
        )),
        "sale_id"
    );
    sale.total_minor = i64::MIN;
    assert_eq!(
        refusal_field(models::validate_redemption_due(
            1,
            &sale,
            "sale-1",
            0,
            0,
            0,
            i64::MAX
        )),
        "sale_id"
    );

    // The amount door runs before the due derivation: a non-positive
    // redemption refuses on the amount even against a sale with
    // nothing due.
    for amount in [0, -1, i64::MIN] {
        assert_eq!(
            refusal_field(models::validate_redemption_due(
                amount, &sale, "sale-1", 0, 0, 0, 0
            )),
            "amount_minor",
            "amount {amount}"
        );
    }
}

#[test]
fn card_for_redemption_door_order_and_balance_boundary() {
    // Door order is status -> expiry -> currency -> balance, so the
    // refusal a cashier sees names the first thing wrong with the
    // card, and a wrong-denomination tender on a well-funded card is
    // a currency error, never "insufficient balance".
    let frozen_expired = gift_card(100, "frozen", Some("2020-01-01T00:00:00Z"));
    assert_eq!(
        refusal_field(models::validate_card_for_redemption(
            &frozen_expired,
            10_000,
            Some("USD")
        )),
        "status"
    );

    let active_expired = gift_card(100, "active", Some("2020-01-01T00:00:00Z"));
    assert_eq!(
        refusal_field(models::validate_card_for_redemption(
            &active_expired,
            10_000,
            Some("USD")
        )),
        "expiry_date"
    );

    let active = gift_card(100, "active", None);
    assert_eq!(
        models::validate_card_for_redemption(&active, 10_000, Some("USD")).unwrap_err(),
        GiftCardRefusal::CurrencyMismatch("IDR".into(), "USD".into()),
        "currency is reported before balance, card denomination first"
    );

    // Balance boundary is inclusive: the exact remaining balance
    // redeems, one minor unit more refuses on the balance field.
    assert!(models::validate_card_for_redemption(&active, 100, Some("IDR")).is_ok());
    assert!(models::validate_card_for_redemption(&active, 100, None).is_ok());
    assert_eq!(
        refusal_field(models::validate_card_for_redemption(
            &active,
            101,
            Some("IDR")
        )),
        "current_balance_minor"
    );

    // A corrupt negative stored balance spends nothing: even a single
    // minor unit refuses at the balance door.
    let negative = gift_card(-5_000, "active", None);
    assert_eq!(
        refusal_field(models::validate_card_for_redemption(
            &negative,
            1,
            Some("IDR")
        )),
        "current_balance_minor"
    );

    // Status identity is exact: case or padding variants of "active"
    // are not active, so a synced/garbled status can never spend.
    for status in ["Active", "ACTIVE", " active", "active "] {
        let card = gift_card(100, status, None);
        assert_eq!(
            refusal_field(models::validate_card_for_redemption(&card, 1, Some("IDR"))),
            "status",
            "status {status:?}"
        );
    }

    // Denomination identity is exact too: a lower-case caller currency
    // does not match the canonical stored code (callers canonicalise
    // at issue; the money doors string-compare).
    assert_eq!(
        models::validate_card_for_redemption(&active, 1, Some("idr")).unwrap_err(),
        GiftCardRefusal::CurrencyMismatch("IDR".into(), "idr".into())
    );

    // The amount door itself: non-positive refuses, and so does any
    // amount past the money ceiling (balance/due doors bound the
    // rest later).
    for amount in [0, -1, i64::MIN] {
        assert_eq!(
            refusal_field(models::validate_redeem_amount(amount)),
            "amount_minor",
            "amount {amount}"
        );
    }
    assert!(models::validate_redeem_amount(1).is_ok());
    assert!(models::validate_redeem_amount(1_000_000_000_000).is_ok());
    assert_eq!(
        refusal_field(models::validate_redeem_amount(i64::MAX)),
        "amount_minor",
        "amount past the money ceiling refuses"
    );
}

#[test]
fn issue_input_door_order_created_by_and_expiry() {
    // Mutation pins: reordering the issue doors, or dropping the
    // created_by / expiry checks, survived — only amount, card
    // number and currency were exercised, one fault at a time. Door
    // order matters: the first refusal is the one the operator sees,
    // and an unparseable expiry stored verbatim would read as
    // expired at redemption, minting value that can never be spent.
    let base = IssueGiftCardInput {
        card_number: "GC-1".into(),
        initial_amount_minor: 5_000,
        currency: "IDR".into(),
        issued_to: None,
        created_by: "staff-1".into(),
        expiry_date: None,
    };
    let with = |mutate: &dyn Fn(&mut IssueGiftCardInput)| {
        let mut input = base.clone();
        mutate(&mut input);
        models::validate_issue_input(&input)
    };

    assert_eq!(
        refusal_field(with(&|i| {
            i.initial_amount_minor = 0;
            i.card_number = "  ".into();
        })),
        "initial_amount_minor",
        "amount is reported before card number"
    );
    assert_eq!(
        refusal_field(with(&|i| {
            i.card_number = String::default();
            i.currency = "ID".into();
        })),
        "card_number",
        "card number is reported before currency"
    );
    assert_eq!(
        refusal_field(with(&|i| {
            i.currency = "ID".into();
            i.created_by = "  ".into();
        })),
        "currency",
        "currency is reported before created_by"
    );
    assert_eq!(
        refusal_field(with(&|i| {
            i.created_by = String::default();
            i.expiry_date = Some("not-a-date".into());
        })),
        "created_by",
        "created_by is reported before expiry"
    );
    for expiry in [
        "2999-01-01",
        " 2999-01-01T00:00:00Z",
        "2020-01-01T00:00:00Z",
    ] {
        assert_eq!(
            refusal_field(with(&|i| i.expiry_date = Some(expiry.into()))),
            "expiry_date",
            "expiry {expiry:?} refuses (date-only/padded unparseable, past expired)"
        );
    }
    assert_eq!(
        with(&|i| i.expiry_date = Some("2999-01-01T00:00:00Z".into())).unwrap(),
        "IDR",
        "a future RFC 3339 expiry issues cleanly"
    );
}

#[test]
fn list_query_subset_placeholder_numbering_and_params() {
    // Mutation pins: placeholder numbering for filter subsets survived
    // — only the full set and the lone balance floor were pinned, so
    // a builder that always numbers from the full-set positions (or
    // drops a lone filter) would bind the wrong values at runtime.
    let status_only = models::gift_card_list_query(&GiftCardFilter {
        status: Some("frozen".into()),
        ..GiftCardFilter::default()
    });
    assert!(
        status_only.sql.contains("g.status = ?1"),
        "{}",
        status_only.sql
    );
    assert_eq!(
        status_only.params,
        vec![models::GiftCardListParam::Text("frozen".into())]
    );

    let issued_only = models::gift_card_list_query(&GiftCardFilter {
        issued_to: Some("a_b".into()),
        ..GiftCardFilter::default()
    });
    assert!(
        issued_only.sql.contains("g.issued_to LIKE ?1"),
        "{}",
        issued_only.sql
    );
    assert_eq!(
        issued_only.params,
        vec![models::GiftCardListParam::Text("%a\\_b%".into())],
        "issued-to substring escapes LIKE wildcards"
    );

    let search_and_floor = models::gift_card_list_query(&GiftCardFilter {
        search: Some("GC".into()),
        min_balance: Some(-5),
        ..GiftCardFilter::default()
    });
    assert!(
        search_and_floor.sql.contains("g.card_number LIKE ?1"),
        "{}",
        search_and_floor.sql
    );
    assert!(
        search_and_floor
            .sql
            .contains("g.current_balance_minor >= ?2"),
        "{}",
        search_and_floor.sql
    );
    assert_eq!(
        search_and_floor.params,
        vec![
            models::GiftCardListParam::Text("%GC%".into()),
            models::GiftCardListParam::MinBalance(-5),
        ],
        "params stay in placeholder order, floor verbatim"
    );
    assert!(
        search_and_floor.sql.contains("ORDER BY g.updated_at DESC"),
        "{}",
        search_and_floor.sql
    );
}

#[test]
fn validation_takes_owned_text_and_manifest_contract_is_exact() {
    // Mutation pins: validation() with an owned String message (the
    // shape callers formatting a refusal actually pass) and the
    // manifest permission/capability contract survived — only a
    // &'static str message and id/dependencies were compared.
    match GiftCardsError::validation("balance_minor", String::from("must not be negative")) {
        GiftCardsError::Validation { field, message } => {
            assert_eq!(field, "balance_minor");
            assert_eq!(message, "must not be negative");
        }
        other => panic!("expected Validation, got {other:?}"),
    }
    match GiftCardsError::validation("balance_minor", std::borrow::Cow::Borrowed("borrowed")) {
        GiftCardsError::Validation { message, .. } => assert_eq!(message, "borrowed"),
        other => panic!("expected Validation, got {other:?}"),
    }

    let manifest = include_str!("../manifest.json");
    let parsed: serde_json::Value =
        serde_json::from_str(manifest).expect("manifest.json must be valid JSON");
    let strings = |key: &str| -> Vec<&str> {
        parsed[key]
            .as_array()
            .expect("manifest field must be an array")
            .iter()
            .map(|v| v.as_str().expect("manifest entry must be a string"))
            .collect()
    };
    assert_eq!(
        strings("permissions"),
        vec![
            "giftcards:view",
            "giftcards:issue",
            "giftcards:redeem",
            "giftcards:manage"
        ]
    );
    assert_eq!(
        strings("capabilities"),
        vec!["read:giftcards", "read:sales", "write:giftcards"]
    );
    assert_eq!(models::LOCAL_TENANT_ID, "default");
}

/// The manifest pins above parse generic JSON, so they cannot see the
/// kernel schema: `ModuleManifest` denies unknown fields and
/// `validate` refuses an empty name and a non-semver version, so a
/// manifest drifting past those rules is one tooling rejects while
/// this crate stays green. Parse the shipped file through the kernel
/// type itself and pin every typed field exactly. In particular this
/// module owns no stores — command bodies sit below the bridge doors
/// while card tables and SQL live in kasirmu-core inside the
/// settlement transaction — so it must claim no `database_namespace`
/// table prefix: a `sales_` prefix would pass generic-JSON pins and
/// kernel format validation alike while silently claiming the sales
/// namespace redemption is evaluated against. Description and author
/// are pinned exactly, not by substring or omission, so the
/// placement claim tooling reads can only change deliberately.
#[test]
fn manifest_passes_kernel_validation_with_exact_typed_fields() {
    use platform_kernel::ModuleManifest;

    let manifest = ModuleManifest::from_json(include_str!("../manifest.json"))
        .expect("manifest.json must parse as a kernel ModuleManifest");
    manifest
        .validate()
        .expect("manifest.json must pass kernel validation");

    assert_eq!(manifest.id, GiftCardsModule::new().id());
    assert_eq!(manifest.name, "Gift Cards");
    assert_eq!(manifest.version, "0.1.0");
    assert_eq!(
        manifest.description,
        "Gift card issuance, balance tracking, redemption, and \
         transaction history. Command bodies below the bridge doors; \
         card tables stay in kasirmu-core, types and pure rules in \
         foundation."
    );
    assert_eq!(manifest.author, "kasir.mu contributors");
    assert_eq!(manifest.dependencies, GiftCardsModule::new().dependencies());
    assert_eq!(
        manifest.permissions,
        [
            "giftcards:view",
            "giftcards:issue",
            "giftcards:redeem",
            "giftcards:manage"
        ]
    );
    assert_eq!(
        manifest.capabilities,
        ["read:giftcards", "read:sales", "write:giftcards"]
    );
    assert!(manifest.database_namespace.is_empty());
    // No repository here reads a foreign namespace through kernel
    // grants, so the declared grant set stays empty until a
    // repository migration widens it deliberately.
    assert!(GiftCardsModule::new().namespace_grants().is_empty());
    // Unit-struct construction (clippy::default_constructed_unit_structs);
    // the Default derive stays pinned by the bound assertion, since
    // removing it would otherwise compile clean.
    fn assert_default<T: Default>() {}
    assert_default::<GiftCardsModule>();
    assert!(GiftCardsModule.namespace_grants().is_empty());
}

#[test]
fn redemption_due_combines_line_ceiling_with_partial_tender() {
    // Residual mutant: the line-derived ceiling and a partial tender
    // were only pinned separately (exact line ceiling with nothing
    // tendered; partial tender against the stored total), so a
    // derivation that stops subtracting already-tendered once line
    // rows exist would let stored value pay the tendered part twice.
    let mut sale = settlement_row(10_000);
    sale.tip_minor = 300;
    sale.service_charge_minor = 200;

    // Line ceiling 6000 + 500 tax + 300 tip + 200 service = 7000;
    // 2000 already tendered leaves exactly 5000 due.
    assert_eq!(
        models::validate_redemption_due(5_000, &sale, "sale-1", 2, 6_000, 500, 2_000).unwrap(),
        5_000
    );
    assert_eq!(
        refusal_field(models::validate_redemption_due(
            5_001, &sale, "sale-1", 2, 6_000, 500, 2_000
        )),
        "amount_minor"
    );

    // Tendered reaching the line ceiling leaves nothing due, even
    // though the stored total is higher: the refusal is on the sale.
    assert_eq!(
        refusal_field(models::validate_redemption_due(
            1, &sale, "sale-1", 2, 6_000, 500, 7_000
        )),
        "sale_id"
    );
}

#[test]
fn redemption_due_corrupt_line_count_and_service_overflow() {
    // A negative line-row count is corrupt data, not a line set: the
    // stored total stays the ceiling and the accompanying sums are
    // not consulted, however extreme. Reading any non-zero count as
    // lines would overflow the ceiling derivation on a sale whose
    // stored total is perfectly redeemable.
    let mut sale = settlement_row(10_000);
    assert_eq!(
        models::validate_redemption_due(10_000, &sale, "sale-1", -1, i64::MAX, i64::MAX, 0)
            .unwrap(),
        10_000
    );
    assert_eq!(
        refusal_field(models::validate_redemption_due(
            10_001, &sale, "sale-1", -1, 0, 0, 0
        )),
        "amount_minor"
    );

    // The service-charge term is the last checked addition in the
    // ceiling derivation: line sum plus tax plus tip fits exactly,
    // and the service term alone overflows. It must refuse as
    // MoneyOverflow, never wrap into a small or negative ceiling.
    sale.tip_minor = 0;
    sale.service_charge_minor = 1;
    assert_eq!(
        models::validate_redemption_due(1, &sale, "sale-1", 1, i64::MAX - 1, 1, 0).unwrap_err(),
        GiftCardRefusal::MoneyOverflow {
            left: i64::MAX - 1,
            right: 1,
            currency: "IDR".into(),
        }
    );
}

#[test]
fn redemption_replay_refuses_non_debit_stored_deltas() {
    // Sign invariant on the idempotent-replay door: only a stored
    // DEBIT (negative ledger delta) can honour a replay. A zero or
    // positive delta is a credit row (issue/top-up) or corruption
    // matched against the (card, sale) key by mistake; honouring it
    // at its exact magnitude -- the `abs()` shape -- would book a
    // tender that never left the card, and honouring a zero delta
    // would answer "redeemed" for no debit at all. Magnitude alone
    // must never be enough: the sign is the proof of debit.
    for (stored_delta, replayed) in [
        (0, 1),
        (0, 5_000),
        (1, 1),
        (5_000, 5_000),
        (5_000, 4_999),
        (i64::MAX, i64::MAX),
    ] {
        assert_eq!(
            refusal_field(models::validate_replay_amount(
                stored_delta,
                replayed,
                "sale-1",
                "IDR"
            )),
            "amount_minor",
            "non-debit stored delta {stored_delta} must refuse replay of {replayed}"
        );
    }

    // Debit boundaries still honour exactly: the smallest debit and
    // the largest within-ceiling one, each only at its own amount.
    // A debit past the money ceiling refuses even at its exact
    // amount, so an oversized leg cannot replay.
    models::validate_replay_amount(-1, 1, "sale-1", "IDR")
        .expect("smallest debit replays at its exact amount");
    models::validate_replay_amount(-1_000_000_000_000, 1_000_000_000_000, "sale-1", "IDR")
        .expect("largest within-ceiling debit replays at its exact amount");
    assert_eq!(
        refusal_field(models::validate_replay_amount(
            -i64::MAX,
            i64::MAX,
            "sale-1",
            "IDR"
        )),
        "amount_minor",
        "debit past the money ceiling refuses at its exact amount"
    );
    assert_eq!(
        refusal_field(models::validate_replay_amount(
            -i64::MAX,
            i64::MAX - 1,
            "sale-1",
            "IDR"
        )),
        "amount_minor",
        "largest debit refuses one minor unit less"
    );
}

#[test]
fn terminal_status_cards_neither_spend_nor_take_top_up() {
    // The stored status vocabulary is exactly active/frozen/redeemed/
    // expired (the gift_cards CHECK constraint): `redeemed` is stamped
    // when a redemption drains the balance to zero, and `expired` is
    // terminal. Both money doors must refuse those statuses even when
    // every other door would pass -- ample balance, no expiry date,
    // matching denomination -- or a widened status allowlist lets a
    // closed card spend residual/synced value again, or lets a top-up
    // credit a dead card whose value redemption will never release.
    // Mutation evidence: allowing `redeemed` at the redemption door
    // and `expired` at the top-up door each survived this crate's
    // whole suite before this pin (redeemed top-up was only ever
    // stacked behind an expiry fault, and neither terminal status was
    // ever presented to the redemption door). An unknown status from
    // a synced row fails closed the same way: the doors are an
    // allowlist, not a denylist of known-bad statuses.
    for status in ["redeemed", "expired", "closed"] {
        let card = gift_card(5_000, status, None);
        assert_eq!(
            refusal_field(models::validate_card_for_redemption(&card, 1, Some("IDR"))),
            "status",
            "{status} card must not redeem"
        );
        assert_eq!(
            refusal_field(models::validate_card_for_top_up(&card, Some("IDR"))),
            "status",
            "{status} card must not take a top-up"
        );
    }

    // Controls: the two live statuses keep their exact doors -- active
    // spends and takes top-up, frozen refuses to spend but takes the
    // top-up that reactivates it.
    let active = gift_card(5_000, "active", None);
    assert!(models::validate_card_for_redemption(&active, 1, Some("IDR")).is_ok());
    assert!(models::validate_card_for_top_up(&active, Some("IDR")).is_ok());
    let frozen = gift_card(5_000, "frozen", None);
    assert_eq!(
        refusal_field(models::validate_card_for_redemption(
            &frozen,
            1,
            Some("IDR")
        )),
        "status",
        "frozen card must not redeem"
    );
    assert!(models::validate_card_for_top_up(&frozen, Some("IDR")).is_ok());
}

#[test]
fn list_query_filters_narrow_conjunctively_when_executed() {
    // Mutation pins, executed rather than substring-matched: the
    // search clause is `(card_number LIKE ? OR issued_to LIKE ?)`
    // and must stay parenthesised, or SQL precedence (AND binds
    // tighter than OR) lets a card-number match bypass the status
    // and balance-floor filters entirely -- the list would answer
    // broader than the filter staff set, bearer numbers included.
    // The LIKEs must also keep their ESCAPE clause, or the escaped
    // pattern stops matching the literal `%`/`_` a searcher typed.
    // Dropping the parentheses or any ESCAPE survived every
    // substring pin in this crate and in foundation.
    let conn = rusqlite::Connection::open_in_memory().expect("in-memory db");
    conn.execute_batch(
        "CREATE TABLE gift_cards (
             id TEXT, card_number TEXT, initial_balance_minor INTEGER,
             current_balance_minor INTEGER, currency TEXT, status TEXT,
             issued_to TEXT, issue_date TEXT, expiry_date TEXT,
             created_by TEXT, updated_at TEXT
         );",
    )
    .expect("create gift_cards");
    // (id, card_number, balance, status, issued_to, updated_at)
    let rows = [
        ("a-frozen", "GC-50%-A", 100, "frozen", "alice", "2026-01-04"),
        ("b-low", "GC-50%-B", 100, "active", "carol", "2026-01-03"),
        (
            "c-issued",
            "GC-2",
            9_000,
            "active",
            "bob 50% club",
            "2026-01-02",
        ),
        ("d-nomatch", "GC-3", 9_000, "active", "dave", "2026-01-01"),
        (
            "e-wildcard",
            "GC-500",
            9_000,
            "active",
            "erin",
            "2026-01-05",
        ),
        (
            "f-underscore",
            "GC-5_0",
            9_000,
            "active",
            "frank",
            "2026-01-06",
        ),
    ];
    for (id, number, balance, status, issued_to, updated_at) in rows {
        conn.execute(
            "INSERT INTO gift_cards VALUES (?1, ?2, ?3, ?3, 'IDR', ?4, ?5, \
             '2026-01-01', NULL, NULL, ?6)",
            rusqlite::params![id, number, balance, status, issued_to, updated_at],
        )
        .expect("insert card");
    }
    let list_ids = |filter: &GiftCardFilter| -> Vec<String> {
        let query = models::gift_card_list_query(filter);
        let mut stmt = conn.prepare(&query.sql).expect("prepare list query");
        let values: Vec<Box<dyn rusqlite::types::ToSql>> = query
            .params
            .into_iter()
            .map(|param| match param {
                models::GiftCardListParam::Text(text) => {
                    Box::new(text) as Box<dyn rusqlite::types::ToSql>
                }
                models::GiftCardListParam::MinBalance(value) => {
                    Box::new(value) as Box<dyn rusqlite::types::ToSql>
                }
            })
            .collect();
        let refs: Vec<&dyn rusqlite::types::ToSql> =
            values.iter().map(std::convert::AsRef::as_ref).collect();
        stmt.query_map(refs.as_slice(), |row| row.get::<_, String>(0))
            .expect("run list query")
            .collect::<Result<Vec<_>, _>>()
            .expect("collect ids")
    };

    // Literal "50%" search + active + floor: only the issued-to
    // match survives. The frozen and low-balance cards match the
    // search by number and must still be narrowed out, and GC-500
    // must not match through an unescaped % wildcard.
    assert_eq!(
        list_ids(&GiftCardFilter {
            search: Some("50%".into()),
            status: Some("active".into()),
            min_balance: Some(5_000),
            ..GiftCardFilter::default()
        }),
        vec!["c-issued"],
        "search OR-arm must not bypass status/balance narrowing"
    );
    // Literal underscore: GC-5_0 matches, GC-500 does not.
    assert_eq!(
        list_ids(&GiftCardFilter {
            search: Some("5_0".into()),
            status: Some("active".into()),
            min_balance: Some(5_000),
            ..GiftCardFilter::default()
        }),
        vec!["f-underscore"],
        "underscore in search is literal, not a single-char wildcard"
    );
    // The issued-to filter is the same literal substring match:
    // its ESCAPE clause is load-bearing too.
    assert_eq!(
        list_ids(&GiftCardFilter {
            issued_to: Some("50%".into()),
            ..GiftCardFilter::default()
        }),
        vec!["c-issued"],
        "issued-to filter matches the literal percent"
    );
    // Control: no filter lists everything, newest first.
    assert_eq!(
        list_ids(&GiftCardFilter::default()),
        vec![
            "f-underscore",
            "e-wildcard",
            "a-frozen",
            "b-low",
            "c-issued",
            "d-nomatch"
        ],
        "unfiltered list is complete and newest-first"
    );
}

#[test]
fn redemption_due_corrupt_negative_components_fail_closed() {
    // Corrupt stored components in the line-derived ceiling (synced
    // refund/void lines, a negative tax/tip/service stamp) must fail
    // closed, never be clamped or ignored: clamping a negative term
    // to zero, or falling back to the stored total when the parts
    // sum negative, inflates the amount due above what the sale's
    // own lines derive and lets stored value pay the difference.
    // The negative tendered sum is the one documented exception
    // (counts as nothing tendered); the ceiling terms are not.
    let mut sale = settlement_row(10_000);

    // Parts sum negative: nothing is due, however large the stored
    // total -- the refusal is on the sale, not the amount.
    assert_eq!(
        refusal_field(models::validate_redemption_due(
            1, &sale, "sale-1", 2, -5_000, 0, 0
        )),
        "sale_id",
        "negative line sum leaves nothing due"
    );
    // Parts cancelling to exactly zero likewise leave nothing due.
    assert_eq!(
        refusal_field(models::validate_redemption_due(
            1, &sale, "sale-1", 2, 5_000, -5_000, 0
        )),
        "sale_id",
        "line sum cancelled by negative tax leaves nothing due"
    );

    // A negative tax term reduces the ceiling exactly: due is
    // 9000 - 2000, the exact due redeems, one unit more refuses.
    assert_eq!(
        models::validate_redemption_due(7_000, &sale, "sale-1", 2, 9_000, -2_000, 0).unwrap(),
        7_000
    );
    assert_eq!(
        refusal_field(models::validate_redemption_due(
            7_001, &sale, "sale-1", 2, 9_000, -2_000, 0
        )),
        "amount_minor",
        "negative tax must not be clamped away"
    );

    // Same for a negative tip stamp and a negative service stamp:
    // each is a term of the derivation, not noise to discard.
    sale.tip_minor = -2_000;
    assert_eq!(
        models::validate_redemption_due(7_000, &sale, "sale-1", 2, 9_000, 0, 0).unwrap(),
        7_000
    );
    assert_eq!(
        refusal_field(models::validate_redemption_due(
            7_001, &sale, "sale-1", 2, 9_000, 0, 0
        )),
        "amount_minor",
        "negative tip must not be clamped away"
    );
    sale.tip_minor = 0;
    sale.service_charge_minor = -2_000;
    assert_eq!(
        models::validate_redemption_due(7_000, &sale, "sale-1", 2, 9_000, 0, 0).unwrap(),
        7_000
    );
    assert_eq!(
        refusal_field(models::validate_redemption_due(
            7_001, &sale, "sale-1", 2, 9_000, 0, 0
        )),
        "amount_minor",
        "negative service charge must not be clamped away"
    );
}

#[test]
fn replay_door_honours_exact_amount_when_card_no_longer_spendable() {
    // Hazard pin, AGENT3-1738-GIFTCARD-REPLAY-AFTER-DRAIN-01: the
    // replay door and the card door answer different questions. The
    // replay door honours an exact-amount retry of a debit that
    // already landed, whatever the card looks like NOW; the card
    // door refuses a card that can no longer spend. A caller that
    // composes card-door-before-replay-lookup therefore breaks
    // idempotency exactly when the first redemption drained the
    // card (status flips to `redeemed`, balance zero) -- the retry
    // is refused as "not active" instead of returning the original
    // transaction, inviting a void or a second tender for a sale
    // already paid. The sale-closed twin is already honoured
    // (replay lookup before the open-sale checks, ADR-82 D5); the
    // card-state twin is not: core's redeem door validates the card
    // before the replay lookup. The fix belongs in that caller
    // (replay lookup first, then the card door for fresh debits);
    // this pin fixes the two pure facts that make the order
    // load-bearing, so neither door can be "simplified" into the
    // other.
    let original_amount = 5_000;
    let stored_delta = -original_amount;

    // Card states a retry can legitimately meet after the original
    // debit landed, with the field the card door refuses on.
    let unspendable = [
        // Drained by the original redemption itself.
        (gift_card(0, "redeemed", None), "status"),
        // Frozen after the sale, balance since spent elsewhere.
        (gift_card(100, "frozen", None), "status"),
        // Expired between the debit and the retry.
        (
            gift_card(100, "active", Some("2020-01-01T00:00:00Z")),
            "expiry_date",
        ),
        // Still active, but the remaining balance no longer covers
        // the original amount.
        (gift_card(4_999, "active", None), "current_balance_minor"),
    ];
    for (card, field) in &unspendable {
        models::validate_replay_amount(stored_delta, original_amount, "sale-1", "IDR")
            .expect("exact replay is honoured regardless of current card state");
        assert_eq!(
            refusal_field(models::validate_card_for_redemption(
                card,
                original_amount,
                Some("IDR")
            )),
            *field,
            "card door refuses the now-unspendable card on {field}"
        );
        // The replay door is not a blanket Ok: a different amount
        // still refuses, so honouring the retry cannot be used to
        // book a tender that never left the card.
        assert_eq!(
            refusal_field(models::validate_replay_amount(
                stored_delta,
                original_amount + 1,
                "sale-1",
                "IDR"
            )),
            "amount_minor",
            "non-exact replay still refuses"
        );
    }

    // Control: a still-spendable card passes both doors, so the
    // refusals above are the card's current state, not the amount.
    let funded = gift_card(original_amount, "active", None);
    assert!(models::validate_card_for_redemption(&funded, original_amount, Some("IDR")).is_ok());
    models::validate_replay_amount(stored_delta, original_amount, "sale-1", "IDR")
        .expect("exact replay honoured for a spendable card too");
}

#[test]
fn card_door_alone_admits_non_positive_amounts_so_amount_door_must_run_first() {
    // Hazard pin, amount-sign asymmetry between the redemption doors:
    // the due door and the replay door each refuse a non-positive
    // amount internally, but the card door does not -- its balance
    // check (balance < amount) is vacuously false for zero and
    // negative amounts, so an active funded card answers Ok for a
    // redemption of 0, -1, or i64::MIN. A caller that debits on the
    // card door alone would credit the card by the negative amount:
    // stored value created from nothing. Checkout composition is
    // safe today only because the amount door runs first (core
    // redeem validates the amount before the card), so this pin
    // fixes both facts -- the card door alone admits, the composed
    // doors refuse on amount_minor -- and any future caller, or a
    // simplification that drops the amount door as redundant, breaks
    // here instead of minting value. The durable fix belongs in the
    // card door itself (refuse non-positive amounts like its twin
    // doors); when that lands, the Ok assertions below must flip
    // deliberately.
    let active = gift_card(5_000, "active", None);
    let sale = settlement_row(10_000);
    for amount in [0, -1, -5_000, i64::MIN] {
        assert!(
            models::validate_card_for_redemption(&active, amount, Some("IDR")).is_ok(),
            "card door alone currently admits amount {amount}"
        );
        assert_eq!(
            refusal_field(models::validate_redeem_amount(amount)),
            "amount_minor",
            "amount door refuses {amount}"
        );
        assert_eq!(
            refusal_field(models::validate_redemption_due(
                amount, &sale, "sale-1", 0, 0, 0, 0
            )),
            "amount_minor",
            "due door self-refuses {amount}"
        );
        assert_eq!(
            refusal_field(attempt_redemption(&active, amount, Some("IDR"), &sale, 0)),
            "amount_minor",
            "composed checkout doors refuse {amount} before any debit"
        );
    }

    // Sign-flipped replay pair: a stored credit delta of +5_000
    // negates to exactly a -5_000 replay amount, so without the
    // amount door inside the replay check the pair would answer Ok
    // -- honouring a negative redemption against a credit row.
    assert_eq!(
        refusal_field(models::validate_replay_amount(
            5_000, -5_000, "sale-1", "IDR"
        )),
        "amount_minor",
        "replay door self-refuses a negative amount even when negation matches"
    );

    // Composition order is load-bearing and observable: a frozen
    // card presented with a negative amount refuses on the amount,
    // not the status, because the amount door runs first; the card
    // door alone reports the status for the same pair.
    let frozen = gift_card(5_000, "frozen", None);
    assert_eq!(
        refusal_field(attempt_redemption(&frozen, -1, Some("IDR"), &sale, 0)),
        "amount_minor",
        "amount door is reported before card status in composition"
    );
    assert_eq!(
        refusal_field(models::validate_card_for_redemption(
            &frozen,
            -1,
            Some("IDR")
        )),
        "status",
        "card door alone reports status for the same pair"
    );

    // Control: a positive amount within balance and due passes the
    // composed doors, so the refusals above are the amount sign,
    // not the card or the sale.
    attempt_redemption(&active, 5_000, Some("IDR"), &sale, 0)
        .expect("positive redemption within balance and due is admitted");
}

#[test]
fn list_query_debug_unredacts_the_bearer_search_term_the_filter_redacts() {
    // Hazard pin, bearer-credential Debug twin: since the PIN was
    // removed the card number is the sole bearer credential for the
    // balance, and `GiftCardFilter` hand-writes `Debug` to redact
    // `search` for exactly that reason -- it is matched against
    // `card_number`, so it can carry the full number verbatim. The
    // list query assembled FROM that filter derives `Debug` instead:
    // its bound params carry the same term as a LIKE pattern, so a
    // stray `{:?}` on the query (or its params) in the list path
    // prints a redeemable card number the filter rendering withheld.
    // The SQL text itself is clean (the term is bound, never
    // interpolated), so this is a rendering leak, not an injection.
    // The durable fix belongs with the type definitions (a
    // hand-written redacting `Debug` for the query/param types --
    // the param enum loses which text was the search term, so text
    // params must redact as a class -- or no `Debug` at all); when
    // it lands, the `contains` assertions below must flip
    // deliberately. The params assertions pin the functional
    // contract a redaction fix must not break: binding still needs
    // the exact pattern.
    const BEARER: &str = "GC-BEARER-987654321";
    let filter = GiftCardFilter {
        search: Some(BEARER.into()),
        status: Some("active".into()),
        issued_to: None,
        min_balance: Some(5_000),
    };

    // Control: the filter rendering withholds the term.
    let filter_dbg = format!("{filter:?}");
    assert!(
        !filter_dbg.contains(BEARER),
        "GiftCardFilter Debug must redact search: {filter_dbg}"
    );
    assert!(filter_dbg.contains("<redacted>"), "{filter_dbg}");

    let query = models::gift_card_list_query(&filter);

    // Functional contract: the search term is a bound LIKE pattern,
    // in placeholder order, and never reaches the SQL text.
    assert!(
        !query.sql.contains(BEARER),
        "search term must stay bound, not interpolated: {}",
        query.sql
    );
    assert_eq!(
        query.params,
        vec![
            models::GiftCardListParam::Text(format!("%{BEARER}%")),
            models::GiftCardListParam::Text("active".into()),
            models::GiftCardListParam::MinBalance(5_000),
        ],
        "params carry the exact pattern the caller binds"
    );

    // The hazard: both renderings of the assembled query print the
    // bearer term the filter withheld.
    let query_dbg = format!("{query:?}");
    assert!(
        query_dbg.contains(BEARER),
        "hazard: GiftCardListQuery Debug currently prints the bearer          search term: {query_dbg}"
    );
    let params_dbg = format!("{:?}", query.params);
    assert!(
        params_dbg.contains(BEARER),
        "hazard: list params Debug currently prints the bearer          search term: {params_dbg}"
    );
}

#[test]
fn replay_door_honours_exact_amount_when_sale_closed_and_fully_tendered() {
    // Failure-injection pin, replay composition twin of the
    // card-state hazard above: the NORMAL retry of a landed
    // redemption meets a sale that has since completed and a due
    // ledger that already counts the original tender. Both fresh-
    // debit doors therefore refuse the exact retry -- the sale door
    // on `sale_id` (closed for settlement) and the due door on
    // `sale_id`/`amount_minor` (nothing, or not enough, left due)
    // -- while the replay door honours it. Replay lookup must run
    // before those doors (core does, ADR-82 D5), or a cashier
    // retrying a sale the card already paid in full is told the
    // tender failed and invites a void or a second tender for a
    // paid sale. This pin fixes the three pure facts that make
    // that order load-bearing at this vertical's surface.
    let original_amount = 5_000;
    let stored_delta = -original_amount;

    // The card paid the whole sale; the sale then completed.
    let mut sale = settlement_row(original_amount);
    sale.status = "completed".into();
    models::validate_replay_amount(stored_delta, original_amount, "sale-1", "IDR")
        .expect("exact replay is honoured after the sale completed");
    assert_eq!(
        refusal_field(models::validate_sale_for_redemption(
            &sale, "sale-1", "IDR", None
        )),
        "sale_id",
        "sale door refuses a fresh tender on the completed sale"
    );
    assert_eq!(
        refusal_field(models::validate_redemption_due(
            original_amount,
            &sale,
            "sale-1",
            0,
            0,
            0,
            original_amount,
        )),
        "sale_id",
        "due door refuses: the original tender already covers the sale"
    );

    // Partial-tender twin: the sale is still open, but the due
    // ledger already counts the original 5_000, leaving only
    // 3_000 due -- the exact retry exceeds it and the due door
    // refuses on the amount, while the replay door still honours.
    let open_sale = settlement_row(8_000);
    assert_eq!(
        refusal_field(models::validate_redemption_due(
            original_amount,
            &open_sale,
            "sale-1",
            0,
            0,
            0,
            original_amount,
        )),
        "amount_minor",
        "due door refuses the retry amount above the remaining due"
    );
    models::validate_replay_amount(stored_delta, original_amount, "sale-1", "IDR")
        .expect("exact replay is honoured against the open sale too");

    // The replay door is not a blanket Ok in either state: a
    // different amount still refuses, so honouring the retry
    // cannot book a tender that never left the card.
    assert_eq!(
        refusal_field(models::validate_replay_amount(
            stored_delta,
            original_amount + 1,
            "sale-1",
            "IDR"
        )),
        "amount_minor",
        "non-exact replay still refuses"
    );

    // Control: before the original debit lands, the same amount
    // is a legitimate fresh redemption -- open sale, full amount
    // due -- so the refusals above are the landed tender and the
    // closed sale, not the amount itself.
    let fresh_sale = settlement_row(original_amount);
    assert!(models::validate_sale_for_redemption(&fresh_sale, "sale-1", "IDR", None).is_ok());
    assert_eq!(
        models::validate_redemption_due(original_amount, &fresh_sale, "sale-1", 0, 0, 0, 0)
            .unwrap(),
        original_amount,
        "fresh redemption of the full amount is admitted"
    );
}

#[test]
fn top_up_doors_admit_corrupt_negative_balance_the_redemption_door_refuses() {
    // Hazard pin, twin asymmetry on corrupt stored balance: the
    // redemption door refuses a negative-balance card (balance <
    // amount for any positive amount), but neither top-up door reads
    // the balance at all -- the amount door bounds only the amount,
    // the card door checks status/expiry/currency. Core's top-up
    // UPDATE then computes MAX(current_balance_minor, 0) + amount, so
    // a card at -5_000 topped up by 100 lands at 100: the negative
    // 5_000 is silently forgiven and the ledger delta (+100) no
    // longer explains the balance jump (+5_100). Stored value is
    // created from a corrupt/synced row with no refusal anywhere.
    // The durable fix belongs in the top-up card door (refuse a
    // negative stored balance, like the redemption twin effectively
    // does) or in core's clamp; when it lands, the Ok assertions
    // below must flip deliberately.
    for status in ["active", "frozen"] {
        let corrupt = gift_card(-5_000, status, None);
        assert!(
            models::validate_top_up_amount(100).is_ok(),
            "amount door admits a small positive top-up ({status})"
        );
        assert!(
            models::validate_card_for_top_up(&corrupt, Some("IDR")).is_ok(),
            "top-up card door admits negative balance ({status})"
        );
    }

    // Twin contrast: the same corrupt card cannot spend even one
    // minor unit, so the asymmetry is the top-up doors, not a
    // blanket acceptance of negative balances.
    let corrupt_active = gift_card(-5_000, "active", None);
    assert_eq!(
        refusal_field(models::validate_card_for_redemption(
            &corrupt_active,
            1,
            Some("IDR")
        )),
        "current_balance_minor",
        "redemption door refuses the corrupt negative balance"
    );

    // The top-up doors are not blanket Ok: a non-positive amount
    // and a terminal status still refuse, so the admission above
    // is specifically the unread balance.
    assert_eq!(
        refusal_field(models::validate_top_up_amount(0)),
        "amount_minor"
    );
    let corrupt_redeemed = gift_card(-5_000, "redeemed", None);
    assert_eq!(
        refusal_field(models::validate_card_for_top_up(
            &corrupt_redeemed,
            Some("IDR")
        )),
        "status"
    );

    // Control: a zero-balance active card tops up cleanly, so the
    // hazard is the negative stored value, not top-up itself.
    let empty = gift_card(0, "active", None);
    assert!(models::validate_card_for_top_up(&empty, Some("IDR")).is_ok());
}

#[test]
fn replay_door_has_no_denomination_guard_so_card_door_order_is_load_bearing() {
    // Hazard pin, denomination twin of the replay-after-drain pin
    // above: the replay door compares only the amount. Its
    // `card_currency` argument formats the refusal message; there
    // is no caller-currency input, so an exact-amount retry quoted
    // in a different denomination is honoured by this door alone.
    // Today the denomination is protected only because core runs
    // the card door (status -> expiry -> currency -> balance)
    // BEFORE the replay lookup -- the same order that breaks
    // replay-after-drain. The sale door cannot substitute: replay
    // lookup deliberately runs before the sale checks so a
    // completed sale still returns its original transaction. So
    // the drain fix must not simply move replay first; it has to
    // carry the currency refusal into the replay path (or run
    // `refuse_currency_mismatch` before honouring the stored
    // debit) while skipping status/expiry/balance. Otherwise a
    // retry entered as 5_000 USD against a 5_000 IDR debit answers
    // Ok and the settlement books a tender in a denomination the
    // card never paid. When that fix lands, the replay-door Ok
    // below must flip deliberately for the mismatched caller.
    let original_amount = 5_000;
    let stored_delta = -original_amount;
    let funded = gift_card(original_amount, "active", None);

    // The replay door honours the exact amount with no way to
    // express that the retry was quoted in USD.
    models::validate_replay_amount(stored_delta, original_amount, "sale-1", "IDR")
        .expect("exact replay is honoured by the replay door alone");

    // The card door is currently the only denomination guard on
    // that retry, and it refuses with the card denomination first.
    assert_eq!(
        models::validate_card_for_redemption(&funded, original_amount, Some("USD")).unwrap_err(),
        GiftCardRefusal::CurrencyMismatch("IDR".into(), "USD".into()),
        "card door refuses the wrong-denomination retry"
    );
    assert_eq!(
        models::refuse_currency_mismatch(Some("USD"), "IDR").unwrap_err(),
        GiftCardRefusal::CurrencyMismatch("IDR".into(), "USD".into()),
        "the standalone currency refusal the replay path would need"
    );

    // Nor can the sale door guard the retry denomination: it
    // compares the sale currency against the card denomination
    // (both IDR here, so it passes) and likewise has no
    // caller-currency input -- and replay lookup runs before it
    // by design (completed-sale replay) regardless.
    let sale = settlement_row(original_amount);
    assert!(
        models::validate_sale_for_redemption(&sale, "sale-1", "IDR", None).is_ok(),
        "sale door passes card/sale denomination and never sees the caller currency"
    );

    // Controls: the same retry in the card denomination passes
    // every door, and a non-exact amount still refuses at the
    // replay door, so the hazard is specifically the missing
    // caller-currency input, not replay honouring itself.
    assert!(models::validate_card_for_redemption(&funded, original_amount, Some("IDR")).is_ok());
    assert!(models::refuse_currency_mismatch(Some("IDR"), "IDR").is_ok());
    assert_eq!(
        refusal_field(models::validate_replay_amount(
            stored_delta,
            original_amount + 1,
            "sale-1",
            "IDR"
        )),
        "amount_minor",
        "non-exact replay still refuses"
    );
}

#[test]
fn top_up_doors_never_bound_the_cumulative_balance_against_the_money_ceiling() {
    // Hazard pin, cumulative twin of the per-amount ceiling: issue
    // and top-up amounts are each capped at the money ceiling
    // (1e12 minor units, pinned above) because stored value minted
    // above it poisons balance aggregates. But no top-up door ever
    // sees balance and amount together -- the amount door bounds
    // only the amount, the card door takes no amount at all -- so
    // a card already AT the ceiling accepts another full-ceiling
    // top-up, and repeats mint stored value without bound short
    // of i64. Core's guarded UPDATE is the only remaining check
    // and it guards i64 overflow only (`MAX(balance, 0) <=
    // i64::MAX - amount`), not the ceiling. The durable fix gives
    // the card door the amount (refuse when balance + amount
    // exceeds the ceiling, checked) or adds the ceiling to core's
    // UPDATE predicate; when it lands, the Ok assertions below
    // must flip deliberately.
    let ceiling = 1_000_000_000_000_i64;
    for status in ["active", "frozen"] {
        let at_ceiling = gift_card(ceiling, status, None);
        assert!(
            models::validate_top_up_amount(ceiling).is_ok(),
            "amount door admits a full-ceiling top-up ({status})"
        );
        assert!(
            models::validate_card_for_top_up(&at_ceiling, Some("IDR")).is_ok(),
            "card door admits a card already at the ceiling ({status})"
        );
        // Even one minor unit past the ceiling is admitted by both
        // doors, so the gap is the unread sum, not a boundary
        // rounding choice.
        assert!(models::validate_top_up_amount(1).is_ok());
    }

    // The doors are not blanket Ok: an amount one unit over the
    // ceiling and a terminal status still refuse, so the
    // admission above is specifically the cumulative sum.
    assert_eq!(
        refusal_field(models::validate_top_up_amount(ceiling + 1)),
        "amount_minor"
    );
    let redeemed_at_ceiling = gift_card(ceiling, "redeemed", None);
    assert_eq!(
        refusal_field(models::validate_card_for_top_up(
            &redeemed_at_ceiling,
            Some("IDR")
        )),
        "status"
    );

    // Control: a zero-balance card taking a full-ceiling top-up
    // lands exactly at the ceiling and passes both doors, so the
    // hazard is topping up an already-funded card, not the
    // ceiling amount itself.
    let empty = gift_card(0, "active", None);
    assert!(models::validate_card_for_top_up(&empty, Some("IDR")).is_ok());
    assert!(models::validate_top_up_amount(ceiling).is_ok());
}

#[test]
fn money_doors_refuse_garbage_denomination_when_both_sides_agree() {
    // Flipped hazard pin: every money door used to check denomination
    // by string equality alone, so a corrupt/synced stored row whose
    // garbage denomination the caller (or sale) agreed with passed
    // the redemption, top-up, and sale doors, and stored value moved
    // in a denomination with no defined minor-unit exponent: 5_000
    // could be 5_000 units or 50.00 depending on the exponent nobody
    // checked. The doors now validate the agreed code itself, the
    // same canonical-code rule the issue door mints under, and
    // refuse on the currency field.
    for garbage in ["", "ID", "garbage!"] {
        let mut card = gift_card(5_000, "active", None);
        card.currency = garbage.into();
        assert_eq!(
            refusal_field(models::validate_card_for_redemption(
                &card,
                5_000,
                Some(garbage)
            )),
            "currency",
            "redemption door refuses agreed garbage denomination {garbage:?}"
        );
        assert_eq!(
            refusal_field(models::validate_card_for_top_up(&card, Some(garbage))),
            "currency",
            "top-up door refuses agreed garbage denomination {garbage:?}"
        );
        let mut sale = settlement_row(5_000);
        sale.currency = garbage.into();
        assert_eq!(
            refusal_field(models::validate_sale_for_redemption(
                &sale, "sale-1", garbage, None
            )),
            "currency",
            "sale door refuses agreed garbage denomination {garbage:?}"
        );
    }

    // The ledger-note helper still falls back to the USD exponent for
    // a malformed code (a note must never fail to render), but the
    // doors above now refuse before any debit can be recorded with
    // such a note, so the invented denomination is unreachable on
    // the money path.
    assert_eq!(
        models::redeem_ledger_note(5_000, "garbage!", "s1"),
        "Redeemed 50.00 on sale s1"
    );

    // Controls: the issue door refuses to mint this denomination,
    // so the refusal above needs a corrupt/synced stored row, not an
    // operator typo at issuance; a garbage stored code against a
    // real caller currency still refuses as a mismatch; and a valid
    // agreed denomination passes, so the refusal is specifically
    // the unvalidated agreement.
    let issue = IssueGiftCardInput {
        card_number: "GC-1".into(),
        initial_amount_minor: 5_000,
        currency: "garbage!".into(),
        issued_to: None,
        created_by: "staff-1".into(),
        expiry_date: None,
    };
    assert_eq!(
        refusal_field(models::validate_issue_input(&issue)),
        "currency",
        "issue door refuses the garbage denomination the money doors now refuse too"
    );
    assert_eq!(
        models::refuse_currency_mismatch(Some("IDR"), "garbage!").unwrap_err(),
        GiftCardRefusal::CurrencyMismatch("garbage!".into(), "IDR".into()),
        "garbage against a real denomination still refuses"
    );
    let funded = gift_card(5_000, "active", None);
    assert!(models::validate_card_for_redemption(&funded, 5_000, Some("IDR")).is_ok());
}

#[test]
fn replay_and_due_doors_refuse_noncanonical_denomination() {
    // Parity pin for the two money doors the agreed-garbage pin above
    // does not reach: the idempotent-replay door and the amount-due
    // door. Both gained the canonical-denomination refusal with the
    // other money doors, but at this surface only redemption, top-up,
    // and sale were pinned, and only for empty/short/garbage codes.
    // A replay honoured in a non-canonical denomination answers
    // "redeemed" for stored value whose minor-unit exponent is
    // undefined, and a due derivation in such a denomination caps
    // the debit by a number nobody can denominate; lower-case and
    // padded codes refuse here rather than canonicalising, because
    // the stored row was minted canonical and anything else is a
    // corrupt/synced row. Door order: the positive-amount refusal
    // still wins over the denomination refusal on both doors.
    for noncanonical in ["", "ID", "garbage!", "idr", " IDR", "IDR "] {
        assert_eq!(
            refusal_field(models::validate_replay_amount(
                -5_000,
                5_000,
                "sale-1",
                noncanonical
            )),
            "currency",
            "exact replay in non-canonical denomination {noncanonical:?} must refuse"
        );

        let mut sale = settlement_row(10_000);
        sale.currency = noncanonical.into();
        assert_eq!(
            refusal_field(models::validate_redemption_due(
                5_000, &sale, "sale-1", 0, 0, 0, 0
            )),
            "currency",
            "due derivation in non-canonical denomination {noncanonical:?} must refuse"
        );
    }

    // Amount door first: a non-positive amount refuses on the amount
    // even when the denomination is also non-canonical, so the
    // denomination check cannot mask the sign refusal.
    assert_eq!(
        refusal_field(models::validate_replay_amount(-5_000, 0, "sale-1", "idr")),
        "amount_minor",
        "replay amount refusal precedes denomination"
    );
    let mut sale = settlement_row(10_000);
    sale.currency = "idr".into();
    assert_eq!(
        refusal_field(models::validate_redemption_due(
            0, &sale, "sale-1", 0, 0, 0, 0
        )),
        "amount_minor",
        "due amount refusal precedes denomination"
    );

    // Controls: the same exact replay and due derivation in the
    // canonical denomination pass, so the refusals above are
    // specifically the denomination, not replay/due themselves.
    models::validate_replay_amount(-5_000, 5_000, "sale-1", "IDR")
        .expect("exact replay in canonical denomination is honoured");
    let sale = settlement_row(10_000);
    assert_eq!(
        models::validate_redemption_due(5_000, &sale, "sale-1", 0, 0, 0, 0).unwrap(),
        10_000,
        "due derivation in canonical denomination returns the due"
    );
}

#[test]
fn expiry_offset_instant_agrees_across_issue_redeem_and_top_up_doors() {
    // Timezone parity across the three expiry doors: an expiry is an
    // INSTANT, not a wall-clock reading. The same instant spelled in
    // UTC, at +07:00 (this product's home offset) and at -05:00 must
    // get the same verdict at issue, redemption and top-up, or the
    // doors disagree about whether stored value is live: a door that
    // drops or flips the offset admits a card an hour past expiry
    // when it is spelled +07:00 (its wall reading is still six hours
    // in the future) and refuses a live card spelled -05:00 (its
    // wall reading is already four hours past). The helper-level
    // offset pin lives in foundation; this pins that every door this
    // vertical owns actually consults that instant comparison, so a
    // future door-local parse cannot drift from the others.
    //
    // No chrono dev-dependency in this package, so format the
    // instants from the system clock with the civil-from-days
    // algorithm; the one-hour margins make the verdicts insensitive
    // to execution delay.
    fn rfc3339_at_offset(unix_secs: i64, offset_hours: i64) -> String {
        let wall = unix_secs + offset_hours * 3_600;
        let days = wall.div_euclid(86_400);
        let secs_of_day = wall.rem_euclid(86_400);
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = yoe + era * 400 + i64::from(month <= 2);
        let (hour, minute, second) = (
            secs_of_day / 3_600,
            secs_of_day % 3_600 / 60,
            secs_of_day % 60,
        );
        if offset_hours == 0 {
            format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
        } else {
            let sign = if offset_hours < 0 { '-' } else { '+' };
            format!(
                "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}{sign}{:02}:00",
                offset_hours.abs()
            )
        }
    }

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("system clock after the Unix epoch")
        .as_secs() as i64;
    // One instant an hour past, one an hour ahead; each spelled three
    // ways. The +07:00 spelling of the past instant reads as a future
    // wall time and the -05:00 spelling of the future instant reads
    // as a past one, so only a true instant comparison agrees.
    for (instant, live) in [(now - 3_600, false), (now + 3_600, true)] {
        for offset_hours in [0, 7, -5] {
            let expiry = rfc3339_at_offset(instant, offset_hours);
            let card = gift_card(10_000, "active", Some(&expiry));
            let frozen = gift_card(10_000, "frozen", Some(&expiry));
            let issue = IssueGiftCardInput {
                card_number: "GC-1".into(),
                initial_amount_minor: 5_000,
                currency: "IDR".into(),
                issued_to: None,
                created_by: "staff-1".into(),
                expiry_date: Some(expiry.clone()),
            };
            if live {
                assert!(
                    models::validate_card_for_redemption(&card, 100, Some("IDR")).is_ok(),
                    "live expiry {expiry} must redeem"
                );
                assert!(
                    models::validate_card_for_top_up(&frozen, Some("IDR")).is_ok(),
                    "live expiry {expiry} must top up (frozen reactivates)"
                );
                assert_eq!(
                    models::validate_issue_input(&issue).unwrap(),
                    "IDR",
                    "live expiry {expiry} must issue"
                );
            } else {
                assert_eq!(
                    refusal_field(models::validate_card_for_redemption(
                        &card,
                        100,
                        Some("IDR")
                    )),
                    "expiry_date",
                    "past expiry {expiry} must refuse redemption"
                );
                assert_eq!(
                    refusal_field(models::validate_card_for_top_up(&frozen, Some("IDR"))),
                    "expiry_date",
                    "past expiry {expiry} must refuse top-up"
                );
                assert_eq!(
                    refusal_field(models::validate_issue_input(&issue)),
                    "expiry_date",
                    "past expiry {expiry} must refuse issue"
                );
            }
        }
    }
}

#[test]
fn sale_store_scope_admits_agreement_on_blank_store_identity() {
    // Hazard pin, store-scope twin of the agreed-garbage
    // denomination the money doors now refuse: every other identity
    // in the sale door is checked against something fixed -- the
    // tenant against the local tenant constant, the status against
    // the open set, the denomination for canonical form -- but the
    // store stamp is checked only for AGREEMENT with the resolved
    // store. Agreement is not validity here either: a sale stamped
    // with a blank store id (a corrupt/synced row; both checkout
    // doors leave the stamp unset or stamp a real store) settles
    // whenever the resolved store is blank in the same way, whether
    // that blank came from the caller's explicit store argument or
    // a blank primary-location id. Stored value then tenders onto
    // a sale whose store origin is unknown, booking the tender to
    // whichever store this database happens to be. A padded stamp
    // agreeing with a padded resolved store admits the same way,
    // so the gap is the unvalidated identity, not one spelling.
    // The durable fix belongs in the sale door itself (refuse a
    // blank store stamp or blank resolved store, the foundation
    // blank-identity rule its sibling doors use); when it lands,
    // the Ok assertions below must flip deliberately.
    for blank in ["", "  "] {
        let mut sale = settlement_row(10_000);
        sale.store_id = Some(blank.into());
        assert!(
            models::validate_sale_for_redemption(&sale, "sale-1", "IDR", Some(blank)).is_ok(),
            "hazard: blank store stamp {blank:?} agreeing with blank resolved store admits"
        );
    }
    let mut padded = settlement_row(10_000);
    padded.store_id = Some(" store-1 ".into());
    assert!(
        models::validate_sale_for_redemption(&padded, "sale-1", "IDR", Some(" store-1 ")).is_ok(),
        "hazard: padded store identity agreeing with itself admits"
    );

    // Controls: the door is not blanket Ok, and the comparison is
    // exact -- a blank stamp refuses against no resolved store and
    // against a real one, a real stamp refuses against a blank
    // resolved store, and a padded stamp does not trim-match the
    // real store it pads. A real stamp agreeing with itself and
    // the legacy unstamped sale still admit, so the hazard is
    // specifically agreement on an unvalidated identity.
    let mut blank_stamped = settlement_row(10_000);
    blank_stamped.store_id = Some(String::default());
    for resolved in [None, Some("store-1")] {
        assert_eq!(
            refusal_field(models::validate_sale_for_redemption(
                &blank_stamped,
                "sale-1",
                "IDR",
                resolved
            )),
            "store_id",
            "blank stamp against {resolved:?} refuses"
        );
    }
    let mut real_stamped = settlement_row(10_000);
    real_stamped.store_id = Some("store-1".into());
    assert_eq!(
        refusal_field(models::validate_sale_for_redemption(
            &real_stamped,
            "sale-1",
            "IDR",
            Some("")
        )),
        "store_id",
        "real stamp against blank resolved store refuses"
    );
    assert_eq!(
        refusal_field(models::validate_sale_for_redemption(
            &padded,
            "sale-1",
            "IDR",
            Some("store-1")
        )),
        "store_id",
        "padded stamp does not trim-match the real store"
    );
    assert!(
        models::validate_sale_for_redemption(&real_stamped, "sale-1", "IDR", Some("store-1"))
            .is_ok(),
        "real stamp agreeing with itself admits"
    );
    let unstamped = settlement_row(10_000);
    assert!(
        models::validate_sale_for_redemption(&unstamped, "sale-1", "IDR", None).is_ok(),
        "legacy unstamped sale belongs to the local store"
    );

    // Blank-store agreement does not waive the other scope doors:
    // tenant, open status, and denomination still refuse in door
    // order on the same blank-stamped sale.
    let mut foreign = blank_stamped.clone();
    foreign.tenant_id = "other-tenant".into();
    assert_eq!(
        refusal_field(models::validate_sale_for_redemption(
            &foreign,
            "sale-1",
            "IDR",
            Some("")
        )),
        "tenant_id",
        "tenant scope still refuses ahead of the blank store agreement"
    );
    let mut closed = blank_stamped.clone();
    closed.status = "completed".into();
    assert_eq!(
        refusal_field(models::validate_sale_for_redemption(
            &closed,
            "sale-1",
            "IDR",
            Some("")
        )),
        "sale_id",
        "closed status still refuses behind the blank store agreement"
    );
    assert_eq!(
        models::validate_sale_for_redemption(&blank_stamped, "sale-1", "USD", Some(""))
            .unwrap_err(),
        GiftCardRefusal::CurrencyMismatch("USD".into(), "IDR".into()),
        "denomination still refuses behind the blank store agreement"
    );
}

#[test]
fn unchallenged_denomination_still_refuses_at_redeem_and_top_up_doors() {
    // Parity pin for the caller-currency-absent cell of the
    // denomination doors: `None` means the caller could not name
    // its currency, not that the stored denomination is waived.
    // The agreed-garbage pin above always presents the garbage
    // code from both sides, and the replay/due pin covers the two
    // doors that take a bare denomination string; neither reaches
    // a redemption or top-up whose caller passes no currency at
    // all against a corrupt/synced stored row. A door that treats
    // an absent caller currency as agreement (or skips the check
    // when unchallenged) would move stored value in a
    // denomination with no defined minor-unit exponent exactly
    // when nobody is watching it -- and the frozen top-up cell is
    // the reactivation path, so the same gap would also resurrect
    // a frozen garbage-denomination card to active. Lower-case
    // and padded stored codes refuse rather than canonicalising,
    // because the issue door mints canonical and anything else is
    // a corrupt row.
    for noncanonical in ["", "ID", "garbage!", "idr", " IDR", "IDR "] {
        assert_eq!(
            refusal_field(models::refuse_currency_mismatch(None, noncanonical)),
            "currency",
            "unchallenged non-canonical denomination {noncanonical:?} must refuse"
        );
        let mut card = gift_card(5_000, "active", None);
        card.currency = noncanonical.into();
        assert_eq!(
            refusal_field(models::validate_card_for_redemption(&card, 100, None)),
            "currency",
            "redemption with no caller currency against {noncanonical:?} must refuse"
        );
        assert_eq!(
            refusal_field(models::validate_card_for_top_up(&card, None)),
            "currency",
            "top-up with no caller currency against {noncanonical:?} must refuse"
        );
        let mut frozen = gift_card(5_000, "frozen", None);
        frozen.currency = noncanonical.into();
        assert_eq!(
            refusal_field(models::validate_card_for_top_up(&frozen, None)),
            "currency",
            "frozen top-up with no caller currency against {noncanonical:?} must refuse"
        );
    }

    // A blank caller currency is not agreement either: against a
    // canonical stored denomination it refuses as a mismatch
    // naming the blank caller, on both money doors, rather than
    // reading as "no currency named" and falling through to the
    // unchallenged path.
    let funded = gift_card(5_000, "active", None);
    assert_eq!(
        models::validate_card_for_redemption(&funded, 100, Some("")).unwrap_err(),
        GiftCardRefusal::CurrencyMismatch("IDR".into(), String::new()),
        "blank caller currency mismatches a canonical card at redemption"
    );
    assert_eq!(
        models::validate_card_for_top_up(&funded, Some("")).unwrap_err(),
        GiftCardRefusal::CurrencyMismatch("IDR".into(), String::new()),
        "blank caller currency mismatches a canonical card at top-up"
    );

    // Controls: an absent caller currency against a canonical
    // stored denomination passes every door, frozen top-up
    // included, so the refusals above are specifically the stored
    // denomination's validity, not the absent caller.
    assert!(models::refuse_currency_mismatch(None, "IDR").is_ok());
    assert!(models::validate_card_for_redemption(&funded, 100, None).is_ok());
    assert!(models::validate_card_for_top_up(&funded, None).is_ok());
    let frozen = gift_card(5_000, "frozen", None);
    assert!(models::validate_card_for_top_up(&frozen, None).is_ok());
}

#[test]
fn issue_door_refuses_control_and_invisible_bearing_card_numbers() {
    // Flipped hazard pin: the issue door judged the card number by
    // `trim().is_empty()` alone, so a bearer credential made only
    // of invisible or control characters minted stored value, and a
    // visible number carrying an invisible or control character
    // minted a second, visually identical card beside the plain
    // spelling (core stores the trimmed spelling verbatim and the
    // UNIQUE constraint is exact, so the two spellings are distinct
    // rows). Since PIN removal the number is the sole bearer
    // credential: an invisible-only number is effectively a blank
    // credential anyone can present, an interior newline or tab
    // makes the number practically untypeable at redemption (lookup
    // is exact and untrimmed), and an ESC-bearing number carries
    // terminal/printer escape material into every surface that
    // echoes it. The door now runs the trimmed number through
    // foundation's identity classifiers and refuses invisible
    // format characters anywhere in the spelling -- the classifiers
    // alone would still admit the `GC\u{200b}-1` twin, because a
    // visible character makes it a real identity for exact-match
    // lookup doors; a mint door may be stricter than a lookup door.
    let base = IssueGiftCardInput {
        card_number: "GC-1".into(),
        initial_amount_minor: 5_000,
        currency: "IDR".into(),
        issued_to: None,
        created_by: "staff-1".into(),
        expiry_date: None,
    };
    let with = |mutate: &dyn Fn(&mut IssueGiftCardInput)| {
        let mut input = base.clone();
        mutate(&mut input);
        models::validate_issue_input(&input)
    };

    for card_number in [
        // Invisible-only and control-only: effectively blank
        // bearer credentials that `trim()` cannot see.
        "\u{200b}",
        "\u{1b}",
        // Interior control material in a visible number.
        "GC\u{1b}[31m-1",
        "GC\n-1",
        "GC\t-1",
        // Edge control: `trim()` strips whitespace, not ESC, so
        // core would store this spelling with the ESC attached.
        "\u{1b}GC-1",
        // Invisible-bearing twins of a plain number: different
        // strings an operator cannot tell apart from `GC-1` on
        // screen or paper, so they must not mint beside it.
        "GC\u{200b}-1",
        "GC\u{feff}-1",
    ] {
        assert_eq!(
            refusal_field(with(&|i| i.card_number = card_number.into())),
            "card_number",
            "card number {card_number:?} must refuse at issue"
        );
    }
    assert_ne!("GC\u{200b}-1", "GC-1");

    // Controls: a whitespace-only number still refuses on
    // `card_number`, and the plain and edge-padded spellings issue
    // (core trims edge padding before storing, so padding alone
    // mints no twin).
    assert_eq!(
        refusal_field(with(&|i| i.card_number = "  ".into())),
        "card_number",
        "whitespace-only card number refuses"
    );
    assert_eq!(with(&|_| {}).unwrap(), "IDR", "plain number issues");
    assert_eq!(
        with(&|i| i.card_number = " GC-1 ".into()).unwrap(),
        "IDR",
        "edge-padded number issues; core trims it before storing"
    );

    // Door order: the amount doors still report before the card
    // number, and the card-number refusal now reports before the
    // currency and created_by doors behind it.
    assert_eq!(
        refusal_field(with(&|i| {
            i.card_number = "GC\u{1b}-1".into();
            i.initial_amount_minor = 0;
        })),
        "initial_amount_minor",
        "amount is reported before the control-bearing number"
    );
    assert_eq!(
        refusal_field(with(&|i| {
            i.card_number = "GC\u{1b}-1".into();
            i.currency = "ID".into();
        })),
        "card_number",
        "control-bearing number is reported before currency"
    );
    assert_eq!(
        refusal_field(with(&|i| {
            i.card_number = "GC\u{1b}-1".into();
            i.created_by = "  ".into();
        })),
        "card_number",
        "control-bearing number is reported before created_by"
    );
}
#[test]
fn unfreeze_reactivates_expired_card_the_top_up_door_refuses_to_reactivate() {
    // Hazard pin, not a contract: a frozen card has two reactivation
    // doors and they disagree on expiry. Top-up reactivates a frozen
    // card only after the expiry door passes, so an expired frozen
    // card refuses there; unfreeze judges the status string alone
    // (its rule takes no expiry at all, and the core caller adds no
    // expiry check), so the same card reactivates to `active` by
    // unfreeze. The reactivated status is a lie the money doors then
    // contradict: redemption and top-up both refuse the card on
    // expiry, so the operator is told the card is re-enabled while
    // its stored value can neither leave nor grow. An unparseable
    // stored expiry, which every money door reads fail-safe as
    // expired, reactivates the same way. No value moves -- this is
    // a wrong-state hazard, not an over-honour -- but `active` is
    // the status list and balance surfaces present as spendable.
    // The durable fix gives the unfreeze rule the card (or its
    // expiry) and refuses `expiry_date` exactly as the top-up door
    // does; when it lands, the Ok assertions below flip deliberately.
    for expiry in [Some("2020-01-01T00:00:00Z"), Some("not-a-date")] {
        let frozen = gift_card(5_000, "frozen", expiry);
        assert_eq!(
            refusal_field(models::validate_card_for_top_up(&frozen, Some("IDR"))),
            "expiry_date",
            "top-up reactivation refuses expiry {expiry:?}"
        );
        assert!(
            models::validate_unfreeze_status(&frozen.status).is_ok(),
            "hazard: unfreeze reactivates expiry {expiry:?} on status alone"
        );

        // After the unfreeze flip to `active`, both money doors
        // refuse the same card on expiry: the balance is trapped
        // behind a spendable-looking status.
        let mut reactivated = frozen.clone();
        reactivated.status = "active".into();
        assert_eq!(
            refusal_field(models::validate_card_for_redemption(
                &reactivated,
                100,
                Some("IDR")
            )),
            "expiry_date",
            "reactivated card still cannot redeem, expiry {expiry:?}"
        );
        assert_eq!(
            refusal_field(models::validate_card_for_top_up(&reactivated, Some("IDR"))),
            "expiry_date",
            "reactivated card still cannot take a top-up, expiry {expiry:?}"
        );
    }

    // The freeze side of the cycle admits the same card: an expired
    // active card freezes on status alone, so freeze -> unfreeze
    // round-trips an expired card back to `active` without any door
    // ever naming the expiry.
    let expired_active = gift_card(5_000, "active", Some("2020-01-01T00:00:00Z"));
    assert!(
        models::validate_freeze_status(&expired_active.status).is_ok(),
        "hazard: freeze admits an expired card on status alone"
    );

    // Controls: the disagreement is specifically expiry. A frozen
    // card with no expiry, or a future one, reactivates by unfreeze
    // and then passes both money doors, and a frozen card in a
    // terminal status spelling still refuses unfreeze on status, so
    // the unfreeze door is not blanket Ok.
    for expiry in [None, Some("2999-01-01T00:00:00Z")] {
        let frozen = gift_card(5_000, "frozen", expiry);
        assert!(models::validate_unfreeze_status(&frozen.status).is_ok());
        let mut reactivated = frozen.clone();
        reactivated.status = "active".into();
        assert!(
            models::validate_card_for_redemption(&reactivated, 100, Some("IDR")).is_ok(),
            "unexpired reactivated card redeems, expiry {expiry:?}"
        );
        assert!(
            models::validate_card_for_top_up(&reactivated, Some("IDR")).is_ok(),
            "unexpired reactivated card takes a top-up, expiry {expiry:?}"
        );
    }
    assert_eq!(
        refusal_field(models::validate_unfreeze_status("redeemed")),
        "status",
        "terminal status still refuses unfreeze"
    );
}

#[test]
fn duplicate_same_card_splits_in_one_settlement_debit_once_but_tender_twice() {
    // Hazard pin, not a contract: two IDENTICAL gift-card splits for
    // the same card inside ONE settlement pass every pure door, yet
    // only the first debits. Core composes the doors as: amount,
    // card, replay lookup, sale, due -- and settles every gift-card
    // split BEFORE the tender loop writes any `payments` row, so
    // the due door sees `already_tendered = 0` for both splits and
    // the aggregate split-sum bound is satisfied (5_000 + 5_000
    // covers a 10_000 sale exactly, no non-cash excess). The second
    // split then meets the first split's stored ledger delta at
    // the replay lookup: same (card, sale) key, exact same amount,
    // so it is honoured as an idempotent retry and returns the
    // first transaction WITHOUT a second debit -- but it is not a
    // retry, it is a second tender leg of the same settlement, and
    // the tender loop still writes its `payments` row. The sale
    // closes fully tendered while stored value left the card only
    // once: 5_000 of the bill is paid with money that never moved.
    // A cashier (or any IPC caller able to shape splits) who
    // duplicates a gift-card leg under-tenders by the split amount.
    // The replay door cannot tell a same-settlement duplicate from
    // a genuine retry -- that distinction lives in the settlement
    // caller, so the durable fix belongs there: dedupe gift-card
    // splits by resolved card before settling (or refuse a second
    // split naming a card already settled in this transaction).
    // When it lands, the second-split Ok assertions below flip
    // deliberately.
    let split = 5_000;
    let sale = settlement_row(2 * split);
    let mut card = gift_card(2 * split, "active", None);

    // First split: every door passes, the debit lands, and the
    // stored ledger delta is -split. The due door reports the
    // full sale total due because no tender row exists yet.
    models::validate_redeem_amount(split).expect("first split amount is positive");
    models::validate_card_for_redemption(&card, split, Some("IDR"))
        .expect("first split passes the card door");
    assert!(
        models::validate_sale_for_redemption(&sale, "sale-1", "IDR", None).is_ok(),
        "first split passes the sale door"
    );
    assert_eq!(
        models::validate_redemption_due(split, &sale, "sale-1", 0, 0, 0, 0).unwrap(),
        2 * split,
        "due door sees nothing tendered before the tender loop runs"
    );
    card.current_balance_minor -= split;
    let stored_delta = -split;
    let mut debited = split;
    let mut tender_recorded = split;

    // Second split, same card, same amount, same settlement: the
    // amount and card doors pass again (the remaining balance
    // covers the split exactly), and the replay door honours it
    // against the first split's delta -- so core returns the
    // original transaction and debits nothing, while the tender
    // loop records the second leg in full.
    models::validate_redeem_amount(split).expect("second split amount is positive");
    models::validate_card_for_redemption(&card, split, Some("IDR"))
        .expect("hazard: second identical split passes the card door");
    models::validate_replay_amount(stored_delta, split, "sale-1", "IDR")
        .expect("hazard: second identical split is honoured as a replay");
    tender_recorded += split;

    assert_eq!(tender_recorded, 2 * split, "sale closes fully tendered");
    assert_eq!(debited, split, "but stored value left the card only once");
    assert_eq!(
        card.current_balance_minor, split,
        "half the recorded gift tender is still on the card"
    );
    assert_eq!(
        tender_recorded - debited,
        split,
        "the duplicate leg is phantom tender"
    );

    // Controls: the hole is specifically the identical duplicate.
    // An unequal second leg on the same card refuses at the replay
    // door, so it cannot slip through as a second tender either.
    assert_eq!(
        refusal_field(models::validate_replay_amount(
            stored_delta,
            split - 1_000,
            "sale-1",
            "IDR"
        )),
        "amount_minor",
        "unequal second leg on the same card refuses"
    );

    // The exploit also needs the balance to cover the split twice
    // over: one minor unit less at issue and the card door refuses
    // the second leg on the remaining balance, before replay.
    let mut poorer = gift_card(2 * split - 1, "active", None);
    models::validate_card_for_redemption(&poorer, split, Some("IDR"))
        .expect("first leg passes on the poorer card");
    poorer.current_balance_minor -= split;
    assert_eq!(
        refusal_field(models::validate_card_for_redemption(
            &poorer,
            split,
            Some("IDR")
        )),
        "current_balance_minor",
        "second leg refuses when the balance cannot cover it twice"
    );

    // A second leg on a DIFFERENT card is a fresh debit, not a
    // replay: no stored delta exists for that card, every door
    // passes, and tender recorded equals value debited.
    let other_card = gift_card(split, "active", None);
    models::validate_card_for_redemption(&other_card, split, Some("IDR"))
        .expect("different card passes the card door");
    assert_eq!(
        models::validate_redemption_due(split, &sale, "sale-1", 0, 0, 0, 0).unwrap(),
        2 * split,
        "due door still sees no tender rows during settlement"
    );
    debited += split;
    assert_eq!(
        debited, tender_recorded,
        "two cards conserve: every recorded tender was debited"
    );
}

#[test]
fn issue_door_admits_invisible_or_control_only_created_by() {
    // Hazard pin, not a contract: the issue door judges `created_by`
    // by `trim().is_empty()` alone, so an issuer identity made only
    // of invisible or control characters -- or carrying them, or
    // edge-padded -- mints stored value. `created_by` is
    // caller-supplied (the bridge issue command does not stamp the
    // session user over it) and core stores it verbatim, so the
    // audit trail for minted value can name an issuer nobody can
    // read, a padded spelling no exact staff-id lookup matches, or
    // an invisible-bearing twin of a real staff id. The card-number
    // door beside it refuses exactly these shapes since the
    // control/invisible card-number fix; the issuer door was not
    // tightened with it. The durable fix judges `created_by` with
    // the same identity classifiers (blank-identity plus
    // control/invisible refusal, exact spelling) in the foundation
    // validator, and stamps the session user at the bridge; when
    // it lands, the Ok assertions below flip deliberately.
    let base = IssueGiftCardInput {
        card_number: "GC-1".into(),
        initial_amount_minor: 5_000,
        currency: "IDR".into(),
        issued_to: None,
        created_by: "staff-1".into(),
        expiry_date: None,
    };
    let with_created_by = |created_by: &str| {
        let mut input = base.clone();
        input.created_by = created_by.into();
        models::validate_issue_input(&input)
    };

    for created_by in [
        // Invisible-only and control-only: an issuer nobody can
        // read, which `trim()` cannot see as blank.
        "\u{200b}",
        "\u{feff}",
        "\u{1b}",
        "\u{1b}[31m",
        // Invisible/control-bearing twins of a real staff id.
        "staff\u{200b}-1",
        "staff\n-1",
        // Edge-padded: stored verbatim, so it names no staff id
        // an exact lookup would find.
        " staff-1 ",
    ] {
        assert_eq!(
            with_created_by(created_by).unwrap(),
            "IDR",
            "hazard: created_by {created_by:?} mints stored value"
        );
    }
    assert_ne!("staff\u{200b}-1", "staff-1");

    // Controls: a whitespace-only issuer still refuses on
    // `created_by`, and the plain spelling issues, so the
    // admissions above are the identity shape, not a blanket Ok.
    for blank in ["", "  "] {
        assert_eq!(
            refusal_field(with_created_by(blank)),
            "created_by",
            "blank created_by {blank:?} refuses"
        );
    }
    assert_eq!(with_created_by("staff-1").unwrap(), "IDR");
}

#[test]
fn redemption_doors_bound_a_single_tender_against_the_money_ceiling() {
    // Refusal pin (flipped from the hazard pin that admitted this):
    // the money ceiling (1e12 minor units) is the ingest bound for
    // ONE money amount -- a tender leg included. The minting doors
    // enforce it per amount, and the redemption amount door now does
    // too, exactly as its top-up twin does. Stored value inflated
    // past the ceiling in ceiling-sized top-up pieces (or carried in
    // on a corrupt/synced row) therefore redeems in ceiling-sized
    // legs, never one oversized leg booking a payment leg every
    // aggregate that assumes the ceiling then has to absorb. The
    // replay and due doors compose the amount door, so an oversized
    // debit is refused on retry as well.
    let ceiling = 1_000_000_000_000_i64;
    let oversized = 2 * ceiling;

    // Minting twins refuse one minor unit past the ceiling.
    assert_eq!(
        refusal_field(models::validate_top_up_amount(ceiling + 1)),
        "amount_minor",
        "top-up amount door caps at the ceiling"
    );
    let issue = IssueGiftCardInput {
        card_number: "GC-1".into(),
        initial_amount_minor: ceiling + 1,
        currency: "IDR".into(),
        issued_to: None,
        created_by: "staff-1".into(),
        expiry_date: None,
    };
    assert_eq!(
        refusal_field(models::validate_issue_input(&issue)),
        "initial_amount_minor",
        "issue door caps at the ceiling"
    );

    // The redemption amount door refuses the oversized tender even
    // when the balance and the sale total both cover it, and the
    // composed checkout doors, due door, and replay door refuse it
    // through that same door.
    assert_eq!(
        refusal_field(models::validate_redeem_amount(oversized)),
        "amount_minor",
        "redemption amount door caps at the ceiling"
    );
    assert_eq!(
        refusal_field(models::validate_redeem_amount(ceiling + 1)),
        "amount_minor",
        "one minor unit past the ceiling refuses"
    );
    let inflated = gift_card(oversized, "active", None);
    let sale = settlement_row(oversized);
    assert_eq!(
        refusal_field(models::validate_redemption_due(
            oversized, &sale, "sale-1", 0, 0, 0, 0
        )),
        "amount_minor",
        "due door refuses a tender past the ceiling"
    );
    assert_eq!(
        refusal_field(attempt_redemption(
            &inflated,
            oversized,
            Some("IDR"),
            &sale,
            0
        )),
        "amount_minor",
        "composed checkout doors refuse one oversized tender"
    );
    assert_eq!(
        refusal_field(models::validate_replay_amount(
            -oversized, oversized, "sale-1", "IDR"
        )),
        "amount_minor",
        "replay door refuses the oversized debit on retry"
    );

    // Controls: the ceiling is inclusive, and the other doors still
    // bound by balance and due exactly. A tender of exactly the
    // ceiling passes every door (so an inflated balance still
    // redeems, in ceiling-sized legs); one minor unit past a
    // ceiling-sized balance refuses on the balance at the card
    // door, which itself takes no ceiling view.
    let at_ceiling = gift_card(ceiling, "active", None);
    let ceiling_sale = settlement_row(ceiling);
    attempt_redemption(&at_ceiling, ceiling, Some("IDR"), &ceiling_sale, 0)
        .expect("a tender of exactly the ceiling is admitted");
    models::validate_replay_amount(-ceiling, ceiling, "sale-1", "IDR")
        .expect("a ceiling-sized debit replays at its exact amount");
    assert_eq!(
        refusal_field(models::validate_card_for_redemption(
            &at_ceiling,
            ceiling + 1,
            Some("IDR")
        )),
        "current_balance_minor",
        "card door bounds by balance"
    );
    assert_eq!(
        refusal_field(models::validate_replay_amount(
            -oversized,
            oversized - 1,
            "sale-1",
            "IDR"
        )),
        "amount_minor",
        "replay refuses a near-oversized amount too"
    );
}

#[test]
fn issue_door_refuses_invisible_format_characters_beyond_the_old_refused_set() {
    // Flipped hazard pin: the issue door once refused only six
    // enumerated invisible code points (U+00AD, U+200B..U+200D,
    // U+2060, U+FEFF), so other invisible format characters --
    // neither in that set nor `char::is_control` -- still minted.
    // Core stores the trimmed spelling verbatim under an exact
    // UNIQUE constraint, so `GC-1` carrying one of these was a
    // second row an operator cannot tell apart from the plain card
    // on screen or paper: two balances behind what reads as one
    // bearer credential, and an invisible-only number was an
    // effectively blank credential the blank check could not see.
    // The door now refuses the format-character class itself
    // (foundation's `is_invisible_format_char`: every Unicode `Cf`
    // code point, variation selectors, and the combining grapheme
    // joiner) instead of enumerating code points.
    let base = IssueGiftCardInput {
        card_number: "GC-1".into(),
        initial_amount_minor: 5_000,
        currency: "IDR".into(),
        issued_to: None,
        created_by: "staff-1".into(),
        expiry_date: None,
    };
    let with_card_number = |card_number: &str| {
        let mut input = base.clone();
        input.card_number = card_number.into();
        models::validate_issue_input(&input)
    };

    for card_number in [
        // Invisible-bearing twins of the plain number: arabic letter
        // mark, deprecated format controls, interlinear annotation
        // anchor, variation selector, tag space, combining grapheme
        // joiner, mongolian vowel separator.
        "GC\u{061c}-1",
        "GC\u{206a}-1",
        "GC\u{206f}-1",
        "GC\u{fff9}-1",
        "GC\u{fe0f}-1",
        "GC\u{e0020}-1",
        "GC\u{034f}-1",
        "GC\u{180e}-1",
        // Further class members the old enumeration also missed:
        // bidi override, isolate initiator, supplementary variation
        // selector, language tag.
        "GC\u{202e}-1",
        "GC\u{2066}-1",
        "GC\u{e0100}-1",
        "GC\u{e0001}-1",
        // Renders-as-nothing beyond `Cf`: braille blank, Hangul
        // filler, Mongolian free variation selector -- the same
        // supplement the loyalty/terminal/crm blank doors apply.
        "GC\u{2800}-1",
        "GC\u{115f}-1",
        "GC\u{180b}-1",
        // Invisible-only: an effectively blank bearer credential.
        "\u{206a}",
        "\u{fe0f}",
        // The originally enumerated set still refuses.
        "GC\u{200b}-1",
        "GC\u{feff}-1",
        "\u{200b}",
    ] {
        assert_eq!(
            refusal_field(with_card_number(card_number)),
            "card_number",
            "card number {card_number:?} must refuse at issue"
        );
        assert_ne!(card_number, "GC-1");
    }

    // Controls: the plain spelling and a visible non-ASCII spelling
    // still issue, so the refusals above are the invisible class,
    // not a blanket non-ASCII refusal.
    assert_eq!(with_card_number("GC-1").unwrap(), "IDR");
    assert_eq!(with_card_number("GC-\u{00e9}1").unwrap(), "IDR");
}
