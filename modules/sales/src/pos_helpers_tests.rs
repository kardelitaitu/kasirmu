//! Sibling unit tests for `pos_helpers.rs` (no tests in production files).
//!
//! These pin the pure helpers that moved from `kasirmu-bridge` in the
//! bridge ceiling bank; the bridge's own POS tests keep pinning the
//! doors and wrappers end to end.

use super::*;

fn split(method: &str) -> PaymentSplitArg {
    PaymentSplitArg {
        method: method.into(),
        amount_minor: 100,
        gateway_reference: None,
        gateway_status: None,
        gateway_response: None,
        idempotency_key: None,
    }
}

fn usd() -> Currency {
    "USD".parse().unwrap()
}

#[test]
fn payment_kind_stamp_marks_only_non_empty_splits() {
    // ADR-73 D1: any supplied split (even one leg) stamps the marker;
    // None/empty is a single tender stamped with the lowercased header.
    assert_eq!(
        PaymentKind::stamped_method::<PaymentSplitArg>("CASH", None),
        "cash"
    );
    assert_eq!(
        PaymentKind::stamped_method::<PaymentSplitArg>("Card", Some(&[])),
        "card"
    );
    assert_eq!(
        PaymentKind::stamped_method("cash", Some(&[split("cash")])),
        PaymentKind::SPLIT_MARKER
    );
    assert_eq!(PaymentKind::Single.wire_method("qris"), "qris");
    assert_eq!(PaymentKind::Split.wire_method("qris"), "split");
}

#[test]
fn runtime_stock_targets_dedupe_in_route_order_and_skip_other_routes() {
    let plan = serde_json::json!({"routes": [
        {"source_instance_id": "pos-main", "from_port_id": "stock-out",
         "to_port_id": "stock-in", "relationship_type": "stock-routing",
         "target_instance_id": "wh-b"},
        {"source_instance_id": "pos-main", "from_port_id": "operation-out",
         "to_port_id": "operation-in", "relationship_type": "generic",
         "target_node_kind": "warehouse", "target_instance_id": "wh-a"},
        // Duplicate of the first target: allocation order names it once.
        {"source_instance_id": "pos-main", "from_port_id": "stock-out",
         "to_port_id": "stock-in", "relationship_type": "stock-routing",
         "target_instance_id": "wh-b"},
        // A restaurant operation feed is not a stock route.
        {"source_instance_id": "pos-main", "from_port_id": "operation-out",
         "to_port_id": "operation-in", "relationship_type": "generic",
         "target_node_kind": "kds", "target_instance_id": "kds-1"},
        // Another source instance's route is not this POS's warehouse.
        {"source_instance_id": "other-pos", "from_port_id": "stock-out",
         "to_port_id": "stock-in", "relationship_type": "stock-routing",
         "target_instance_id": "wh-c"},
    ]});
    assert_eq!(
        runtime_stock_target_instances(&plan, "pos-main"),
        vec!["wh-b".to_string(), "wh-a".to_string()],
        "route order is allocation priority, duplicates named once"
    );
    assert!(runtime_stock_target_instances(&plan, "unknown-pos").is_empty());
    assert!(runtime_stock_target_instances(&serde_json::json!({}), "pos-main").is_empty());
}

#[test]
fn resolve_runtime_stock_targets_missing_and_corrupt_plans() {
    let conn = kasirmu_core::migrations::fresh_db();
    assert_eq!(
        resolve_runtime_stock_targets(&conn, "store-1", "pos-main").unwrap(),
        Vec::<String>::new(),
        "a missing plan routes nowhere"
    );
    assert_eq!(
        resolve_runtime_stock_target(&conn, "store-1", "pos-main").unwrap(),
        None
    );
    let key = format!("{TOPOLOGY_RUNTIME_SETTING_KEY}/store-1");
    kasirmu_core::Settings::set(&conn, &key, "{not json").unwrap();
    let fault = resolve_runtime_stock_targets(&conn, "store-1", "pos-main");
    assert!(
        matches!(&fault, Err(PosHelperError::Internal(msg))
            if msg.contains("parse topology runtime plan")),
        "a corrupt plan faults Internal naming the parse: {fault:?}"
    );
}

#[test]
fn resolve_runtime_stock_targets_refuses_garbled_store_or_source_identity() {
    // Twin of the kitchen runtime-plan seat: a blank or padded
    // `store_id` names no store, so the settings lookup misses and
    // the empty target list reads as the legacy no-routing path --
    // stock then deducts locally instead of from the warehouse the
    // store's plan routes to. A garbled `source_instance_id` is the
    // same silent downgrade one seat later: no route's verbatim
    // source match fires, so a routed store again deducts locally.
    // Both must refuse, naming the field, even with a real plan
    // stored for the canonical identities.
    let conn = kasirmu_core::migrations::fresh_db();
    let key = format!("{TOPOLOGY_RUNTIME_SETTING_KEY}/store-1");
    kasirmu_core::Settings::set(
        &conn,
        &key,
        r#"{"routes":[{"source_instance_id":"pos-main","from_port_id":"stock-out","to_port_id":"stock-in","relationship_type":"stock-routing","target_instance_id":"wh-a"}]}"#,
    )
    .unwrap();
    assert_eq!(
        resolve_runtime_stock_targets(&conn, "store-1", "pos-main").unwrap(),
        vec!["wh-a".to_string()],
        "canonical identities still resolve the routed warehouse"
    );
    for store_id in ["", "  ", " store-1", "store-1 "] {
        let fault = resolve_runtime_stock_targets(&conn, store_id, "pos-main");
        assert!(
            matches!(&fault, Err(PosHelperError::Invalid(msg)) if msg.contains("store_id")),
            "store_id {store_id:?} must refuse naming the field: {fault:?}"
        );
    }
    for source in ["", "  ", " pos-main", "pos-main "] {
        let fault = resolve_runtime_stock_targets(&conn, "store-1", source);
        assert!(
            matches!(&fault, Err(PosHelperError::Invalid(msg)) if msg.contains("source_instance_id")),
            "source_instance_id {source:?} must refuse naming the field: {fault:?}"
        );
    }
}

#[test]
fn checkout_discount_percent_clamps_instead_of_truncating() {
    assert_eq!(checkout_discount_percent(300), 100);
    assert_eq!(checkout_discount_percent(256), 100, "256 must not become 0");
    assert_eq!(checkout_discount_percent(100), 100);
    assert_eq!(checkout_discount_percent(42), 42);
    assert_eq!(checkout_discount_percent(0), 0);
    assert_eq!(checkout_discount_percent(-25), 0);
}

#[test]
fn stamp_attempt_split_keys_indexes_per_split_and_no_attempt_is_no_guard() {
    let mut splits = vec![split("cash"), split("card")];
    stamp_attempt_split_keys(Some("att-1"), &mut splits);
    assert_eq!(splits[0].idempotency_key.as_deref(), Some("att-1:0"));
    assert_eq!(splits[1].idempotency_key.as_deref(), Some("att-1:1"));

    let mut legacy = vec![split("cash")];
    stamp_attempt_split_keys(None, &mut legacy);
    assert_eq!(legacy[0].idempotency_key, None);
}

#[test]
fn stamp_tender_states_defaults_and_preserves_explicit() {
    let mut explicit = split("card");
    explicit.gateway_status = Some("settled".into());
    let mut splits = vec![split("cash"), split("card"), split("credit"), explicit];
    stamp_tender_states(&mut splits);
    let states: Vec<Option<&str>> = splits.iter().map(|s| s.gateway_status.as_deref()).collect();
    assert_eq!(
        states,
        vec![
            Some("settled"),     // cash settles at record time
            Some("unconfirmed"), // uncorroborated electronic tender
            Some("pending"),     // deferred tender
            Some("settled"),     // explicit state preserved
        ]
    );
}

#[test]
fn stamp_tender_states_blank_fields_are_absent_not_explicit() {
    // A blank optional tender field is not an explicit state: the
    // payments CHECK admits only the ADR-64 vocabulary or NULL, so a
    // preserved "" rolls the whole settlement transaction back, and a
    // blank gateway reference/response is no corroboration -- counting
    // it records an uncorroborated electronic tender "confirmed".
    let mut cash = split("cash");
    cash.gateway_status = Some(String::default());
    let mut card_blank_ref = split("card");
    card_blank_ref.gateway_status = Some("  ".into());
    card_blank_ref.gateway_reference = Some(String::default());
    card_blank_ref.gateway_response = Some(" ".into());
    let mut card_real_ref = split("card");
    card_real_ref.gateway_reference = Some("gw-123".into());
    let mut explicit_failed = split("card");
    explicit_failed.gateway_status = Some("failed".into());
    let mut splits = vec![cash, card_blank_ref, card_real_ref, explicit_failed];
    stamp_tender_states(&mut splits);
    let states: Vec<Option<&str>> = splits.iter().map(|s| s.gateway_status.as_deref()).collect();
    assert_eq!(
        states,
        vec![
            Some("settled"),     // blank status derives like an absent one
            Some("unconfirmed"), // blank reference/response corroborate nothing
            Some("confirmed"),   // a real reference still corroborates
            Some("failed"),      // an explicit state is never re-derived
        ]
    );
    assert_eq!(splits[1].gateway_reference, None);
    assert_eq!(splits[1].gateway_response, None);
    assert_eq!(splits[2].gateway_reference.as_deref(), Some("gw-123"));
}

#[test]
fn cart_total_minor_for_plugins_refuses_an_unpriceable_cart() {
    // A persisted qty-0 line is the reachable unpriceable shape:
    // `CartLine::new` asserts qty > 0, `Deserialize` does not.
    let persisted = r#"{
        "id": "018f7c1e-0000-7000-8000-000000000000",
        "currency": "USD",
        "lines": [{
            "id": "018f7c1e-0000-7000-8000-000000000001",
            "sku": "SKU-1",
            "qty": 0,
            "unit_price": { "minor_units": 1000, "currency": "USD" }
        }]
    }"#;
    let cart: Cart = serde_json::from_str(persisted).expect("fixture parses");
    let err = cart_total_minor_for_plugins(&cart).expect_err("must refuse, not zero");
    assert!(
        matches!(&err, PosHelperError::Invalid(msg) if msg.contains("cannot be priced")),
        "the refusal names the reason: {err:?}"
    );

    let mut ok = Cart::new(usd());
    ok.add_line(kasirmu_core::CartLine::new(
        Sku::new("SKU-1"),
        2,
        Money {
            minor_units: 500,
            currency: usd(),
        },
    ))
    .unwrap();
    assert_eq!(cart_total_minor_for_plugins(&ok).unwrap(), 1000);
}

#[test]
fn wire_unit_prices_keep_the_line_currency_and_refuse_a_bad_code() {
    let eur: Currency = "EUR".parse().unwrap();
    assert_eq!(
        line_unit_price(500, Some("EUR"), usd()).unwrap().currency,
        eur,
        "the wire currency wins so the cart can reject a mismatch"
    );
    assert_eq!(
        line_unit_price(350, None, usd()).unwrap().currency,
        usd(),
        "absent currency falls back to the cart currency"
    );
    assert_eq!(
        shortfall_line_unit_price(500, Some("EUR"), usd())
            .unwrap()
            .currency,
        eur
    );
    assert_eq!(
        shortfall_line_unit_price(350, None, usd())
            .unwrap()
            .minor_units,
        350
    );
    for err in [
        line_unit_price(1, Some("NOPE!"), usd()).unwrap_err(),
        shortfall_line_unit_price(1, Some("NOPE!"), usd()).unwrap_err(),
    ] {
        assert!(
            matches!(&err, PosHelperError::Invalid(msg)
                if msg == "invalid unit price currency: NOPE!"),
            "exact refusal message: {err:?}"
        );
    }
}

#[test]
fn catalog_unit_price_variant_parent_fallback() {
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type)
             VALUES ('parent', 'PARENT', 'Parent', 1000, 'USD', 'retail');
         INSERT INTO product_variants (id, parent_sku, name, sku, price_minor, currency)
             VALUES ('var-plain', 'PARENT', 'Plain', 'PLAIN', NULL, NULL),
                    ('var-large', 'PARENT', 'Large', 'LARGE', 1500, 'USD');",
    )
    .unwrap();
    let store = Store::new(&conn);
    assert_eq!(
        catalog_unit_price(&store, "PLAIN")
            .unwrap()
            .map(|m| m.minor_units),
        Some(1000),
        "an unpriced variant inherits the parent catalog price"
    );
    assert_eq!(
        catalog_unit_price(&store, "LARGE")
            .unwrap()
            .map(|m| m.minor_units),
        Some(1500),
        "a priced variant uses its own catalog price"
    );
    assert_eq!(catalog_unit_price(&store, "GHOST").unwrap(), None);
}

#[test]
fn build_preview_cart_guards_and_discount_clamp() {
    let line = |sku: &str, qty: i64, minor: i64, cur: &str| PreviewCartLine {
        sku: sku.into(),
        qty,
        unit_price_minor: minor,
        unit_price_currency: cur.into(),
    };
    assert!(matches!(
        build_preview_cart(&[], 0),
        Err(PosHelperError::Invalid(msg)) if msg == "cannot preview an empty cart"
    ));
    assert!(matches!(
        build_preview_cart(&[line(" ", 1, 100, "USD")], 0),
        Err(PosHelperError::Invalid(msg)) if msg == "sku must not be empty"
    ));
    assert!(matches!(
        build_preview_cart(&[line("SKU-1", 0, 100, "USD")], 0),
        Err(PosHelperError::Invalid(msg)) if msg == "qty must be positive, got 0"
    ));
    assert!(matches!(
        build_preview_cart(&[line("SKU-1", 1, -1, "USD")], 0),
        Err(PosHelperError::Invalid(msg)) if msg == "unit price must be >= 0, got -1"
    ));
    let cart = build_preview_cart(&[line("SKU-1", 1, 10_000, "USD")], 300).unwrap();
    assert_eq!(
        cart.discount_percent(),
        100,
        "over-100 clamps, never truncates"
    );
}

#[test]
fn build_preview_cart_total_reflects_qty_price_and_small_discount() {
    // Mutation pin: the preview total must price every unit of every
    // line (qty forced to 1 survived), a 1% discount must apply
    // (threshold raised past 1 survived), and a zero-priced comped
    // line must preview (price guard tightened to <= 0 survived).
    let line = |sku: &str, qty: i64, minor: i64| PreviewCartLine {
        sku: sku.into(),
        qty,
        unit_price_minor: minor,
        unit_price_currency: "USD".into(),
    };
    let cart = build_preview_cart(&[line("SKU-1", 3, 1_000), line("COMP", 1, 0)], 1).unwrap();
    assert_eq!(cart.discount_percent(), 1);
    assert_eq!(
        cart.total().map(|m| m.minor_units),
        Some(2_970),
        "3 x 1000 plus a comped line, less 1%"
    );
}

#[test]
fn override_line_price_zero_comps_and_negative_refuses() {
    // Mutation pin: zero is a legitimate comped override (guard
    // tightened to <= 0 survived — this door had no module test),
    // while a negative override refuses and leaves the price intact.
    let conn = kasirmu_core::migrations::fresh_db();
    let mut cart = Cart::new(usd());
    cart.add_line(kasirmu_core::CartLine::new(
        Sku::new("SKU-1"),
        2,
        Money {
            minor_units: 500,
            currency: usd(),
        },
    ))
    .unwrap();
    let (cart_id, line_id) = (cart.id(), cart.lines()[0].id);
    Store::new(&conn).save_active_cart(&cart, None).unwrap();

    let err = run_override_line_price_unchecked(&conn, &cart_id, &line_id, -1).unwrap_err();
    assert!(
        matches!(err, PosHelperError::Invalid(_)),
        "negative override refuses as Invalid: {err:?}"
    );
    let loaded = load_cart_or_refuse(&Store::new(&conn), &cart_id).unwrap();
    assert_eq!(
        loaded.total().map(|m| m.minor_units),
        Some(1_000),
        "a refused override must not move the payable total"
    );

    run_override_line_price_unchecked(&conn, &cart_id, &line_id, 0).unwrap();
    let loaded = load_cart_or_refuse(&Store::new(&conn), &cart_id).unwrap();
    assert_eq!(
        loaded.lines()[0].overridden_price.map(|m| m.minor_units),
        Some(0),
        "zero override comps the line"
    );
    assert_eq!(loaded.total().map(|m| m.minor_units), Some(0));
}

#[test]
fn bill_type_defaults() {
    assert_eq!(BILL_TYPE_OPEN_BILL, "open_bill");
    assert_eq!(default_bill_type(), "hold");
}

#[test]
fn set_line_course_defaults_hold_and_clearing_course_clears_status() {
    // Mutation pin: this door had no module test — defaulting a new
    // course to "fired" and keeping "hold" after clearing the course
    // both survived. A fired/held status must not outlive its course.
    let conn = kasirmu_core::migrations::fresh_db();
    let mut cart = Cart::new(usd());
    cart.add_line(kasirmu_core::CartLine::new(
        Sku::new("SKU-1"),
        1,
        Money {
            minor_units: 500,
            currency: usd(),
        },
    ))
    .unwrap();
    let (cart_id, line_id) = (cart.id(), cart.lines()[0].id);
    Store::new(&conn).save_active_cart(&cart, None).unwrap();
    let course_status = |conn: &rusqlite::Connection| {
        let loaded = load_cart_or_refuse(&Store::new(conn), &cart_id).unwrap();
        (
            loaded.lines()[0].course.clone(),
            loaded.lines()[0].coursing_status.clone(),
        )
    };

    run_set_line_course_unchecked(&conn, &cart_id, &line_id, Some("main"), None).unwrap();
    assert_eq!(
        course_status(&conn),
        (Some("main".to_string()), Some("hold".to_string())),
        "a newly coursed line waits on hold until fired"
    );

    run_set_line_course_unchecked(&conn, &cart_id, &line_id, Some("main"), Some("fired")).unwrap();
    assert_eq!(
        course_status(&conn),
        (Some("main".to_string()), Some("fired".to_string()))
    );

    // Re-coursing without a status keeps the fired state.
    run_set_line_course_unchecked(&conn, &cart_id, &line_id, Some("dessert"), None).unwrap();
    assert_eq!(
        course_status(&conn),
        (Some("dessert".to_string()), Some("fired".to_string()))
    );

    // Clearing the course clears the status even when one is sent.
    run_set_line_course_unchecked(&conn, &cart_id, &line_id, None, Some("fired")).unwrap();
    assert_eq!(course_status(&conn), (None, None));
}

#[test]
fn tax_scope_now_names_the_location_and_a_business_date() {
    // Mutation pin: blanking the scope's location_id survived — the
    // scope would price tax for no branch at all.
    let conn = kasirmu_core::migrations::fresh_db();
    let scope = tax_scope_now(&Store::new(&conn), "loc-9");
    assert_eq!(scope.location_id, "loc-9");
    assert_eq!(scope.as_of.len(), 10, "YYYY-MM-DD: {}", scope.as_of);
    assert!(
        scope
            .as_of
            .chars()
            .enumerate()
            .all(|(i, c)| if i == 4 || i == 7 {
                c == '-'
            } else {
                c.is_ascii_digit()
            }),
        "business date shape: {}",
        scope.as_of
    );
}

#[test]
fn runtime_stock_targets_reject_every_single_field_near_miss() {
    // Mutation pin: dropping any one conjunct of either route shape
    // (from_port, to_port, relationship) survived — the fixture's
    // wrong routes each differed in several fields at once, so no
    // single check was load-bearing. Each near-miss below differs
    // from a qualifying route in exactly one field; if that field's
    // check is dropped, stock deduction routes to its warehouse.
    let stock = |target: &str| {
        serde_json::json!({"source_instance_id": "pos-main", "from_port_id": "stock-out",
         "to_port_id": "stock-in", "relationship_type": "stock-routing",
         "target_instance_id": target})
    };
    let retail = |target: &str| {
        serde_json::json!({"source_instance_id": "pos-main", "from_port_id": "operation-out",
         "to_port_id": "operation-in", "relationship_type": "generic",
         "target_node_kind": "warehouse", "target_instance_id": target})
    };
    let mut routes = vec![stock("wh-good"), retail("wh-retail")];
    for (field, wrong) in [
        ("source_instance_id", "other-pos"),
        ("from_port_id", "operation-out"),
        ("to_port_id", "operation-in"),
        ("relationship_type", "generic"),
    ] {
        let mut near = stock(&format!("wh-bad-stock-{field}"));
        near[field] = serde_json::json!(wrong);
        routes.push(near);
    }
    for (field, wrong) in [
        ("source_instance_id", "other-pos"),
        ("from_port_id", "stock-out"),
        ("to_port_id", "stock-in"),
        ("relationship_type", "stock-routing"),
        ("target_node_kind", "kds"),
    ] {
        let mut near = retail(&format!("wh-bad-retail-{field}"));
        near[field] = serde_json::json!(wrong);
        routes.push(near);
    }
    // A qualifying route with no usable target names no warehouse:
    // absent and non-string targets are skipped, never defaulted.
    let mut no_target = stock("wh-bad-absent");
    no_target
        .as_object_mut()
        .unwrap()
        .remove("target_instance_id");
    routes.push(no_target);
    let mut numeric_target = stock("wh-bad-numeric");
    numeric_target["target_instance_id"] = serde_json::json!(42);
    routes.push(numeric_target);

    let plan = serde_json::json!({ "routes": routes });
    assert_eq!(
        runtime_stock_target_instances(&plan, "pos-main"),
        vec!["wh-good".to_string(), "wh-retail".to_string()],
        "only the two fully qualifying routes route stock"
    );
    assert!(
        runtime_stock_target_instances(
            &serde_json::json!({"routes": {"not": "an array"}}),
            "pos-main"
        )
        .is_empty(),
        "a non-array routes value routes nowhere"
    );
}

#[test]
fn resolve_runtime_stock_targets_reads_the_stored_plan_for_that_store() {
    // Mutation pin: resolving the LAST target instead of the first
    // survived — the stored-plan success path had no test, only the
    // missing/corrupt arms. Route order is allocation priority, so
    // the singular door must name the first warehouse, and another
    // store's plan must not leak into this store's routing.
    let conn = kasirmu_core::migrations::fresh_db();
    let plan = serde_json::json!({"routes": [
        {"source_instance_id": "pos-main", "from_port_id": "stock-out",
         "to_port_id": "stock-in", "relationship_type": "stock-routing",
         "target_instance_id": "wh-first"},
        {"source_instance_id": "pos-main", "from_port_id": "operation-out",
         "to_port_id": "operation-in", "relationship_type": "generic",
         "target_node_kind": "warehouse", "target_instance_id": "wh-second"},
    ]});
    let key = format!("{TOPOLOGY_RUNTIME_SETTING_KEY}/store-1");
    kasirmu_core::Settings::set(&conn, &key, &plan.to_string()).unwrap();

    assert_eq!(
        resolve_runtime_stock_targets(&conn, "store-1", "pos-main").unwrap(),
        vec!["wh-first".to_string(), "wh-second".to_string()]
    );
    assert_eq!(
        resolve_runtime_stock_target(&conn, "store-1", "pos-main").unwrap(),
        Some("wh-first".to_string()),
        "the preferred warehouse is the first route, not the last"
    );
    assert_eq!(
        resolve_runtime_stock_targets(&conn, "store-2", "pos-main").unwrap(),
        Vec::<String>::new(),
        "store-1's plan does not route store-2's stock"
    );
    assert_eq!(
        resolve_runtime_stock_target(&conn, "store-2", "pos-main").unwrap(),
        None
    );
}

#[test]
fn catalog_unit_price_plain_product_exact_money() {
    // Mutation pin: returning None for a plain (non-variant) product
    // survived — only variant and unknown SKUs were pinned. A plain
    // product read as free-text would let any caller price pass
    // without the override privilege, so its exact catalog money
    // (minor units and currency) is the assertion.
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type)
             VALUES ('plain', 'PLAIN-PRODUCT', 'Plain', 777, 'EUR', 'retail'),
                    ('parent2', 'PARENT2', 'Parent2', 1000, 'USD', 'retail');
         INSERT INTO product_variants (id, parent_sku, name, sku, price_minor, currency)
             VALUES ('var-eur', 'PARENT2', 'Euro', 'EURO-VAR', 555, 'EUR');",
    )
    .unwrap();
    let store = Store::new(&conn);
    let eur: Currency = "EUR".parse().unwrap();
    assert_eq!(
        catalog_unit_price(&store, "PLAIN-PRODUCT").unwrap(),
        Some(Money {
            minor_units: 777,
            currency: eur
        })
    );
    assert_eq!(
        catalog_unit_price(&store, "EURO-VAR").unwrap(),
        Some(Money {
            minor_units: 555,
            currency: eur
        }),
        "a priced variant keeps its own currency, not the parent's"
    );
}

#[test]
fn build_preview_cart_refuses_mixed_currencies_and_bad_codes() {
    // Mutation pin: pricing every line in the first line's currency,
    // and swallowing the cart's line refusal, both survived — no
    // preview fixture mixed currencies. A EUR line previewed at par
    // in a USD cart predicts a payable the checkout refuses.
    let line = |sku: &str, minor: i64, cur: &str| PreviewCartLine {
        sku: sku.into(),
        qty: 1,
        unit_price_minor: minor,
        unit_price_currency: cur.into(),
    };
    for lines in [
        vec![line("SKU-1", 1_000, "USD"), line("SKU-2", 500, "EUR")],
        vec![line("SKU-1", 500, "EUR"), line("SKU-2", 1_000, "USD")],
    ] {
        assert!(
            matches!(
                build_preview_cart(&lines, 0),
                Err(PosHelperError::Invalid(_))
            ),
            "mixed-currency preview must refuse, not convert at par"
        );
    }
    assert!(matches!(
        build_preview_cart(&[line("SKU-1", 100, "NOPE!")], 0),
        Err(PosHelperError::Invalid(msg)) if msg == "invalid currency code: NOPE!"
    ));
    // A negative discount is no discount, never a surcharge.
    let cart = build_preview_cart(&[line("SKU-1", 1_000, "USD")], -25).unwrap();
    assert_eq!(cart.discount_percent(), 0);
    assert_eq!(cart.total().map(|m| m.minor_units), Some(1_000));
}

#[test]
fn line_unit_price_exact_minor_units() {
    // Mutation pin: line_unit_price returning minor+1 survived —
    // only its currency was asserted. The exact minor units are
    // what the cart charges.
    let eur: Currency = "EUR".parse().unwrap();
    assert_eq!(
        line_unit_price(500, Some("EUR"), usd()).unwrap(),
        Money {
            minor_units: 500,
            currency: eur
        }
    );
    assert_eq!(
        line_unit_price(350, None, usd()).unwrap(),
        Money {
            minor_units: 350,
            currency: usd()
        }
    );
}

#[test]
fn tax_scope_at_resolves_the_location_business_date() {
    // Mutation pin: resolving as_of in UTC instead of the location's
    // zone survived — the existing pin checks only the date shape.
    // 17:30 UTC is already tomorrow in Jakarta (UTC+7), so a UTC
    // resolution prices tax at yesterday's rate on the boundary day.
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(
        "INSERT INTO locations (id, name, timezone)
             VALUES ('loc-jkt', 'Jakarta store', 'Asia/Jakarta'),
                    ('loc-utc', 'UTC store', 'UTC');",
    )
    .unwrap();
    let instant = chrono::DateTime::parse_from_rfc3339("2026-01-01T17:30:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let store = Store::new(&conn);
    assert_eq!(tax_scope_at(&store, "loc-jkt", instant).as_of, "2026-01-02");
    assert_eq!(tax_scope_at(&store, "loc-utc", instant).as_of, "2026-01-01");
    assert_eq!(
        tax_scope_at(&store, "loc-missing", instant).as_of,
        "2026-01-01",
        "a missing location falls back to the UTC business date"
    );
}

#[test]
fn preview_cart_uses_the_first_line_currency_not_a_hardcoded_one() {
    // Mutation pin: building the preview cart in USD regardless of the
    // lines survived — every all-same-currency fixture was USD, and the
    // mixed fixture refused either way. A EUR-only preview must price
    // in EUR, not refuse (or convert at par) as a USD cart.
    let eur: Currency = "EUR".parse().unwrap();
    let cart = build_preview_cart(
        &[PreviewCartLine {
            sku: "SKU-1".into(),
            qty: 2,
            unit_price_minor: 500,
            unit_price_currency: "EUR".into(),
        }],
        0,
    )
    .unwrap();
    assert_eq!(cart.currency(), eur);
    assert_eq!(
        cart.total(),
        Some(Money {
            minor_units: 1_000,
            currency: eur
        })
    );
}

#[test]
fn restaurant_workspace_is_true_only_for_the_restaurant_vertical() {
    // Mutation pin: negating the check survived — this door had no
    // module test. It gates open bills, so a store-pos/kds/warehouse
    // session reading as restaurant (or the reverse) is an
    // authorization-shaped wrong answer, not a label.
    let session = |type_key: &str| {
        kasirmu_core::session::SessionContext::new(
            "u-1".into(),
            "r-1".into(),
            "t-1".into(),
            "store-1".into(),
            "inst-1".into(),
            type_key.into(),
            None,
            0,
        )
    };
    assert!(is_restaurant_pos_workspace(&session("restaurant-pos")));
    for other in ["store-pos", "kds", "warehouse", "admin", ""] {
        assert!(
            !is_restaurant_pos_workspace(&session(other)),
            "{other:?} is not the restaurant vertical"
        );
    }
}

#[test]
fn line_doors_act_on_the_named_line_and_refuse_a_ghost_line() {
    // Mutation pin: finding the FIRST line regardless of the named id
    // survived in both doors — every fixture had one line, correctly
    // named. Overriding or coursing the wrong line moves money/course
    // state on a line the caller never named; a ghost id must refuse
    // and leave both lines untouched.
    let conn = kasirmu_core::migrations::fresh_db();
    let mut cart = Cart::new(usd());
    for (sku, minor) in [("SKU-1", 500), ("SKU-2", 700)] {
        cart.add_line(kasirmu_core::CartLine::new(
            Sku::new(sku),
            1,
            Money {
                minor_units: minor,
                currency: usd(),
            },
        ))
        .unwrap();
    }
    let (cart_id, first_id, second_id) = (cart.id(), cart.lines()[0].id, cart.lines()[1].id);
    Store::new(&conn).save_active_cart(&cart, None).unwrap();
    let ghost = LineId::new();

    assert!(matches!(
        run_override_line_price_unchecked(&conn, &cart_id, &ghost, 1),
        Err(PosHelperError::Invalid(_))
    ));
    assert!(matches!(
        run_set_line_course_unchecked(&conn, &cart_id, &ghost, Some("main"), None),
        Err(PosHelperError::Invalid(_))
    ));
    let loaded = load_cart_or_refuse(&Store::new(&conn), &cart_id).unwrap();
    assert_eq!(loaded.total().map(|m| m.minor_units), Some(1_200));
    assert!(loaded.lines().iter().all(|l| l.course.is_none()));

    run_override_line_price_unchecked(&conn, &cart_id, &second_id, 100).unwrap();
    run_set_line_course_unchecked(&conn, &cart_id, &second_id, Some("main"), None).unwrap();
    let loaded = load_cart_or_refuse(&Store::new(&conn), &cart_id).unwrap();
    assert_eq!(loaded.lines()[0].id, first_id);
    assert_eq!(loaded.lines()[0].overridden_price, None);
    assert_eq!(loaded.lines()[0].course, None);
    assert_eq!(
        loaded.lines()[1].overridden_price.map(|m| m.minor_units),
        Some(100)
    );
    assert_eq!(loaded.lines()[1].course.as_deref(), Some("main"));
    assert_eq!(loaded.total().map(|m| m.minor_units), Some(600));
}

#[test]
fn stamp_attempt_split_keys_overwrites_stale_keys() {
    // Mutation pin: stamping only splits with no key yet survived —
    // every fixture started keyless. A split carrying a stale/shared
    // key into a new attempt must be re-stamped, or two legs collide
    // on payments.idempotency_key and the second tender is rejected
    // as a replay of the first.
    let mut splits = vec![split("cash"), split("card")];
    for s in &mut splits {
        s.idempotency_key = Some("stale-shared".into());
    }
    stamp_attempt_split_keys(Some("att-9"), &mut splits);
    assert_eq!(splits[0].idempotency_key.as_deref(), Some("att-9:0"));
    assert_eq!(splits[1].idempotency_key.as_deref(), Some("att-9:1"));
}

#[test]
fn preview_cart_preserves_client_line_order() {
    // Mutation pin: building the preview cart in reverse line order
    // survived — every fixture asserted only the total, which is
    // order-blind. The lines-based promotion preview allocates
    // against lines in client order, so the preview cart must carry
    // the lines in the order the till displayed them.
    let line = |sku: &str, minor: i64| PreviewCartLine {
        sku: sku.into(),
        qty: 1,
        unit_price_minor: minor,
        unit_price_currency: "USD".into(),
    };
    let cart = build_preview_cart(
        &[line("SKU-B", 200), line("SKU-A", 100), line("SKU-C", 300)],
        0,
    )
    .unwrap();
    let skus: Vec<&str> = cart.lines().iter().map(|l| l.sku.as_str()).collect();
    assert_eq!(skus, vec!["SKU-B", "SKU-A", "SKU-C"]);
    assert_eq!(cart.total().map(|m| m.minor_units), Some(600));
}

#[test]
fn override_line_price_keeps_the_cart_currency() {
    // Mutation pin: stamping the override in hardcoded USD survived —
    // every override fixture was a USD cart. An override on a EUR
    // cart must price in EUR, or the line total mixes currencies
    // against the cart the till charges.
    let conn = kasirmu_core::migrations::fresh_db();
    let eur: Currency = "EUR".parse().unwrap();
    let mut cart = Cart::new(eur);
    cart.add_line(kasirmu_core::CartLine::new(
        Sku::new("SKU-1"),
        1,
        Money {
            minor_units: 500,
            currency: eur,
        },
    ))
    .unwrap();
    let (cart_id, line_id) = (cart.id(), cart.lines()[0].id);
    Store::new(&conn).save_active_cart(&cart, None).unwrap();

    run_override_line_price_unchecked(&conn, &cart_id, &line_id, 250).unwrap();
    let loaded = load_cart_or_refuse(&Store::new(&conn), &cart_id).unwrap();
    assert_eq!(
        loaded.lines()[0].overridden_price,
        Some(Money {
            minor_units: 250,
            currency: eur
        })
    );
    assert_eq!(
        loaded.total(),
        Some(Money {
            minor_units: 250,
            currency: eur
        })
    );
}

#[test]
fn runtime_stock_targets_skip_blank_targets() {
    // A qualifying route whose target is blank names no warehouse,
    // exactly like the absent/non-string targets already skipped:
    // pushing "" routes stock deduction to an empty instance id
    // instead of the next real warehouse (or the legacy no-routing
    // path when no route names one).
    let stock = |target: &str| {
        serde_json::json!({"source_instance_id": "pos-main", "from_port_id": "stock-out",
         "to_port_id": "stock-in", "relationship_type": "stock-routing",
         "target_instance_id": target})
    };
    let plan = serde_json::json!({"routes": [stock(""), stock("  "), stock("wh-good")]});
    assert_eq!(
        runtime_stock_target_instances(&plan, "pos-main"),
        vec!["wh-good".to_string()],
        "blank targets name no warehouse and must not shadow the real one"
    );
    let blank_only = serde_json::json!({"routes": [stock("")]});
    assert!(
        runtime_stock_target_instances(&blank_only, "pos-main").is_empty(),
        "a blank-only plan is the no-routing path, not a route to \"\""
    );
}

#[test]
fn runtime_stock_targets_skip_padded_and_control_targets() {
    // Twin of the kitchen runtime-plan seats, which select a target
    // only when `classify_identity` accepts it: a padded, interior-
    // whitespace or control-bearing target names no warehouse
    // instance (instance ids are matched verbatim downstream, where
    // an unknown id faults the whole checkout), so keeping one here
    // shadows the real warehouse route behind it and blocks the
    // sale instead of deducting from that warehouse. Skipped, not
    // trimmed -- the blank-target rule, completed.
    let stock = |target: &str| {
        serde_json::json!({"source_instance_id": "pos-main", "from_port_id": "stock-out",
         "to_port_id": "stock-in", "relationship_type": "stock-routing",
         "target_instance_id": target})
    };
    let plan = serde_json::json!({"routes": [
        stock(" wh-padded "),
        stock("wh two"),
        stock("wh\u{7}ctrl"),
        stock("wh-good"),
        stock(" wh-good"),
    ]});
    assert_eq!(
        runtime_stock_target_instances(&plan, "pos-main"),
        vec!["wh-good".to_string()],
        "only the verbatim-matchable warehouse target is selected"
    );
    let padded_only = serde_json::json!({"routes": [stock(" wh-padded ")]});
    assert!(
        runtime_stock_target_instances(&padded_only, "pos-main").is_empty(),
        "a padded-only plan is the no-routing path, not a route to a phantom instance"
    );
}

#[test]
fn preview_cart_refuses_control_character_sku_instead_of_panicking() {
    // The blank-SKU guard exists so a caller-supplied SKU never reaches
    // the panicking `Sku::new`; an interior control character is the
    // other shape that constructor asserts on, so it must refuse as
    // Invalid at this door too instead of crashing the preview.
    let line = |sku: &str| PreviewCartLine {
        sku: sku.into(),
        qty: 1,
        unit_price_minor: 100,
        unit_price_currency: "USD".into(),
    };
    for sku in ["SKU\n1", "SKU\t1", "SKU\u{7}1"] {
        assert!(
            matches!(
                build_preview_cart(&[line(sku)], 0),
                Err(PosHelperError::Invalid(_))
            ),
            "control-character SKU {sku:?} must refuse, not panic"
        );
    }
    // A padded real SKU still previews under its trimmed identity.
    let cart = build_preview_cart(&[line(" SKU-1 ")], 0).unwrap();
    assert_eq!(cart.lines()[0].sku.as_str(), "SKU-1");
}

/// Money-ceiling twin of the negative-price refusals: every product
/// write door and the settlement doors refuse a unit price above
/// `MAX_MINOR_UNITS` (MONEY-BOUNDS), but the sales price doors here
/// sign-checked only. An over-ceiling override persisted into the
/// active cart, a preview priced a basket checkout must refuse, a
/// stored over-ceiling catalog price read back as the sellable
/// truth a caller price could match without the override privilege,
/// and the add-line / shortfall wire prices persisted or rebuilt a
/// basket settlement must refuse.
/// Each seat must refuse as Invalid; the ceiling itself stays
/// legitimate at every seat.
#[test]
fn price_doors_refuse_over_ceiling_unit_price() {
    let ceiling = foundation::money::MAX_MINOR_UNITS;
    let over = ceiling + 1;

    // Override seat: refused, and the persisted cart is unmoved.
    let conn = kasirmu_core::migrations::fresh_db();
    let mut cart = Cart::new(usd());
    cart.add_line(kasirmu_core::CartLine::new(
        Sku::new("SKU-1"),
        2,
        Money {
            minor_units: 500,
            currency: usd(),
        },
    ))
    .unwrap();
    let (cart_id, line_id) = (cart.id(), cart.lines()[0].id);
    Store::new(&conn).save_active_cart(&cart, None).unwrap();
    let err = run_override_line_price_unchecked(&conn, &cart_id, &line_id, over).unwrap_err();
    assert!(
        matches!(err, PosHelperError::Invalid(_)),
        "over-ceiling override refuses as Invalid: {err:?}"
    );
    let loaded = load_cart_or_refuse(&Store::new(&conn), &cart_id).unwrap();
    assert_eq!(
        loaded.total().map(|m| m.minor_units),
        Some(1_000),
        "a refused override must not poison the persisted cart"
    );
    run_override_line_price_unchecked(&conn, &cart_id, &line_id, ceiling).unwrap();
    let loaded = load_cart_or_refuse(&Store::new(&conn), &cart_id).unwrap();
    assert_eq!(
        loaded.lines()[0].overridden_price.map(|m| m.minor_units),
        Some(ceiling),
        "the ceiling boundary override stays legitimate"
    );

    // Preview seat: a basket checkout must refuse is not previewed.
    let line = |minor: i64| PreviewCartLine {
        sku: "SKU-1".into(),
        qty: 1,
        unit_price_minor: minor,
        unit_price_currency: "USD".into(),
    };
    assert!(
        matches!(
            build_preview_cart(&[line(over)], 0),
            Err(PosHelperError::Invalid(_))
        ),
        "over-ceiling preview price refuses as Invalid"
    );
    let cart = build_preview_cart(&[line(ceiling)], 0).unwrap();
    assert_eq!(cart.total().map(|m| m.minor_units), Some(ceiling));

    // Catalog seat: stored over-ceiling prices (plain, priced
    // variant, and parent fallback) refuse instead of reading back
    // as the sellable truth; the boundary price still resolves.
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(&format!(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type)
             VALUES ('p1', 'OVER', 'Over', {over}, 'USD', 'retail'),
                    ('p2', 'PARENT3', 'Parent', {over}, 'USD', 'retail'),
                    ('p3', 'MAXI', 'Max', {ceiling}, 'USD', 'retail');
         INSERT INTO product_variants (id, parent_sku, name, sku, price_minor, currency)
             VALUES ('v1', 'PARENT3', 'Plain', 'PLAIN3', NULL, NULL),
                    ('v2', 'PARENT3', 'Big', 'BIG3', {over}, 'USD');"
    ))
    .unwrap();
    let store = Store::new(&conn);
    for sku in ["OVER", "PLAIN3", "BIG3"] {
        assert!(
            matches!(
                catalog_unit_price(&store, sku),
                Err(PosHelperError::Invalid(_))
            ),
            "stored over-ceiling catalog price for {sku} refuses as Invalid"
        );
    }
    assert_eq!(
        catalog_unit_price(&store, "MAXI")
            .unwrap()
            .map(|m| m.minor_units),
        Some(ceiling),
        "the ceiling boundary catalog price still resolves"
    );

    // Wire-price seats: the add-line and shortfall-reconstruction
    // doors resolve their caller price through these two helpers and
    // sign-check only, so an over-ceiling price persisted into the
    // active cart (add-line, free-text SKU) or rebuilt a basket
    // settlement must refuse (shortfall). Both must refuse as
    // Invalid; the ceiling itself stays legitimate.
    for (seat, resolved) in [
        ("add-line", line_unit_price(over, None, usd())),
        (
            "shortfall",
            shortfall_line_unit_price(over, Some("USD"), usd()),
        ),
    ] {
        assert!(
            matches!(resolved, Err(PosHelperError::Invalid(_))),
            "over-ceiling {seat} wire price refuses as Invalid: {resolved:?}"
        );
    }
    assert_eq!(
        line_unit_price(ceiling, None, usd()).unwrap().minor_units,
        ceiling,
        "the ceiling boundary add-line wire price stays legitimate"
    );
    assert_eq!(
        shortfall_line_unit_price(ceiling, None, usd())
            .unwrap()
            .minor_units,
        ceiling,
        "the ceiling boundary shortfall wire price stays legitimate"
    );
}

#[test]
fn stamp_tender_states_canonicalizes_padded_method_names() {
    // The tender method is matched verbatim downstream: the deferred
    // filter that raises the kasbon receivable, the ADR-64 state
    // derivation, and the refund ceiling SQL all compare against the
    // bare vocabulary ("pay_later", "cash", ...), lowercasing but
    // never trimming. A padded wire method therefore settled as an
    // unconfirmed electronic tender and raised no receivable -- the
    // debt was lost while the sale completed. Twin seats (ledger
    // mapping, gift-card filter, split-marker check) already read the
    // method trimmed and case-insensitively, so the stamp canonicalizes
    // to that same spelling before settlement sees the splits.
    let mut splits = vec![split(" Pay_Later "), split("CASH"), split(" open_bill")];
    stamp_tender_states(&mut splits);
    let methods: Vec<&str> = splits.iter().map(|s| s.method.as_str()).collect();
    assert_eq!(methods, vec!["pay_later", "cash", "open_bill"]);
    let states: Vec<Option<&str>> = splits.iter().map(|s| s.gateway_status.as_deref()).collect();
    assert_eq!(
        states,
        vec![Some("pending"), Some("settled"), Some("pending")],
        "a padded deferred tender is pending, not unconfirmed"
    );
    // The header stamp is the same vocabulary on the sales row.
    assert_eq!(
        PaymentKind::stamped_method::<PaymentSplitArg>(" Pay_Later ", None),
        "pay_later"
    );
}

#[test]
fn stamp_tender_states_canonicalizes_padded_explicit_gateway_status() {
    // The explicit tender state is stored verbatim through
    // `effective_gateway_status`, and the payments CHECK admits only
    // the bare ADR-64 vocabulary: a wire status of " Settled " or
    // "FAILED" therefore rolled the whole settlement transaction
    // back at the payment INSERT, exactly like the blank status the
    // stamp already treats as absent. Canonicalizing the spelling
    // (trim + lowercase, the method treatment above) is not
    // re-deriving the state: a failed tender stays failed, and an
    // unknown state stays unknown for the CHECK to refuse.
    let mut settled = split("card");
    settled.gateway_status = Some(" Settled ".into());
    let mut failed = split("card");
    failed.gateway_status = Some("FAILED".into());
    let mut unknown = split("card");
    unknown.gateway_status = Some(" Bogus ".into());
    let mut splits = vec![settled, failed, unknown];
    stamp_tender_states(&mut splits);
    let states: Vec<Option<&str>> = splits.iter().map(|s| s.gateway_status.as_deref()).collect();
    assert_eq!(
        states,
        vec![Some("settled"), Some("failed"), Some("bogus")],
        "explicit states keep their meaning in the stored vocabulary spelling"
    );
}

#[test]
fn stamp_tender_states_trims_padded_gateway_reference() {
    // The reference is matched verbatim downstream, never trimmed:
    // for a credit tender it carries the customer name, and the
    // credit-ceiling check sums outstanding debt with
    // `p.gateway_reference = ?name` (sales_checkout), so a padded
    // name (" Budi ") matches no stored row and the ceiling is
    // bypassed one padded spelling at a time -- new debt granted
    // past the configured limit while the sale completes. The
    // gift-card number rides the same field and is trimmed at
    // redemption, so the stored row must carry that spelling too.
    // Trim only: a reference is an identity, not vocabulary, so
    // case and interior spacing are preserved.
    let mut credit = split("credit");
    credit.gateway_reference = Some("  Budi Santoso  ".into());
    let mut card = split("card");
    card.gateway_reference = Some(" Gw-123 ".into());
    let mut splits = vec![credit, card];
    stamp_tender_states(&mut splits);
    assert_eq!(
        splits[0].gateway_reference.as_deref(),
        Some("Budi Santoso"),
        "a padded credit name must stamp to the spelling the ceiling sum matches"
    );
    assert_eq!(splits[0].gateway_status.as_deref(), Some("pending"));
    assert_eq!(
        splits[1].gateway_reference.as_deref(),
        Some("Gw-123"),
        "reference case is identity and stays untouched"
    );
    assert_eq!(splits[1].gateway_status.as_deref(), Some("confirmed"));
}

#[test]
fn catalog_unit_price_resolves_padded_sku_and_refuses_unusable_sku() {
    // Privilege-bypass twin of the padded-identity guards: the
    // shortfall-retry reconstruction passes the caller's raw SKU
    // string here to decide whether an off-catalog price needs
    // SALES_OVERRIDE_PRICE, then builds the cart line through
    // `Sku::new`, which TRIMS. A padded catalog SKU (" LATTE ")
    // therefore missed the exact-match catalog lookup, read as a
    // free-text line exempt from the override privilege, and still
    // landed in the cart under its canonical spelling -- a cashier
    // without the privilege could sell a catalog item for one minor
    // unit by padding its SKU. The lookup must resolve the same
    // trimmed identity the cart line will carry. A blank or
    // control-bearing SKU names no line at all (`Sku::new` panics on
    // it downstream, the F08 shape), so it refuses as Invalid here
    // instead of reading as free-text.
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type)
             VALUES ('latte', 'LATTE', 'Latte', 1500, 'USD', 'retail');",
    )
    .unwrap();
    let store = Store::new(&conn);
    assert_eq!(
        catalog_unit_price(&store, " LATTE ").unwrap(),
        Some(Money {
            minor_units: 1500,
            currency: usd()
        }),
        "a padded catalog SKU must resolve to its catalog price, not free-text"
    );
    for bad in ["", "   ", "LAT\u{7}TE"] {
        assert!(
            matches!(
                catalog_unit_price(&store, bad),
                Err(PosHelperError::Invalid(_))
            ),
            "an unusable SKU {bad:?} must refuse, not read as free-text"
        );
    }
    // A genuinely unknown SKU stays free-text.
    assert_eq!(catalog_unit_price(&store, " SERVICE ").unwrap(), None);
}

#[test]
fn catalog_unit_price_resolves_padded_stored_parent_sku() {
    // Stored-identity twin of the padded wire SKU above: an unpriced
    // variant inherits its parent product's price, resolved by exact
    // match on the STORED `parent_sku`. A padded stored spelling
    // (restored/imported row; the rebuilt table carries no FK back
    // to `products(sku)`) missed that lookup, so the variant read as
    // free-text (`None`) and any caller price passed without the
    // override privilege -- the catalog item sold at the caller's
    // price. The parent identity must resolve through the same
    // trimmed spelling the cart line carries, and a blank or
    // control-bearing stored parent names no product at all, so it
    // refuses instead of reading as free-text.
    let conn = kasirmu_core::migrations::fresh_db();
    // Seeded with FK enforcement off, as a restore/import writes
    // rows: the inexact stored spellings are the subject, and the
    // live FK would refuse to create them through the front door.
    conn.execute_batch("PRAGMA foreign_keys = OFF;").unwrap();
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, product_type)
             VALUES ('parent', 'PARENT', 'Parent', 1000, 'USD', 'retail');
         INSERT INTO product_variants (id, parent_sku, name, sku, price_minor, currency)
             VALUES ('var-padded', ' PARENT ', 'Padded', 'PADDED', NULL, NULL),
                    ('var-blank', '   ', 'Blank', 'BLANKPARENT', NULL, NULL),
                    ('var-control', 'PAR' || char(7) || 'ENT', 'Control', 'CTRLPARENT', NULL, NULL);",
    )
    .unwrap();
    conn.execute_batch("PRAGMA foreign_keys = ON;").unwrap();
    let store = Store::new(&conn);
    assert_eq!(
        catalog_unit_price(&store, "PADDED").unwrap(),
        Some(Money {
            minor_units: 1000,
            currency: usd()
        }),
        "a padded stored parent_sku must resolve to the parent catalog price, not free-text"
    );
    for sku in ["BLANKPARENT", "CTRLPARENT"] {
        assert!(
            matches!(
                catalog_unit_price(&store, sku),
                Err(PosHelperError::Invalid(_))
            ),
            "variant {sku} with an unusable stored parent_sku must refuse, not read as free-text"
        );
    }
}
