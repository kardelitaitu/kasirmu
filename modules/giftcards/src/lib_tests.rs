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
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(GiftCardsModule::new()))
        .expect("first registration");
    assert!(kernel.register(Box::new(GiftCardsModule::new())).is_err());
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
        issued_to: String::new(),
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
    // Replay discipline: a second start_all must refuse rather than
    // re-run on_start, a stray load_all while started must neither
    // fail nor demote the module, and a stopped module must restart
    // through a fresh load/start cycle. Registration order is
    // giftcards-first to pin that dependency order, not registration
    // order, drives the lifecycle.
    let mut kernel = Kernel::new();
    kernel
        .register(Box::new(GiftCardsModule::new()))
        .expect("register giftcards first");
    kernel
        .register(Box::new(StubModule("sales")))
        .expect("register sales stub");

    kernel.load_all().expect("first load_all");
    kernel.load_all().expect("replayed load_all is idempotent");
    kernel.start_all().expect("first start_all");
    assert!(kernel.is_started());

    kernel
        .load_all()
        .expect("load_all while started is a no-op");
    assert!(kernel.is_started(), "stray load must not demote");
    assert_eq!(
        kernel.all_statuses().get("giftcards"),
        Some(&platform_kernel::ModuleStatus::Started)
    );

    match kernel.start_all() {
        Err(platform_kernel::KernelError::Internal(_)) => {}
        other => panic!("expected Internal refusal on double start, got {other:?}"),
    }

    kernel.stop_all().expect("first stop_all");
    assert!(!kernel.is_started());
    kernel.stop_all().expect("replayed stop_all is tolerated");

    kernel.start_all().expect("restart after stop");
    assert!(kernel.is_started());
    kernel.stop_all().expect("stop after restart");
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
