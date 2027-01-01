use super::*;
use crate::db::Store;
use crate::migrations;

/// The caller owns the connection, so this no longer `Box::leak`s a
/// database per test to manufacture a `'static` (O-T03).
fn setup(db: &rusqlite::Connection) -> Store<'_> {
    Store::new(db)
}

fn test_promo(id: &str) -> Promotion {
    Promotion {
        id: id.to_owned(),
        name: format!("Promo {id}"),
        description: "Test".into(),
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
    }
}

#[test]
fn create_and_list() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let p = test_promo("p1");
    store.create_promotion(&p).unwrap();
    let list = store.list_promotions().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "Promo p1");
}

#[test]
fn list_promotions_empty() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let list = store.list_promotions().unwrap();
    assert_eq!(list, []);
}

#[test]
fn get_by_id() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let p = test_promo("p2");
    store.create_promotion(&p).unwrap();
    let found = store.get_promotion("p2").unwrap().unwrap();
    assert_eq!(found.name, "Promo p2");
    assert!(store.get_promotion("nonexistent").unwrap().is_none());
}

#[test]
fn update() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let mut p = test_promo("p3");
    store.create_promotion(&p).unwrap();
    p.name = "Updated".into();
    p.updated_at = "2025-06-01T00:00:00.000Z".into();
    store.update_promotion(&p).unwrap();
    let found = store.get_promotion("p3").unwrap().unwrap();
    assert_eq!(found.name, "Updated");
}

#[test]
fn update_not_found() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let p = test_promo("nonexistent");
    let err = store.update_promotion(&p).unwrap_err();
    assert!(matches!(err, CoreError::NotFound { .. }));
}

#[test]
fn delete() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let p = test_promo("p4");
    store.create_promotion(&p).unwrap();
    store.delete_promotion("p4").unwrap();
    assert!(store.get_promotion("p4").unwrap().is_none());
}

#[test]
fn delete_not_found() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let err = store.delete_promotion("nonexistent").unwrap_err();
    assert!(matches!(err, CoreError::NotFound { .. }));
}

#[test]
fn get_active_promotions() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let now = chrono::Utc::now();
    let past = now - chrono::Duration::hours(2);
    let future = now + chrono::Duration::hours(2);

    // Active — no time bounds.
    let p1 = test_promo("p1");
    store.create_promotion(&p1).unwrap();

    // Active — within window.
    let mut p2 = test_promo("p2");
    p2.starts_at = Some(past.to_rfc3339());
    p2.ends_at = Some(future.to_rfc3339());
    store.create_promotion(&p2).unwrap();

    // Inactive — active = 0.
    let mut p3 = test_promo("p3");
    p3.active = false;
    store.create_promotion(&p3).unwrap();

    // Expired.
    let far_past = now - chrono::Duration::hours(48);
    let mut p4 = test_promo("p4");
    p4.starts_at = Some(far_past.to_rfc3339());
    p4.ends_at = Some((far_past + chrono::Duration::hours(1)).to_rfc3339());
    store.create_promotion(&p4).unwrap();

    let active = store.get_active_promotions().unwrap();
    assert_eq!(active.len(), 2);
}

#[test]
fn record_and_get_applications() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    // Create a promotion first (FK constraint).
    let promo = test_promo("promo-1");
    store.create_promotion(&promo).unwrap();

    // Create a sale (FK constraint).
    store
        .conn
        .execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, created_at, updated_at)
         VALUES ('sale-1', 1000, 'USD', 1, ?1, ?1)",
            params![now],
        )
        .unwrap();

    let app = PromotionApplication {
        id: "app-1".into(),
        promotion_id: "promo-1".into(),
        sale_id: "sale-1".into(),
        discount_minor: 100,
        description: "10% off".into(),
        created_at: now.clone(),
    };
    store.record_promotion_application(&app).unwrap();

    let apps = store.get_promotion_applications_for_sale("sale-1").unwrap();
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0].discount_minor, 100);
}

// ── Additional edge-case tests ─────────────────────────────────

#[test]
fn list_promotions_ordered_by_name() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let c = test_promo("p-c");
    store.create_promotion(&c).unwrap();
    let a = test_promo("p-a");
    store.create_promotion(&a).unwrap();
    let b = test_promo("p-b");
    store.create_promotion(&b).unwrap();

    let list = store.list_promotions().unwrap();
    assert_eq!(list.len(), 3);
    // ORDER BY name ASC: Promo p-a, Promo p-b, Promo p-c
    assert_eq!(list[0].name, "Promo p-a");
    assert_eq!(list[1].name, "Promo p-b");
    assert_eq!(list[2].name, "Promo p-c");
}

#[test]
fn create_promotion_duplicate_id() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let p = test_promo("dup");
    store.create_promotion(&p).unwrap();
    let result = store.create_promotion(&p);
    assert!(result.is_err());
}

#[test]
fn update_changes_all_fields() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let mut p = test_promo("all");
    store.create_promotion(&p).unwrap();

    p.name = "All Updated".into();
    p.description = "New desc".into();
    p.promo_type = "fixed_amount".into();
    p.value_minor = 500;
    p.min_qty = Some(2);
    p.trigger_sku = Some("SKU-TRIGGER".into());
    p.reward_sku = Some("SKU-REWARD".into());
    p.reward_qty = Some(1);
    p.min_order_minor = 1000;
    p.category_id = Some("cat-1".into());
    p.active = false;
    p.updated_at = "2025-06-01T00:00:00.000Z".into();
    store.update_promotion(&p).unwrap();

    let found = store.get_promotion("all").unwrap().unwrap();
    assert_eq!(found.name, "All Updated");
    assert_eq!(found.description, "New desc");
    assert_eq!(found.promo_type, "fixed_amount");
    assert_eq!(found.value_minor, 500);
    assert_eq!(found.min_qty, Some(2));
    assert_eq!(found.trigger_sku, Some("SKU-TRIGGER".to_owned()));
    assert_eq!(found.reward_sku, Some("SKU-REWARD".to_owned()));
    assert_eq!(found.reward_qty, Some(1));
    assert_eq!(found.min_order_minor, 1000);
    assert_eq!(found.category_id, Some("cat-1".to_owned()));
    assert!(!found.active);
}

#[test]
fn get_active_promotions_no_time_bounds() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let p = test_promo("no-time");
    store.create_promotion(&p).unwrap();

    // starts_at = NULL, ends_at = NULL, active = true → should be active
    let active = store.get_active_promotions().unwrap();
    assert!(active.iter().any(|x| x.id == "no-time"));
}

#[test]
fn get_active_promotions_no_active_promos() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);

    // Create only inactive promos
    let mut p1 = test_promo("i1");
    p1.active = false;
    store.create_promotion(&p1).unwrap();
    let mut p2 = test_promo("i2");
    p2.active = false;
    store.create_promotion(&p2).unwrap();

    let active = store.get_active_promotions().unwrap();
    assert_eq!(active, []);
}

#[test]
fn get_active_promotions_future_starts_at() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let future = chrono::Utc::now() + chrono::Duration::hours(24);

    let mut p = test_promo("future");
    p.starts_at = Some(future.to_rfc3339());
    store.create_promotion(&p).unwrap();

    // starts_at is in the future → not yet active
    let active = store.get_active_promotions().unwrap();
    assert!(!active.iter().any(|x| x.id == "future"));
}

#[test]
fn get_active_promotions_past_ends_at() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let past = chrono::Utc::now() - chrono::Duration::hours(24);

    let mut p = test_promo("past");
    p.ends_at = Some(past.to_rfc3339());
    store.create_promotion(&p).unwrap();

    // ends_at is in the past → expired
    let active = store.get_active_promotions().unwrap();
    assert!(!active.iter().any(|x| x.id == "past"));
}

#[test]
fn get_promotion_applications_multiple_for_sale() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    let p1 = test_promo("mp1");
    store.create_promotion(&p1).unwrap();
    let p2 = test_promo("mp2");
    store.create_promotion(&p2).unwrap();

    store
        .conn
        .execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, created_at, updated_at)
         VALUES ('multi-sale', 2000, 'USD', 2, ?1, ?1)",
            params![now],
        )
        .unwrap();

    let app1 = PromotionApplication {
        id: "app-m1".into(),
        promotion_id: "mp1".into(),
        sale_id: "multi-sale".into(),
        discount_minor: 100,
        description: "10% off".into(),
        created_at: now.clone(),
    };
    let app2 = PromotionApplication {
        id: "app-m2".into(),
        promotion_id: "mp2".into(),
        sale_id: "multi-sale".into(),
        discount_minor: 50,
        description: "$5 off".into(),
        created_at: now.clone(),
    };
    store.record_promotion_application(&app1).unwrap();
    store.record_promotion_application(&app2).unwrap();

    let apps = store
        .get_promotion_applications_for_sale("multi-sale")
        .unwrap();
    assert_eq!(apps.len(), 2);
}

#[test]
fn get_promotion_applications_empty_for_sale() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let apps = store
        .get_promotion_applications_for_sale("no-apps-sale")
        .unwrap();
    assert_eq!(apps, []);
}

// ── Validation tests ────────────────────────────────────────

#[test]
fn create_promotion_empty_name_rejected() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let mut p = test_promo("v1");
    p.name = String::default();
    let err = store.create_promotion(&p).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "name"));
}

#[test]
fn create_promotion_whitespace_name_rejected() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let mut p = test_promo("v2");
    p.name = "   ".into();
    let err = store.create_promotion(&p).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "name"));
}

#[test]
fn create_promotion_empty_type_rejected() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let mut p = test_promo("v3");
    p.promo_type = String::default();
    let err = store.create_promotion(&p).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "promo_type"));
}

#[test]
fn create_promotion_invalid_type_rejected() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let mut p = test_promo("v4");
    p.promo_type = "invalid_type".into();
    let err = store.create_promotion(&p).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "promo_type"));
}

#[test]
fn create_promotion_negative_value_rejected() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let mut p = test_promo("v5");
    p.value_minor = -1;
    let err = store.create_promotion(&p).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "value_minor"));
}

#[test]
fn create_promotion_negative_min_order_rejected() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let mut p = test_promo("v6");
    p.min_order_minor = -50;
    let err = store.create_promotion(&p).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "min_order_minor"));
}

#[test]
fn update_promotion_empty_name_rejected() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let mut p = test_promo("v7");
    store.create_promotion(&p).unwrap();
    p.name = String::default();
    let err = store.update_promotion(&p).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "name"));
}

#[test]
fn record_application_negative_discount_rejected() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let app = PromotionApplication {
        id: "app1".into(),
        promotion_id: "p1".into(),
        sale_id: "s1".into(),
        discount_minor: -100,
        description: "test".into(),
        created_at: "2025-01-01T00:00:00.000Z".into(),
    };
    let err = store.record_promotion_application(&app).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "discount_minor"));
}

// ── Validation hardening (PROMO-8) ──────────────────────────────────

#[test]
fn create_rejects_percentage_value_over_100() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let mut p = test_promo("v-over");
    p.value_minor = 150;
    let err = store.create_promotion(&p).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "value_minor"));
    assert!(store.get_promotion("v-over").unwrap().is_none());
}

#[test]
fn create_rejects_percentage_value_zero() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let mut p = test_promo("v-zero");
    p.value_minor = 0;
    let err = store.create_promotion(&p).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "value_minor"));
}

#[test]
fn create_rejects_buy_x_get_y_without_trigger_sku() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let mut p = test_promo("v-bxgy");
    p.promo_type = "buy_x_get_y".into();
    p.trigger_sku = None;
    let err = store.create_promotion(&p).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "trigger_sku"));
}

#[test]
fn create_rejects_buy_x_get_y_non_positive_quantities() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let mut p = test_promo("v-bxgy-qty");
    p.promo_type = "buy_x_get_y".into();
    p.trigger_sku = Some("COFFEE".into());
    p.min_qty = Some(0);
    p.reward_qty = Some(1);
    let err = store.create_promotion(&p).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "min_qty"));

    p.min_qty = Some(2);
    p.reward_qty = Some(-3);
    let err = store.create_promotion(&p).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "reward_qty"));
}

#[test]
fn create_accepts_valid_buy_x_get_y() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let mut p = test_promo("v-bxgy-ok");
    p.promo_type = "buy_x_get_y".into();
    p.value_minor = 100;
    p.trigger_sku = Some("COFFEE".into());
    p.reward_sku = Some("COOKIE".into());
    p.min_qty = Some(2);
    p.reward_qty = Some(1);
    store.create_promotion(&p).unwrap();
    assert!(store.get_promotion("v-bxgy-ok").unwrap().is_some());
}

#[test]
fn create_accepts_fixed_amount_any_non_negative_value() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let mut p = test_promo("v-fixed");
    p.promo_type = "fixed_amount".into();
    p.value_minor = 0; // fixed discount may be zero or any amount
    store.create_promotion(&p).unwrap();
    let mut p2 = test_promo("v-fixed-big");
    p2.promo_type = "fixed_amount".into();
    p2.value_minor = 999_999;
    store.create_promotion(&p2).unwrap();
}

#[test]
fn update_rejects_invalid_value_even_when_name_valid() {
    // COR-12 asymmetry: update used to validate only the name.
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let mut p = test_promo("v-upd");
    store.create_promotion(&p).unwrap();
    p.value_minor = 500; // percentage percent out of range
    let err = store.update_promotion(&p).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "value_minor"));
    // The stored row is untouched.
    let stored = store.get_promotion("v-upd").unwrap().unwrap();
    assert_eq!(stored.value_minor, 10);
}

// ── Atomic apply-to-payable (PROMO-3/4) ─────────────────────────────

use crate::foundation::Money;
use crate::sale::Sale;
use crate::{Cart, CartLine, Sku};

fn usd() -> crate::foundation::Currency {
    "USD".parse().unwrap()
}

fn usd_money(minor: i64) -> Money {
    Money {
        minor_units: minor,
        currency: usd(),
    }
}

/// Cart: 2x COFFEE @ 350 + 1x BAGEL @ 450 = 1150.
fn cart_sale(store: &Store<'_>) -> Sale {
    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("COFFEE"), 2, usd_money(350)))
        .unwrap();
    cart.add_line(CartLine::new(Sku::new("BAGEL"), 1, usd_money(450)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    store.create_sale(&sale).unwrap();
    sale
}

#[test]
fn apply_reduces_sale_total_and_records_application() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let sale = cart_sale(&store);
    let p = test_promo("ap-1"); // percentage 10
    store.create_promotion(&p).unwrap();

    let app = store
        .apply_promotion_to_sale(&sale.id, "ap-1", chrono::Utc::now())
        .unwrap();
    assert_eq!(app.discount_minor, 115);

    let updated = store.get_sale(&sale.id).unwrap().unwrap();
    assert_eq!(updated.total.minor_units, 1035);

    let apps = store.get_promotion_applications_for_sale(&sale.id).unwrap();
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0].promotion_id, "ap-1");
}

/// PROMO-ZERO-APPLICATION-CONSUMES-SLOT-01. A cart that does not satisfy the promotion yet
/// records a 0-worth application (deliberate: the sale carries the history). Counting that
/// row as "already applied" made the LATER, valid application impossible — the customer lost
/// the discount for the life of the sale.
/// PROMO-DELETE-SURFACES-DRIVER-ERROR-01. `promotion_applications.promotion_id` is a
/// RESTRICT foreign key, so deleting an applied promotion fails — correctly. What the
/// caller saw was `database error: FOREIGN KEY constraint failed`, which names neither the
/// entity nor the way out. The refusal has to read as a product rule.
#[test]
fn deleting_an_applied_promotion_is_a_validation_error_not_a_driver_error() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    store_db.execute_batch("PRAGMA foreign_keys = ON").unwrap();
    let sale = cart_sale(&store);
    store.create_promotion(&test_promo("ap-del")).unwrap();
    store
        .apply_promotion_to_sale(&sale.id, "ap-del", chrono::Utc::now())
        .unwrap();

    let err = store.delete_promotion("ap-del").unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { .. }),
        "an applied promotion must be refused as a validation, got {err:?}"
    );
    let message = format!("{err:?}");
    assert!(
        message.contains("applied") && message.contains("deactivate"),
        "the refusal must say what to do instead: {message}"
    );
    // And it stayed: the row is untouched.
    assert!(store.get_promotion("ap-del").unwrap().is_some());
}

#[test]
fn a_zero_application_does_not_block_a_later_valid_one() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let sale = cart_sale(&store); // 2x COFFEE, 1x BAGEL
    let mut p = test_promo("ap-zero");
    p.promo_type = "buy_x_get_y".into();
    p.value_minor = 100;
    p.min_qty = Some(5); // the cart holds 2 — nothing to discount yet
    p.trigger_sku = Some("COFFEE".into());
    p.reward_sku = Some("BAGEL".into());
    p.reward_qty = Some(1);
    store.create_promotion(&p).unwrap();

    let first = store
        .apply_promotion_to_sale(&sale.id, "ap-zero", chrono::Utc::now())
        .unwrap();
    assert_eq!(first.discount_minor, 0, "the cart does not qualify yet");
    let unchanged = store.get_sale(&sale.id).unwrap().unwrap();
    assert_eq!(unchanged.total.minor_units, 1150);

    // The cart now qualifies (the shop lowered the threshold); the retry must work.
    p.min_qty = Some(2);
    store.update_promotion(&p).unwrap();
    let second = store
        .apply_promotion_to_sale(&sale.id, "ap-zero", chrono::Utc::now())
        .unwrap();
    assert!(
        second.discount_minor > 0,
        "the zero row must not claim the once-per-sale slot: got {}",
        second.discount_minor
    );
    let discounted = store.get_sale(&sale.id).unwrap().unwrap();
    assert_eq!(discounted.total.minor_units, 1150 - second.discount_minor);
}

#[test]
fn apply_rejects_second_application_of_same_promotion() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let sale = cart_sale(&store);
    let p = test_promo("ap-dup");
    store.create_promotion(&p).unwrap();

    store
        .apply_promotion_to_sale(&sale.id, "ap-dup", chrono::Utc::now())
        .unwrap();
    let err = store
        .apply_promotion_to_sale(&sale.id, "ap-dup", chrono::Utc::now())
        .unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "promotion_id"),
        "expected duplicate-application rejection, got {err:?}"
    );
    // Total was reduced exactly once; one application row exists.
    let updated = store.get_sale(&sale.id).unwrap().unwrap();
    assert_eq!(updated.total.minor_units, 1035);
    assert_eq!(
        store
            .get_promotion_applications_for_sale(&sale.id)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn apply_rejects_completed_sale() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let sale = cart_sale(&store);
    store.finalize_sale(&sale.id).unwrap();
    let p = test_promo("ap-done");
    store.create_promotion(&p).unwrap();

    let err = store
        .apply_promotion_to_sale(&sale.id, "ap-done", chrono::Utc::now())
        .unwrap_err();
    assert!(err.to_string().contains("not modifiable"));

    let updated = store.get_sale(&sale.id).unwrap().unwrap();
    assert_eq!(updated.total.minor_units, 1150);
    assert_eq!(
        store.get_promotion_applications_for_sale(&sale.id).unwrap(),
        []
    );
}

#[test]
fn apply_different_promotions_stack() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let sale = cart_sale(&store);
    let mut pct = test_promo("ap-pct");
    pct.promo_type = "percentage".into();
    pct.value_minor = 10;
    store.create_promotion(&pct).unwrap();
    let mut fixed = test_promo("ap-fixed");
    fixed.promo_type = "fixed_amount".into();
    fixed.value_minor = 100;
    store.create_promotion(&fixed).unwrap();

    store
        .apply_promotion_to_sale(&sale.id, "ap-pct", chrono::Utc::now())
        .unwrap();
    store
        .apply_promotion_to_sale(&sale.id, "ap-fixed", chrono::Utc::now())
        .unwrap();
    // 1150 - 115 (10%) - 100 (fixed) = 935.
    let updated = store.get_sale(&sale.id).unwrap().unwrap();
    assert_eq!(updated.total.minor_units, 935);
    assert_eq!(
        store
            .get_promotion_applications_for_sale(&sale.id)
            .unwrap()
            .len(),
        2
    );
}

#[test]
fn apply_zero_discount_records_row_without_changing_total() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let sale = cart_sale(&store);
    // BXGY never satisfied (no trigger SKU in cart) → 0 discount.
    let mut p = test_promo("ap-zero");
    p.promo_type = "buy_x_get_y".into();
    p.value_minor = 100;
    p.trigger_sku = Some("TEA".into());
    p.reward_sku = Some("TEA".into());
    p.min_qty = Some(2);
    p.reward_qty = Some(1);
    store.create_promotion(&p).unwrap();

    let app = store
        .apply_promotion_to_sale(&sale.id, "ap-zero", chrono::Utc::now())
        .unwrap();
    assert_eq!(app.discount_minor, 0);
    let updated = store.get_sale(&sale.id).unwrap().unwrap();
    assert_eq!(updated.total.minor_units, 1150);
}

#[test]
fn apply_missing_promotion_is_not_found() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let sale = cart_sale(&store);
    let err = store
        .apply_promotion_to_sale(&sale.id, "nope", chrono::Utc::now())
        .unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "promotion"));
}

#[test]
fn apply_category_promotion_propagates_db_error_when_resolving_product() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);

    // Create category and product with category "cat-drinks"
    store_db
        .execute(
            "INSERT INTO categories (id, name, created_at, updated_at) VALUES ('cat-drinks', 'Drinks', '2025-01-01', '2025-01-01')",
            [],
        )
        .unwrap();
    store
        .create_product(
            "COFFEE",
            "Coffee",
            usd_money(350),
            Some("cat-drinks"),
            None,
            100,
            None,
        )
        .unwrap();

    let mut cart = Cart::new(usd());
    cart.add_line(CartLine::new(Sku::new("COFFEE"), 2, usd_money(350)))
        .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    store.create_sale(&sale).unwrap();

    let mut p = test_promo("promo-cat");
    p.category_id = Some("cat-drinks".into());
    store.create_promotion(&p).unwrap();

    // Verify healthy application works and discounts 10% of 700 = 70
    let app = store
        .apply_promotion_to_sale(&sale.id, "promo-cat", chrono::Utc::now())
        .unwrap();
    assert_eq!(app.discount_minor, 70);

    // Create a second sale
    let sale2 = Sale::from_cart(&cart).unwrap();
    store.create_sale(&sale2).unwrap();

    // Corrupt products table price_minor with invalid blob data so get_product fails
    store_db
        .execute(
            "UPDATE products SET price_minor = X'FFFF' WHERE sku = 'COFFEE'",
            [],
        )
        .unwrap();

    let err = store
        .apply_promotion_to_sale(&sale2.id, "promo-cat", chrono::Utc::now())
        .expect_err("a database error resolving product category must not silently collapse to zero discount");
    assert!(
        matches!(err, CoreError::Db(_)),
        "expected CoreError::Db, got {err:?}"
    );
}

/// PROMO-ZERO-ROW-BLOCKS-CHECKOUT-01. The apply door learned that a 0-worth
/// application must not claim the once-per-sale slot
/// (`a_zero_application_does_not_block_a_later_valid_one`), but the checkout
/// door's duplicate probe counted ANY row for the promotion — so a zero row
/// recorded while the cart was too small refused the real discount at
/// settlement ("promotion already applied to this sale"), leaving the customer
/// paying full price for a promotion the promotion list still showed as
/// applied.
#[test]
fn a_zero_row_does_not_block_the_checkout_door() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let sale = cart_sale(&store);
    store.create_promotion(&test_promo("chk-zero")).unwrap();

    // A previous attempt recorded a 0-worth application on this sale (the cart
    // was too small at the time).
    store_db
        .execute(
            "INSERT INTO promotion_applications (id, promotion_id, sale_id, discount_minor, description, created_at)
             VALUES ('app-zero', 'chk-zero', ?1, 0, 'nothing off', '2026-01-01T00:00:00.000Z')",
            rusqlite::params![sale.id],
        )
        .unwrap();

    // The cart now qualifies and checkout computes a real discount for the
    // same promotion.
    let real = PromotionApplication {
        id: "app-real".into(),
        promotion_id: "chk-zero".into(),
        sale_id: sale.id.clone(),
        discount_minor: 150,
        description: "chk-zero: 1.50 off".into(),
        created_at: "2026-01-01T00:00:01.000Z".into(),
    };
    let tx = store_db.unchecked_transaction().unwrap();
    crate::db::promotions::persist_checkout_applications(&tx, &sale.id, &[real])
        .expect("a zero row must not refuse the real checkout discount");
    tx.commit().unwrap();

    let applied: i64 = store_db
        .query_row(
            "SELECT COALESCE(SUM(discount_minor), 0) FROM promotion_applications
             WHERE sale_id = ?1 AND promotion_id = 'chk-zero'",
            rusqlite::params![sale.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(applied, 150, "the real discount must be recorded");
}

/// The other half of the same predicate: a REAL application still claims the
/// slot at checkout, so the discount cannot be taken twice.
#[test]
fn a_real_row_is_still_single_use_at_checkout() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let sale = cart_sale(&store);
    store.create_promotion(&test_promo("chk-dup")).unwrap();

    let app = |id: &str, minor: i64| PromotionApplication {
        id: id.into(),
        promotion_id: "chk-dup".into(),
        sale_id: sale.id.clone(),
        discount_minor: minor,
        description: "off".into(),
        created_at: "2026-01-01T00:00:00.000Z".into(),
    };
    let tx = store_db.unchecked_transaction().unwrap();
    crate::db::promotions::persist_checkout_applications(&tx, &sale.id, &[app("a1", 100)]).unwrap();
    let err =
        crate::db::promotions::persist_checkout_applications(&tx, &sale.id, &[app("a2", 100)])
            .expect_err("a second real application must be refused");
    assert!(
        format!("{err:?}").contains("already applied"),
        "got {err:?}"
    );
    tx.rollback().unwrap();
}

#[test]
fn money_ceiling_fixed_amount_promotion_above_ceiling_refused_boundary_accepted() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let mut over = test_promo("v-fixed-huge");
    over.promo_type = "fixed_amount".into();
    over.value_minor = 1_000_000_000_001;
    let err = store.create_promotion(&over).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "value_minor"),
        "over-ceiling fixed discount must be a field-named Validation, got {err:?}"
    );
    let mut at_max = test_promo("v-fixed-maxok");
    at_max.promo_type = "fixed_amount".into();
    at_max.value_minor = 1_000_000_000_000;
    store.create_promotion(&at_max).unwrap();
    // The update door shares validate_promotion, so it refuses too.
    at_max.value_minor = 1_000_000_000_001;
    let err = store.update_promotion(&at_max).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "value_minor"),
        "over-ceiling fixed discount update must be refused, got {err:?}"
    );
}

#[test]
fn money_ceiling_promotion_application_discount_above_ceiling_refused() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let app = PromotionApplication {
        id: "app-huge".into(),
        promotion_id: "p-huge".into(),
        sale_id: "sale-huge".into(),
        discount_minor: 1_000_000_000_001,
        description: "huge".into(),
        created_at: "2025-01-01T00:00:00.000Z".into(),
    };
    let err = store.record_promotion_application(&app).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == "discount_minor"),
        "over-ceiling discount must be a field-named Validation, got {err:?}"
    );
}

/// Stored non-boolean `active` must refuse, not project a
/// discount as active on list/get while `get_active_promotions`
/// (`active = 1`) excludes it.
#[test]
fn non_boolean_stored_active_refused_on_promotion_reads() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    store.create_promotion(&test_promo("p-bool")).unwrap();
    // The schema CHECK now refuses planting these values; bypass it to
    // prove the read doors still refuse a tampered/restored row.
    store_db
        .execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    for bad in [2, -1] {
        // Boolean B CHECK now refuses planting a corrupt row; bypass it
        // to prove the exact gate still refuses a tampered/restored one.
        store_db
            .execute_batch("PRAGMA ignore_check_constraints = ON;")
            .unwrap();
        store_db
            .execute(
                "UPDATE promotions SET active = ?1 WHERE id = 'p-bool'",
                [bad],
            )
            .unwrap();
        store_db
            .execute_batch("PRAGMA ignore_check_constraints = OFF;")
            .unwrap();
        for err in [
            store.list_promotions().unwrap_err(),
            store.get_promotion("p-bool").unwrap_err(),
        ] {
            assert!(
                matches!(err, CoreError::Validation { field, .. } if field == "active"),
                "stored active={bad} must be a field-named Validation, got {err:?}"
            );
        }
        assert_eq!(store.get_active_promotions().unwrap().len(), 0);
    }
}

#[test]
fn get_active_promotions_parses_offsets_instead_of_lexicographic_sql() {
    // The window used to be a lexicographic TEXT comparison in SQL, so an
    // offset spelling could sort on the wrong side of `now` while naming
    // the opposite instant. Both rows below sorted as active in SQL.
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let now = chrono::Utc::now();
    // Starts in one hour (future), spelled at UTC-12 so the string reads
    // ~13 hours behind UTC now and lex-sorted as already started.
    let mut future = test_promo("offset-future");
    future.starts_at = Some(
        (now + chrono::Duration::hours(1))
            .with_timezone(&chrono::FixedOffset::west_opt(12 * 3600).unwrap())
            .to_rfc3339(),
    );
    store.create_promotion(&future).unwrap();
    // Ended one hour ago, spelled at UTC+14 so the string reads ~13 hours
    // ahead of UTC now and lex-sorted as still running.
    let mut ended = test_promo("offset-ended");
    ended.ends_at = Some(
        (now - chrono::Duration::hours(1))
            .with_timezone(&chrono::FixedOffset::east_opt(14 * 3600).unwrap())
            .to_rfc3339(),
    );
    store.create_promotion(&ended).unwrap();
    let active = store.get_active_promotions().unwrap();
    assert!(
        active.is_empty(),
        "offset-spelled out-of-window promos must not list active: {active:?}"
    );
}

#[test]
fn promotion_window_must_parse_and_be_nonempty_at_create_and_update() {
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    for (label, starts, ends, field) in [
        ("bad-start", Some("not-a-time"), None, "starts_at"),
        ("bad-end", None, Some("zzzz"), "ends_at"),
        (
            "inverted",
            Some("2027-01-02T00:00:00Z"),
            Some("2027-01-01T00:00:00Z"),
            "ends_at",
        ),
        (
            "empty",
            Some("2027-01-01T00:00:00Z"),
            Some("2027-01-01T00:00:00Z"),
            "ends_at",
        ),
    ] {
        let mut p = test_promo(label);
        p.starts_at = starts.map(str::to_owned);
        p.ends_at = ends.map(str::to_owned);
        let err = store.create_promotion(&p).unwrap_err();
        assert!(
            matches!(&err, CoreError::Validation { field: f, .. } if *f == field),
            "{label}: got {err:?}"
        );
    }
    // Update door shares the validator.
    let mut p = test_promo("window-update");
    store.create_promotion(&p).unwrap();
    p.ends_at = Some("not-a-time".into());
    let err = store.update_promotion(&p).unwrap_err();
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "ends_at"),
        "got {err:?}"
    );
}

#[test]
fn get_active_promotions_refuses_a_stored_unparseable_window() {
    // A legacy/tampered row whose ends_at lex-sorts after now ("zzzz")
    // listed as active forever. Unreadable window = refusal, not active.
    let store_db = migrations::fresh_db();
    let store = setup(&store_db);
    let p = test_promo("stored-bad-window");
    store.create_promotion(&p).unwrap();
    store
        .conn
        .execute(
            "UPDATE promotions SET ends_at = 'zzzz' WHERE id = 'stored-bad-window'",
            [],
        )
        .unwrap();
    let err = store.get_active_promotions().unwrap_err();
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "ends_at"),
        "got {err:?}"
    );
}
