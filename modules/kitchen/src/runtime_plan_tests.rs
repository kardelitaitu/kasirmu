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

#[test]
fn operation_route_requires_every_field_exactly() {
    // Mutation pins: dropping the to_port or relationship check
    // survived — each route below is wrong in exactly one field.
    let plan = serde_json::json!({"routes": [
        {"source_instance_id":"pos-main","target_instance_id":"kds-good","from_port_id":"operation-out","to_port_id":"operation-in","relationship_type":"generic"},
        {"source_instance_id":"pos-main","target_instance_id":"kds-wrong-to","from_port_id":"operation-out","to_port_id":"ticket-in","relationship_type":"generic"},
        {"source_instance_id":"pos-main","target_instance_id":"kds-wrong-rel","from_port_id":"operation-out","to_port_id":"operation-in","relationship_type":"ticket-routing"},
        {"source_instance_id":"pos-main","target_instance_id":"kds-wrong-from","from_port_id":"ticket-out","to_port_id":"operation-in","relationship_type":"generic"},
        {"source_instance_id":"other-pos","target_instance_id":"kds-wrong-source","from_port_id":"operation-out","to_port_id":"operation-in","relationship_type":"generic"},
        {"source_instance_id":"pos-main","from_port_id":"operation-out","to_port_id":"operation-in","relationship_type":"generic"},
        {"source_instance_id":"pos-main","target_instance_id":42,"from_port_id":"operation-out","to_port_id":"operation-in","relationship_type":"generic"}
    ]});
    assert_eq!(
        runtime_kds_target_instances(&plan, "pos-main"),
        vec!["kds-good"]
    );
}

#[test]
fn hardware_route_requires_every_field_and_selected_source() {
    // Mutation pins: dropping the relationship check or the
    // selected-source membership check survived.
    let plan = serde_json::json!({"routes": [
        {"source_instance_id":"kds-main","target_instance_id":"printer-good","from_port_id":"ticket-out","to_port_id":"ticket-in","relationship_type":"ticket-routing"},
        {"source_instance_id":"kds-main","target_instance_id":"printer-wrong-rel","from_port_id":"ticket-out","to_port_id":"ticket-in","relationship_type":"generic"},
        {"source_instance_id":"kds-main","target_instance_id":"printer-wrong-to","from_port_id":"ticket-out","to_port_id":"operation-in","relationship_type":"ticket-routing"},
        {"source_instance_id":"kds-main","target_instance_id":"printer-wrong-from","from_port_id":"operation-out","to_port_id":"ticket-in","relationship_type":"ticket-routing"},
        {"source_instance_id":"kds-other","target_instance_id":"printer-unselected","from_port_id":"ticket-out","to_port_id":"ticket-in","relationship_type":"ticket-routing"},
        {"source_instance_id":"kds-main","from_port_id":"ticket-out","to_port_id":"ticket-in","relationship_type":"ticket-routing"}
    ]});
    assert_eq!(
        runtime_kds_hardware_targets(&plan, &["kds-main".into()]),
        vec![("kds-main".into(), "printer-good".into())]
    );
}

fn job_order(id: &str) -> KdsOrder {
    KdsOrder {
        id: id.into(),
        sale_id: format!("sale-{id}"),
        store_id: Some("store-1".into()),
        target_instance_id: Some("kds-main".into()),
        status: "pending".into(),
        items_summary: "Burger".into(),
        item_count: 1,
        display_number: Some(1),
        ticket_prefix: String::default(),
        received_at: "2026-08-09T12:00:00.000Z".into(),
        started_at: None,
        ready_at: None,
        served_at: None,
        prep_time_seconds: 0,
        kitchen_zone: None,
        notes: String::default(),
        table_number: None,
        priority: false,
    }
}

#[test]
fn build_chit_jobs_crosses_orders_with_hardware_once_each() {
    // Mutation pin: dropping the seen-set dedupe survived — a
    // duplicated order in the batch must not double-print its chits.
    let plan = serde_json::json!({"routes": [
        {"source_instance_id":"kds-main","target_instance_id":"printer-a","from_port_id":"ticket-out","to_port_id":"ticket-in","relationship_type":"ticket-routing"},
        {"source_instance_id":"kds-main","target_instance_id":"printer-b","from_port_id":"ticket-out","to_port_id":"ticket-in","relationship_type":"ticket-routing"},
        {"source_instance_id":"kds-main","target_instance_id":"printer-a","from_port_id":"ticket-out","to_port_id":"ticket-in","relationship_type":"ticket-routing"}
    ]});
    let orders = [
        job_order("order-1"),
        job_order("order-1"),
        job_order("order-2"),
    ];
    let jobs = build_kds_chit_jobs(&orders, &["kds-main".into()], &plan);
    let summary: Vec<(&str, &str, &str)> = jobs
        .iter()
        .map(|j| {
            (
                j.order_id.as_str(),
                j.kds_instance_id.as_str(),
                j.hardware_instance_id.as_str(),
            )
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            ("order-1", "kds-main", "printer-a"),
            ("order-1", "kds-main", "printer-b"),
            ("order-2", "kds-main", "printer-a"),
            ("order-2", "kds-main", "printer-b"),
        ]
    );
}
