use super::*;

#[test]
fn resolve_unknown_order_is_named_not_found() {
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    let err = resolve_targets(&conn, "pos-main", "order-missing").unwrap_err();
    assert_eq!(err.to_string(), "KDS order not found: order-missing");
    assert!(matches!(err, KitchenError::OrderNotFound(_)));
}

#[test]
fn empty_rule_set_lists_and_saves() {
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    assert!(list_rules(&conn, "pos-main").unwrap().is_empty());
    assert!(save_rules(&conn, "pos-main", &[]).unwrap().is_empty());
}
