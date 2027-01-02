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

#[test]
fn plan_is_scoped_per_store_and_nonobject_shapes_route_nowhere() {
    // Mutation pins: the settings key composition (store suffix), the
    // exported key constant itself, and non-array/non-object plan
    // shapes all survived — only one store with a well-formed plan
    // was exercised.
    assert_eq!(TOPOLOGY_RUNTIME_SETTING_KEY, "oz-pos/topology-runtime");
    let conn = conn();
    kasirmu_core::Settings::set(
        &conn,
        "oz-pos/topology-runtime/store-1",
        r#"{"routes":[{"source_instance_id":"pos-main","target_instance_id":"kds-b","from_port_id":"operation-out","to_port_id":"operation-in","relationship_type":"generic"},{"source_instance_id":"pos-main","target_instance_id":"kds-a","from_port_id":"operation-out","to_port_id":"operation-in","relationship_type":"generic"}]}"#,
    )
    .unwrap();
    assert_eq!(
        resolve_runtime_kds_plan(&conn, "store-2").unwrap(),
        None,
        "another store's plan is not this store's plan"
    );
    let plan = resolve_runtime_kds_plan(&conn, "store-1").unwrap().unwrap();
    assert_eq!(
        runtime_kds_target_instances(&plan, "pos-main"),
        vec!["kds-b", "kds-a"],
        "route order is preserved, not sorted"
    );

    for shape in [
        serde_json::json!([]),
        serde_json::json!("routes"),
        serde_json::json!({"routes": "nope"}),
        serde_json::json!({"routes": [42, null, "x"]}),
        serde_json::json!(null),
    ] {
        assert!(
            runtime_kds_target_instances(&shape, "pos-main").is_empty(),
            "shape {shape} routes nowhere"
        );
        assert!(
            runtime_kds_hardware_targets(&shape, &["kds-main".into()]).is_empty(),
            "shape {shape} has no hardware"
        );
    }

    // A stored plan that parses but is not an object is still a plan:
    // Some(..) with no routes, so ticket creation stays disabled
    // rather than falling back to the legacy untargeted path.
    kasirmu_core::Settings::set(&conn, "oz-pos/topology-runtime/store-2", "[]").unwrap();
    let plan = resolve_runtime_kds_plan(&conn, "store-2").unwrap();
    assert_eq!(plan, Some(serde_json::json!([])));
    let targets = plan.map(|p| runtime_kds_target_instances(&p, "pos-main"));
    assert!(!should_create_kds_tickets(targets.as_deref()));
}

#[test]
fn blank_instance_ids_in_plan_are_not_routes() {
    // A route whose target instance id is blank or padded names no
    // instance, exactly like a missing or non-string target: it must
    // not select a target (a blank-only plan then routes nowhere and
    // creates no unreachable ticket), and a blank hardware endpoint
    // must not become a chit job that can never print.
    let plan = serde_json::json!({"routes": [
        {"source_instance_id":"pos-main","target_instance_id":"","from_port_id":"operation-out","to_port_id":"operation-in","relationship_type":"generic"},
        {"source_instance_id":"pos-main","target_instance_id":" kds-padded","from_port_id":"operation-out","to_port_id":"operation-in","relationship_type":"generic"},
        {"source_instance_id":"pos-main","target_instance_id":"\u{200b}","from_port_id":"operation-out","to_port_id":"operation-in","relationship_type":"generic"},
        {"source_instance_id":"pos-main","target_instance_id":"kds-good","from_port_id":"operation-out","to_port_id":"operation-in","relationship_type":"generic"},
        {"source_instance_id":"kds-good","target_instance_id":"","from_port_id":"ticket-out","to_port_id":"ticket-in","relationship_type":"ticket-routing"},
        {"source_instance_id":"kds-good","target_instance_id":"\u{200b}","from_port_id":"ticket-out","to_port_id":"ticket-in","relationship_type":"ticket-routing"},
        {"source_instance_id":"kds-good","target_instance_id":"printer-good","from_port_id":"ticket-out","to_port_id":"ticket-in","relationship_type":"ticket-routing"}
    ]});
    assert_eq!(
        runtime_kds_target_instances(&plan, "pos-main"),
        vec!["kds-good"]
    );
    assert_eq!(
        runtime_kds_hardware_targets(&plan, &["kds-good".into()]),
        vec![("kds-good".into(), "printer-good".into())]
    );

    let blank_only = serde_json::json!({"routes": [
        {"source_instance_id":"pos-main","target_instance_id":"","from_port_id":"operation-out","to_port_id":"operation-in","relationship_type":"generic"}
    ]});
    let targets = runtime_kds_target_instances(&blank_only, "pos-main");
    assert!(targets.is_empty());
    assert!(
        !should_create_kds_tickets(Some(&targets)),
        "blank-only plan disables creation instead of firing at nobody"
    );
}

#[test]
fn blank_or_padded_store_id_refuses_instead_of_legacy_downgrade() {
    // A blank/padded store id names no store, so the settings lookup
    // misses and used to return Ok(None) — the legacy path, which
    // creates untargeted tickets visible to every instance. That
    // silently bypasses a topology plan that routes nowhere (or only
    // to named displays): a malformed store identity must refuse by
    // field, never fail open into legacy fan-out. A well-formed store
    // with no plan is still the legitimate legacy None.
    let conn = conn();
    kasirmu_core::Settings::set(&conn, "oz-pos/topology-runtime/store-1", r#"{"routes":[]}"#)
        .unwrap();
    for store_id in ["", "  ", " store-1", "store-1 ", "\u{200b}"] {
        let err = resolve_runtime_kds_plan(&conn, store_id).unwrap_err();
        assert!(
            matches!(
                err,
                KitchenError::Validation {
                    field: "store_id",
                    ..
                }
            ),
            "store_id {store_id:?} must refuse by field: {err:?}"
        );
    }
    assert_eq!(
        resolve_runtime_kds_plan(&conn, "store-1").unwrap(),
        Some(serde_json::json!({"routes": []})),
        "the real store still resolves its plan"
    );
    assert_eq!(
        resolve_runtime_kds_plan(&conn, "store-absent").unwrap(),
        None,
        "a well-formed store without a plan stays legacy"
    );
}

#[test]
fn operation_route_to_non_workspace_target_is_not_a_kds_feed() {
    // The generic operation-out -> operation-in pairing has two
    // semantic endpoints: restaurant-pos -> workspace:kds and
    // store-pos -> warehouse (topologySemantics.json). The sales
    // twin already reads target_node_kind to claim the warehouse
    // arm as a stock target; this door ignored the annotation, so
    // a warehouse (or hardware / branch) target was selected as a
    // KDS display and the ticket was stamped for an instance that
    // never shows it, with ticket creation still enabled. An
    // annotated non-workspace target is not a KDS feed; a legacy
    // route without the annotation keeps selecting as before.
    let route = |target: &str, kind: Option<serde_json::Value>| {
        let mut route = serde_json::json!({
            "source_instance_id": "pos-main",
            "target_instance_id": target,
            "from_port_id": "operation-out",
            "to_port_id": "operation-in",
            "relationship_type": "generic",
        });
        if let Some(kind) = kind {
            route["target_node_kind"] = kind;
        }
        route
    };
    let plan = serde_json::json!({"routes": [
        route("wh-main", Some(serde_json::json!("warehouse"))),
        route("printer-main", Some(serde_json::json!("hardware"))),
        route("branch-main", Some(serde_json::json!("branch-location"))),
        route("kds-annotated", Some(serde_json::json!("workspace"))),
        route("kds-legacy", None),
    ]});
    assert_eq!(
        runtime_kds_target_instances(&plan, "pos-main"),
        vec!["kds-annotated", "kds-legacy"],
        "only workspace (or legacy unannotated) targets are KDS feeds"
    );

    // A warehouse-only operation route enables no ticket creation:
    // it is the store-pos stock arm, not a kitchen feed.
    let warehouse_only = serde_json::json!({"routes": [
        route("wh-main", Some(serde_json::json!("warehouse"))),
    ]});
    let targets = runtime_kds_target_instances(&warehouse_only, "pos-main");
    assert!(targets.is_empty());
    assert!(!should_create_kds_tickets(Some(&targets)));
}

#[test]
fn ticket_route_to_non_hardware_target_is_not_a_chit_endpoint() {
    // Twin of the operation-route kind gate above: the ticket-routing
    // pairing is workspace:kds -> hardware only (topologySemantics.json),
    // and the compiler annotates every route with target_node_kind.
    // This door ignored the annotation, so a ticket route whose target
    // is annotated workspace / warehouse / branch-location (or carries
    // a blank kind, which the compiler emits for a typeless node) was
    // still selected as a hardware endpoint: a chit job was built for
    // an instance that is not a printer, so the chit silently never
    // printed (or, on an id collision with a registered printer,
    // printed on hardware the route never named). Only an annotated
    // hardware target is a chit endpoint; a legacy route without the
    // annotation keeps selecting as before.
    let route = |target: &str, kind: Option<serde_json::Value>| {
        let mut route = serde_json::json!({
            "source_instance_id": "kds-main",
            "target_instance_id": target,
            "from_port_id": "ticket-out",
            "to_port_id": "ticket-in",
            "relationship_type": "ticket-routing",
        });
        if let Some(kind) = kind {
            route["target_node_kind"] = kind;
        }
        route
    };
    let plan = serde_json::json!({"routes": [
        route("kds-expo", Some(serde_json::json!("workspace"))),
        route("wh-main", Some(serde_json::json!("warehouse"))),
        route("branch-main", Some(serde_json::json!("branch-location"))),
        route("typeless", Some(serde_json::json!(""))),
        route("printer-annotated", Some(serde_json::json!("hardware"))),
        route("printer-legacy", None),
    ]});
    assert_eq!(
        runtime_kds_hardware_targets(&plan, &["kds-main".into()]),
        vec![
            ("kds-main".into(), "printer-annotated".into()),
            ("kds-main".into(), "printer-legacy".into()),
        ],
        "only hardware (or legacy unannotated) targets are chit endpoints"
    );

    // A non-hardware-only ticket route builds no chit job at all.
    let workspace_only = serde_json::json!({"routes": [
        route("kds-expo", Some(serde_json::json!("workspace"))),
    ]});
    assert!(
        build_kds_chit_jobs(
            &[job_order("order-1")],
            &["kds-main".into()],
            &workspace_only
        )
        .is_empty(),
        "no chit job for a non-hardware target"
    );
}

#[test]
fn build_chit_jobs_prints_once_per_order_and_printer_across_instances() {
    // Two KDS instances routed to the same hardware printer each
    // built a job for the same ticket, so one auto-print batch put
    // two identical chits on that printer. The chit carries no
    // station or instance label, so the second copy is not a
    // per-station copy a cook can tell apart -- it reads as a second
    // order to cook. One job per (order, printer): a distinct
    // printer and a distinct order still each get their chit.
    let plan = serde_json::json!({"routes": [
        {"source_instance_id":"kds-main","target_instance_id":"printer-shared","from_port_id":"ticket-out","to_port_id":"ticket-in","relationship_type":"ticket-routing"},
        {"source_instance_id":"kds-expo","target_instance_id":"printer-shared","from_port_id":"ticket-out","to_port_id":"ticket-in","relationship_type":"ticket-routing"},
        {"source_instance_id":"kds-expo","target_instance_id":"printer-bar","from_port_id":"ticket-out","to_port_id":"ticket-in","relationship_type":"ticket-routing"}
    ]});
    let jobs = build_kds_chit_jobs(
        &[job_order("order-1"), job_order("order-2")],
        &["kds-main".into(), "kds-expo".into()],
        &plan,
    );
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
            ("order-1", "kds-main", "printer-shared"),
            ("order-1", "kds-expo", "printer-bar"),
            ("order-2", "kds-main", "printer-shared"),
            ("order-2", "kds-expo", "printer-bar"),
        ],
        "shared printer gets one chit per order, not one per routed instance"
    );
}
