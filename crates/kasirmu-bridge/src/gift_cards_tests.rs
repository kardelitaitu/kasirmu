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
            ..GiftCardFilter::default()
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
            ..GiftCardFilter::default()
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

// ── Slice 30d: gift-card fault doors ────────────────────────────────
//
// Slice 10 pinned the lifecycle and the permission split, but no fault
// ever reached a gift-card door: the `store db lock` arm of all eight
// scoped doors and the query-error closing lines were unexercised. A
// fault swallowed as `None` / an empty list would present a broken
// store as "no such card" / "no cards", and a lock fault misreported
// as a denial would send the operator chasing permissions.

/// Every scoped gift-card door with valid arguments, normalised to
/// `Result<(), BridgeError>` so one assertion shape covers all eight.
async fn s30d_all_gift_doors(
    bridge: &crate::testing::TestBridge,
    issue: &str,
    manage: &str,
    redeem: &str,
) -> Vec<(&'static str, Result<(), BridgeError>)> {
    use kasirmu_core::gift_card::GiftCardFilter;

    let ctx = bridge.ctx();
    vec![
        (
            "issue",
            issue_gift_card_scoped(&ctx, slice10_input("GC-S30D-NEW", 100), issue)
                .await
                .map(|_| ()),
        ),
        (
            "get",
            get_gift_card_scoped(&ctx, "GC-S30D", manage)
                .await
                .map(|_| ()),
        ),
        (
            "list",
            list_gift_cards_scoped(&ctx, GiftCardFilter::default(), manage)
                .await
                .map(|_| ()),
        ),
        (
            "balance",
            get_gift_card_balance_scoped(&ctx, "GC-S30D", manage)
                .await
                .map(|_| ()),
        ),
        (
            "redeem",
            redeem_gift_card_scoped(&ctx, "GC-S30D", 100, "IDR", "sale-slice10", redeem)
                .await
                .map(|_| ()),
        ),
        (
            "top_up",
            top_up_gift_card_scoped(&ctx, "GC-S30D", 100, "IDR", issue)
                .await
                .map(|_| ()),
        ),
        (
            "freeze",
            freeze_gift_card_scoped(&ctx, "GC-S30D", manage)
                .await
                .map(|_| ()),
        ),
        (
            "unfreeze",
            unfreeze_gift_card_scoped(&ctx, "GC-S30D", manage)
                .await
                .map(|_| ()),
        ),
    ]
}

async fn s30d_gift_tokens(bridge: &crate::testing::TestBridge) -> (String, String, String) {
    use kasirmu_core::permissions;

    (
        bridge.token_granting(permissions::GIFTCARDS_ISSUE).await,
        bridge.token_granting(permissions::GIFTCARDS_MANAGE).await,
        bridge.token_granting(permissions::GIFTCARDS_REDEEM).await,
    )
}

#[tokio::test]
async fn s30d_poisoned_store_lock_is_internal_for_every_gift_door() {
    let bridge = crate::testing::TestBridge::new();
    let (issue, manage, redeem) = s30d_gift_tokens(&bridge).await;
    slice10_seed_store_user(&bridge, &issue);
    issue_gift_card_scoped(&bridge.ctx(), slice10_input("GC-S30D", 2_000), &issue)
        .await
        .expect("seed card");
    // Control: the same setup answers before the poison.
    assert!(
        get_gift_card_balance_scoped(&bridge.ctx(), "GC-S30D", &manage)
            .await
            .expect("balance before poison")
            .is_some()
    );

    let store_conn = bridge.db_manager().open_store("store-pin").unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = store_conn.lock().unwrap();
        panic!("s30d deliberate poison");
    });
    assert!(poisoner.join().is_err());

    // Even redeem — whose core lane refuses before any query — must
    // surface the lock fault first: the door takes the lock before it
    // can learn the refusal, so Internal is the honest answer here.
    let doors = s30d_all_gift_doors(&bridge, &issue, &manage, &redeem).await;
    assert_eq!(doors.len(), 8, "every scoped gift-card door is swept");
    for (door, result) in doors {
        assert!(
            matches!(&result, Err(BridgeError::Internal(msg))
                if msg.contains("store db lock")),
            "{door} with a poisoned store lock must refuse Internal: {result:?}"
        );
    }
}

#[tokio::test]
async fn s30d_broken_gift_tables_refuse_not_empty_for_every_gift_door() {
    let bridge = crate::testing::TestBridge::new();
    let (issue, manage, redeem) = s30d_gift_tokens(&bridge).await;
    slice10_seed_store_user(&bridge, &issue);
    issue_gift_card_scoped(&bridge.ctx(), slice10_input("GC-S30D", 2_000), &issue)
        .await
        .expect("seed card");
    {
        let store_conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = store_conn.lock().unwrap();
        db.execute_batch(
            "PRAGMA foreign_keys = OFF;
             DROP TABLE IF EXISTS gift_card_transactions;
             DROP TABLE IF EXISTS gift_cards;",
        )
        .unwrap();
    }

    let doors = s30d_all_gift_doors(&bridge, &issue, &manage, &redeem).await;
    assert_eq!(doors.len(), 8, "every scoped gift-card door is swept");
    for (door, result) in doors {
        if door == "redeem" {
            // ADR-82: the standalone redeem lane refuses before it ever
            // queries, so broken tables cannot change its answer — the
            // settlement refusal (Validation), never a success and
            // never a Db fault masquerading as one.
            assert!(
                matches!(&result, Err(BridgeError::Core {
                    sub_kind: kasirmu_core::CoreErrorKind::Validation,
                    message,
                }) if message.to_lowercase().contains("settlement")),
                "redeem over broken tables must keep the settlement refusal: {result:?}"
            );
        } else {
            assert!(
                matches!(
                    &result,
                    Err(BridgeError::Core {
                        sub_kind: kasirmu_core::CoreErrorKind::Db,
                        ..
                    })
                ),
                "{door} over broken gift tables must fault as Core/Db, \
                 never None/empty/success: {result:?}"
            );
        }
    }
}

/// Slice 10 checked the permission split on some doors and an unknown
/// token on two. The remaining doors — unfreeze above all, the one
/// that makes a frozen card spendable again — get the same sweep:
/// every door refuses an unknown token, and no single-permission
/// token can drive a door outside its grant. The card must survive
/// the whole sweep untouched.
#[tokio::test]
async fn s30d_every_gift_door_refuses_unknown_token_and_wrong_permission() {
    let bridge = crate::testing::TestBridge::new();
    let (issue, manage, redeem) = s30d_gift_tokens(&bridge).await;
    slice10_seed_store_user(&bridge, &issue);
    issue_gift_card_scoped(&bridge.ctx(), slice10_input("GC-S30D", 2_000), &issue)
        .await
        .expect("seed card");
    freeze_gift_card_scoped(&bridge.ctx(), "GC-S30D", &manage)
        .await
        .expect("freeze the seed card");

    // Unknown token: InvalidSession at every door, before any gate.
    let doors = s30d_all_gift_doors(&bridge, "bogus", "bogus", "bogus").await;
    assert_eq!(doors.len(), 8);
    for (door, result) in doors {
        assert!(
            matches!(result, Err(BridgeError::InvalidSession)),
            "{door} with an unknown token must be InvalidSession: {result:?}"
        );
    }

    // Wrong permission: rotate the grants so each door is driven by a
    // real session that lacks exactly its permission — issue doors by
    // the manage token, manage doors by the redeem token, redeem by
    // the issue token.
    let doors = s30d_all_gift_doors(&bridge, &manage, &redeem, &issue).await;
    assert_eq!(doors.len(), 8);
    for (door, result) in doors {
        assert!(
            matches!(result, Err(BridgeError::PermissionDenied(_))),
            "{door} driven outside its grant must be PermissionDenied: {result:?}"
        );
    }

    // Nothing moved: still frozen, still 2_000, and no second card was
    // issued by the refused issue attempts.
    let balance = get_gift_card_balance_scoped(&bridge.ctx(), "GC-S30D", &manage)
        .await
        .expect("balance")
        .expect("card present");
    assert_eq!(balance.balance_minor, 2_000);
    assert_eq!(balance.status, "frozen", "refused unfreeze must not thaw");
    assert!(
        get_gift_card_scoped(&bridge.ctx(), "GC-S30D-NEW", &manage)
            .await
            .expect("get refused card")
            .is_none(),
        "a refused issue must not create the card"
    );
}
