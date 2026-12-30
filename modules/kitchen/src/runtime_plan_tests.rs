use super::*;

fn conn() -> rusqlite::Connection {
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    conn
}

#[test]
fn empty_runtime_targets_disable_ticket_creation() {
    let conn = conn();
    kasirmu_core::Settings::set(&conn, "oz-pos/topology-runtime/store-1", r#"{"routes":[]}"#)
        .unwrap();
    let targets = resolve_runtime_kds_plan(&conn, "store-1")
        .unwrap()
        .map(|plan| runtime_kds_target_instances(&plan, "pos-main"));
    assert_eq!(targets, Some(Vec::<String>::new()));
    assert!(!should_create_kds_tickets(targets.as_deref()));
    assert!(should_create_kds_tickets(None));
    assert!(should_create_kds_tickets(Some(&["kds-main".into()])));
}

#[test]
fn missing_plan_is_none_and_malformed_plan_is_internal() {
    let conn = conn();
    assert_eq!(resolve_runtime_kds_plan(&conn, "store-1").unwrap(), None);
    kasirmu_core::Settings::set(&conn, "oz-pos/topology-runtime/store-1", "not json").unwrap();
    let err = resolve_runtime_kds_plan(&conn, "store-1").unwrap_err();
    assert!(
        matches!(err, KitchenError::Internal(ref m) if m.starts_with("parse topology runtime plan: ")),
        "{err}"
    );
}

#[test]
fn runtime_plan_selects_deduped_targets_and_hardware() {
    let plan = serde_json::json!({"routes": [
        {"source_instance_id":"pos-main","target_instance_id":"kds-main","from_port_id":"operation-out","to_port_id":"operation-in","relationship_type":"generic"},
        {"source_instance_id":"pos-main","target_instance_id":"kds-main","from_port_id":"operation-out","to_port_id":"operation-in","relationship_type":"generic"},
        {"source_instance_id":"pos-main","target_instance_id":"kds-wrong-port","from_port_id":"ticket-out","to_port_id":"operation-in","relationship_type":"generic"},
        {"source_instance_id":"kds-main","target_instance_id":"printer-grill","from_port_id":"ticket-out","to_port_id":"ticket-in","relationship_type":"ticket-routing"},
        {"source_instance_id":"kds-main","target_instance_id":"printer-grill","from_port_id":"ticket-out","to_port_id":"ticket-in","relationship_type":"ticket-routing"}
    ]});
    assert_eq!(
        runtime_kds_target_instances(&plan, "pos-main"),
        vec!["kds-main"]
    );
    assert!(runtime_kds_target_instances(&plan, "other-pos").is_empty());
    assert_eq!(
        runtime_kds_hardware_targets(&plan, &["kds-main".into()]),
        vec![("kds-main".into(), "printer-grill".into())]
    );
    assert!(runtime_kds_hardware_targets(&serde_json::json!({}), &["kds-main".into()]).is_empty());
}
