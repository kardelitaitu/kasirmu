use super::*;
use kasirmu_test_support::tempdir;

#[test]
fn create_promotion_args_deserialize_minimal() {
    let json = r#"{"name":"Summer Sale","promo_type":"percentage","value_minor":10}"#;
    let args: CreatePromotionArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.name, "Summer Sale");
    assert_eq!(args.promo_type, "percentage");
    assert_eq!(args.value_minor, 10);
    assert!(args.active);
    assert_eq!(args.min_order_minor, 0);
    assert_eq!(args.description, "");
}

#[test]
fn create_promotion_args_deserialize_all_fields() {
    let json = r#"{"name":"Flash Deal","description":"Limited time","promo_type":"fixed_amount","value_minor":500,"min_qty":2,"trigger_sku":"SKU-A","reward_sku":"SKU-B","reward_qty":1,"starts_at":"2026-01-01","ends_at":"2026-12-31","min_order_minor":5000,"category_id":"cat-1","active":true}"#;
    let args: CreatePromotionArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.name, "Flash Deal");
    assert_eq!(args.min_order_minor, 5000);
    assert_eq!(args.category_id.unwrap(), "cat-1");
}

#[test]
fn create_promotion_args_explicit_inactive() {
    let json = r#"{"name":"Draft","promo_type":"percentage","value_minor":5,"active":false}"#;
    let args: CreatePromotionArgs = serde_json::from_str(json).unwrap();
    assert!(!args.active);
}

#[test]
fn create_promotion_args_debug() {
    let args = CreatePromotionArgs {
        name: "Test".into(),
        description: "Desc".into(),
        promo_type: "percentage".into(),
        value_minor: 10,
        min_qty: None,
        trigger_sku: None,
        reward_sku: None,
        reward_qty: None,
        starts_at: None,
        ends_at: None,
        min_order_minor: 0,
        category_id: None,
        active: true,
    };
    let debug = format!("{args:?}");
    assert!(debug.contains("Test"));
}

// ── Scoped-write permission gates (T8) ────────────────────────────────
//
// Everything above this line is store- and DTO-level: none of it reaches a
// `#[command]`, which is why the four scoped promotion writes could demand a
// required `user_id: String` that the promotion wrappers in
// `ui/src/api/promotions.ts` never send (`{sessionToken, args}`, `{sessionToken, promotion}`,
// `{sessionToken, id}`, `{sessionToken, saleId, promotionId}`) without anything
// in the tree noticing. Tauri rejected all four at
// `tauri-2.11.3/src/ipc/command.rs:100`
// comment-citation: allow: vendored Tauri macro source, not this tree
// before their bodies ran, so the whole
// promotion write and apply surface was dead on this shell — the fourth
// occurrence of the pattern after settings, terminals and tables.
//
// The permission mapping is read off the preset, not guessed:
// `platform/core/src/rbac_presets.rs:136-159` gives Staff `discounts:apply` but
// **no `promotions:*` key at all**. So a cashier may discount a line at the
// register and may not create, edit, delete or *apply* a promotion. If that
// asymmetry is wrong as a matter of product intent, this is the test that will
// say so when it is fixed — and the denial half below is the one to change, not
// delete.
//
// Harness duplicated from `tables_tests.rs` for the same reason noted there.

use kasirmu_core::Store;
use kasirmu_core::session::SessionContext;
use platform_core::StoreDatabaseManager;
use tauri::Manager as _;

fn seed_identity(conn: &rusqlite::Connection) {
    Store::new(conn).seed_default_roles().unwrap();
    for (id, role) in [("user-owner", "role-owner"), ("user-cashier", "role-staff")] {
        conn.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active,
                                created_at, updated_at)
             VALUES (?1, ?1, 'hash', ?1, ?2, 1, '2026-07-31T00:00:00.000Z',
                     '2026-07-31T00:00:00.000Z')",
            rusqlite::params![id, role],
        )
        .unwrap();
    }
}

fn promotions_app(
    sessions: &[(&str, &str)],
) -> (tauri::App<tauri::test::MockRuntime>, tempfile::TempDir) {
    let conn = kasirmu_core::migrations::fresh_db();
    seed_identity(&conn);
    let temp = tempdir();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager =
        StoreDatabaseManager::new(temp.path().to_path_buf(), kasirmu_core::migrations::ALL);
    for (token, user_id) in sessions {
        let role = if *user_id == "user-owner" {
            "role-owner"
        } else {
            "role-staff"
        };
        state.session_store.write().unwrap().insert(
            (*token).into(),
            SessionContext::new(
                (*user_id).into(),
                role.into(),
                "terminal-1".into(),
                "store-promotions".into(),
                "instance-1".into(),
                "pos".into(),
                None,
                0,
            ),
        );
    }
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();
    (app, temp)
}

fn create_args(name: &str) -> CreatePromotionArgs {
    CreatePromotionArgs {
        name: name.into(),
        description: String::default(),
        promo_type: "percentage".into(),
        value_minor: 10,
        min_qty: None,
        trigger_sku: None,
        reward_sku: None,
        reward_qty: None,
        starts_at: None,
        ends_at: None,
        min_order_minor: 0,
        category_id: None,
        active: true,
    }
}

/// All four scoped promotion writes refuse a Staff session, which holds no
/// `promotions:*` grant. The update case is driven with a Promotion the owner
/// really created, so the refusal is the gate and not a shape problem.
/// A promo_type the domain does not know is refused by the command door, not
/// stored as a zero-value rule. The validation lives in `kasirmu_bridge`, which
/// this module delegates to since 2026-12-23 — this leg proves the delegation
/// kept the refusal rather than only the happy path.
#[tokio::test]
async fn create_with_an_unknown_promo_type_is_refused_through_the_command_door() {
    let (app, _temp) = promotions_app(&[("owner-token", "user-owner")]);
    let mut args = create_args("Unknown Type");
    args.promo_type = "teleportation".into();

    let err = create_promotion_scoped("owner-token".into(), args, app.state())
        .await
        .expect_err("an unknown promo_type must not become a promotion row");
    let message = format!("{err:?}");
    assert!(
        message.to_lowercase().contains("promo"),
        "the refusal must name the promo_type field: got {message}"
    );
}

#[tokio::test]
async fn scoped_promotion_writes_deny_a_session_without_promotions_grants() {
    let (app, _temp) = promotions_app(&[
        ("cashier-token", "user-cashier"),
        ("owner-token", "user-owner"),
    ]);
    let created = create_promotion_scoped(
        "owner-token".into(),
        create_args("Owner Promo"),
        app.state(),
    )
    .await
    .expect("the owner can create a promotion to test against");

    assert!(matches!(
        create_promotion_scoped(
            "cashier-token".into(),
            create_args("Cashier Promo"),
            app.state()
        )
        .await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        update_promotion_scoped("cashier-token".into(), created, app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        delete_promotion_scoped("cashier-token".into(), "p-missing".into(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        apply_promotion_scoped(
            "cashier-token".into(),
            "sale-1".into(),
            "p-1".into(),
            app.state()
        )
        .await,
        Err(AppError::PermissionDenied(_))
    ));
}

/// The functional half: create, read back, edit, delete — every one of them
/// impossible on a tablet before this pass because the renderer does not send a
/// `userId`.
#[tokio::test]
async fn scoped_promotion_write_path_actually_writes_for_an_owner() {
    let (app, _temp) = promotions_app(&[("owner-token", "user-owner")]);

    let created = create_promotion_scoped(
        "owner-token".into(),
        create_args("Summer Sale"),
        app.state(),
    )
    .await
    .expect("create_promotion_scoped must succeed for an owner");
    assert_eq!(created.name, "Summer Sale");

    let fetched = get_promotion_scoped("owner-token".into(), created.id.clone(), app.state())
        .await
        .expect("get_promotion_scoped must succeed for an owner");
    assert!(
        fetched.is_some(),
        "the created promotion must be readable back"
    );

    let mut edited = created.clone();
    edited.name = "Autumn Sale".into();
    let updated = update_promotion_scoped("owner-token".into(), edited, app.state())
        .await
        .expect("update_promotion_scoped must succeed for an owner");
    assert_eq!(updated.name, "Autumn Sale");

    delete_promotion_scoped("owner-token".into(), created.id.clone(), app.state())
        .await
        .expect("delete_promotion_scoped must succeed for an owner");
    assert!(
        get_promotion_scoped("owner-token".into(), created.id, app.state())
            .await
            .expect("get after delete")
            .is_none(),
        "the delete must take effect in the store, not merely answer Ok"
    );
}

// ── R10 gate-ORDER (BR-X4): the gate runs BEFORE the store is opened ──────

/// With an UNOPENABLE store, an unauthorised caller is refused by the GATE, not
/// by the store.
///
/// **This is the guard for R10's gate-ORDER half, and it is the only kind of test
/// that can see it.** The sibling test above proves the four writes deny a Staff
/// session — but it passes with the gate before *or* after `resolve_scope`, because
/// both orders end in `PermissionDenied` when the store opens fine. Order is only
/// observable when opening the store FAILS: before this sweep the body called
/// `state.resolve_scope` first, so an unauthorised caller got
/// `Internal("opening store db: …")` — an authorisation failure surfacing as an
/// infrastructure error — and `open_store` had already created the directory and the
/// database file, i.e. done filesystem work for a caller who was never going to be
/// allowed in (`platform/core/src/database/manager.rs:73-103`).
///
/// The store is made unopenable by putting a FILE where the manager expects its
/// directory, which makes `open_store` fail for every store id without touching the
/// permissions of the caller. The assertion is therefore exact: an unauthorised
/// caller must be refused for the authorisation reason, which can only happen if the
/// gate ran first.
#[tokio::test]
async fn scoped_promotion_write_gates_before_it_opens_the_store() {
    let conn = kasirmu_core::migrations::fresh_db();
    seed_identity(&conn);
    // A regular FILE where the store-manager's directory would go: `open_store`
    // cannot create or use it, so every store id fails to open.
    let temp = tempdir();
    let blocked = temp.path().join("not-a-directory");
    std::fs::write(&blocked, b"a file, not a store dir").unwrap();
    let mut state = AppState::for_test_with_conn(conn);
    state.db_manager = StoreDatabaseManager::new(blocked.clone(), kasirmu_core::migrations::ALL);
    state.session_store.write().unwrap().insert(
        "cashier-token".into(),
        SessionContext::new(
            "user-cashier".into(),
            "role-staff".into(),
            "terminal-1".into(),
            "store-promotions".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    let app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap();

    let result = create_promotion_scoped(
        "cashier-token".into(),
        create_args("Denied Promo"),
        app.state(),
    )
    .await;

    // A control, so a pass cannot come from `open_store` quietly succeeding:
    // with the store pointed at a file, resolving it directly must fail.
    assert!(
        app.state::<AppState>()
            .resolve_store("cashier-token")
            .is_err(),
        "the fixture must make the store genuinely unopenable, or this test proves nothing"
    );
    assert!(
        matches!(result, Err(AppError::PermissionDenied(_))),
        "an unauthorised caller must be refused by the GATE, not by the store: got {result:?}"
    );
}

#[tokio::test]
async fn apply_and_read_sale_promotions_answer_unknown_ids_without_a_promotion_row() {
    let (app, _temp) = promotions_app(&[("owner-token", "user-owner")]);
    let state = app.state::<AppState>();

    // The apply door resolves the store from the session and hands the pair to
    // the engine; an unknown sale or promotion is answered by the engine's own
    // validation, which proves the adapter reached it (rather than refusing the
    // session first).
    let missing_sale = apply_promotion_scoped(
        "owner-token".into(),
        "sale-missing".into(),
        "promo-missing".into(),
        state.clone(),
    )
    .await;
    let text = format!("{missing_sale:?}");
    assert!(missing_sale.is_err(), "{text}");
    assert!(
        !text.contains("InvalidSession"),
        "the session was accepted: {text}"
    );

    // The read door answers an empty list for a sale with no applications.
    let read =
        get_sale_promotions_scoped("owner-token".into(), "sale-missing".into(), state.clone())
            .await
            .expect("no applications is an empty list, not an error");
    assert_eq!(read.len(), 0);
}

#[tokio::test]
async fn apply_refuses_a_session_without_the_promotion_grants() {
    let (app, _temp) = promotions_app(&[
        ("owner-token", "user-owner"),
        ("cashier-token", "user-cashier"),
    ]);
    let state = app.state::<AppState>();

    let refused = apply_promotion_scoped(
        "cashier-token".into(),
        "sale-1".into(),
        "promo-1".into(),
        state.clone(),
    )
    .await;
    assert!(
        matches!(refused, Err(AppError::PermissionDenied(_))),
        "{refused:?}"
    );

    let ghost = apply_promotion_scoped(
        "ghost-token".into(),
        "sale-1".into(),
        "promo-1".into(),
        state.clone(),
    )
    .await;
    assert!(matches!(ghost, Err(AppError::InvalidSession)), "{ghost:?}");
}

/// The APPLY success path: a real sale, a real rule, and the discount the
/// engine computes landing in the sale total plus one application row the
/// read door can see. The engine itself is covered in core; what this pins is
/// that the desktop adapter wires session -> store -> engine -> DTO.
#[tokio::test]
async fn apply_discounts_a_real_sale_and_the_read_door_sees_the_application() {
    use kasirmu_core::foundation::Money;
    use kasirmu_core::{Cart, CartLine, Promotion, Sale, Sku};

    let (app, _temp) = promotions_app(&[("owner-token", "user-owner")]);
    let state_handle = app.state::<AppState>();

    let usd = "USD".parse().expect("USD is a currency");
    let money = |minor: i64| Money {
        minor_units: minor,
        currency: usd,
    };

    let (sale_id, promo_id) = {
        let store_conn = state_handle
            .db_manager
            .open_store("store-promotions")
            .expect("open the session store");
        let db = store_conn.lock().unwrap();
        let store = Store::new(&db);

        let mut cart = Cart::new(usd);
        cart.add_line(CartLine::new(Sku::new("COFFEE"), 2, money(350)))
            .unwrap();
        cart.add_line(CartLine::new(Sku::new("BAGEL"), 1, money(450)))
            .unwrap();
        let sale = Sale::from_cart(&cart).unwrap();
        store.create_sale(&sale).unwrap();

        let promo = Promotion {
            id: "promo-desktop-10".into(),
            name: "Ten percent".into(),
            description: String::default(),
            promo_type: "percentage".into(),
            value_minor: 10,
            min_qty: None,
            trigger_sku: None,
            reward_sku: None,
            reward_qty: None,
            starts_at: None,
            ends_at: None,
            min_order_minor: 0,
            category_id: None,
            active: true,
            created_at: "2025-01-01T00:00:00.000Z".into(),
            updated_at: "2025-01-01T00:00:00.000Z".into(),
        };
        store.create_promotion(&promo).unwrap();
        (sale.id.clone(), promo.id.clone())
    };

    let applied = apply_promotion_scoped(
        "owner-token".into(),
        sale_id.clone(),
        promo_id.clone(),
        state_handle.clone(),
    )
    .await
    .expect("the owner holds promotions:apply");
    assert_eq!(applied.discount_minor, 115, "10% of the 1150 subtotal");
    assert_eq!(applied.promotion_id, promo_id);

    let listed = get_sale_promotions_scoped("owner-token".into(), sale_id, state_handle.clone())
        .await
        .expect("the application is readable");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].promotion_id, promo_id);
}

// ── The list door: the read the register calls before every sale ──────────

/// The list wrapper answers the store corpus in name order, active and inactive
/// rows alike (the register filters by date, not the door).
#[tokio::test]
async fn promotions_list_answers_the_corpus_in_name_order() {
    let (app, _temp) = promotions_app(&[("owner-token", "user-owner")]);
    assert!(
        list_promotions_scoped("owner-token".into(), app.state())
            .await
            .expect("an empty corpus is an empty list, not an error")
            .is_empty()
    );

    let mut dormant = create_args("Zeta Dormant");
    dormant.active = false;
    create_promotion_scoped("owner-token".into(), dormant, app.state())
        .await
        .expect("create the inactive row");
    create_promotion_scoped("owner-token".into(), create_args("Alpha Live"), app.state())
        .await
        .expect("create the active row");

    let listed = list_promotions_scoped("owner-token".into(), app.state())
        .await
        .expect("the list door must answer for an owner");
    let names: Vec<&str> = listed.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(
        names,
        vec!["Alpha Live", "Zeta Dormant"],
        "the corpus is ordered by name, not by insertion"
    );
    assert!(
        !listed[1].active,
        "the inactive row must still be listed; the door filters nothing"
    );
}

/// The gate has TWO accepted grants: sales:process (the register reading rules
/// before a sale) falls back to promotions:edit only when the first is absent.
/// A session holding nothing but promotions:edit takes that fallback arm.
#[tokio::test]
async fn promotions_list_accepts_a_promotions_edit_session_without_sales_process() {
    let (app, _temp) = promotions_app(&[("owner-token", "user-owner")]);
    let state = app.state::<AppState>();
    {
        let db = state.db.lock().await;
        db.execute(
            "INSERT INTO roles (id, name, description, permissions)
             VALUES ('role-promo-only', 'Promo Only', 'promotions:edit and nothing else', ?1)",
            rusqlite::params![r#"["promotions:edit"]"#],
        )
        .unwrap();
        db.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active,
                                created_at, updated_at)
             VALUES ('user-promo-only', 'user-promo-only', 'hash', 'promo', 'role-promo-only', 1,
                     '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
            [],
        )
        .unwrap();
    }
    state.session_store.write().unwrap().insert(
        "promo-only-token".into(),
        SessionContext::new(
            "user-promo-only".into(),
            "role-promo-only".into(),
            "terminal-1".into(),
            "store-promotions".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );

    create_promotion_scoped(
        "owner-token".into(),
        create_args("Visible Rule"),
        app.state(),
    )
    .await
    .expect("seed one row so the answer is non-empty");

    let listed = list_promotions_scoped("promo-only-token".into(), app.state())
        .await
        .expect("promotions:edit alone must be enough to read the corpus");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].name, "Visible Rule");
}

/// No grant at all is the refusal, and an unknown token is its own refusal
/// before the permissions are consulted.
#[tokio::test]
async fn promotions_list_refuses_a_session_without_either_grant() {
    let (app, _temp) = promotions_app(&[("cashier-token", "user-cashier")]);
    let state = app.state::<AppState>();
    {
        let db = state.db.lock().await;
        db.execute(
            "INSERT INTO roles (id, name, description, permissions)
             VALUES ('role-desk', 'Desk', 'no sales and no promotions', '[]')",
            [],
        )
        .unwrap();
        db.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active,
                                created_at, updated_at)
             VALUES ('user-desk', 'user-desk', 'hash', 'desk', 'role-desk', 1,
                     '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
            [],
        )
        .unwrap();
    }
    state.session_store.write().unwrap().insert(
        "desk-token".into(),
        SessionContext::new(
            "user-desk".into(),
            "role-desk".into(),
            "terminal-1".into(),
            "store-promotions".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );

    assert!(matches!(
        list_promotions_scoped("desk-token".into(), app.state()).await,
        Err(AppError::PermissionDenied(_))
    ));
    assert!(matches!(
        list_promotions_scoped("ghost-token".into(), app.state()).await,
        Err(AppError::InvalidSession)
    ));
}
