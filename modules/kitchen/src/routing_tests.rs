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

fn routed_conn() -> (rusqlite::Connection, String, String, String) {
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    conn.execute(
        "INSERT OR IGNORE INTO terminals (id, name, device_id, is_active, created_at, updated_at) VALUES (?1, ?2, ?3, 1, ?4, ?4)",
        rusqlite::params!["pos-main", "POS", "dev-pos-main", "2026-08-09T12:00:00.000Z"],
    )
    .unwrap();
    conn.execute(
        "INSERT OR IGNORE INTO categories (id, name, colour, icon, created_at, updated_at) VALUES ('cat-food', 'Food', '#06b6d4', '', '2026-08-09T12:00:00.000Z', '2026-08-09T12:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, category_id, kitchen_zone, created_at, updated_at) VALUES ('BURGER', 'BURGER', 'Burger', 500, 'USD', 'cat-food', 'grill', '2026-08-09T12:00:00.000Z', '2026-08-09T12:00:00.000Z')",
        [],
    )
    .unwrap();
    let store = Store::new(&conn);
    let usd: kasirmu_core::Currency = "USD".parse().unwrap();
    let mut cart = kasirmu_core::Cart::new(usd);
    cart.add_line(kasirmu_core::CartLine::new(
        kasirmu_core::Sku::new("BURGER"),
        1,
        kasirmu_core::Money {
            minor_units: 500,
            currency: usd,
        },
    ))
    .unwrap();
    let sale = kasirmu_core::Sale::from_cart(&cart).unwrap();
    store.create_sale(&sale).unwrap();
    let order = store
        .create_kds_order(kasirmu_core::CreateKdsOrderInput {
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
            &[kasirmu_core::CreateKdsLineItemInput {
                sku: "BURGER".into(),
                display_name: "Burger".into(),
                qty: 1,
                course: None,
                modifiers: Vec::new(),
            }],
        )
        .unwrap();
    let register = |name: &str, station: &str| {
        store
            .register_kds_device(kasirmu_core::kds::RegisterKdsDeviceInput {
                name: name.into(),
                restaurant_pos_id: "pos-main".into(),
                station_ids: vec![station.into()],
            })
            .unwrap()
            .id
    };
    let grill = register("Grill display", "grill");
    let bar = register("Bar display", "bar");
    let ghost = register("Retired grill display", "grill");
    store.deactivate_kds_device(&ghost).unwrap();
    (conn, order.id, grill, bar)
}

#[test]
fn resolve_targets_uses_zone_active_devices_and_category_rules() {
    // Mutation pins: dropping the active-device filter, the
    // kitchen_zone lookup, or the category lookup all survived —
    // routing had no device/order fixture at all.
    let (conn, order_id, grill, bar) = routed_conn();
    assert_eq!(
        resolve_targets(&conn, "pos-main", &order_id).unwrap(),
        vec![grill.clone()],
        "zone routes to the active grill device only, not the retired one or the bar"
    );

    let saved = save_rules(
        &conn,
        "pos-main",
        &[KdsRoutingRuleInput {
            priority: 1,
            matcher: KdsRuleMatcher::Category,
            matcher_value: "cat-food".into(),
            target_station: "bar".into(),
            is_active: true,
        }],
    )
    .unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].matcher, KdsRuleMatcher::Category);
    assert_eq!(saved[0].matcher_value, "cat-food");
    assert_eq!(saved[0].target_station, "bar");
    assert_eq!(list_rules(&conn, "pos-main").unwrap(), saved);
    assert_eq!(
        resolve_targets(&conn, "pos-main", &order_id).unwrap(),
        vec![bar],
        "category rule overrides the zone default"
    );

    assert!(save_rules(&conn, "pos-main", &[]).unwrap().is_empty());
    assert_eq!(
        resolve_targets(&conn, "pos-main", &order_id).unwrap(),
        vec![grill],
        "clearing the rule set restores zone routing"
    );
}

#[test]
fn save_rules_scope_priority_and_invalid_rule_preserves_set() {
    // Mutation pins: saving/listing without the restaurant scope,
    // listing in insertion instead of priority order, or swallowing
    // a validation refusal (and clearing the set) all survived —
    // only one scope with one rule was exercised.
    let (conn, _order_id, _grill, _bar) = routed_conn();
    let rule = |priority: i64, value: &str, station: &str| KdsRoutingRuleInput {
        priority,
        matcher: KdsRuleMatcher::Sku,
        matcher_value: value.into(),
        target_station: station.into(),
        is_active: true,
    };
    let saved = save_rules(
        &conn,
        "pos-main",
        &[rule(2, "BURGER", "bar"), rule(1, "FRIES", "grill")],
    )
    .unwrap();
    let priorities: Vec<i64> = saved.iter().map(|r| r.priority).collect();
    assert_eq!(
        priorities,
        vec![1, 2],
        "highest priority (lowest number) first"
    );
    assert!(saved.iter().all(|r| r.restaurant_pos_id == "pos-main"));

    conn.execute(
        "INSERT OR IGNORE INTO terminals (id, name, device_id, is_active, created_at, updated_at) VALUES ('pos-other', 'POS 2', 'dev-pos-other', 1, '2026-08-09T12:00:00.000Z', '2026-08-09T12:00:00.000Z')",
        [],
    )
    .unwrap();
    save_rules(&conn, "pos-other", &[rule(1, "BURGER", "expo")]).unwrap();
    assert_eq!(list_rules(&conn, "pos-main").unwrap().len(), 2);
    let other = list_rules(&conn, "pos-other").unwrap();
    assert_eq!(other.len(), 1);
    assert_eq!(other[0].target_station, "expo");

    for (rules, field) in [
        (vec![rule(1, "  ", "bar")], "matcher_value"),
        (vec![rule(1, "BURGER", "")], "target_station"),
    ] {
        let err = save_rules(&conn, "pos-main", &rules).unwrap_err();
        assert!(
            matches!(
                err,
                KitchenError::Core(kasirmu_core::CoreError::Validation {
                    field: f,
                    ..
                }) if f == field
            ),
            "blank {field} refuses by field: {err:?}"
        );
        assert_eq!(
            list_rules(&conn, "pos-main").unwrap(),
            saved,
            "refused save preserves the previous rule set"
        );
    }
    let err = save_rules(&conn, "  ", &[rule(1, "BURGER", "bar")]).unwrap_err();
    assert!(
        matches!(
            err,
            KitchenError::Core(kasirmu_core::CoreError::Validation {
                field: "restaurant_pos_id",
                ..
            })
        ),
        "blank scope refuses by field: {err:?}"
    );
}

#[test]
fn resolve_targets_rule_kinds_broadcast_and_wrong_scope() {
    // Mutation pins: an inactive rule overriding the zone, a Tag rule
    // matching as if tags were modeled, the broadcast (empty-station)
    // device being dropped, and devices leaking across restaurant
    // scopes all survived the single category-rule fixture.
    let (conn, order_id, grill, bar) = routed_conn();
    let store = Store::new(&conn);

    assert!(
        resolve_targets(&conn, "pos-other", &order_id)
            .unwrap()
            .is_empty(),
        "another restaurant's devices never receive this order"
    );

    save_rules(
        &conn,
        "pos-main",
        &[KdsRoutingRuleInput {
            priority: 1,
            matcher: KdsRuleMatcher::Category,
            matcher_value: "cat-food".into(),
            target_station: "bar".into(),
            is_active: false,
        }],
    )
    .unwrap();
    assert_eq!(
        resolve_targets(&conn, "pos-main", &order_id).unwrap(),
        vec![grill.clone()],
        "inactive category rule does not override the zone"
    );

    save_rules(
        &conn,
        "pos-main",
        &[KdsRoutingRuleInput {
            priority: 1,
            matcher: KdsRuleMatcher::Tag,
            matcher_value: "BURGER".into(),
            target_station: "bar".into(),
            is_active: true,
        }],
    )
    .unwrap();
    assert_eq!(
        resolve_targets(&conn, "pos-main", &order_id).unwrap(),
        vec![grill.clone()],
        "tag rules never match while tags are unmodeled"
    );

    save_rules(
        &conn,
        "pos-main",
        &[KdsRoutingRuleInput {
            priority: 1,
            matcher: KdsRuleMatcher::Sku,
            matcher_value: "BURGER".into(),
            target_station: "bar".into(),
            is_active: true,
        }],
    )
    .unwrap();
    assert_eq!(
        resolve_targets(&conn, "pos-main", &order_id).unwrap(),
        vec![bar],
        "sku rule overrides the zone without a catalog lookup"
    );

    save_rules(&conn, "pos-main", &[]).unwrap();
    let broadcast = store
        .register_kds_device(kasirmu_core::kds::RegisterKdsDeviceInput {
            name: "Expo screen".into(),
            restaurant_pos_id: "pos-main".into(),
            station_ids: Vec::new(),
        })
        .unwrap()
        .id;
    let mut targets = resolve_targets(&conn, "pos-main", &order_id).unwrap();
    targets.sort();
    let mut expected = vec![grill, broadcast];
    expected.sort();
    assert_eq!(
        targets, expected,
        "broadcast device receives everything alongside the zoned device"
    );
}

#[test]
fn resolve_targets_order_is_deterministic_sorted() {
    // The pure router collects targets into a HashSet, so without a
    // sort in this wrapper the same order resolves to a different
    // device order on every call — sync payloads churn and any
    // consumer diffing two resolutions sees phantom changes. The
    // wrapper contract is a sorted, stable list.
    let (conn, order_id, grill, _bar) = routed_conn();
    let store = Store::new(&conn);
    let mut expected = vec![grill];
    for i in 0..8 {
        let id = store
            .register_kds_device(kasirmu_core::kds::RegisterKdsDeviceInput {
                name: format!("Expo screen {i}"),
                restaurant_pos_id: "pos-main".into(),
                station_ids: Vec::new(),
            })
            .unwrap()
            .id;
        expected.push(id);
    }
    expected.sort();
    for _ in 0..3 {
        assert_eq!(
            resolve_targets(&conn, "pos-main", &order_id).unwrap(),
            expected,
            "same order, same devices, same order every call"
        );
    }
}

#[test]
fn padded_rule_identities_refuse_instead_of_silently_never_matching() {
    // Rule fields are matched verbatim downstream: matcher_value
    // against the line SKU / product category, target_station
    // against device station_ids, restaurant_pos_id against the
    // session scope. The store only refused blank spellings, so a
    // padded paste (" BURGER", "grill ") saved successfully and
    // then never matched anything — routing silently fell back to
    // the zone default while the operator believed the rule live.
    // Padded/control spellings must refuse by field and preserve
    // the previous set; interior whitespace is part of a spelling
    // and stays legitimate.
    let (conn, _order_id, _grill, _bar) = routed_conn();
    let rule = |value: &str, station: &str| KdsRoutingRuleInput {
        priority: 1,
        matcher: KdsRuleMatcher::Sku,
        matcher_value: value.into(),
        target_station: station.into(),
        is_active: true,
    };
    let saved = save_rules(&conn, "pos-main", &[rule("BURGER", "grill")]).unwrap();

    for (scope, rules, field) in [
        ("pos-main", vec![rule(" BURGER", "grill")], "matcher_value"),
        ("pos-main", vec![rule("BURGER", "grill ")], "target_station"),
        (
            " pos-main",
            vec![rule("BURGER", "grill")],
            "restaurant_pos_id",
        ),
    ] {
        let err = save_rules(&conn, scope, &rules).unwrap_err();
        assert!(
            matches!(
                err,
                KitchenError::Validation { field: f, .. } if f == field
            ),
            "padded {field} must refuse by field: {err:?}"
        );
        assert_eq!(
            list_rules(&conn, "pos-main").unwrap(),
            saved,
            "refused save preserves the previous rule set"
        );
    }
    assert!(
        list_rules(&conn, " pos-main").unwrap().is_empty(),
        "padded scope stored nothing under its own spelling"
    );

    let corrected = save_rules(&conn, "pos-main", &[rule("ICE TEA", "grill")]).unwrap();
    assert_eq!(corrected.len(), 1, "interior whitespace stays a spelling");
    assert_eq!(corrected[0].matcher_value, "ICE TEA");
}

#[test]
fn contradictory_equal_rank_rules_refuse_instead_of_coin_flip_routing() {
    // Two active rules at the same priority with the same matcher and
    // value but different stations are a contradiction the router
    // cannot rank: priority ties, specificity ties, and the remaining
    // tie-break is list order, which for a batch save is created_at
    // (identical for the whole set) then the random tail of the
    // server-assigned UUID v7 ids. The same submitted set could
    // therefore route BURGER to grill on one save and bar on the
    // next. The save must refuse by field and preserve the previous
    // set; unambiguous sets (different priority, an inactive twin, or
    // an exact duplicate) stay legitimate.
    let (conn, _order_id, _grill, _bar) = routed_conn();
    let rule = |priority: i64, station: &str, is_active: bool| KdsRoutingRuleInput {
        priority,
        matcher: KdsRuleMatcher::Sku,
        matcher_value: "BURGER".into(),
        target_station: station.into(),
        is_active,
    };
    let saved = save_rules(&conn, "pos-main", &[rule(1, "grill", true)]).unwrap();

    let err = save_rules(
        &conn,
        "pos-main",
        &[rule(1, "grill", true), rule(1, "bar", true)],
    )
    .unwrap_err();
    assert!(
        matches!(
            err,
            KitchenError::Validation {
                field: "priority",
                ..
            }
        ),
        "contradictory equal-rank rules must refuse by field: {err:?}"
    );
    assert_eq!(
        list_rules(&conn, "pos-main").unwrap(),
        saved,
        "refused save preserves the previous rule set"
    );

    let ranked = save_rules(
        &conn,
        "pos-main",
        &[rule(1, "grill", true), rule(2, "bar", true)],
    )
    .unwrap();
    assert_eq!(ranked.len(), 2, "different priorities rank unambiguously");

    let dormant = save_rules(
        &conn,
        "pos-main",
        &[rule(1, "grill", true), rule(1, "bar", false)],
    )
    .unwrap();
    assert_eq!(dormant.len(), 2, "an inactive twin never routes");

    let dormant_first = save_rules(
        &conn,
        "pos-main",
        &[rule(1, "bar", false), rule(1, "grill", true)],
    )
    .unwrap();
    assert_eq!(
        dormant_first.len(),
        2,
        "an inactive twin listed first still never routes"
    );

    let duplicate = save_rules(
        &conn,
        "pos-main",
        &[rule(1, "grill", true), rule(1, "grill", true)],
    )
    .unwrap();
    assert_eq!(duplicate.len(), 2, "an exact duplicate agrees with itself");
}
