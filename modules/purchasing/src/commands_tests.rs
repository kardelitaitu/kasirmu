//! Unit tests for the purchasing command DTOs and pure bodies.
//!
//! The bodies moved from `kasirmu_bridge::purchasing` (PR 189
//! bridge-size repair); the bridge keeps the door tests (session,
//! permission and gate-order pins). These tests pin the module half:
//! the validators' exact refusal messages, the MSL-41 status
//! preservation, SKU trimming at PO creation, and the
//! receive-with-damage accounting, over a fully migrated store DB.

use super::*;
use kasirmu_core::db::Store;
use kasirmu_core::migrations;

fn temp_conn() -> rusqlite::Connection {
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    conn
}

fn supplier_args() -> CreateSupplierArgs {
    CreateSupplierArgs {
        code: " SUP-1 ".into(),
        name: " Acme ".into(),
        contact_person: None,
        phone: None,
        email: None,
        address: None,
        tax_id: None,
        payment_terms: None,
        notes: None,
    }
}

fn update_args(id: &str, status: Option<&str>) -> UpdateSupplierArgs {
    UpdateSupplierArgs {
        id: id.into(),
        code: "SUP-1".into(),
        name: "Acme Renamed".into(),
        contact_person: None,
        phone: None,
        email: None,
        address: None,
        tax_id: None,
        payment_terms: None,
        notes: None,
        status: status.map(str::to_owned),
    }
}

#[test]
fn validators_refuse_blank_fields_with_the_bridge_messages() {
    // Name is judged before code, exactly as the doors ordered it.
    let err = validate_supplier_args("  ", "").unwrap_err();
    assert!(
        matches!(err, PurchasingError::Invalid(ref m) if m.contains("name")),
        "{err:?}"
    );
    let err = validate_supplier_args("Acme", " ").unwrap_err();
    assert!(
        matches!(err, PurchasingError::Invalid(ref m) if m.contains("code")),
        "{err:?}"
    );
    assert!(validate_supplier_args("Acme", "SUP-1").is_ok());

    let mut po = CreatePurchaseOrderArgs {
        po_number: " ".into(),
        supplier_id: "sup".into(),
        expected_date: None,
        notes: None,
        location_id: None,
        lines: vec![],
    };
    let err = validate_create_purchase_order_args(&po).unwrap_err();
    assert!(
        matches!(err, PurchasingError::Invalid(ref m) if m.contains("po_number")),
        "{err:?}"
    );
    po.po_number = "PO-1".into();
    assert!(validate_create_purchase_order_args(&po).is_ok());
}

#[test]
fn status_for_update_blank_and_padded_arms() {
    assert_eq!(status_for_update(None, "inactive"), "inactive");
    assert_eq!(status_for_update(Some(""), "inactive"), "inactive");
    assert_eq!(status_for_update(Some("   "), "active"), "active");
    assert_eq!(
        status_for_update(Some("  inactive  "), "active"),
        "inactive"
    );
    assert_eq!(status_for_update(Some("active"), "inactive"), "active");
}

#[test]
fn supplier_bodies_trim_and_preserve_status() {
    let conn = temp_conn();
    assert!(run_list_suppliers(&conn).unwrap().is_empty());
    assert!(run_get_supplier(&conn, "ghost").unwrap().is_none());

    let created = run_create_supplier(&conn, &supplier_args()).unwrap();
    assert_eq!(created.code, "SUP-1");
    assert_eq!(created.name, "Acme");
    assert_eq!(run_list_suppliers(&conn).unwrap().len(), 1);
    assert_eq!(
        run_get_supplier(&conn, &created.id).unwrap().unwrap().id,
        created.id
    );

    // Deactivate, then edit without a status: MSL-41 preservation.
    let inactive = run_update_supplier(&conn, &update_args(&created.id, Some("inactive"))).unwrap();
    assert_eq!(inactive.status, "inactive");
    let edited = run_update_supplier(&conn, &update_args(&created.id, None)).unwrap();
    assert_eq!(edited.name, "Acme Renamed");
    assert_eq!(
        edited.status, "inactive",
        "omitted status must not resurrect"
    );
}

#[test]
fn purchase_order_bodies_trim_sku_and_receive_with_damage() {
    let conn = temp_conn();
    let supplier = run_create_supplier(&conn, &supplier_args()).unwrap();
    Store::new(&conn)
        .create_product(
            "SKU-1",
            "Widget",
            foundation::Money {
                minor_units: 2000,
                currency: "IDR".parse().unwrap(),
            },
            None,
            None,
            0,
            None,
        )
        .unwrap();

    // A padded SKU is stored trimmed, so the order stays receivable.
    let po = run_create_purchase_order(
        &conn,
        &CreatePurchaseOrderArgs {
            po_number: " PO-1 ".into(),
            supplier_id: supplier.id.clone(),
            expected_date: None,
            notes: None,
            location_id: None,
            lines: vec![PoLineInput {
                sku: " SKU-1 ".into(),
                product_name: "Widget".into(),
                qty: 5,
                unit_cost_minor: 1000,
            }],
        },
    )
    .unwrap();
    assert_eq!(po.po_number, "PO-1");
    assert_eq!(po.lines[0].sku, "SKU-1");
    assert_eq!(run_list_purchase_orders(&conn).unwrap().len(), 1);
    assert_eq!(
        run_get_purchase_order(&conn, &po.id).unwrap().unwrap().id,
        po.id
    );
    assert!(run_get_purchase_order(&conn, "ghost").unwrap().is_none());

    // Bogus status refuses as a typed core failure.
    let err = run_update_po_status(
        &conn,
        &UpdatePoStatusArgs {
            id: po.id.clone(),
            status: "banana".into(),
        },
    )
    .unwrap_err();
    assert!(matches!(err, PurchasingError::Core(_)), "{err:?}");

    let approved = run_update_po_status(
        &conn,
        &UpdatePoStatusArgs {
            id: po.id.clone(),
            status: "approved".into(),
        },
    )
    .unwrap();
    assert_eq!(approved.status, "approved");

    let received = run_receive_purchase_order_with_lines(
        &conn,
        &po.id,
        &[ReceivePoLineDto {
            line_id: po.lines[0].id.clone(),
            received_qty: 4,
            damaged_qty: 1,
        }],
    )
    .unwrap();
    assert_eq!(received.lines[0].received_qty, 4);
    assert_eq!(received.lines[0].damaged_qty, 1);
}

#[test]
fn receive_in_full_body() {
    let conn = temp_conn();
    let supplier = run_create_supplier(&conn, &supplier_args()).unwrap();
    Store::new(&conn)
        .create_product(
            "SKU-1",
            "Widget",
            foundation::Money {
                minor_units: 2000,
                currency: "IDR".parse().unwrap(),
            },
            None,
            None,
            0,
            None,
        )
        .unwrap();
    let po = run_create_purchase_order(
        &conn,
        &CreatePurchaseOrderArgs {
            po_number: "PO-2".into(),
            supplier_id: supplier.id,
            expected_date: None,
            notes: None,
            location_id: None,
            lines: vec![PoLineInput {
                sku: "SKU-1".into(),
                product_name: "Widget".into(),
                qty: 2,
                unit_cost_minor: 1000,
            }],
        },
    )
    .unwrap();
    run_update_po_status(
        &conn,
        &UpdatePoStatusArgs {
            id: po.id.clone(),
            status: "approved".into(),
        },
    )
    .unwrap();
    let received = run_receive_purchase_order(&conn, &po.id).unwrap();
    assert_eq!(received.lines[0].received_qty, 2);
}
