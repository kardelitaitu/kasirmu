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

#[test]
fn stored_contradictory_equal_rank_rules_refuse_at_resolve_instead_of_coin_flip() {
    // The save door refuses a contradictory set, but a set stored
    // before that gate (or written by another path) still reached
    // the pure router, where the winner between two active
    // equal-rank rules naming different stations is list order:
    // created_at, then the id tail. The same stored set could send
    // BURGER to grill or bar depending on those accidents, and the
    // losing station never sees the ticket. Resolution must refuse
    // by field when the contradiction actually matches a line of
    // this order; a contradiction about an item not on the order
    // must not block routing it, and deactivating one twin makes
    // the set unambiguous again.
    let (conn, order_id, grill, _bar) = routed_conn();
    let insert = |id: &str, kind: &str, value: &str, station: &str| {
        conn.execute(
            "INSERT INTO kds_routing_rules \
             (id, restaurant_pos_id, priority, matcher_kind, matcher_value, \
              target_station, is_active, created_at, updated_at) \
             VALUES (?1, 'pos-main', 1, ?2, ?3, ?4, 1, \
                     '2026-08-09T12:00:00.000Z', '2026-08-09T12:00:00.000Z')",
            rusqlite::params![id, kind, value, station],
        )
        .unwrap();
    };

    insert("rule-cocktail-grill", "sku", "COCKTAIL", "grill");
    insert("rule-cocktail-bar", "sku", "COCKTAIL", "bar");
    assert_eq!(
        resolve_targets(&conn, "pos-main", &order_id).unwrap(),
        vec![grill.clone()],
        "a contradiction about an item not on this order does not block it"
    );

    insert("rule-burger-grill", "sku", "BURGER", "grill");
    insert("rule-burger-bar", "sku", "BURGER", "bar");
    let err = resolve_targets(&conn, "pos-main", &order_id).unwrap_err();
    assert!(
        matches!(
            err,
            KitchenError::Validation {
                field: "priority",
                ..
            }
        ),
        "stored contradictory rules matching a line must refuse by field: {err:?}"
    );

    conn.execute(
        "UPDATE kds_routing_rules SET is_active = 0 WHERE id = 'rule-burger-bar'",
        [],
    )
    .unwrap();
    assert_eq!(
        resolve_targets(&conn, "pos-main", &order_id).unwrap(),
        vec![grill.clone()],
        "an inactive twin never routes, so the set is unambiguous again"
    );

    // An exact duplicate at the top rank agrees with itself, and a
    // contradictory category pair at the same priority is
    // lower-ranked than the SKU rule (specificity), so neither can
    // coin-flip this line while the SKU rule stands.
    insert("rule-burger-grill-dupe", "sku", "BURGER", "grill");
    insert("rule-cat-grill", "category", "cat-food", "grill");
    insert("rule-cat-bar", "category", "cat-food", "bar");
    assert_eq!(
        resolve_targets(&conn, "pos-main", &order_id).unwrap(),
        vec![grill],
        "agreeing duplicates and lower-ranked disagreement do not refuse"
    );

    // With the SKU rules dormant the category contradiction is the
    // top rank for the line and must refuse the same way.
    conn.execute(
        "UPDATE kds_routing_rules SET is_active = 0 WHERE matcher_kind = 'sku'",
        [],
    )
    .unwrap();
    let err = resolve_targets(&conn, "pos-main", &order_id).unwrap_err();
    assert!(
        matches!(
            err,
            KitchenError::Validation {
                field: "priority",
                ..
            }
        ),
        "stored contradictory category rules at top rank must refuse: {err:?}"
    );
}

#[test]
fn stored_inexact_rule_identities_refuse_at_resolve_instead_of_misrouting() {
    // The save door refuses padded matcher/station spellings, but a
    // rule stored before that gate (or written by another path) is
    // still admitted by the list projection. At resolve a padded
    // matcher (" BURGER") never matches verbatim, so the line
    // silently falls back to the zone default and the station the
    // operator named never sees the paid ticket; a padded station
    // ("bar ") matches no device, so the unclaimed-station catch-all
    // broadcasts the ticket to every display instead. Resolution
    // must refuse by field when the inexact spelling bears on this
    // order; an unrelated or inactive padded rule, and a
    // lower-ranked one that cannot win the line, stay legitimate.
    let (conn, order_id, grill, bar) = routed_conn();
    let insert = |id: &str, priority: i64, kind: &str, value: &str, station: &str, active: i64| {
        conn.execute(
            "INSERT INTO kds_routing_rules \
             (id, restaurant_pos_id, priority, matcher_kind, matcher_value, \
              target_station, is_active, created_at, updated_at) \
             VALUES (?1, 'pos-main', ?2, ?3, ?4, ?5, ?6, \
                     '2026-08-09T12:00:00.000Z', '2026-08-09T12:00:00.000Z')",
            rusqlite::params![id, priority, kind, value, station, active],
        )
        .unwrap();
    };

    insert("rule-cocktail-padded", 1, "sku", " COCKTAIL", "bar", 1);
    insert("rule-burger-padded", 1, "sku", " BURGER", "bar", 0);
    assert_eq!(
        resolve_targets(&conn, "pos-main", &order_id).unwrap(),
        vec![grill.clone()],
        "unrelated and inactive padded rules do not block this order"
    );

    conn.execute(
        "UPDATE kds_routing_rules SET is_active = 1 WHERE id = 'rule-burger-padded'",
        [],
    )
    .unwrap();
    let err = resolve_targets(&conn, "pos-main", &order_id).unwrap_err();
    assert!(
        matches!(
            err,
            KitchenError::Validation {
                field: "matcher_value",
                ..
            }
        ),
        "stored padded matcher that would match a line must refuse by field: {err:?}"
    );

    conn.execute(
        "UPDATE kds_routing_rules SET matcher_value = 'BURGER' WHERE id = 'rule-burger-padded'",
        [],
    )
    .unwrap();
    assert_eq!(
        resolve_targets(&conn, "pos-main", &order_id).unwrap(),
        vec![bar.clone()],
        "the corrected stored rule routes to its station"
    );

    conn.execute(
        "UPDATE kds_routing_rules SET target_station = 'bar ' WHERE id = 'rule-burger-padded'",
        [],
    )
    .unwrap();
    let err = resolve_targets(&conn, "pos-main", &order_id).unwrap_err();
    assert!(
        matches!(
            err,
            KitchenError::Validation {
                field: "target_station",
                ..
            }
        ),
        "stored padded station on the winning rule must refuse by field: {err:?}"
    );

    insert("rule-burger-grill-top", 0, "sku", "BURGER", "grill", 1);
    assert_eq!(
        resolve_targets(&conn, "pos-main", &order_id).unwrap(),
        vec![grill],
        "a lower-ranked padded station cannot win the line, so it does not refuse"
    );

    conn.execute(
        "UPDATE kds_routing_rules SET is_active = 0 WHERE id IN ('rule-burger-grill-top', 'rule-burger-padded')",
        [],
    )
    .unwrap();
    insert("rule-cat-padded", 1, "category", " cat-food", "bar", 1);
    let err = resolve_targets(&conn, "pos-main", &order_id).unwrap_err();
    assert!(
        matches!(
            err,
            KitchenError::Validation {
                field: "matcher_value",
                ..
            }
        ),
        "stored padded category matcher that would match a line must refuse: {err:?}"
    );
}

#[test]
fn stored_inexact_device_station_refuses_at_resolve_instead_of_broadcast() {
    // Twin of the stored routing-rule gate: registration refuses a
    // padded station id, but a device row stored before that gate
    // (or written by another path) is still admitted by the list
    // projection. Its "grill " entry claims nothing verbatim, so a
    // grill ticket hits the unclaimed-station catch-all and
    // broadcasts to every display instead of the named station —
    // or, when another display claims grill exactly, silently
    // never reaches the display the operator bound to grill.
    // Resolution must refuse by field when the inexact spelling
    // bears on this order; an unrelated padded entry, and one
    // shadowed by an exact entry for the same station on the same
    // device (no misroute: the ticket still lands there), stay
    // legitimate.
    let (conn, order_id, grill, bar) = routed_conn();
    let set_stations = |id: &str, json: &str| {
        conn.execute(
            "UPDATE kds_devices SET station_ids = ?1 WHERE id = ?2",
            rusqlite::params![json, id],
        )
        .unwrap();
    };

    // An inactive device's padded entry cannot misroute anything.
    Store::new(&conn).deactivate_kds_device(&bar).unwrap();
    set_stations(&bar, r#"["grill "]"#);
    assert_eq!(
        resolve_targets(&conn, "pos-main", &order_id).unwrap(),
        vec![grill.clone()],
        "inactive padded device does not block this order"
    );
    conn.execute(
        "UPDATE kds_devices SET is_active = 1 WHERE id = ?1",
        rusqlite::params![bar],
    )
    .unwrap();

    set_stations(&bar, r#"[" cocktail"]"#);
    assert_eq!(
        resolve_targets(&conn, "pos-main", &order_id).unwrap(),
        vec![grill.clone()],
        "an unrelated padded station entry does not block this order"
    );

    set_stations(&grill, r#"["grill "]"#);
    let err = resolve_targets(&conn, "pos-main", &order_id).unwrap_err();
    assert!(
        matches!(
            err,
            KitchenError::Validation {
                field: "station_ids",
                ..
            }
        ),
        "stored padded device station bearing on a line must refuse by field: {err:?}"
    );

    let grill_two = Store::new(&conn)
        .register_kds_device(kasirmu_core::kds::RegisterKdsDeviceInput {
            name: "Grill display 2".into(),
            restaurant_pos_id: "pos-main".into(),
            station_ids: vec!["grill".into()],
        })
        .unwrap()
        .id;
    let err = resolve_targets(&conn, "pos-main", &order_id).unwrap_err();
    assert!(
        matches!(
            err,
            KitchenError::Validation {
                field: "station_ids",
                ..
            }
        ),
        "another exact claimer does not cure the bound display missing its ticket: {err:?}"
    );

    set_stations(&grill, r#"["grill ", "grill"]"#);
    let targets = resolve_targets(&conn, "pos-main", &order_id).unwrap();
    assert_eq!(
        targets.len(),
        2,
        "exact entry beside padded routes: {targets:?}"
    );
    assert!(targets.contains(&grill) && targets.contains(&grill_two));
    assert!(!targets.contains(&bar));

    // The bearing station may come from a winning rule, not only
    // the zone default.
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
    set_stations(&bar, r#"["bar "]"#);
    let err = resolve_targets(&conn, "pos-main", &order_id).unwrap_err();
    assert!(
        matches!(
            err,
            KitchenError::Validation {
                field: "station_ids",
                ..
            }
        ),
        "padded device station for the rule-supplied station must refuse: {err:?}"
    );

    set_stations(&bar, r#"["bar"]"#);
    assert_eq!(
        resolve_targets(&conn, "pos-main", &order_id).unwrap(),
        vec![bar],
        "the corrected stored device receives its station ticket"
    );
}

#[test]
fn stored_inexact_product_kitchen_zone_refuses_at_resolve_instead_of_broadcast() {
    // Third station source, twin of the stored rule-station and
    // device-station gates: when no rule wins a line, the product
    // `kitchen_zone` is the station, matched verbatim against
    // device `station_ids`. A stored padded zone (" grill ") claims
    // no device, so the unclaimed-station catch-all broadcasts the
    // ticket to every display instead of the grill alone; a
    // whitespace-only zone does the same. Resolution must refuse by
    // field when the inexact zone actually bears on a line. An
    // empty zone is the legitimate unzoned spelling the fanout and
    // queue doors already honour (no station, so only broadcast
    // devices receive the line — here none), and a winning rule
    // makes the zone not bear at all.
    let (conn, order_id, grill, bar) = routed_conn();
    let set_zone = |zone: &str| {
        conn.execute(
            "UPDATE products SET kitchen_zone = ?1 WHERE sku = 'BURGER'",
            rusqlite::params![zone],
        )
        .unwrap();
    };

    for zone in [" grill ", "   "] {
        set_zone(zone);
        let err = resolve_targets(&conn, "pos-main", &order_id).unwrap_err();
        assert!(
            matches!(
                err,
                KitchenError::Validation {
                    field: "kitchen_zone",
                    ..
                }
            ),
            "stored inexact kitchen_zone {zone:?} bearing on a line must refuse by field: {err:?}"
        );
    }

    set_zone("");
    assert!(
        resolve_targets(&conn, "pos-main", &order_id)
            .unwrap()
            .is_empty(),
        "empty zone is unzoned: no station-bound device is claimed and nothing broadcasts"
    );

    set_zone(" grill ");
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
        "a winning rule supplies the station, so the padded zone does not bear"
    );

    save_rules(&conn, "pos-main", &[]).unwrap();
    set_zone("grill");
    assert_eq!(
        resolve_targets(&conn, "pos-main", &order_id).unwrap(),
        vec![grill],
        "the corrected stored zone routes to its station alone"
    );
}

#[test]
fn stored_inexact_product_category_refuses_at_resolve_instead_of_zone_fallback() {
    // Fact-side twin of the stored padded category-matcher gate:
    // the rule matcher is exact ("cat-food" -> bar) but the stored
    // product `category_id` is padded (" cat-food "), so the
    // category rule never matches verbatim and the line silently
    // falls back to the kitchen_zone station — the bar never sees
    // the ticket and the grill cooks it. Resolution must refuse by
    // field when the inexact category actually bears: an active
    // category rule names its trimmed spelling and would win (or
    // tie-break against) the line if the category were exact. An
    // inactive or unrelated category rule, and a category rule
    // outranked by a winning SKU rule, do not bear.
    let (conn, order_id, grill, bar) = routed_conn();
    let category_rule = |matcher_value: &str, is_active: bool| KdsRoutingRuleInput {
        priority: 1,
        matcher: KdsRuleMatcher::Category,
        matcher_value: matcher_value.into(),
        target_station: "bar".into(),
        is_active,
    };
    let set_category = |category_id: &str| {
        conn.execute(
            "INSERT OR IGNORE INTO categories (id, name, colour, icon, created_at, updated_at) VALUES (?1, ?1, '#06b6d4', '', '2026-08-09T12:00:00.000Z', '2026-08-09T12:00:00.000Z')",
            rusqlite::params![category_id],
        )
        .unwrap();
        conn.execute(
            "UPDATE products SET category_id = ?1 WHERE sku = 'BURGER'",
            rusqlite::params![category_id],
        )
        .unwrap();
    };

    save_rules(&conn, "pos-main", &[category_rule("cat-food", true)]).unwrap();
    assert_eq!(
        resolve_targets(&conn, "pos-main", &order_id).unwrap(),
        vec![bar.clone()],
        "exact category routes by the category rule"
    );

    for category_id in [" cat-food ", "\tcat-food\n"] {
        set_category(category_id);
        let err = resolve_targets(&conn, "pos-main", &order_id).unwrap_err();
        assert!(
            matches!(
                err,
                KitchenError::Validation {
                    field: "category_id",
                    ..
                }
            ),
            "stored inexact category_id {category_id:?} bearing on a line must refuse by field: {err:?}"
        );
    }

    save_rules(
        &conn,
        "pos-main",
        &[
            category_rule("cat-food", false),
            category_rule("cat-drinks", true),
        ],
    )
    .unwrap();
    assert_eq!(
        resolve_targets(&conn, "pos-main", &order_id).unwrap(),
        vec![grill.clone()],
        "an inactive category rule does not bear, so the zone routes"
    );

    save_rules(
        &conn,
        "pos-main",
        &[
            KdsRoutingRuleInput {
                priority: 0,
                matcher: KdsRuleMatcher::Sku,
                matcher_value: "BURGER".into(),
                target_station: "grill".into(),
                is_active: true,
            },
            category_rule("cat-food", true),
        ],
    )
    .unwrap();
    assert_eq!(
        resolve_targets(&conn, "pos-main", &order_id).unwrap(),
        vec![grill],
        "a category rule outranked by the winning SKU rule does not bear"
    );

    set_category("cat-food");
    save_rules(&conn, "pos-main", &[category_rule("cat-food", true)]).unwrap();
    assert_eq!(
        resolve_targets(&conn, "pos-main", &order_id).unwrap(),
        vec![bar],
        "the corrected stored category routes by its rule again"
    );
}

#[test]
fn stored_edge_control_spellings_refuse_at_resolve_instead_of_misrouting() {
    // Edge-control twin of the padded-spelling gates above: the
    // bearing comparisons trimmed whitespace only, so a stored
    // spelling carrying a control character at its edge (ESC
    // suffix/prefix, not whitespace) was never recognised as
    // bearing on the line. A product category "cat-food<ESC>"
    // silently missed the exact category rule and fell back to
    // the zone, a rule matcher "cat-food<ESC>" never matched the
    // exact category, and a device station "grill<ESC>" claimed
    // nothing so the ticket broadcast through the catch-all.
    // Resolution must refuse by field for each; an interior
    // control names a different spelling altogether (not a
    // near-miss of the rule), and an unrelated edge-control
    // device entry cannot misroute this order, so both stay
    // legitimate.
    let (conn, order_id, grill, bar) = routed_conn();
    let set_category = |category_id: &str| {
        conn.execute(
            "INSERT OR IGNORE INTO categories (id, name, colour, icon, created_at, updated_at) VALUES (?1, ?1, '#06b6d4', '', '2026-08-09T12:00:00.000Z', '2026-08-09T12:00:00.000Z')",
            rusqlite::params![category_id],
        )
        .unwrap();
        conn.execute(
            "UPDATE products SET category_id = ?1 WHERE sku = 'BURGER'",
            rusqlite::params![category_id],
        )
        .unwrap();
    };
    save_rules(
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

    set_category("cat-food\u{1b}");
    let err = resolve_targets(&conn, "pos-main", &order_id).unwrap_err();
    assert!(
        matches!(
            err,
            KitchenError::Validation {
                field: "category_id",
                ..
            }
        ),
        "stored edge-control category_id bearing on a line must refuse by field: {err:?}"
    );

    set_category("cat-\u{1b}food");
    assert_eq!(
        resolve_targets(&conn, "pos-main", &order_id).unwrap(),
        vec![grill.clone()],
        "an interior control names a different category, so the zone routes"
    );

    set_category("cat-food");
    save_rules(&conn, "pos-main", &[]).unwrap();
    conn.execute(
        "INSERT INTO kds_routing_rules \
         (id, restaurant_pos_id, priority, matcher_kind, matcher_value, \
          target_station, is_active, created_at, updated_at) \
         VALUES ('rule-edge-control', 'pos-main', 1, 'category', ?1, \
                 'bar', 1, '2026-08-09T12:00:00.000Z', '2026-08-09T12:00:00.000Z')",
        rusqlite::params!["cat-food\u{1b}"],
    )
    .unwrap();
    let err = resolve_targets(&conn, "pos-main", &order_id).unwrap_err();
    assert!(
        matches!(
            err,
            KitchenError::Validation {
                field: "matcher_value",
                ..
            }
        ),
        "stored edge-control matcher bearing on a line must refuse by field: {err:?}"
    );

    conn.execute(
        "UPDATE kds_routing_rules SET matcher_kind = 'sku', matcher_value = ?1 \
         WHERE id = 'rule-edge-control'",
        rusqlite::params!["\u{1b}BURGER"],
    )
    .unwrap();
    let err = resolve_targets(&conn, "pos-main", &order_id).unwrap_err();
    assert!(
        matches!(
            err,
            KitchenError::Validation {
                field: "matcher_value",
                ..
            }
        ),
        "stored edge-control SKU matcher bearing on a line must refuse by field: {err:?}"
    );

    conn.execute("DELETE FROM kds_routing_rules", []).unwrap();
    conn.execute(
        "UPDATE kds_devices SET station_ids = ?1 WHERE id = ?2",
        rusqlite::params![r#"["grill\u001b"]"#, grill],
    )
    .unwrap();
    let err = resolve_targets(&conn, "pos-main", &order_id).unwrap_err();
    assert!(
        matches!(
            err,
            KitchenError::Validation {
                field: "station_ids",
                ..
            }
        ),
        "stored edge-control device station bearing on a line must refuse by field: {err:?}"
    );

    conn.execute(
        "UPDATE kds_devices SET station_ids = '[\"grill\"]' WHERE id = ?1",
        rusqlite::params![grill],
    )
    .unwrap();
    conn.execute(
        "UPDATE kds_devices SET station_ids = ?1 WHERE id = ?2",
        rusqlite::params![r#"["cocktail\u001b"]"#, bar],
    )
    .unwrap();
    assert_eq!(
        resolve_targets(&conn, "pos-main", &order_id).unwrap(),
        vec![grill],
        "an unrelated edge-control station entry does not block this order"
    );
}

#[test]
fn stored_inexact_line_sku_refuses_at_resolve_instead_of_misrouting() {
    // Fact-side twin of the stored inexact category gate, for the
    // other matcher fact source: the SKU rule is exact
    // ("BURGER" -> bar) but the stored line SKU is padded or
    // edge-control-bearing, so the rule never matches verbatim and
    // the line silently falls back to the zone station (or, when
    // the catalog lookup keyed by the inexact spelling also
    // misses, to nobody) — the bar never sees the ticket.
    // Resolution must refuse by field when an active SKU rule
    // names the line SKU's bearing core. An inactive, unrelated
    // or Tag rule does not bear, and an interior control names a
    // different SKU altogether.
    let (conn, order_id, grill, bar) = routed_conn();
    let rule =
        |matcher: KdsRuleMatcher, matcher_value: &str, is_active: bool| KdsRoutingRuleInput {
            priority: 1,
            matcher,
            matcher_value: matcher_value.into(),
            target_station: "bar".into(),
            is_active,
        };
    let set_sku = |sku: &str| {
        conn.execute(
            "UPDATE kds_line_items SET sku = ?1 WHERE kds_order_id = ?2",
            rusqlite::params![sku, order_id],
        )
        .unwrap();
    };
    // A catalog row stored under the padded spelling, so the zone
    // fallback still routes when no SKU rule bears on the line.
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, category_id, kitchen_zone, created_at, updated_at) VALUES ('BURGER-PADDED', ' BURGER ', 'Burger', 500, 'USD', 'cat-food', 'grill', '2026-08-09T12:00:00.000Z', '2026-08-09T12:00:00.000Z')",
        [],
    )
    .unwrap();

    save_rules(
        &conn,
        "pos-main",
        &[rule(KdsRuleMatcher::Sku, "BURGER", true)],
    )
    .unwrap();
    assert_eq!(
        resolve_targets(&conn, "pos-main", &order_id).unwrap(),
        vec![bar.clone()],
        "exact line SKU routes by the SKU rule"
    );

    for sku in [" BURGER ", "\tBURGER\n", "BURGER\u{1b}", "\u{1b}BURGER"] {
        set_sku(sku);
        let err = resolve_targets(&conn, "pos-main", &order_id).unwrap_err();
        assert!(
            matches!(err, KitchenError::Validation { field: "sku", .. }),
            "stored inexact line sku {sku:?} bearing on a rule must refuse by field: {err:?}"
        );
    }

    set_sku(" BURGER ");
    for (rules, why) in [
        (
            vec![rule(KdsRuleMatcher::Sku, "BURGER", false)],
            "an inactive SKU rule does not bear, so the zone routes",
        ),
        (
            vec![rule(KdsRuleMatcher::Tag, "BURGER", true)],
            "a Tag rule never matches, so it does not bear",
        ),
        (
            vec![rule(KdsRuleMatcher::Sku, "FRIES", true)],
            "an unrelated SKU rule does not bear, so the zone routes",
        ),
    ] {
        save_rules(&conn, "pos-main", &rules).unwrap();
        assert_eq!(
            resolve_targets(&conn, "pos-main", &order_id).unwrap(),
            vec![grill.clone()],
            "{why}"
        );
    }

    save_rules(
        &conn,
        "pos-main",
        &[rule(KdsRuleMatcher::Sku, "BURGER", true)],
    )
    .unwrap();
    set_sku("BUR\u{1b}GER");
    assert!(
        resolve_targets(&conn, "pos-main", &order_id)
            .unwrap()
            .is_empty(),
        "an interior control names a different SKU, so no rule bears on it"
    );

    set_sku("BURGER");
    assert_eq!(
        resolve_targets(&conn, "pos-main", &order_id).unwrap(),
        vec![bar],
        "the corrected stored line SKU routes by its rule again"
    );
}

#[test]
fn terminal_ticket_resolves_to_no_devices() {
    // Twin of the chit auto-print terminal skip: resolution names the
    // devices that should RECEIVE the order and the caller pushes to
    // them, so a served or cancelled ticket resolving to its station
    // would re-fire food already served (or never to be cooked) on
    // every replay. Active states keep routing.
    let (conn, order_id, grill, _bar) = routed_conn();
    let set_status = |status: &str| {
        conn.execute(
            "UPDATE kds_orders SET status = ?1 WHERE id = ?2",
            rusqlite::params![status, order_id],
        )
        .unwrap();
    };
    for active in ["pending", "preparing", "ready"] {
        set_status(active);
        assert_eq!(
            resolve_targets(&conn, "pos-main", &order_id).unwrap(),
            vec![grill.clone()],
            "{active} ticket still routes to its station"
        );
    }
    for terminal in ["served", "cancelled"] {
        set_status(terminal);
        assert!(
            resolve_targets(&conn, "pos-main", &order_id)
                .unwrap()
                .is_empty(),
            "{terminal} ticket must resolve to no devices"
        );
    }
}

#[test]
fn terminal_lines_do_not_refire_their_station() {
    // Line-level twin of the terminal-ticket skip: line bumps do not
    // derive the order status, so a ticket can stay pending/preparing
    // while some (or all) of its lines are already served or
    // cancelled. Resolution names the devices the caller pushes to,
    // so routing by a done line re-fires food already served (or
    // never to be cooked) at that station on every replay, and a
    // ticket whose lines are all done must reach nobody — not even
    // a broadcast display, which the pure router adds unconditionally.
    let (conn, order_id, grill, bar) = routed_conn();
    let store = Store::new(&conn);
    conn.execute(
        "INSERT INTO products (id, sku, name, price_minor, currency, category_id, kitchen_zone, created_at, updated_at) VALUES ('FRIES', 'FRIES', 'Fries', 300, 'USD', 'cat-food', 'bar', '2026-08-09T12:00:00.000Z', '2026-08-09T12:00:00.000Z')",
        [],
    )
    .unwrap();
    store
        .create_kds_line_items(
            &order_id,
            &[kasirmu_core::CreateKdsLineItemInput {
                sku: "FRIES".into(),
                display_name: "Fries".into(),
                qty: 1,
                course: None,
                modifiers: Vec::new(),
            }],
        )
        .unwrap();
    let broadcast = store
        .register_kds_device(kasirmu_core::kds::RegisterKdsDeviceInput {
            name: "Expo screen".into(),
            restaurant_pos_id: "pos-main".into(),
            station_ids: Vec::new(),
        })
        .unwrap()
        .id;
    let set_line_status = |sku: &str, status: &str| {
        conn.execute(
            "UPDATE kds_line_items SET item_status = ?1 WHERE kds_order_id = ?2 AND sku = ?3",
            rusqlite::params![status, order_id, sku],
        )
        .unwrap();
    };

    // Mixed ticket: the grill line is done, the bar line still cooks.
    // Only the bar station (plus the broadcast display) is pushed to.
    for done in ["served", "cancelled"] {
        set_line_status("BURGER", done);
        let mut expected = vec![bar.clone(), broadcast.clone()];
        expected.sort();
        assert_eq!(
            resolve_targets(&conn, "pos-main", &order_id).unwrap(),
            expected,
            "{done} grill line must not re-fire the grill station"
        );
    }

    // Active line states keep routing to their station.
    for active in ["pending", "preparing", "ready"] {
        set_line_status("BURGER", active);
        let mut expected = vec![grill.clone(), bar.clone(), broadcast.clone()];
        expected.sort();
        assert_eq!(
            resolve_targets(&conn, "pos-main", &order_id).unwrap(),
            expected,
            "{active} grill line still routes to the grill station"
        );
    }

    // Every line done while the order itself was never bumped:
    // nobody receives the ticket, broadcast included.
    set_line_status("BURGER", "served");
    set_line_status("FRIES", "cancelled");
    assert!(
        resolve_targets(&conn, "pos-main", &order_id)
            .unwrap()
            .is_empty(),
        "all-terminal lines resolve to no devices, broadcast included"
    );
}

#[test]
fn legacy_ticket_without_lines_still_reaches_broadcast_display() {
    // Mutation pin: dropping the `had_lines` guard on the
    // all-terminal-lines early return survived — a legacy
    // summary-only ticket (created without structured line items)
    // has no active lines either, so it resolved to nobody and the
    // expo/broadcast display never received a paid order that only
    // exists as a summary. No lines is not all-lines-done: the
    // ticket keeps its broadcast-only resolution, and station
    // devices still do not claim a ticket naming no station.
    let (conn, order_id, _grill, _bar) = routed_conn();
    conn.execute(
        "DELETE FROM kds_line_items WHERE kds_order_id = ?1",
        rusqlite::params![order_id],
    )
    .unwrap();
    assert!(
        resolve_targets(&conn, "pos-main", &order_id)
            .unwrap()
            .is_empty(),
        "station devices do not claim a ticket with no lines"
    );

    let broadcast = Store::new(&conn)
        .register_kds_device(kasirmu_core::kds::RegisterKdsDeviceInput {
            name: "Expo screen".into(),
            restaurant_pos_id: "pos-main".into(),
            station_ids: Vec::new(),
        })
        .unwrap()
        .id;
    assert_eq!(
        resolve_targets(&conn, "pos-main", &order_id).unwrap(),
        vec![broadcast],
        "summary-only ticket still reaches the broadcast display"
    );
}

#[test]
fn invisible_only_rule_identities_and_inexact_resolve_scope_refuse() {
    // Twin of the padded-spelling save gate and the create-from-sale
    // store stamp: a zero-width spelling is neither whitespace nor
    // control, so the exact gate let it through. An invisible-only
    // matcher never matches a line, an invisible-only station
    // matches no device (the unclaimed-station catch-all then
    // broadcasts the ticket to every display), and an
    // invisible-only scope saves rules under a restaurant no
    // session names — all while the save reports success. The
    // resolve door had no scope gate at all: a blank, padded,
    // control-bearing or invisible-only scope matched no devices
    // or rules and answered an empty target list, so the caller
    // pushed the paid ticket to nobody without any error. Both
    // doors must refuse by field; the exact scope still resolves.
    let (conn, order_id, grill, _bar) = routed_conn();
    let rule = |value: &str, station: &str| KdsRoutingRuleInput {
        priority: 1,
        matcher: KdsRuleMatcher::Sku,
        matcher_value: value.into(),
        target_station: station.into(),
        is_active: true,
    };
    let saved = save_rules(&conn, "pos-main", &[rule("BURGER", "grill")]).unwrap();

    for (scope, rules, field) in [
        ("pos-main", vec![rule("\u{200b}", "grill")], "matcher_value"),
        (
            "pos-main",
            vec![rule("BURGER", "\u{feff}")],
            "target_station",
        ),
        (
            "\u{200b}",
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
            "invisible-only {field} must refuse by field: {err:?}"
        );
        assert_eq!(
            list_rules(&conn, "pos-main").unwrap(),
            saved,
            "refused save preserves the previous rule set"
        );
    }

    for scope in ["", " pos-main", "pos-main\u{1b}", "\u{200b}"] {
        let err = resolve_targets(&conn, scope, &order_id).unwrap_err();
        assert!(
            matches!(
                err,
                KitchenError::Validation {
                    field: "restaurant_pos_id",
                    ..
                }
            ),
            "inexact resolve scope {scope:?} must refuse by field: {err:?}"
        );
    }
    assert_eq!(
        resolve_targets(&conn, "pos-main", &order_id).unwrap(),
        vec![grill],
        "exact scope still resolves to the grill device"
    );
}

#[test]
fn invisible_edged_routing_identities_refuse_at_save_and_resolve() {
    // Twin of the invisible-only gate: a zero-width character at the
    // EDGE of an otherwise visible identity is neither whitespace
    // nor control, so the exact gate and the blank-identity
    // supplement both let it through. It still matches nothing
    // verbatim downstream: an invisible-edged scope resolves to no
    // devices (paid ticket pushed to nobody), an invisible-edged
    // matcher or fact (line SKU / product category) never matches
    // its rule (silent zone fallback), and an invisible-edged
    // station from any source (rule target, product kitchen_zone,
    // device claim) is unclaimed, so the catch-all broadcasts the
    // ticket to every display instead of the named station. Both
    // doors must refuse by field; interior spellings are untouched.
    let (conn, order_id, grill, bar) = routed_conn();
    let rule = |value: &str, station: &str| KdsRoutingRuleInput {
        priority: 1,
        matcher: KdsRuleMatcher::Sku,
        matcher_value: value.into(),
        target_station: station.into(),
        is_active: true,
    };
    let saved = save_rules(&conn, "pos-main", &[rule("BURGER", "grill")]).unwrap();

    for (scope, rules, field) in [
        (
            "pos-main",
            vec![rule("\u{200b}BURGER", "grill")],
            "matcher_value",
        ),
        (
            "pos-main",
            vec![rule("BURGER", "\u{200b}grill")],
            "target_station",
        ),
        (
            "pos-main",
            vec![rule("BURGER", "grill\u{feff}")],
            "target_station",
        ),
        (
            "\u{200b}pos-main",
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
            "invisible-edged {field} must refuse at save by field: {err:?}"
        );
        assert_eq!(
            list_rules(&conn, "pos-main").unwrap(),
            saved,
            "refused save preserves the previous rule set"
        );
    }

    let err = resolve_targets(&conn, "\u{200b}pos-main", &order_id).unwrap_err();
    assert!(
        matches!(
            err,
            KitchenError::Validation {
                field: "restaurant_pos_id",
                ..
            }
        ),
        "invisible-edged resolve scope must refuse by field: {err:?}"
    );

    // Stored spellings, written past the save door: clear the set,
    // then plant each inexact identity where resolution reads it.
    save_rules(&conn, "pos-main", &[]).unwrap();
    let insert = |id: &str, kind: &str, value: &str, station: &str| {
        conn.execute(
            "INSERT INTO kds_routing_rules \
             (id, restaurant_pos_id, priority, matcher_kind, matcher_value, \
              target_station, is_active, created_at, updated_at) \
             VALUES (?1, 'pos-main', 1, ?2, ?3, ?4, 1, \
                     '2026-08-09T12:00:00.000Z', '2026-08-09T12:00:00.000Z')",
            rusqlite::params![id, kind, value, station],
        )
        .unwrap();
    };
    let refuse_field = |field: &'static str| {
        let err = resolve_targets(&conn, "pos-main", &order_id).unwrap_err();
        assert!(
            matches!(
                err,
                KitchenError::Validation { field: f, .. } if f == field
            ),
            "stored invisible-edged {field} bearing on a line must refuse by field: {err:?}"
        );
    };

    insert("rule-invisible-matcher", "sku", "\u{200b}BURGER", "bar");
    refuse_field("matcher_value");
    conn.execute("DELETE FROM kds_routing_rules", []).unwrap();

    insert("rule-invisible-station", "sku", "BURGER", "\u{200b}bar");
    refuse_field("target_station");
    conn.execute("DELETE FROM kds_routing_rules", []).unwrap();

    for zone in ["\u{200b}grill", "\u{200b}"] {
        conn.execute(
            "UPDATE products SET kitchen_zone = ?1 WHERE sku = 'BURGER'",
            rusqlite::params![zone],
        )
        .unwrap();
        refuse_field("kitchen_zone");
    }
    conn.execute(
        "UPDATE products SET kitchen_zone = 'grill' WHERE sku = 'BURGER'",
        [],
    )
    .unwrap();

    conn.execute(
        "UPDATE kds_devices SET station_ids = ?1 WHERE id = ?2",
        rusqlite::params!["[\"\u{200b}grill\"]", grill],
    )
    .unwrap();
    refuse_field("station_ids");
    conn.execute(
        "UPDATE kds_devices SET station_ids = '[\"grill\"]' WHERE id = ?1",
        rusqlite::params![grill],
    )
    .unwrap();

    insert("rule-burger-bar", "sku", "BURGER", "bar");
    conn.execute(
        "UPDATE kds_line_items SET sku = '\u{200b}BURGER' WHERE kds_order_id = ?1",
        rusqlite::params![order_id],
    )
    .unwrap();
    refuse_field("sku");
    conn.execute(
        "UPDATE kds_line_items SET sku = 'BURGER' WHERE kds_order_id = ?1",
        rusqlite::params![order_id],
    )
    .unwrap();
    conn.execute("DELETE FROM kds_routing_rules", []).unwrap();

    insert("rule-cat-bar", "category", "cat-food", "bar");
    conn.execute(
        "INSERT OR IGNORE INTO categories (id, name, colour, icon, created_at, updated_at) VALUES (?1, ?1, '#06b6d4', '', '2026-08-09T12:00:00.000Z', '2026-08-09T12:00:00.000Z')",
        rusqlite::params!["\u{200b}cat-food"],
    )
    .unwrap();
    conn.execute(
        "UPDATE products SET category_id = ?1 WHERE sku = 'BURGER'",
        rusqlite::params!["\u{200b}cat-food"],
    )
    .unwrap();
    refuse_field("category_id");
    conn.execute(
        "UPDATE products SET category_id = 'cat-food' WHERE sku = 'BURGER'",
        [],
    )
    .unwrap();
    conn.execute("DELETE FROM kds_routing_rules", []).unwrap();

    assert_eq!(
        resolve_targets(&conn, "pos-main", &order_id).unwrap(),
        vec![grill],
        "exact spellings still route to the grill device alone, not the bar ({bar})"
    );
}
