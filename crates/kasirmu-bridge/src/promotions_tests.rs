use super::*;
use crate::testing::TestBridge;
use kasirmu_core::session::SessionContext;

// ── Existing deserialization tests (preserved) ────────────────────

#[test]
fn create_promotion_args_deserialize_minimal() {
    let json = r#"{"name":"10% Off","promo_type":"percentage","value_minor":10}"#;
    let args: CreatePromotionArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.name, "10% Off");
    assert_eq!(args.description, "");
    assert_eq!(args.promo_type, "percentage");
    assert_eq!(args.value_minor, 10);
    assert!(args.min_qty.is_none());
    assert!(args.trigger_sku.is_none());
    assert!(args.reward_sku.is_none());
    assert!(args.reward_qty.is_none());
    assert!(args.starts_at.is_none());
    assert!(args.ends_at.is_none());
    assert_eq!(args.min_order_minor, 0);
    assert!(args.category_id.is_none());
    assert!(args.active);
}

#[test]
fn create_promotion_args_deserialize_all_fields() {
    let json = r#"{
        "name": "Buy 2 Get 1",
        "description": "Buy two coffees, get one free",
        "promo_type": "buy_x_get_y",
        "value_minor": 100,
        "min_qty": 2,
        "trigger_sku": "COFFEE",
        "reward_sku": "COFFEE",
        "reward_qty": 1,
        "starts_at": "2026-01-01T00:00:00.000Z",
        "ends_at": "2026-12-31T23:59:59.000Z",
        "min_order_minor": 1000,
        "category_id": "cat-drinks",
        "active": true
    }"#;
    let args: CreatePromotionArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.name, "Buy 2 Get 1");
    assert_eq!(args.description, "Buy two coffees, get one free");
    assert_eq!(args.promo_type, "buy_x_get_y");
    assert_eq!(args.value_minor, 100);
    assert_eq!(args.min_qty, Some(2));
    assert_eq!(args.trigger_sku.as_deref(), Some("COFFEE"));
    assert_eq!(args.reward_sku.as_deref(), Some("COFFEE"));
    assert_eq!(args.reward_qty, Some(1));
    assert_eq!(args.min_order_minor, 1000);
    assert_eq!(args.category_id.as_deref(), Some("cat-drinks"));
    assert!(args.active);
}

#[test]
fn create_promotion_args_active_defaults_true() {
    let json = r#"{"name":"test","promo_type":"fixed_amount","value_minor":500}"#;
    let args: CreatePromotionArgs = serde_json::from_str(json).unwrap();
    assert!(args.active, "active should default to true");
}

#[test]
fn create_promotion_args_explicit_inactive() {
    let json =
        r#"{"name":"Disabled Promo","promo_type":"percentage","value_minor":5,"active":false}"#;
    let args: CreatePromotionArgs = serde_json::from_str(json).unwrap();
    assert!(!args.active);
}

#[test]
fn create_promotion_args_debug() {
    let args = CreatePromotionArgs {
        name: "Flash Sale".into(),
        description: "Limited time".into(),
        promo_type: "percentage".into(),
        value_minor: 20,
        min_qty: None,
        trigger_sku: None,
        reward_sku: None,
        reward_qty: None,
        starts_at: Some("2026-07-01T00:00:00.000Z".into()),
        ends_at: Some("2026-07-07T23:59:59.000Z".into()),
        min_order_minor: 0,
        category_id: None,
        active: true,
    };
    let debug = format!("{args:?}");
    assert!(debug.contains("Flash Sale"));
    assert!(debug.contains("percentage"));
    assert!(debug.contains("2026-07-01"));
}

// ── Helpers ───────────────────────────────────────────────────────

fn seed_owner(conn: &rusqlite::Connection) {
    let store = Store::new(conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
}

fn seed_staff(conn: &rusqlite::Connection) {
    let store = Store::new(conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-staff', 'staff', 'hash', 'Staff', 'role-staff', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
}

fn scoped_state(
    conn: rusqlite::Connection,
    token: &str,
    user_id: &str,
    role_id: &str,
    store_id: &str,
) -> TestBridge {
    let bridge = TestBridge::new().with_conn(conn);
    bridge.sessions().write().unwrap().insert(
        token.into(),
        SessionContext::new(
            user_id.into(),
            role_id.into(),
            "terminal-1".into(),
            store_id.into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    bridge
}

fn make_promo_args(name: &str) -> CreatePromotionArgs {
    CreatePromotionArgs {
        name: name.into(),
        description: format!("Test promotion: {name}"),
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

// ── Session validation ────────────────────────────────────────────

#[tokio::test]
async fn scoped_list_promotions_rejects_invalid_token() {
    let conn = crate::testing::temp_conn();
    let bridge = scoped_state(conn, "tok", "user-owner", "role-owner", "s1");

    let result = list_promotions_scoped(&bridge.ctx(), "bad-token").await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

// ── Permission matrix: owner has PROMOTIONS_CREATE/EDIT/DELETE ────

#[tokio::test]
async fn owner_can_create_promotion() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_state(conn, "tok", "user-owner", "role-owner", "s1");

    let result = create_promotion_scoped(&bridge.ctx(), "tok", &make_promo_args("10% Off")).await;
    assert!(result.is_ok(), "owner should create a promotion");
    let p = result.unwrap();
    assert_eq!(p.name, "10% Off");
    assert!(!p.id.is_empty());
}

#[tokio::test]
async fn owner_can_list_promotions() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_state(conn, "tok", "user-owner", "role-owner", "s1");

    create_promotion_scoped(&bridge.ctx(), "tok", &make_promo_args("Promo A"))
        .await
        .unwrap();
    create_promotion_scoped(&bridge.ctx(), "tok", &make_promo_args("Promo B"))
        .await
        .unwrap();

    let list = list_promotions_scoped(&bridge.ctx(), "tok").await.unwrap();
    assert_eq!(list.len(), 2);
    assert!(list.iter().any(|p| p.name == "Promo A"));
    assert!(list.iter().any(|p| p.name == "Promo B"));
}

#[tokio::test]
async fn owner_can_get_promotion_by_id() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_state(conn, "tok", "user-owner", "role-owner", "s1");

    let created = create_promotion_scoped(&bridge.ctx(), "tok", &make_promo_args("Promo"))
        .await
        .unwrap();
    let fetched = get_promotion_scoped(&bridge.ctx(), "tok", &created.id).await;
    assert!(fetched.is_ok());
    assert!(fetched.unwrap().is_some());
}

#[tokio::test]
async fn owner_can_update_promotion() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_state(conn, "tok", "user-owner", "role-owner", "s1");

    let mut created = create_promotion_scoped(&bridge.ctx(), "tok", &make_promo_args("Old Name"))
        .await
        .unwrap();
    created.name = "New Name".into();
    let result = update_promotion_scoped(&bridge.ctx(), "tok", created).await;
    assert!(result.is_ok(), "owner should update a promotion");
    assert_eq!(result.unwrap().name, "New Name");
}

#[tokio::test]
async fn owner_can_delete_promotion() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_state(conn, "tok", "user-owner", "role-owner", "s1");

    let created = create_promotion_scoped(&bridge.ctx(), "tok", &make_promo_args("Delete Me"))
        .await
        .unwrap();
    let result = delete_promotion_scoped(&bridge.ctx(), "tok", &created.id).await;
    assert!(result.is_ok(), "owner should delete a promotion");

    let fetched = get_promotion_scoped(&bridge.ctx(), "tok", &created.id)
        .await
        .unwrap();
    assert!(fetched.is_none(), "deleted promotion should not exist");
}

// ── Permission matrix: staff (no PROMOTIONS_* permissions) ────────

#[tokio::test]
async fn staff_denied_create_promotion() {
    let conn = crate::testing::temp_conn();
    seed_staff(&conn);
    let bridge = scoped_state(conn, "tok", "user-staff", "role-staff", "s1");

    let result =
        create_promotion_scoped(&bridge.ctx(), "tok", &make_promo_args("Staff Promo")).await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn staff_can_list_promotions() {
    // list_promotions_scoped gates on sales:process or
    // promotions:edit; Staff holds sales:process, so the register
    // read passes without any promotions:* grant.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    seed_staff(&conn);
    let bridge = scoped_state(conn, "tok", "user-staff", "role-staff", "s1");

    let result = list_promotions_scoped(&bridge.ctx(), "tok").await;
    assert!(
        result.is_ok(),
        "staff holds sales:process, so the gated list should answer"
    );
    assert!(result.unwrap().is_empty());
}

#[tokio::test]
async fn staff_denied_delete_promotion() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    seed_staff(&conn);
    let bridge = scoped_state(conn, "owner-tok", "user-owner", "role-owner", "s1");
    bridge.sessions().write().unwrap().insert(
        "staff-tok".into(),
        SessionContext::new(
            "user-staff".into(),
            "role-staff".into(),
            "terminal-1".into(),
            "s1".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );

    let result = delete_promotion_scoped(&bridge.ctx(), "staff-tok", "nonexistent").await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

// ── Edge cases ────────────────────────────────────────────────────

#[tokio::test]
async fn list_promotions_empty_when_none() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_state(conn, "tok", "user-owner", "role-owner", "s1");

    let list = list_promotions_scoped(&bridge.ctx(), "tok").await.unwrap();
    assert!(list.is_empty());
}

#[tokio::test]
async fn get_promotion_returns_none_for_unknown() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_state(conn, "tok", "user-owner", "role-owner", "s1");

    let result = get_promotion_scoped(&bridge.ctx(), "tok", "nonexistent-id")
        .await
        .unwrap();
    assert!(result.is_none());
}

// ── Slice 14 doors ──────────────────────────────────────────────────

#[tokio::test]
async fn slice14_promotions_invalid_session_and_ghost_doors() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_state(conn, "tok", "user-owner", "role-owner", "s1");
    let ctx = bridge.ctx();
    assert!(matches!(
        get_promotion_scoped(&ctx, "bad", "x").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        get_sale_promotions_scoped(&ctx, "bad", "sale").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        create_promotion_scoped(&ctx, "bad", &make_promo_args("X")).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        delete_promotion_scoped(&ctx, "bad", "x").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        apply_promotion_scoped(&ctx, "bad", "sale", "promo").await,
        Err(BridgeError::InvalidSession)
    ));
    let created = create_promotion_scoped(&ctx, "tok", &make_promo_args("Slice14"))
        .await
        .unwrap();
    assert!(
        get_sale_promotions_scoped(&ctx, "tok", "ghost-sale")
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        apply_promotion_scoped(&ctx, "tok", "ghost-sale", &created.id)
            .await
            .is_err()
    );
    assert!(
        apply_promotion_scoped(&ctx, "tok", "ghost-sale", "ghost-promo")
            .await
            .is_err()
    );
    let mut ghost = created.clone();
    ghost.id = "ghost-promo".into();
    assert!(update_promotion_scoped(&ctx, "tok", ghost).await.is_err());
    assert!(
        delete_promotion_scoped(&ctx, "tok", "ghost-promo")
            .await
            .is_err()
    );
    let mut renamed = created.clone();
    renamed.name = "Slice14 Renamed".into();
    let updated = update_promotion_scoped(&ctx, "tok", renamed).await.unwrap();
    assert_eq!(updated.name, "Slice14 Renamed");
}

#[tokio::test]
async fn slice14_promotions_staff_write_doors_refuse() {
    let conn = crate::testing::temp_conn();
    seed_staff(&conn);
    let bridge = scoped_state(conn, "tok", "user-staff", "role-staff", "s1");
    let ctx = bridge.ctx();
    assert!(matches!(
        create_promotion_scoped(&ctx, "tok", &make_promo_args("X")).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        delete_promotion_scoped(&ctx, "tok", "x").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        apply_promotion_scoped(&ctx, "tok", "sale", "promo").await,
        Err(BridgeError::PermissionDenied(_))
    ));
}

// ── Slice 28e: apply success, field fidelity, fault arms ───────────

/// Seed a pending sale (2x COFFEE @350 + 1x BAGEL @450 = 1150) into
/// the session store DB and return its id.
fn s28e_seed_pending_sale(bridge: &TestBridge) -> String {
    use kasirmu_core::{Cart, CartLine, Money, Sale, Sku};
    let usd: kasirmu_core::Currency = "USD".parse().unwrap();
    let mut cart = Cart::new(usd);
    cart.add_line(CartLine::new(
        Sku::new("COFFEE"),
        2,
        Money {
            minor_units: 350,
            currency: usd,
        },
    ))
    .unwrap();
    cart.add_line(CartLine::new(
        Sku::new("BAGEL"),
        1,
        Money {
            minor_units: 450,
            currency: usd,
        },
    ))
    .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    assert_eq!(sale.total.minor_units, 1150);
    let store_conn = bridge.db_manager().open_store("s1").unwrap();
    let db = store_conn.lock().unwrap();
    Store::new(&db).create_sale(&sale).unwrap();
    sale.id
}

fn s28e_sale_total(bridge: &TestBridge, sale_id: &str) -> i64 {
    let store_conn = bridge.db_manager().open_store("s1").unwrap();
    let db = store_conn.lock().unwrap();
    Store::new(&db)
        .get_sale(sale_id)
        .unwrap()
        .unwrap()
        .total
        .minor_units
}

#[tokio::test]
async fn s28e_apply_promotion_reduces_total_once_and_lists_application() {
    // The apply door's success leg: a 10% promotion on an 1150 sale
    // records a 115 application, the payable total drops to 1035, the
    // per-sale listing shows exactly that row, and a second apply of
    // the same promotion refuses without moving the total again.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_state(conn, "tok", "user-owner", "role-owner", "s1");
    let ctx = bridge.ctx();
    let created = create_promotion_scoped(&ctx, "tok", &make_promo_args("Ten Off"))
        .await
        .unwrap();
    let sale_id = s28e_seed_pending_sale(&bridge);

    let app = apply_promotion_scoped(&ctx, "tok", &sale_id, &created.id)
        .await
        .expect("applying a live promotion to a pending sale succeeds");
    assert_eq!(app.promotion_id, created.id);
    assert_eq!(app.sale_id, sale_id);
    assert_eq!(app.discount_minor, 115, "10% of 1150");
    assert_eq!(s28e_sale_total(&bridge, &sale_id), 1035);

    let listed = get_sale_promotions_scoped(&ctx, "tok", &sale_id)
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, app.id);
    assert_eq!(listed[0].discount_minor, 115);

    let again = apply_promotion_scoped(&ctx, "tok", &sale_id, &created.id).await;
    assert!(
        again.is_err(),
        "the same promotion must not discount one sale twice: {again:?}"
    );
    assert_eq!(
        s28e_sale_total(&bridge, &sale_id),
        1035,
        "a refused re-apply leaves the total where the first apply put it"
    );
    assert_eq!(
        get_sale_promotions_scoped(&ctx, "tok", &sale_id)
            .await
            .unwrap()
            .len(),
        1,
        "a refused re-apply records no second application row"
    );

    // An applied promotion cannot be deleted out from under its
    // application history; the refusal leaves the promotion listed.
    let deleted = delete_promotion_scoped(&ctx, "tok", &created.id).await;
    assert!(
        deleted.is_err(),
        "deleting an applied promotion must refuse: {deleted:?}"
    );
    assert!(
        get_promotion_scoped(&ctx, "tok", &created.id)
            .await
            .unwrap()
            .is_some(),
        "the applied promotion survives the refused delete"
    );
}

#[tokio::test]
async fn s28e_create_and_update_carry_every_field_verbatim() {
    // Every create-args field lands on the stored promotion under its
    // own name — distinct values throughout, so a swapped pair
    // (trigger/reward sku, starts/ends, min/reward qty) cannot pass.
    // Update then rewrites the fields, restamps updated_at, and
    // leaves created_at alone.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_state(conn, "tok", "user-owner", "role-owner", "s1");
    let ctx = bridge.ctx();
    let args = CreatePromotionArgs {
        name: "Fidelity".into(),
        description: "every field distinct".into(),
        promo_type: "buy_x_get_y".into(),
        value_minor: 77,
        min_qty: Some(3),
        trigger_sku: Some("TRIGGER-SKU".into()),
        reward_sku: Some("REWARD-SKU".into()),
        reward_qty: Some(2),
        starts_at: Some("2026-02-01T00:00:00.000Z".into()),
        ends_at: Some("2026-03-01T00:00:00.000Z".into()),
        min_order_minor: 4242,
        category_id: Some("cat-fidelity".into()),
        active: false,
    };
    let created = create_promotion_scoped(&ctx, "tok", &args).await.unwrap();
    assert_eq!(created.name, "Fidelity");
    assert_eq!(created.description, "every field distinct");
    assert_eq!(created.promo_type, "buy_x_get_y");
    assert_eq!(created.value_minor, 77);
    assert_eq!(created.min_qty, Some(3));
    assert_eq!(created.trigger_sku.as_deref(), Some("TRIGGER-SKU"));
    assert_eq!(created.reward_sku.as_deref(), Some("REWARD-SKU"));
    assert_eq!(created.reward_qty, Some(2));
    assert_eq!(
        created.starts_at.as_deref(),
        Some("2026-02-01T00:00:00.000Z")
    );
    assert_eq!(created.ends_at.as_deref(), Some("2026-03-01T00:00:00.000Z"));
    assert_eq!(created.min_order_minor, 4242);
    assert_eq!(created.category_id.as_deref(), Some("cat-fidelity"));
    assert!(!created.active);
    assert_eq!(
        created.created_at, created.updated_at,
        "a fresh promotion is stamped once"
    );

    let mut edited = created.clone();
    edited.name = "Fidelity Edited".into();
    edited.value_minor = 88;
    edited.active = true;
    edited.updated_at = "2020-01-01T00:00:00.000Z".into();
    let updated = update_promotion_scoped(&ctx, "tok", edited).await.unwrap();
    assert_eq!(updated.id, created.id);
    assert_eq!(updated.name, "Fidelity Edited");
    assert_eq!(updated.value_minor, 88);
    assert!(updated.active);
    assert_eq!(updated.trigger_sku.as_deref(), Some("TRIGGER-SKU"));
    assert_eq!(
        updated.created_at, created.created_at,
        "update never rewrites the creation stamp"
    );
    assert_ne!(
        updated.updated_at, "2020-01-01T00:00:00.000Z",
        "update restamps updated_at instead of trusting the caller"
    );
    let fetched = get_promotion_scoped(&ctx, "tok", &created.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(fetched.name, "Fidelity Edited");
    assert_eq!(fetched.updated_at, updated.updated_at);
}

#[tokio::test]
async fn s28e_create_only_permission_passes_create_and_no_other_write_door() {
    // The four write doors gate on four distinct permissions: a
    // promotions:create-only session creates, and is refused by
    // update (promotions:edit), delete (promotions:delete) and apply
    // (promotions:apply) — each refusal before any store write, so
    // the created promotion survives untouched.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_state(conn, "tok", "user-owner", "role-owner", "s1");
    let create_only = bridge.token_granting("promotions:create").await;
    let ctx = bridge.ctx();

    let created = create_promotion_scoped(&ctx, &create_only, &make_promo_args("Create Only"))
        .await
        .expect("promotions:create passes the create door");
    let mut renamed = created.clone();
    renamed.name = "Renamed By Create Only".into();
    assert!(
        matches!(
            update_promotion_scoped(&ctx, &create_only, renamed).await,
            Err(BridgeError::PermissionDenied(_))
        ),
        "promotions:create must not pass the edit door"
    );
    assert!(
        matches!(
            delete_promotion_scoped(&ctx, &create_only, &created.id).await,
            Err(BridgeError::PermissionDenied(_))
        ),
        "promotions:create must not pass the delete door"
    );
    assert!(
        matches!(
            apply_promotion_scoped(&ctx, &create_only, "sale-x", &created.id).await,
            Err(BridgeError::PermissionDenied(_))
        ),
        "promotions:create must not pass the apply door"
    );
    // promotions:create alone is neither sales:process nor
    // promotions:edit, so the read door refuses it too.
    assert!(matches!(
        list_promotions_scoped(&ctx, &create_only).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    // The promotions:edit arm reads the same store the create landed in.
    let edit_only = bridge.token_granting("promotions:edit").await;
    let listed = list_promotions_scoped(&ctx, &edit_only).await.unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(
        listed[0].name, "Create Only",
        "the refused doors left the promotion untouched"
    );
}

fn s28e_promo_literal() -> Promotion {
    Promotion {
        id: "promo-s28e".into(),
        name: "Literal".into(),
        description: String::new(),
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
        created_at: "2026-07-31T00:00:00.000Z".into(),
        updated_at: "2026-07-31T00:00:00.000Z".into(),
    }
}

#[tokio::test]
async fn s28e_unsafe_store_id_is_internal_for_every_write_door() {
    // A session store id that would escape the data directory refuses
    // as Internal at every write door that opens the store directly —
    // never a file created outside it, never misreported as a denial.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_state(conn, "tok", "user-owner", "role-owner", "../s28e-escape");
    let ctx = bridge.ctx();
    let results: Vec<(&str, Result<(), BridgeError>)> = vec![
        (
            "create",
            create_promotion_scoped(&ctx, "tok", &make_promo_args("Escape"))
                .await
                .map(|_| ()),
        ),
        (
            "update",
            update_promotion_scoped(&ctx, "tok", s28e_promo_literal())
                .await
                .map(|_| ()),
        ),
        (
            "delete",
            delete_promotion_scoped(&ctx, "tok", "promo-s28e").await,
        ),
        (
            "apply",
            apply_promotion_scoped(&ctx, "tok", "sale-x", "promo-s28e")
                .await
                .map(|_| ()),
        ),
    ];
    for (door, result) in results {
        assert!(
            matches!(&result, Err(BridgeError::Internal(msg))
                if msg.contains("opening store db")),
            "{door} with an unsafe store id must refuse Internal: {result:?}"
        );
    }
}

#[tokio::test]
async fn s28e_poisoned_store_lock_is_internal_for_every_promotion_door() {
    // A poisoned store connection is a fault (Internal naming the
    // lock), never a permission or session refusal and never an
    // empty list a till would read as "no promotions", on every door
    // — reads included, once their permission gate has passed.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = scoped_state(conn, "tok", "user-owner", "role-owner", "s1");
    let ctx = bridge.ctx();
    let created = create_promotion_scoped(&ctx, "tok", &make_promo_args("Poison Control"))
        .await
        .unwrap();
    assert_eq!(
        list_promotions_scoped(&ctx, "tok").await.unwrap().len(),
        1,
        "control: the same setup answers before the poison"
    );

    let store_conn = bridge.db_manager().open_store("s1").unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = store_conn.lock().unwrap();
        panic!("s28e deliberate poison");
    });
    assert!(poisoner.join().is_err(), "the poisoner must panic");

    let results: Vec<(&str, Result<(), BridgeError>)> = vec![
        (
            "list",
            list_promotions_scoped(&ctx, "tok").await.map(|_| ()),
        ),
        (
            "get",
            get_promotion_scoped(&ctx, "tok", &created.id)
                .await
                .map(|_| ()),
        ),
        (
            "create",
            create_promotion_scoped(&ctx, "tok", &make_promo_args("Poisoned"))
                .await
                .map(|_| ()),
        ),
        (
            "update",
            update_promotion_scoped(&ctx, "tok", created.clone())
                .await
                .map(|_| ()),
        ),
        (
            "delete",
            delete_promotion_scoped(&ctx, "tok", &created.id).await,
        ),
        (
            "apply",
            apply_promotion_scoped(&ctx, "tok", "sale-x", &created.id)
                .await
                .map(|_| ()),
        ),
        (
            "get_sale_promotions",
            get_sale_promotions_scoped(&ctx, "tok", "sale-x")
                .await
                .map(|_| ()),
        ),
    ];
    for (door, result) in results {
        assert!(
            matches!(&result, Err(BridgeError::Internal(msg))
                if msg.contains("store db lock")),
            "{door} with a poisoned store lock must refuse Internal: {result:?}"
        );
    }
}

// ── Session-only read gates (slice A) ─────────────────────────────

fn seed_gate_user(conn: &rusqlite::Connection, user_id: &str, role_id: &str) {
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES (?1, ?1, 'hash', ?1, ?2, 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        rusqlite::params![user_id, role_id],
    )
    .unwrap();
}

fn insert_gate_session(bridge: &TestBridge, token: &str, user_id: &str, role_id: &str) {
    bridge.sessions().write().unwrap().insert(
        token.into(),
        SessionContext::new(
            user_id.into(),
            role_id.into(),
            "terminal-1".into(),
            "s1".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
}

#[tokio::test]
async fn promotion_reads_gate_on_sales_process_or_promotions_edit_and_sale_reads_on_sales_view() {
    // A valid session alone used to read promotion rules and per-sale
    // applications. List/get now need sales:process (the register) or
    // promotions:edit (the rule author); per-sale reads need sales:view.
    // Staff holds both sales keys, Manager holds all three, Auditor
    // holds only sales:view, and the empty Custom preset holds none.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    seed_gate_user(&conn, "user-staff", "role-staff");
    seed_gate_user(&conn, "user-auditor", "role-auditor");
    seed_gate_user(&conn, "user-manager", "role-manager");
    seed_gate_user(&conn, "user-zero", "role-custom");
    let bridge = scoped_state(conn, "owner-tok", "user-owner", "role-owner", "s1");
    insert_gate_session(&bridge, "staff-tok", "user-staff", "role-staff");
    insert_gate_session(&bridge, "auditor-tok", "user-auditor", "role-auditor");
    insert_gate_session(&bridge, "manager-tok", "user-manager", "role-manager");
    insert_gate_session(&bridge, "zero-tok", "user-zero", "role-custom");
    let ctx = bridge.ctx();
    let created = create_promotion_scoped(&ctx, "owner-tok", &make_promo_args("Gated Read"))
        .await
        .unwrap();

    // Zero-permission session: denied at all three read doors.
    assert!(matches!(
        list_promotions_scoped(&ctx, "zero-tok").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_promotion_scoped(&ctx, "zero-tok", &created.id).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_sale_promotions_scoped(&ctx, "zero-tok", "sale-x").await,
        Err(BridgeError::PermissionDenied(_))
    ));

    // Staff (sales:process + sales:view) passes all three.
    assert_eq!(
        list_promotions_scoped(&ctx, "staff-tok")
            .await
            .unwrap()
            .len(),
        1
    );
    assert!(
        get_promotion_scoped(&ctx, "staff-tok", &created.id)
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        get_sale_promotions_scoped(&ctx, "staff-tok", "sale-x")
            .await
            .unwrap()
            .is_empty()
    );

    // Auditor (sales:view only) reads per-sale applications but not rules.
    assert!(matches!(
        list_promotions_scoped(&ctx, "auditor-tok").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_promotion_scoped(&ctx, "auditor-tok", &created.id).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(
        get_sale_promotions_scoped(&ctx, "auditor-tok", "sale-x")
            .await
            .unwrap()
            .is_empty()
    );

    // Manager passes all three.
    assert_eq!(
        list_promotions_scoped(&ctx, "manager-tok")
            .await
            .unwrap()
            .len(),
        1
    );
    assert!(
        get_promotion_scoped(&ctx, "manager-tok", &created.id)
            .await
            .unwrap()
            .is_some()
    );
    assert!(
        get_sale_promotions_scoped(&ctx, "manager-tok", "sale-x")
            .await
            .unwrap()
            .is_empty()
    );
}
