use super::*;

// ── Existing tests (preserved) ────────────────────────────────────

#[test]
fn balance_result_debug() {
    let result = BalanceResult {
        balance_minor: 1500,
        currency: "USD".into(),
        status: "active".into(),
    };
    let d = format!("{result:?}");
    assert!(d.contains("1500"));
}

#[test]
fn balance_result_serialize() {
    let result = BalanceResult {
        balance_minor: 2500,
        currency: "IDR".into(),
        status: "active".into(),
    };
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["balance_minor"], 2500);
    assert_eq!(json["currency"], "IDR");
}

#[test]
fn balance_result_zero_and_empty() {
    let result = BalanceResult {
        balance_minor: 0,
        currency: "".into(),
        status: "".into(),
    };
    assert_eq!(result.balance_minor, 0);
}

// ── Helper ────────────────────────────────────────────────────────

// ── CRUD tests ────────────────────────────────────────────────────

/*
 * THE BRIDGE LEG OF THE REDEMPTION GATE.
 *
 * Round 247 threaded the entered currency through every layer so core could refuse a
 * gift card used in a different denomination. ADR-82 then moved redemption INSIDE the
 * sale's settlement transaction: the standalone `redeem_gift_card_scoped` door refuses
 * unconditionally instead of debiting the card (D6), so this test grades the refusal
 * that reaches the caller and the stored value it protects. The currency forward itself
 * is still graded by the top-up leg below, which remains a live money path.
 */
#[tokio::test]
async fn redeem_gift_card_scoped_refuses_outside_settlement() {
    use crate::testing::TestBridge;
    use kasirmu_core::db::Store;

    let bridge = TestBridge::new();
    let token = bridge
        .token_granting(kasirmu_core::permissions::GIFTCARDS_REDEEM)
        .await;

    // Seed a KWD card in the very store DB the scoped path opens.
    {
        // Seed the store the SESSION resolves to, not a guessed one: resolve_scope
        // opens session.store_id, and seeding "default" puts the card in a database
        // the scoped call never reads (learned the hard way this round).
        let store_id = bridge
            .sessions()
            .read()
            .unwrap()
            .get(&token)
            .map(|s| s.store_id.clone())
            .expect("token_granting must have registered the session");
        let conn = bridge.db_manager().open_store(&store_id).unwrap();
        let guard = conn.lock().unwrap();
        // created_by is a FK to users; seed the role and user the same way
        // crates/kasirmu-core/src/db/gift_cards_tests.rs::seed_user does.
        guard
            .execute(
                "INSERT OR IGNORE INTO roles (id, name, description, permissions, created_at, updated_at) 
                 VALUES ('role-owner', 'Owner', 'Owner role', '[\"*\"]', 
                 '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
                [],
            )
            .expect("seed role");
        guard
            .execute(
                "INSERT INTO users (id, username, pin_hash, display_name, role_id, created_at, updated_at) 
                 VALUES ('staff-1', 'staff-1', 'hash', 'staff-1', 'role-owner', 
                 '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
                [],
            )
            .expect("seed user");

        // The sale the redemption names must EXIST, or a dropped currency is masked by a
        // foreign-key failure on the ledger insert and the test reddens for the wrong
        // reason. With the row present, losing the currency means the card is DRAINED
        // and the redemption SUCCEEDS -- which is the real failure this test must catch.
        guard
            .execute(
                "INSERT INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at, subtotal_minor, tax_total_minor) 
                 VALUES ('sale-bridge-cur', 5000, 'KWD', 0, 'completed', 
                 '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 5000, 0)",
                [],
            )
            .expect("seed the sale the redemption names");
        let store = Store::new(&guard);
        store
            .issue_gift_card(kasirmu_core::gift_card::IssueGiftCardInput {
                card_number: "GC-BRIDGE-CUR".into(),
                initial_amount_minor: 5000,
                currency: "KWD".into(),
                issued_to: None,
                created_by: "staff-1".into(),
                expiry_date: None,
            })
            .expect("seed the KWD card the assertion needs");
    }

    let ctx = bridge.ctx();
    let result = super::redeem_gift_card_scoped(
        &ctx,
        "GC-BRIDGE-CUR",
        1000,
        "IDR",
        "sale-bridge-cur",
        &token,
    )
    .await;

    let err = result.expect_err(
        "redemption outside settlement must be refused; if this door still debits the \
         card, the sale is paid with value no settlement transaction ever recorded",
    );
    let text = format!("{err}").to_lowercase();
    assert!(
        text.contains("settlement"),
        "expected the settlement refusal to reach the caller, got: {err}"
    );

    // The refusal must leave the stored value exactly where it was.
    let manage = bridge
        .token_granting(kasirmu_core::permissions::GIFTCARDS_MANAGE)
        .await;
    let balance = super::get_gift_card_balance_scoped(&ctx, "GC-BRIDGE-CUR", &manage)
        .await
        .expect("balance")
        .expect("present");
    assert_eq!(
        balance.balance_minor, 5_000,
        "a refused redemption must not drain the card"
    );
}

/*
 * THE TOP-UP LEG OF THE SAME GUARD.
 *
 * Round 248 gave redeem a bridge-level test after mutating the bridge to drop the
 * currency left every test green. The top-up leg was changed the same way in round
 * 247 and is a SEPARATE forward -- its own `Some(currency)` at gift_cards.rs:167 --
 * so the redeem case does not cover it. Measured 2026-10-26 (round 249): replacing
 * that forward with `None` left all four bridge tests passing. The gap was real and
 * the symmetry was an assumption.
 *
 * Top-up needs no sale row (the ledger's sale_id is NULL), so the only confound is the
 * card's own currency. If the currency is dropped, the top-up SUCCEEDS and credits a
 * KWD card with a number quoted in IDR -- a 1000x under-credit written into stored
 * value.
 */
#[tokio::test]
async fn top_up_gift_card_scoped_forwards_the_currency_it_was_given() {
    use crate::testing::TestBridge;
    use kasirmu_core::db::Store;

    let bridge = TestBridge::new();
    let token = bridge
        .token_granting(kasirmu_core::permissions::GIFTCARDS_ISSUE)
        .await;

    {
        let store_id = bridge
            .sessions()
            .read()
            .unwrap()
            .get(&token)
            .map(|s| s.store_id.clone())
            .expect("token_granting must have registered the session");
        let conn = bridge.db_manager().open_store(&store_id).unwrap();
        let guard = conn.lock().unwrap();
        guard
            .execute(
                "INSERT OR IGNORE INTO roles (id, name, description, permissions, created_at, updated_at)
                 VALUES ('role-owner', 'Owner', 'Owner role', '[\"*\"]',
                 '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
                [],
            )
            .expect("seed role");
        guard
            .execute(
                "INSERT INTO users (id, username, pin_hash, display_name, role_id, created_at, updated_at)
                 VALUES ('staff-1', 'staff-1', 'hash', 'staff-1', 'role-owner',
                 '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
                [],
            )
            .expect("seed user");
        let store = Store::new(&guard);
        store
            .issue_gift_card(kasirmu_core::gift_card::IssueGiftCardInput {
                card_number: "GC-BRIDGE-TOPUP".into(),
                initial_amount_minor: 5000,
                currency: "KWD".into(),
                issued_to: None,
                created_by: "staff-1".into(),
                expiry_date: None,
            })
            .expect("seed the KWD card the assertion needs");
    }

    let ctx = bridge.ctx();
    let result = super::top_up_gift_card_scoped(&ctx, "GC-BRIDGE-TOPUP", 1000, "IDR", &token).await;

    let err = result.expect_err(
        "a KWD card topped up as IDR must be refused; if the bridge drops the currency \
         this call succeeds and credits the card with a number quoted in another denomination",
    );
    let text = format!("{err}").to_lowercase();
    assert!(
        text.contains("currency"),
        "expected a currency refusal to reach the caller, got: {err}"
    );
}

// ── Slice 10: scoped doors lifecycle + refusals ─────────────────────

fn slice10_seed_store_user(bridge: &crate::testing::TestBridge, token: &str) {
    let store_id = bridge
        .sessions()
        .read()
        .unwrap()
        .get(token)
        .map(|s| s.store_id.clone())
        .expect("session registered");
    let conn = bridge.db_manager().open_store(&store_id).unwrap();
    let guard = conn.lock().unwrap();
    guard
        .execute_batch(
            "INSERT OR IGNORE INTO roles (id, name, description, permissions, created_at, updated_at)
             VALUES ('role-owner', 'Owner', 'Owner role', '[\"*\"]',
             '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
             INSERT OR IGNORE INTO users (id, username, pin_hash, display_name, role_id, created_at, updated_at)
             VALUES ('staff-1', 'staff-1', 'hash', 'staff-1', 'role-owner',
             '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');
             INSERT OR IGNORE INTO sales (id, total_minor, currency, line_count, status, created_at, updated_at, subtotal_minor, tax_total_minor)
             VALUES ('sale-slice10', 5000, 'IDR', 0, 'completed',
             '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 5000, 0);",
        )
        .expect("seed store user and sale");
}

fn slice10_input(number: &str, amount: i64) -> kasirmu_core::gift_card::IssueGiftCardInput {
    kasirmu_core::gift_card::IssueGiftCardInput {
        card_number: number.into(),
        initial_amount_minor: amount,
        currency: "IDR".into(),
        issued_to: Some("slice10".into()),
        created_by: "staff-1".into(),
        expiry_date: None,
    }
}

#[tokio::test]
async fn gift_card_scoped_lifecycle_issue_read_topup_freeze_redeem() {
    use crate::testing::TestBridge;
    use kasirmu_core::gift_card::GiftCardFilter;
    use kasirmu_core::permissions;

    let bridge = TestBridge::new();
    let issue = bridge.token_granting(permissions::GIFTCARDS_ISSUE).await;
    let manage = bridge.token_granting(permissions::GIFTCARDS_MANAGE).await;
    let redeem = bridge.token_granting(permissions::GIFTCARDS_REDEEM).await;
    slice10_seed_store_user(&bridge, &issue);
    let ctx = bridge.ctx();

    let issued = issue_gift_card_scoped(&ctx, slice10_input("GC-S10", 10_000), &issue)
        .await
        .expect("issue");
    assert_eq!(issued.card.current_balance_minor, 10_000);
    assert_eq!(issued.card.status, "active");

    let got = get_gift_card_scoped(&ctx, "GC-S10", &manage)
        .await
        .expect("get")
        .expect("card present");
    assert_eq!(got.card.card_number, "GC-S10");
    assert!(!got.transactions.is_empty(), "issue txn recorded");

    let listed = list_gift_cards_scoped(
        &ctx,
        GiftCardFilter {
            status: Some("active".into()),
            ..Default::default()
        },
        &manage,
    )
    .await
    .expect("list");
    assert!(listed.iter().any(|c| c.card.card_number == "GC-S10"));
    let none_listed = list_gift_cards_scoped(
        &ctx,
        GiftCardFilter {
            search: Some("no-such-card-xyz".into()),
            ..Default::default()
        },
        &manage,
    )
    .await
    .expect("list filtered");
    assert!(none_listed.is_empty());

    let topped = top_up_gift_card_scoped(&ctx, "GC-S10", 5_000, "IDR", &issue)
        .await
        .expect("top up");
    assert_eq!(topped.card.current_balance_minor, 15_000);

    let frozen = freeze_gift_card_scoped(&ctx, "GC-S10", &manage)
        .await
        .expect("freeze");
    assert_eq!(frozen.status, "frozen");
    assert!(
        redeem_gift_card_scoped(&ctx, "GC-S10", 1_000, "IDR", "sale-slice10", &redeem)
            .await
            .is_err(),
        "frozen card must not redeem"
    );

    let unfrozen = unfreeze_gift_card_scoped(&ctx, "GC-S10", &manage)
        .await
        .expect("unfreeze");
    assert_eq!(unfrozen.status, "active");

    // ADR-82 D6: this standalone lane refuses — a redemption happens inside the
    // sale's settlement transaction, which no bridge door opens here.
    let err = redeem_gift_card_scoped(&ctx, "GC-S10", 4_000, "IDR", "sale-slice10", &redeem)
        .await
        .expect_err("a redemption outside settlement must be refused");
    assert!(
        format!("{err}").to_lowercase().contains("settlement"),
        "the refusal must say where stored value may leave from, got: {err}"
    );

    let balance = get_gift_card_balance_scoped(&ctx, "GC-S10", &manage)
        .await
        .expect("balance")
        .expect("present");
    assert_eq!(
        balance.balance_minor, 15_000,
        "a refused redemption must not move money"
    );
    assert_eq!(balance.currency, "IDR");
    assert_eq!(balance.status, "active");
}

#[tokio::test]
async fn gift_card_scoped_refusals_permissions_unknown_and_invalid_amounts() {
    use crate::testing::TestBridge;
    use kasirmu_core::gift_card::GiftCardFilter;
    use kasirmu_core::permissions;

    let bridge = TestBridge::new();
    let issue = bridge.token_granting(permissions::GIFTCARDS_ISSUE).await;
    let manage = bridge.token_granting(permissions::GIFTCARDS_MANAGE).await;
    slice10_seed_store_user(&bridge, &issue);
    let ctx = bridge.ctx();
    issue_gift_card_scoped(&ctx, slice10_input("GC-S10-R", 2_000), &issue)
        .await
        .expect("seed card");

    // Permission split: MANAGE cannot create stored money, ISSUE cannot read it.
    for result in [
        issue_gift_card_scoped(&ctx, slice10_input("GC-S10-X", 100), &manage)
            .await
            .map(|_| ()),
        top_up_gift_card_scoped(&ctx, "GC-S10-R", 100, "IDR", &manage)
            .await
            .map(|_| ()),
        redeem_gift_card_scoped(&ctx, "GC-S10-R", 100, "IDR", "sale-slice10", &manage)
            .await
            .map(|_| ()),
    ] {
        assert!(
            matches!(result, Err(BridgeError::PermissionDenied(_))),
            "manage-only token must be denied, got {result:?}"
        );
    }
    assert!(matches!(
        get_gift_card_scoped(&ctx, "GC-S10-R", &issue).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        list_gift_cards_scoped(&ctx, GiftCardFilter::default(), &issue).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_gift_card_balance_scoped(&ctx, "GC-S10-R", &issue).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        freeze_gift_card_scoped(&ctx, "GC-S10-R", &issue).await,
        Err(BridgeError::PermissionDenied(_))
    ));

    // Invalid session on every door shape.
    assert!(matches!(
        get_gift_card_scoped(&ctx, "GC-S10-R", "bogus").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        issue_gift_card_scoped(&ctx, slice10_input("GC-S10-Y", 100), "bogus").await,
        Err(BridgeError::InvalidSession)
    ));

    // Unknown card: reads are None, writes refuse.
    assert!(
        get_gift_card_scoped(&ctx, "GC-GHOST", &manage)
            .await
            .expect("get ghost")
            .is_none()
    );
    assert!(
        get_gift_card_balance_scoped(&ctx, "GC-GHOST", &manage)
            .await
            .expect("balance ghost")
            .is_none()
    );
    assert!(
        freeze_gift_card_scoped(&ctx, "GC-GHOST", &manage)
            .await
            .is_err()
    );
    assert!(
        unfreeze_gift_card_scoped(&ctx, "GC-GHOST", &manage)
            .await
            .is_err()
    );
    assert!(
        top_up_gift_card_scoped(&ctx, "GC-GHOST", 100, "IDR", &issue)
            .await
            .is_err()
    );

    // Invalid issuance: duplicate, non-positive, blank number.
    assert!(
        issue_gift_card_scoped(&ctx, slice10_input("GC-S10-R", 100), &issue)
            .await
            .is_err()
    );
    assert!(
        issue_gift_card_scoped(&ctx, slice10_input("GC-S10-Z", 0), &issue)
            .await
            .is_err()
    );
    assert!(
        issue_gift_card_scoped(&ctx, slice10_input("GC-S10-Z", -5), &issue)
            .await
            .is_err()
    );
    assert!(
        issue_gift_card_scoped(&ctx, slice10_input("  ", 100), &issue)
            .await
            .is_err()
    );

    // Over-balance and non-positive redemption refuse, balance untouched.
    let redeem = bridge.token_granting(permissions::GIFTCARDS_REDEEM).await;
    assert!(
        redeem_gift_card_scoped(&ctx, "GC-S10-R", 2_001, "IDR", "sale-slice10", &redeem)
            .await
            .is_err()
    );
    assert!(
        redeem_gift_card_scoped(&ctx, "GC-S10-R", 0, "IDR", "sale-slice10", &redeem)
            .await
            .is_err()
    );
    // Even a well-formed redemption is refused at this door: ADR-82 moved the
    // debit inside the sale's settlement transaction.
    let err = redeem_gift_card_scoped(&ctx, "GC-S10-R", 1_000, "IDR", "sale-slice10", &redeem)
        .await
        .expect_err("the standalone lane must refuse a valid redemption too");
    assert!(
        format!("{err}").to_lowercase().contains("settlement"),
        "expected the settlement refusal, got: {err}"
    );

    let balance = get_gift_card_balance_scoped(&ctx, "GC-S10-R", &manage)
        .await
        .expect("balance")
        .expect("present");
    assert_eq!(balance.balance_minor, 2_000, "refusals must not move money");
}
