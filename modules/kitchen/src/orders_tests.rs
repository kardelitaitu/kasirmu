use super::*;
use kasirmu_core::{Cart, CartLine, CreateKdsLineItemInput, CreateKdsOrderInput, Money, Sale, Sku};

fn conn_with_order() -> (rusqlite::Connection, String) {
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    let store = Store::new(&conn);
    let usd: kasirmu_core::Currency = "USD".parse().unwrap();
    let mut cart = Cart::new(usd);
    cart.add_line(CartLine::new(
        Sku::new("BURGER"),
        1,
        Money {
            minor_units: 500,
            currency: usd,
        },
    ))
    .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    store.create_sale(&sale).unwrap();
    let order = store
        .create_kds_order(CreateKdsOrderInput {
            sale_id: sale.id.clone(),
            store_id: Some("store-1".into()),
            items_summary: "Burger".into(),
            item_count: 1,
            kitchen_zone: Some("grill".into()),
            notes: String::default(),
            table_number: None,
            priority: false,
        })
        .unwrap();
    store
        .create_kds_line_items(
            &order.id,
            &[CreateKdsLineItemInput {
                sku: "BURGER".into(),
                display_name: "Burger".into(),
                qty: 1,
                course: None,
                modifiers: Vec::new(),
            }],
        )
        .unwrap();
    (conn, order.id)
}

#[test]
fn list_queue_get_and_lines_read_the_ticket() {
    let (conn, id) = conn_with_order();
    assert_eq!(list_orders(&conn, None, "kds-main").unwrap().len(), 1);
    assert_eq!(
        list_orders(&conn, Some("preparing"), "kds-main")
            .unwrap()
            .len(),
        0
    );
    assert_eq!(queue(&conn, Some("grill"), "kds-main").unwrap().len(), 1);
    assert_eq!(get_order(&conn, &id, "kds-main").unwrap().unwrap().id, id);
    let lines = order_lines(&conn, &id, "kds-main").unwrap();
    assert_eq!(lines.len(), 1);
    let updated = update_line_status(&conn, &lines[0].id, "preparing", "kds-main").unwrap();
    assert_eq!(updated.item_status, "preparing");
}

#[test]
fn served_ticket_recalls_backward_but_forward_moves_stay_forward() {
    let (conn, id) = conn_with_order();
    for status in ["preparing", "ready", "served"] {
        update_status(&conn, &id, status, "kds-main").unwrap();
    }
    let recalled = update_status(&conn, &id, "preparing", "kds-main").unwrap();
    assert_eq!(recalled.status, "preparing");
}

#[test]
fn empty_runtime_targets_create_no_tickets() {
    let (conn, _id) = conn_with_order();
    let orders = create_from_sale(&conn, "sale-any", "store-1", Some(&[])).unwrap();
    assert!(orders.is_empty());
}

#[test]
fn served_ticket_recalls_to_ready_and_cycles() {
    // Mutation pin: dropping "ready" from the recall arm survived —
    // only the preparing recall was exercised.
    let (conn, id) = conn_with_order();
    for status in ["preparing", "ready", "served"] {
        update_status(&conn, &id, status, "kds-main").unwrap();
    }
    let recalled = update_status(&conn, &id, "ready", "kds-main").unwrap();
    assert_eq!(recalled.status, "ready");
    update_status(&conn, &id, "served", "kds-main").unwrap();
    let recalled = update_status(&conn, &id, "preparing", "kds-main").unwrap();
    assert_eq!(recalled.status, "preparing");
}

#[test]
fn update_order_items_replaces_lines_and_refuses_other_instance() {
    // Mutation pins: update_order_items had no test at all — dropping
    // the instance check, ignoring the structured lines, or trusting
    // the caller summary/count over the derived ones all survived.
    let (conn, id) = conn_with_order();
    conn.execute(
        "UPDATE kds_orders SET target_instance_id = 'kds-main' WHERE id = ?1",
        rusqlite::params![id],
    )
    .unwrap();
    let input = |instance_lines: Vec<CreateKdsLineItemInput>| UpdateKdsOrderItemsInput {
        id: id.clone(),
        items_summary: "caller summary must be ignored".into(),
        item_count: 99,
        line_items: Some(instance_lines),
    };
    let lines = vec![
        CreateKdsLineItemInput {
            sku: "FRIES".into(),
            display_name: "Fries".into(),
            qty: 2,
            course: None,
            modifiers: Vec::new(),
        },
        CreateKdsLineItemInput {
            sku: "SHAKE".into(),
            display_name: "Shake".into(),
            qty: 1,
            course: None,
            modifiers: Vec::new(),
        },
    ];
    let err = update_order_items(&conn, input(lines.clone()), "kds-other").unwrap_err();
    assert!(
        matches!(
            err,
            KitchenError::Core(kasirmu_core::CoreError::NotFound {
                entity: "kds_order",
                ..
            })
        ),
        "other instance must not rewrite the ticket: {err:?}"
    );
    assert_eq!(
        get_order(&conn, &id, "kds-main")
            .unwrap()
            .unwrap()
            .item_count,
        1,
        "refused update leaves the ticket unchanged"
    );

    let updated = update_order_items(&conn, input(lines), "kds-main").unwrap();
    assert_eq!(updated.item_count, 3, "count is derived from the lines");
    assert!(
        updated.items_summary.contains("Fries"),
        "{}",
        updated.items_summary
    );
    assert!(
        updated.items_summary.contains("Shake"),
        "{}",
        updated.items_summary
    );
    let stored = order_lines(&conn, &id, "kds-main").unwrap();
    let skus: Vec<&str> = stored.iter().map(|l| l.sku.as_str()).collect();
    assert_eq!(
        skus,
        vec!["FRIES", "SHAKE"],
        "old lines are replaced, not appended"
    );

    let err = update_order_items(
        &conn,
        UpdateKdsOrderItemsInput {
            id: id.clone(),
            items_summary: "x".into(),
            item_count: 1,
            line_items: Some(Vec::new()),
        },
        "kds-main",
    )
    .unwrap_err();
    assert!(
        matches!(
            err,
            KitchenError::Core(kasirmu_core::CoreError::Validation {
                field: "line_items",
                ..
            })
        ),
        "empty structured lines refuse by field: {err:?}"
    );
}

#[test]
fn targeted_order_is_invisible_to_other_instance_at_every_door() {
    // Mutation pins: each delegation dropping its instance argument
    // (unscoped list/queue/get/lines, unscoped line/status writes)
    // survived — the only fixture order was legacy-untargeted, which
    // every instance may see.
    let (conn, id) = conn_with_order();
    conn.execute(
        "UPDATE kds_orders SET target_instance_id = 'kds-main' WHERE id = ?1",
        rusqlite::params![id],
    )
    .unwrap();
    assert_eq!(
        list_orders(&conn, Some("pending"), "kds-main")
            .unwrap()
            .len(),
        1
    );
    assert!(list_orders(&conn, None, "kds-other").unwrap().is_empty());
    assert_eq!(queue(&conn, None, "kds-main").unwrap().len(), 1);
    assert!(queue(&conn, None, "kds-other").unwrap().is_empty());
    assert!(get_order(&conn, &id, "kds-other").unwrap().is_none());

    let err = order_lines(&conn, &id, "kds-other").unwrap_err();
    assert!(
        matches!(
            err,
            KitchenError::Core(kasirmu_core::CoreError::NotFound {
                entity: "kds_order",
                ..
            })
        ),
        "lines of another instance's ticket refuse as not-found: {err:?}"
    );
    let line_id = order_lines(&conn, &id, "kds-main").unwrap()[0].id.clone();
    assert!(update_line_status(&conn, &line_id, "preparing", "kds-other").is_err());
    assert_eq!(
        order_lines(&conn, &id, "kds-main").unwrap()[0].item_status,
        "pending",
        "refused line write changes nothing"
    );
    assert!(update_status(&conn, &id, "preparing", "kds-other").is_err());
    assert_eq!(
        get_order(&conn, &id, "kds-main").unwrap().unwrap().status,
        "pending"
    );
}

#[test]
fn recall_arm_fires_only_from_served_and_refusals_keep_state() {
    // Mutation pins: widening the recall status set, dropping the
    // served check, or routing unknown statuses through the recall
    // writer survived — only served->preparing/ready were exercised.
    let (conn, id) = conn_with_order();
    let err = update_status(&conn, &id, "ready", "kds-main").unwrap_err();
    assert!(
        matches!(
            err,
            KitchenError::Core(kasirmu_core::CoreError::Validation {
                field: "status",
                ..
            })
        ),
        "pending cannot skip to ready: {err:?}"
    );
    assert_eq!(
        get_order(&conn, &id, "kds-main").unwrap().unwrap().status,
        "pending"
    );

    let err = update_status(&conn, "order-missing", "preparing", "kds-main").unwrap_err();
    assert!(
        matches!(
            err,
            KitchenError::Core(kasirmu_core::CoreError::NotFound {
                entity: "kds_order",
                ..
            })
        ),
        "unknown ticket is a typed not-found, not a recall: {err:?}"
    );

    for status in ["preparing", "ready", "served"] {
        update_status(&conn, &id, status, "kds-main").unwrap();
    }
    assert_eq!(
        update_status(&conn, &id, "served", "kds-main")
            .unwrap()
            .status,
        "served",
        "same-state replay is an idempotent no-op"
    );
    for refused in ["bogus", "cancelled", "pending"] {
        let err = update_status(&conn, &id, refused, "kds-main").unwrap_err();
        assert!(
            matches!(err, KitchenError::Core(_)),
            "served -> {refused} must refuse typed: {err:?}"
        );
        assert_eq!(
            get_order(&conn, &id, "kds-main").unwrap().unwrap().status,
            "served",
            "refused move to {refused} keeps the ticket served"
        );
    }
}

#[test]
fn create_from_sale_legacy_and_targeted_carry_store_and_sale() {
    // Mutation pins: only the empty-targets early return was tested —
    // swapping sale/store, dropping the store stamp, or treating the
    // legacy None path as disabled all survived.
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    let store = Store::new(&conn);
    let usd: kasirmu_core::Currency = "USD".parse().unwrap();
    store
        .create_product(
            "BURGER",
            "Burger",
            Money {
                minor_units: 500,
                currency: usd,
            },
            None,
            None,
            100,
            Some("restaurant"),
        )
        .unwrap();
    let make_sale = |store: &Store<'_>| {
        let mut cart = Cart::new(usd);
        cart.add_line(CartLine::new(
            Sku::new("BURGER"),
            2,
            Money {
                minor_units: 500,
                currency: usd,
            },
        ))
        .unwrap();
        let sale = Sale::from_cart(&cart).unwrap();
        store.create_sale(&sale).unwrap();
        sale.id
    };

    let legacy_sale = make_sale(&store);
    let orders = create_from_sale(&conn, &legacy_sale, "store-9", None).unwrap();
    assert_eq!(orders.len(), 1, "legacy None still creates the ticket");
    assert_eq!(orders[0].sale_id, legacy_sale);
    assert_eq!(orders[0].store_id.as_deref(), Some("store-9"));
    assert_eq!(orders[0].target_instance_id, None);
    assert_eq!(orders[0].item_count, 2);

    let targeted_sale = make_sale(&store);
    let targets = vec!["kds-main".to_owned(), "kds-expediter".to_owned()];
    let orders = create_from_sale(&conn, &targeted_sale, "store-9", Some(&targets)).unwrap();
    assert_eq!(orders.len(), 1, "fan-out is one ticket, many targets");
    let ticket = orders[0].id.clone();
    for instance in ["kds-main", "kds-expediter"] {
        assert!(
            queue(&conn, None, instance)
                .unwrap()
                .iter()
                .any(|o| o.id == ticket),
            "targeted ticket visible to {instance}"
        );
    }
    assert!(
        !queue(&conn, None, "kds-other")
            .unwrap()
            .iter()
            .any(|o| o.id == ticket),
        "targeted ticket hidden from other instances"
    );

    let err = create_from_sale(&conn, "sale-missing", "store-9", None).unwrap_err();
    assert!(
        matches!(
            err,
            KitchenError::Core(kasirmu_core::CoreError::NotFound { entity: "sale", .. })
        ),
        "unknown sale refuses typed: {err:?}"
    );
}

#[test]
fn blank_target_instance_refuses_and_creates_no_unreachable_ticket() {
    // A blank target names no KDS instance: the fan-out used to stamp
    // the ticket with target "" and report success, so the paid
    // sale's ticket was invisible to every real display and the
    // kitchen never fired it. The door must refuse instead, create
    // nothing, and leave the sale unconsumed for a corrected retry.
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    let store = Store::new(&conn);
    let usd: kasirmu_core::Currency = "USD".parse().unwrap();
    store
        .create_product(
            "BURGER",
            "Burger",
            Money {
                minor_units: 500,
                currency: usd,
            },
            None,
            None,
            100,
            Some("restaurant"),
        )
        .unwrap();
    let mut cart = Cart::new(usd);
    cart.add_line(CartLine::new(
        Sku::new("BURGER"),
        1,
        Money {
            minor_units: 500,
            currency: usd,
        },
    ))
    .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    store.create_sale(&sale).unwrap();

    for targets in [
        vec![String::default()],
        vec!["  ".to_owned()],
        vec!["kds-main".to_owned(), String::new()],
        // Invisible-only (zero-width) names no display either: it is
        // neither whitespace nor control, so the identity gate alone
        // stamped the paid ticket for an instance that cannot exist.
        vec!["\u{200b}".to_owned()],
        vec!["kds-main".to_owned(), "\u{feff}".to_owned()],
    ] {
        let err = create_from_sale(&conn, &sale.id, "store-9", Some(&targets)).unwrap_err();
        assert!(
            matches!(
                err,
                KitchenError::Validation {
                    field: "target_instance_id",
                    ..
                }
            ),
            "blank target {targets:?} must refuse by field: {err:?}"
        );
        assert!(
            list_orders(&conn, None, "kds-main").unwrap().is_empty(),
            "refused fan-out creates no ticket"
        );
    }

    let targets = vec!["kds-main".to_owned()];
    let orders = create_from_sale(&conn, &sale.id, "store-9", Some(&targets)).unwrap();
    assert_eq!(orders.len(), 1, "corrected retry still fires the ticket");
    assert!(
        queue(&conn, None, "kds-main")
            .unwrap()
            .iter()
            .any(|o| o.id == orders[0].id),
        "retried ticket is visible to its target instance"
    );
}

#[test]
fn inexact_store_id_refuses_and_creates_no_misstamped_ticket() {
    // Twin of the blank-target gate above: `store_id` is stamped
    // verbatim onto the ticket, where the daily display counter is
    // keyed by it, the ticket prefix is looked up by it, and KDS
    // tablets filter by it exactly (ADR #8). A blank, padded,
    // control-bearing or invisible-only store id therefore created
    // a paid ticket no tablet filter names, sharing the blank
    // counter key with every other misstamped store. The door must
    // refuse by field, create nothing, and leave the sale
    // unconsumed for a corrected retry.
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    let store = Store::new(&conn);
    let usd: kasirmu_core::Currency = "USD".parse().unwrap();
    store
        .create_product(
            "BURGER",
            "Burger",
            Money {
                minor_units: 500,
                currency: usd,
            },
            None,
            None,
            100,
            Some("restaurant"),
        )
        .unwrap();
    let mut cart = Cart::new(usd);
    cart.add_line(CartLine::new(
        Sku::new("BURGER"),
        1,
        Money {
            minor_units: 500,
            currency: usd,
        },
    ))
    .unwrap();
    let sale = Sale::from_cart(&cart).unwrap();
    store.create_sale(&sale).unwrap();

    for store_id in [
        "",
        "  ",
        " store-9",
        "store-9 ",
        "store 9",
        "store-9\u{1b}",
        "\u{200b}",
    ] {
        let err = create_from_sale(&conn, &sale.id, store_id, None).unwrap_err();
        assert!(
            matches!(
                err,
                KitchenError::Validation {
                    field: "store_id",
                    ..
                }
            ),
            "inexact store_id {store_id:?} must refuse by field: {err:?}"
        );
        assert!(
            list_orders(&conn, None, "kds-main").unwrap().is_empty(),
            "refused fan-out creates no ticket for store_id {store_id:?}"
        );
    }

    let orders = create_from_sale(&conn, &sale.id, "store-9", None).unwrap();
    assert_eq!(orders.len(), 1, "corrected retry still fires the ticket");
    assert_eq!(orders[0].store_id.as_deref(), Some("store-9"));
}
