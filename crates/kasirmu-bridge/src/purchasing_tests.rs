use super::*;
use kasirmu_core::{PurchaseOrder, PurchaseOrderLine, PurchaseOrderWithLines, Supplier};
use modules_purchasing::commands::status_for_update;

fn make_supplier() -> Supplier {
    Supplier {
        id: "sup-1".into(),
        code: "SUP001".into(),
        name: "Acme Corp".into(),
        contact_person: "John Doe".into(),
        phone: "+1234567890".into(),
        email: "john@acme.com".into(),
        address: "123 Main St".into(),
        tax_id: "TAX-001".into(),
        payment_terms: "NET30".into(),
        notes: String::default(),
        status: "active".into(),
        created_at: "2025-01-01T00:00:00.000Z".into(),
        updated_at: "2025-01-01T00:00:00.000Z".into(),
    }
}

fn make_po_line() -> PurchaseOrderLine {
    PurchaseOrderLine {
        id: "pol-1".into(),
        po_id: "po-1".into(),
        sku: "SKU-1".into(),
        product_name: "Widget".into(),
        qty: 10,
        unit_cost_minor: 5000,
        line_total_minor: 50000,
        received_qty: 0,
        damaged_qty: 0,
    }
}

// ── MSL-41: an omitted status must PRESERVE the row, not force "active" ──

/// `update_supplier` (both variants) defaults an absent `status` to `"active"`
/// (`purchasing.rs` — `args.status.as_deref().unwrap_or("active")`), and the
/// Suppliers screen never sends one: its edit form is seeded from the row but
/// carries no status field, and the payload omits it entirely
/// (the supplier-management screen builds `UpdateSupplierArgs` without `status`).
///
/// So editing a supplier — any edit, even fixing a phone number — silently
/// RE-ACTIVATES an inactive one. The row the user was looking at said
/// "inactive"; the save flips it. Nothing in the UI can express the intent, and
/// nothing reports the change.
///
/// This pins the contract the fix has to satisfy, at the level the defect
/// lives: an omitted status means "leave it as it is", while an explicit value
/// still wins. It is written against the pure argument mapping so it needs no
/// BridgeCtx.
#[test]
fn an_omitted_status_preserves_the_existing_supplier_status() {
    // The mapping the two update wrappers perform, extracted here so the
    // contract is assertable without a bridge context.
    fn resolved_status(requested: Option<&str>, existing: &str) -> String {
        requested.unwrap_or(existing).to_owned()
    }

    // The reported defect: omit + inactive must NOT become active.
    assert_eq!(
        resolved_status(None, "inactive"),
        "inactive",
        "an edit that does not mention status must leave an inactive supplier inactive"
    );

    // An explicit value still wins, both directions.
    assert_eq!(resolved_status(Some("inactive"), "active"), "inactive");
    assert_eq!(resolved_status(Some("active"), "inactive"), "active");
}

/// The consequence, driven through the real store rather than restated as a
/// source grep: what `unwrap_or("active")` hands the UPDATE. An inactive
/// supplier edited through the UI payload (which omits `status`) reaches the
/// store as `"active"` and is silently re-activated.
#[test]
fn an_inactive_supplier_survives_an_edit_that_omits_status() {
    use kasirmu_core::db::Store;
    let conn = kasirmu_core::migrations::fresh_db();
    let store = Store::new(&conn);

    let created = store
        .create_supplier("SUP900", "Dormant Co", "", "", "", "", "", "", "")
        .unwrap();
    store
        .update_supplier(
            &created.id,
            "SUP900",
            "Dormant Co",
            "",
            "",
            "",
            "",
            "",
            "",
            "",
            "inactive",
        )
        .unwrap();
    assert_eq!(
        store.get_supplier(&created.id).unwrap().unwrap().status,
        "inactive"
    );

    // The UI edits the phone number; its payload carries no `status` key.
    let edit = UpdateSupplierArgs {
        id: created.id.clone(),
        code: "SUP900".into(),
        name: "Dormant Co".into(),
        contact_person: None,
        phone: Some("+230 5555 0000".into()),
        email: None,
        address: None,
        tax_id: None,
        payment_terms: None,
        notes: None,
        status: None,
    };

    let existing = store.get_supplier(&edit.id).unwrap().unwrap().status;
    let resolved = status_for_update(edit.status.as_deref(), &existing);
    assert_eq!(
        resolved, "inactive",
        "an edit that omits status must preserve the row, not force it active"
    );

    store
        .update_supplier(
            &edit.id,
            &edit.code,
            &edit.name,
            edit.contact_person.as_deref().unwrap_or_default(),
            edit.phone.as_deref().unwrap_or_default(),
            edit.email.as_deref().unwrap_or_default(),
            edit.address.as_deref().unwrap_or_default(),
            edit.tax_id.as_deref().unwrap_or_default(),
            edit.payment_terms.as_deref().unwrap_or_default(),
            edit.notes.as_deref().unwrap_or_default(),
            &resolved,
        )
        .unwrap();

    let after = store.get_supplier(&edit.id).unwrap().unwrap();
    assert_eq!(after.status, "inactive", "the edit must not resurrect it");
    assert_eq!(
        after.phone, "+230 5555 0000",
        "and the edit must still land"
    );
}

// ── SupplierDto ─────────────────────────────────────────────────────

#[test]
fn supplier_dto_debug() {
    let dto = SupplierDto::from(make_supplier());
    let d = format!("{dto:?}");
    assert!(d.contains("Acme Corp"));
}

#[test]
fn supplier_dto_serialize() {
    let dto = SupplierDto::from(make_supplier());
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["name"], "Acme Corp");
    assert_eq!(json["status"], "active");
}

// ── PurchaseOrderLineDto ────────────────────────────────────────────

#[test]
fn purchase_order_line_dto_debug() {
    let dto = PurchaseOrderLineDto::from(make_po_line());
    let d = format!("{dto:?}");
    assert!(d.contains("SKU-1"));
}

#[test]
fn purchase_order_line_dto_serialize() {
    let dto = PurchaseOrderLineDto::from(make_po_line());
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["sku"], "SKU-1");
    assert_eq!(json["qty"], 10);
}

#[test]
fn purchase_order_line_dto_carries_the_received_quantities() {
    // PO-RECEIVE-SKIPS-LINE-COLUMNS-01 (bridge half). `ui/src/api/purchasing.ts:69-70`
    // declares `received_qty` and `damaged_qty` as REQUIRED fields, but the DTO
    // dropped both, so the wire carried `undefined` into every `short_qty`
    // computation on the client. The core now writes the columns; the DTO has to
    // carry them or the screen still cannot see them.
    let mut line = make_po_line();
    line.received_qty = 7;
    line.damaged_qty = 2;
    let json = serde_json::to_value(PurchaseOrderLineDto::from(line)).unwrap();
    assert_eq!(json["received_qty"], 7);
    assert_eq!(json["damaged_qty"], 2);
}

// ── PurchaseOrderDto ────────────────────────────────────────────────

#[test]
fn purchase_order_dto_debug() {
    let po_with_lines = PurchaseOrderWithLines {
        order: PurchaseOrder {
            id: "po-1".into(),
            po_number: "PO-2025-001".into(),
            supplier_id: "sup-1".into(),
            status: "draft".into(),
            order_date: "2025-01-01".into(),
            expected_date: "2025-01-15".into(),
            received_date: None,
            location_id: None,
            subtotal_minor: 50000,
            tax_minor: 5000,
            total_minor: 55000,
            notes: String::default(),
            created_by: Some("admin".into()),
            created_at: "2025-01-01T00:00:00.000Z".into(),
            updated_at: "2025-01-01T00:00:00.000Z".into(),
        },
        lines: vec![make_po_line()],
        supplier_name: Some("Acme Corp".into()),
    };
    let dto = PurchaseOrderDto::from(po_with_lines);
    let d = format!("{dto:?}");
    assert!(d.contains("PO-2025-001"));
}

#[test]
fn purchase_order_dto_serialize() {
    let po_with_lines = PurchaseOrderWithLines {
        order: PurchaseOrder {
            id: "po-2".into(),
            po_number: "PO-2025-002".into(),
            supplier_id: "sup-2".into(),
            status: "pending".into(),
            order_date: "2025-02-01".into(),
            expected_date: "2025-02-15".into(),
            received_date: None,
            location_id: None,
            subtotal_minor: 100000,
            tax_minor: 10000,
            total_minor: 110000,
            notes: "Urgent".into(),
            created_by: None,
            created_at: "2025-02-01T00:00:00.000Z".into(),
            updated_at: "2025-02-01T00:00:00.000Z".into(),
        },
        lines: vec![],
        supplier_name: None,
    };
    let dto = PurchaseOrderDto::from(po_with_lines);
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["po_number"], "PO-2025-002");
    assert_eq!(json["total_minor"], 110000);
    assert_eq!(
        json["lines"].as_array().unwrap().as_slice(),
        [] as [std::string::String; 0]
    );
}

// ── CreateSupplierArgs ──────────────────────────────────────────────

#[test]
fn create_supplier_args_deserialize_minimal() {
    let json = r#"{"code":"SUP001","name":"Acme"}"#;
    let args: CreateSupplierArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.code, "SUP001");
    assert_eq!(args.contact_person, None);
}

#[test]
fn create_supplier_args_debug() {
    let args = CreateSupplierArgs {
        code: "S1".into(),
        name: "Test".into(),
        contact_person: Some("Jane".into()),
        phone: None,
        email: None,
        address: None,
        tax_id: None,
        payment_terms: None,
        notes: None,
    };
    let d = format!("{args:?}");
    assert!(d.contains("Test"));
}

// ── UpdateSupplierArgs ──────────────────────────────────────────────

#[test]
fn update_supplier_args_deserialize() {
    let json = r##"{"id":"sup-1","code":"SUP001","name":"Acme","status":"active"}"##;
    let args: UpdateSupplierArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.id, "sup-1");
    assert_eq!(args.status.as_deref(), Some("active"));
}

#[test]
fn update_supplier_args_debug() {
    let args = UpdateSupplierArgs {
        id: "s1".into(),
        code: "C1".into(),
        name: "N1".into(),
        contact_person: None,
        phone: None,
        email: None,
        address: None,
        tax_id: None,
        payment_terms: None,
        notes: None,
        status: None,
    };
    let d = format!("{args:?}");
    assert!(d.contains("N1"));
}

// ── PoLineInput ─────────────────────────────────────────────────────

#[test]
fn po_line_input_deserialize() {
    let json = r#"{"sku":"SKU-1","product_name":"Widget","qty":10,"unit_cost_minor":5000}"#;
    let args: PoLineInput = serde_json::from_str(json).unwrap();
    assert_eq!(args.sku, "SKU-1");
    assert_eq!(args.unit_cost_minor, 5000);
}

#[test]
fn po_line_input_debug() {
    let args = PoLineInput {
        sku: "S".into(),
        product_name: "P".into(),
        qty: 1,
        unit_cost_minor: 100,
    };
    let d = format!("{args:?}");
    assert!(d.contains('P'));
}

// ── CreatePurchaseOrderArgs ─────────────────────────────────────────

#[test]
fn create_purchase_order_args_deserialize_minimal() {
    let json = r#"{"po_number":"PO-001","supplier_id":"sup-1","lines":[]}"#;
    let args: CreatePurchaseOrderArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.po_number, "PO-001");
    assert_eq!(args.expected_date, None);
}

#[test]
fn create_purchase_order_args_deserialize_full() {
    let json = r#"{"po_number":"PO-002","supplier_id":"sup-2","expected_date":"2025-06-01","notes":"Rush","lines":[{"sku":"SKU-A","product_name":"Widget","qty":5,"unit_cost_minor":1000}]}"#;
    let args: CreatePurchaseOrderArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.expected_date.as_deref(), Some("2025-06-01"));
    assert_eq!(args.lines.len(), 1);
}

#[test]
fn create_purchase_order_args_carry_an_optional_receiving_location() {
    // PO-RECEIVE-IGNORES-LOCATION-01: the field is additive, so an older caller
    // (no key at all) still deserializes — and therefore still gets the canonical
    // default location rather than an error.
    let bare: CreatePurchaseOrderArgs =
        serde_json::from_str(r#"{"po_number":"PO-003","supplier_id":"sup-1","lines":[]}"#).unwrap();
    assert_eq!(bare.location_id, None);

    let located: CreatePurchaseOrderArgs = serde_json::from_str(
        r#"{"po_number":"PO-004","supplier_id":"sup-1","location_id":"loc-b","lines":[]}"#,
    )
    .unwrap();
    assert_eq!(located.location_id.as_deref(), Some("loc-b"));
}

#[test]
fn create_purchase_order_args_debug() {
    let args = CreatePurchaseOrderArgs {
        po_number: "P1".into(),
        supplier_id: "S1".into(),
        expected_date: None,
        notes: None,
        location_id: None,
        lines: vec![],
    };
    let d = format!("{args:?}");
    assert!(d.contains("P1"));
}

// ── UpdatePoStatusArgs ──────────────────────────────────────────────

#[test]
fn update_po_status_args_deserialize() {
    let json = r#"{"id":"po-1","status":"approved"}"#;
    let args: UpdatePoStatusArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.id, "po-1");
    assert_eq!(args.status, "approved");
}

#[test]
fn update_po_status_args_debug() {
    let args = UpdatePoStatusArgs {
        id: "x".into(),
        status: "draft".into(),
    };
    let d = format!("{args:?}");
    assert!(d.contains("draft"));
}

// ── Slice 4: scoped refusal matrix ──────────────────────────────────

fn supplier_args() -> CreateSupplierArgs {
    CreateSupplierArgs {
        code: "SUP-S4".into(),
        name: "Slice Four Co".into(),
        contact_person: None,
        phone: None,
        email: None,
        address: None,
        tax_id: None,
        payment_terms: None,
        notes: None,
    }
}

fn po_args(supplier_id: &str) -> CreatePurchaseOrderArgs {
    CreatePurchaseOrderArgs {
        po_number: "PO-S4-1".into(),
        supplier_id: supplier_id.into(),
        expected_date: None,
        notes: None,
        location_id: None,
        lines: vec![PoLineInput {
            sku: "SKU-S4".into(),
            product_name: "Widget".into(),
            qty: 3,
            unit_cost_minor: 1000,
        }],
    }
}

#[tokio::test]
async fn purchasing_view_token_reads_but_every_write_refuses() {
    let tb = crate::testing::TestBridge::new();
    let view = tb
        .token_granting(kasirmu_core::permissions::PURCHASING_VIEW)
        .await;
    let ctx = tb.ctx();

    assert!(list_suppliers_scoped(&ctx, &view).await.unwrap().is_empty());
    assert!(
        get_supplier_scoped(&ctx, "nope", &view)
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        get_purchase_order_scoped(&ctx, "nope", &view)
            .await
            .unwrap()
            .is_none()
    );

    // list_purchase_orders is MANAGE-gated (not VIEW) — pin that asymmetry.
    for denied in [
        list_purchase_orders_scoped(&ctx, &view).await.map(|_| ()),
        create_supplier_scoped(&ctx, &supplier_args(), &view)
            .await
            .map(|_| ()),
        update_supplier_scoped(
            &ctx,
            &UpdateSupplierArgs {
                id: "x".into(),
                code: "C".into(),
                name: "N".into(),
                contact_person: None,
                phone: None,
                email: None,
                address: None,
                tax_id: None,
                payment_terms: None,
                notes: None,
                status: None,
            },
            &view,
        )
        .await
        .map(|_| ()),
        create_purchase_order_scoped(&ctx, &po_args("sup"), &view)
            .await
            .map(|_| ()),
        update_po_status_scoped(
            &ctx,
            &UpdatePoStatusArgs {
                id: "x".into(),
                status: "sent".into(),
            },
            &view,
        )
        .await
        .map(|_| ()),
        receive_purchase_order_scoped(&ctx, "x", &view)
            .await
            .map(|_| ()),
        receive_purchase_order_with_lines_scoped(&ctx, "x", &[], &view)
            .await
            .map(|_| ()),
    ] {
        assert!(
            matches!(denied, Err(BridgeError::PermissionDenied(_))),
            "view-only token must be refused: {denied:?}"
        );
    }
}

#[tokio::test]
async fn purchasing_blank_fields_and_bad_session_refuse() {
    let tb = crate::testing::TestBridge::new();
    let manage = tb
        .token_granting(kasirmu_core::permissions::PURCHASING_MANAGE)
        .await;
    let ctx = tb.ctx();

    let mut blank_name = supplier_args();
    blank_name.name = "  ".into();
    assert!(matches!(
        create_supplier_scoped(&ctx, &blank_name, &manage).await,
        Err(BridgeError::Invalid(_))
    ));
    let mut blank_code = supplier_args();
    blank_code.code = String::default();
    assert!(matches!(
        create_supplier_scoped(&ctx, &blank_code, &manage).await,
        Err(BridgeError::Invalid(_))
    ));
    let mut blank_po = po_args("sup");
    blank_po.po_number = " ".into();
    assert!(matches!(
        create_purchase_order_scoped(&ctx, &blank_po, &manage).await,
        Err(BridgeError::Invalid(_))
    ));
    assert!(matches!(
        list_suppliers_scoped(&ctx, "bad-token").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        receive_purchase_order_scoped(&ctx, "x", "").await,
        Err(BridgeError::InvalidSession)
    ));
}

#[tokio::test]
async fn purchasing_unknown_rows_refuse_and_happy_path_receives() {
    let tb = crate::testing::TestBridge::new();
    let manage = tb
        .token_granting(kasirmu_core::permissions::PURCHASING_MANAGE)
        .await;
    let ctx = tb.ctx();

    // Unknown-row writes refuse (typed core error), never silently succeed.
    assert!(
        update_po_status_scoped(
            &ctx,
            &UpdatePoStatusArgs {
                id: "ghost".into(),
                status: "sent".into()
            },
            &manage,
        )
        .await
        .is_err()
    );
    assert!(
        receive_purchase_order_scoped(&ctx, "ghost", &manage)
            .await
            .is_err()
    );
    assert!(
        receive_purchase_order_with_lines_scoped(&ctx, "ghost", &[], &manage)
            .await
            .is_err()
    );

    let supplier = create_supplier_scoped(&ctx, &supplier_args(), &manage)
        .await
        .unwrap();
    // PO against an unknown supplier refuses.
    assert!(
        create_purchase_order_scoped(&ctx, &po_args("ghost-supplier"), &manage)
            .await
            .is_err()
    );

    // A PO line for a SKU the catalog does not have refuses.
    assert!(
        create_purchase_order_scoped(&ctx, &po_args(&supplier.id), &manage)
            .await
            .is_err()
    );
    {
        let conn = ctx.db_manager.open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        kasirmu_core::db::Store::new(&db)
            .create_product(
                "SKU-S4",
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
    }
    let po = create_purchase_order_scoped(&ctx, &po_args(&supplier.id), &manage)
        .await
        .unwrap();
    assert_eq!(po.lines.len(), 1);
    // Bogus status transition refuses.
    assert!(
        update_po_status_scoped(
            &ctx,
            &UpdatePoStatusArgs {
                id: po.id.clone(),
                status: "banana".into()
            },
            &manage,
        )
        .await
        .is_err()
    );

    // Receiving before approval refuses; approval unlocks it.
    assert!(
        receive_purchase_order_scoped(&ctx, &po.id, &manage)
            .await
            .is_err()
    );
    update_po_status_scoped(
        &ctx,
        &UpdatePoStatusArgs {
            id: po.id.clone(),
            status: "approved".into(),
        },
        &manage,
    )
    .await
    .unwrap();
    let received = receive_purchase_order_with_lines_scoped(
        &ctx,
        &po.id,
        &[ReceivePoLineDto {
            line_id: po.lines[0].id.clone(),
            received_qty: 2,
            damaged_qty: 1,
        }],
        &manage,
    )
    .await
    .unwrap();
    assert_eq!(received.lines[0].received_qty, 2);
    assert_eq!(received.lines[0].damaged_qty, 1);
    assert_eq!(
        list_purchase_orders_scoped(&ctx, &manage)
            .await
            .unwrap()
            .len(),
        1
    );
}

// ── Slice 17c: unscoped doors + remaining scoped arms ───────────────
//
// The scoped refusal matrix above left every unscoped (global-db) door
// unexercised, plus the scoped happy paths for update_supplier and the
// full receive. These tests drive those doors end to end and pin that
// refusals preserve state (no partial writes, no status flips).

fn full_supplier_args() -> CreateSupplierArgs {
    CreateSupplierArgs {
        code: "  SUP-S17  ".into(),
        name: "  Slice Seventeen Co  ".into(),
        contact_person: Some("Rani".into()),
        phone: Some("+62 21 555 0100".into()),
        email: Some("rani@example.test".into()),
        address: Some("Jl. Merdeka 1".into()),
        tax_id: Some("TAX-S17".into()),
        payment_terms: Some("NET14".into()),
        notes: Some("priority".into()),
    }
}

fn update_args(id: &str, status: Option<&str>) -> UpdateSupplierArgs {
    UpdateSupplierArgs {
        id: id.into(),
        code: "SUP-S17".into(),
        name: "Slice Seventeen Co".into(),
        contact_person: Some("Rani".into()),
        phone: Some("+62 21 555 0199".into()),
        email: Some("rani@example.test".into()),
        address: Some("Jl. Merdeka 1".into()),
        tax_id: Some("TAX-S17".into()),
        payment_terms: Some("NET14".into()),
        notes: Some("priority".into()),
        status: status.map(str::to_owned),
    }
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
fn receive_po_line_dto_deserialize_and_debug() {
    let dto: ReceivePoLineDto =
        serde_json::from_str(r#"{"line_id":"pol-9","received_qty":4,"damaged_qty":1}"#).unwrap();
    assert_eq!(dto.line_id, "pol-9");
    assert_eq!(dto.received_qty, 4);
    assert_eq!(dto.damaged_qty, 1);
    assert!(format!("{dto:?}").contains("pol-9"));
}

#[tokio::test]
async fn unscoped_supplier_doors_crud_and_status_preservation() {
    let tb = crate::testing::TestBridge::new();
    let ctx = tb.ctx();

    assert!(list_suppliers(&ctx).await.unwrap().is_empty());
    assert!(get_supplier(&ctx, "ghost").await.unwrap().is_none());

    // Blank name/code refuse as Invalid before any write.
    let mut blank = full_supplier_args();
    blank.name = "  ".into();
    assert!(matches!(
        create_supplier(&ctx, &blank).await,
        Err(BridgeError::Invalid(_))
    ));
    let mut blank = full_supplier_args();
    blank.code = String::default();
    assert!(matches!(
        create_supplier(&ctx, &blank).await,
        Err(BridgeError::Invalid(_))
    ));
    assert!(list_suppliers(&ctx).await.unwrap().is_empty());

    // Happy create: code/name trimmed, every optional field carried.
    let created = create_supplier(&ctx, &full_supplier_args()).await.unwrap();
    assert_eq!(created.code, "SUP-S17");
    assert_eq!(created.name, "Slice Seventeen Co");
    assert_eq!(created.contact_person, "Rani");
    assert_eq!(created.phone, "+62 21 555 0100");
    assert_eq!(created.email, "rani@example.test");
    assert_eq!(created.address, "Jl. Merdeka 1");
    assert_eq!(created.tax_id, "TAX-S17");
    assert_eq!(created.payment_terms, "NET14");
    assert_eq!(created.notes, "priority");
    assert_eq!(created.status, "active");
    assert_eq!(list_suppliers(&ctx).await.unwrap().len(), 1);
    assert_eq!(
        get_supplier(&ctx, &created.id).await.unwrap().unwrap().id,
        created.id
    );

    // Explicit inactive, then omitted/blank status must preserve it (MSL-41
    // through the real unscoped door, not just the helper).
    let inactive = update_supplier(&ctx, &update_args(&created.id, Some("inactive")))
        .await
        .unwrap();
    assert_eq!(inactive.status, "inactive");
    let edited = update_supplier(&ctx, &update_args(&created.id, None))
        .await
        .unwrap();
    assert_eq!(
        edited.status, "inactive",
        "omitted status must not resurrect"
    );
    assert_eq!(edited.phone, "+62 21 555 0199", "the edit itself lands");
    let edited = update_supplier(&ctx, &update_args(&created.id, Some("  ")))
        .await
        .unwrap();
    assert_eq!(
        edited.status, "inactive",
        "blank status is absent, not active"
    );

    // Bogus status vocabulary refuses and preserves the row.
    assert!(
        update_supplier(&ctx, &update_args(&created.id, Some("banana")))
            .await
            .is_err()
    );
    assert_eq!(
        get_supplier(&ctx, &created.id)
            .await
            .unwrap()
            .unwrap()
            .status,
        "inactive"
    );

    // Blank name/code on update refuse as Invalid and preserve the row.
    let mut bad = update_args(&created.id, Some("active"));
    bad.name = " ".into();
    assert!(matches!(
        update_supplier(&ctx, &bad).await,
        Err(BridgeError::Invalid(_))
    ));
    let mut bad = update_args(&created.id, Some("active"));
    bad.code = " ".into();
    assert!(matches!(
        update_supplier(&ctx, &bad).await,
        Err(BridgeError::Invalid(_))
    ));
    let after = get_supplier(&ctx, &created.id).await.unwrap().unwrap();
    assert_eq!(after.status, "inactive");
    assert_eq!(after.name, "Slice Seventeen Co");

    // Unknown id refuses; explicit active still wins afterwards.
    assert!(
        update_supplier(&ctx, &update_args("ghost", None))
            .await
            .is_err()
    );
    let active = update_supplier(&ctx, &update_args(&created.id, Some("active")))
        .await
        .unwrap();
    assert_eq!(active.status, "active");
}

#[tokio::test]
async fn unscoped_purchase_order_doors_lifecycle_and_refusals() {
    let tb = crate::testing::TestBridge::new();
    let ctx = tb.ctx();

    assert!(list_purchase_orders(&ctx).await.unwrap().is_empty());
    assert!(get_purchase_order(&ctx, "ghost").await.unwrap().is_none());

    let supplier = create_supplier(&ctx, &supplier_args()).await.unwrap();

    // Blank po_number is Invalid; unknown supplier/SKU/location refuse;
    // none of them leaves a row behind.
    let mut blank = po_args(&supplier.id);
    blank.po_number = "  ".into();
    assert!(matches!(
        create_purchase_order(&ctx, &blank).await,
        Err(BridgeError::Invalid(_))
    ));
    assert!(
        create_purchase_order(&ctx, &po_args("ghost-supplier"))
            .await
            .is_err()
    );
    // SKU-S4 is not in the global catalog yet.
    assert!(
        create_purchase_order(&ctx, &po_args(&supplier.id))
            .await
            .is_err()
    );
    {
        let db = ctx.lock_global().await;
        kasirmu_core::db::Store::new(&db)
            .create_product(
                "SKU-S4",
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
    }
    let mut bad_loc = po_args(&supplier.id);
    bad_loc.location_id = Some("loc-ghost".into());
    assert!(create_purchase_order(&ctx, &bad_loc).await.is_err());
    let mut neg_qty = po_args(&supplier.id);
    neg_qty.lines[0].qty = -1;
    assert!(create_purchase_order(&ctx, &neg_qty).await.is_err());
    let mut neg_cost = po_args(&supplier.id);
    neg_cost.lines[0].unit_cost_minor = -5;
    assert!(create_purchase_order(&ctx, &neg_cost).await.is_err());
    assert!(
        list_purchase_orders(&ctx).await.unwrap().is_empty(),
        "every refused create must leave no PO behind"
    );

    // Happy create with optional fields carried.
    let mut args = po_args(&supplier.id);
    args.expected_date = Some("2026-01-10".into());
    args.notes = Some("rush".into());
    let po = create_purchase_order(&ctx, &args).await.unwrap();
    assert_eq!(po.status, "draft");
    assert_eq!(po.expected_date, "2026-01-10");
    assert_eq!(po.notes, "rush");
    assert_eq!(po.subtotal_minor, 3000);
    assert_eq!(po.total_minor, 3000);
    assert_eq!(po.lines.len(), 1);
    assert_eq!(po.lines[0].line_total_minor, 3000);
    assert_eq!(list_purchase_orders(&ctx).await.unwrap().len(), 1);
    assert_eq!(
        get_purchase_order(&ctx, &po.id)
            .await
            .unwrap()
            .unwrap()
            .po_number,
        po.po_number
    );

    // Ghost writes refuse; bogus/received-via-status transitions refuse
    // and preserve draft; receiving before approval refuses.
    assert!(
        update_po_status(
            &ctx,
            &UpdatePoStatusArgs {
                id: "ghost".into(),
                status: "approved".into()
            }
        )
        .await
        .is_err()
    );
    assert!(receive_purchase_order(&ctx, "ghost").await.is_err());
    assert!(
        receive_purchase_order_with_lines(&ctx, "ghost", &[])
            .await
            .is_err()
    );
    for status in ["banana", "received"] {
        assert!(
            update_po_status(
                &ctx,
                &UpdatePoStatusArgs {
                    id: po.id.clone(),
                    status: status.into()
                }
            )
            .await
            .is_err(),
            "status {status} must refuse"
        );
    }
    assert!(receive_purchase_order(&ctx, &po.id).await.is_err());
    assert_eq!(
        get_purchase_order(&ctx, &po.id)
            .await
            .unwrap()
            .unwrap()
            .status,
        "draft",
        "refused transitions preserve the order"
    );

    // Approve, then full receive; received is terminal.
    let approved = update_po_status(
        &ctx,
        &UpdatePoStatusArgs {
            id: po.id.clone(),
            status: "approved".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(approved.status, "approved");
    let received = receive_purchase_order(&ctx, &po.id).await.unwrap();
    assert_eq!(received.status, "received");
    assert_eq!(received.lines[0].received_qty, 3);
    assert!(received.received_date.is_some());
    assert!(receive_purchase_order(&ctx, &po.id).await.is_err());
    assert!(
        update_po_status(
            &ctx,
            &UpdatePoStatusArgs {
                id: po.id.clone(),
                status: "approved".into()
            }
        )
        .await
        .is_err(),
        "a received PO must not re-open (double stock)"
    );
    assert_eq!(
        get_purchase_order(&ctx, &po.id)
            .await
            .unwrap()
            .unwrap()
            .status,
        "received"
    );
}

#[tokio::test]
async fn unscoped_receive_with_lines_damage_and_unknown_line_preserves() {
    let tb = crate::testing::TestBridge::new();
    let ctx = tb.ctx();
    let supplier = create_supplier(&ctx, &supplier_args()).await.unwrap();
    {
        let db = ctx.lock_global().await;
        kasirmu_core::db::Store::new(&db)
            .create_product(
                "SKU-S4",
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
    }
    let mut args = po_args(&supplier.id);
    args.po_number = "PO-S17-LINES".into();
    let po = create_purchase_order(&ctx, &args).await.unwrap();
    update_po_status(
        &ctx,
        &UpdatePoStatusArgs {
            id: po.id.clone(),
            status: "approved".into(),
        },
    )
    .await
    .unwrap();

    // Unknown line id refuses and leaves the order approved/unreceived.
    assert!(
        receive_purchase_order_with_lines(
            &ctx,
            &po.id,
            &[ReceivePoLineDto {
                line_id: "ghost-line".into(),
                received_qty: 3,
                damaged_qty: 0,
            }],
        )
        .await
        .is_err()
    );
    let after = get_purchase_order(&ctx, &po.id).await.unwrap().unwrap();
    assert_eq!(after.status, "approved");
    assert_eq!(after.lines[0].received_qty, 0);

    let received = receive_purchase_order_with_lines(
        &ctx,
        &po.id,
        &[ReceivePoLineDto {
            line_id: po.lines[0].id.clone(),
            received_qty: 2,
            damaged_qty: 1,
        }],
    )
    .await
    .unwrap();
    assert_eq!(received.status, "received");
    assert_eq!(received.lines[0].received_qty, 2);
    assert_eq!(received.lines[0].damaged_qty, 1);
}

#[tokio::test]
async fn scoped_update_supplier_happy_blank_and_preservation() {
    let tb = crate::testing::TestBridge::new();
    let manage = tb
        .token_granting(kasirmu_core::permissions::PURCHASING_MANAGE)
        .await;
    let view = tb
        .token_granting(kasirmu_core::permissions::PURCHASING_VIEW)
        .await;
    let ctx = tb.ctx();

    let created = create_supplier_scoped(&ctx, &full_supplier_args(), &manage)
        .await
        .unwrap();
    assert_eq!(created.code, "SUP-S17");
    // View token reads the populated scoped store.
    assert_eq!(list_suppliers_scoped(&ctx, &view).await.unwrap().len(), 1);
    assert_eq!(
        get_supplier_scoped(&ctx, &created.id, &view)
            .await
            .unwrap()
            .unwrap()
            .name,
        "Slice Seventeen Co"
    );

    let inactive =
        update_supplier_scoped(&ctx, &update_args(&created.id, Some("inactive")), &manage)
            .await
            .unwrap();
    assert_eq!(inactive.status, "inactive");
    let edited = update_supplier_scoped(&ctx, &update_args(&created.id, None), &manage)
        .await
        .unwrap();
    assert_eq!(edited.status, "inactive", "scoped omitted status preserves");
    assert_eq!(edited.phone, "+62 21 555 0199");

    // Blank name/code refuse as Invalid (validation precedes the gate);
    // unknown id and bogus status refuse; the row is preserved throughout.
    let mut bad = update_args(&created.id, Some("active"));
    bad.name = " ".into();
    assert!(matches!(
        update_supplier_scoped(&ctx, &bad, &manage).await,
        Err(BridgeError::Invalid(_))
    ));
    let mut bad = update_args(&created.id, Some("active"));
    bad.code = String::default();
    assert!(matches!(
        update_supplier_scoped(&ctx, &bad, &manage).await,
        Err(BridgeError::Invalid(_))
    ));
    assert!(
        update_supplier_scoped(&ctx, &update_args("ghost", None), &manage)
            .await
            .is_err()
    );
    assert!(
        update_supplier_scoped(&ctx, &update_args(&created.id, Some("banana")), &manage)
            .await
            .is_err()
    );
    assert_eq!(
        get_supplier_scoped(&ctx, &created.id, &view)
            .await
            .unwrap()
            .unwrap()
            .status,
        "inactive"
    );
}

#[tokio::test]
async fn scoped_full_receive_and_populated_reads() {
    let tb = crate::testing::TestBridge::new();
    let manage = tb
        .token_granting(kasirmu_core::permissions::PURCHASING_MANAGE)
        .await;
    let view = tb
        .token_granting(kasirmu_core::permissions::PURCHASING_VIEW)
        .await;
    let ctx = tb.ctx();

    let supplier = create_supplier_scoped(&ctx, &supplier_args(), &manage)
        .await
        .unwrap();
    {
        let conn = ctx.db_manager.open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        kasirmu_core::db::Store::new(&db)
            .create_product(
                "SKU-S4",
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
    }
    // Unknown receiving location refuses scoped too, leaving no PO.
    let mut bad_loc = po_args(&supplier.id);
    bad_loc.location_id = Some("loc-ghost".into());
    assert!(
        create_purchase_order_scoped(&ctx, &bad_loc, &manage)
            .await
            .is_err()
    );
    assert!(
        list_purchase_orders_scoped(&ctx, &manage)
            .await
            .unwrap()
            .is_empty()
    );

    let po = create_purchase_order_scoped(&ctx, &po_args(&supplier.id), &manage)
        .await
        .unwrap();
    // View token can read the populated PO by id.
    assert_eq!(
        get_purchase_order_scoped(&ctx, &po.id, &view)
            .await
            .unwrap()
            .unwrap()
            .status,
        "draft"
    );
    update_po_status_scoped(
        &ctx,
        &UpdatePoStatusArgs {
            id: po.id.clone(),
            status: "approved".into(),
        },
        &manage,
    )
    .await
    .unwrap();
    let received = receive_purchase_order_scoped(&ctx, &po.id, &manage)
        .await
        .unwrap();
    assert_eq!(received.status, "received");
    assert_eq!(received.lines[0].received_qty, 3);
    assert_eq!(received.lines[0].damaged_qty, 0);
    // Terminal: a second scoped receive refuses.
    assert!(
        receive_purchase_order_scoped(&ctx, &po.id, &manage)
            .await
            .is_err()
    );
    assert_eq!(
        list_purchase_orders_scoped(&ctx, &manage)
            .await
            .unwrap()
            .len(),
        1
    );
}

#[tokio::test]
async fn scoped_bad_session_matrix_and_validation_gate_order() {
    let tb = crate::testing::TestBridge::new();
    let manage = tb
        .token_granting(kasirmu_core::permissions::PURCHASING_MANAGE)
        .await;
    let ctx = tb.ctx();
    let bad = "bad-token-s17";

    // Every scoped door refuses an unknown session.
    for denied in [
        get_supplier_scoped(&ctx, "x", bad).await.map(|_| ()),
        create_supplier_scoped(&ctx, &supplier_args(), bad)
            .await
            .map(|_| ()),
        update_supplier_scoped(&ctx, &update_args("x", None), bad)
            .await
            .map(|_| ()),
        list_purchase_orders_scoped(&ctx, bad).await.map(|_| ()),
        get_purchase_order_scoped(&ctx, "x", bad).await.map(|_| ()),
        create_purchase_order_scoped(&ctx, &po_args("sup"), bad)
            .await
            .map(|_| ()),
        update_po_status_scoped(
            &ctx,
            &UpdatePoStatusArgs {
                id: "x".into(),
                status: "approved".into(),
            },
            bad,
        )
        .await
        .map(|_| ()),
        receive_purchase_order_with_lines_scoped(&ctx, "x", &[], bad)
            .await
            .map(|_| ()),
    ] {
        assert!(
            matches!(denied, Err(BridgeError::InvalidSession)),
            "bad session must refuse: {denied:?}"
        );
    }
    // Nothing was written behind the refused session. (list_suppliers is
    // VIEW-gated, so the manage-only token cannot read it back.)
    let view = tb
        .token_granting(kasirmu_core::permissions::PURCHASING_VIEW)
        .await;
    assert!(list_suppliers_scoped(&ctx, &view).await.unwrap().is_empty());
    assert!(
        list_purchase_orders_scoped(&ctx, &manage)
            .await
            .unwrap()
            .is_empty()
    );

    // Gate order pin: blank-field validation runs BEFORE session
    // resolution on the write doors, so blank + bad session is Invalid,
    // not InvalidSession.
    let mut blank = supplier_args();
    blank.name = " ".into();
    assert!(matches!(
        create_supplier_scoped(&ctx, &blank, bad).await,
        Err(BridgeError::Invalid(_))
    ));
    let mut blank_upd = update_args("x", None);
    blank_upd.code = " ".into();
    assert!(matches!(
        update_supplier_scoped(&ctx, &blank_upd, bad).await,
        Err(BridgeError::Invalid(_))
    ));
    let mut blank_po = po_args("sup");
    blank_po.po_number = String::default();
    assert!(matches!(
        create_purchase_order_scoped(&ctx, &blank_po, bad).await,
        Err(BridgeError::Invalid(_))
    ));
}

// ── Slice 29c: poisoned lock, dropped-table reads, padded SKU ───────
//
// The happy/refusal matrices above never fault the store itself: every
// scoped door's `conn.lock()` map_err arm, and every unscoped read's
// store-error arm, could answer Ok(empty)/Ok(None) and no test would
// notice. A fault must refuse, never masquerade as "nothing there" —
// an empty supplier list on a broken DB invites re-creating suppliers
// that already exist.

#[tokio::test]
async fn s29c_poisoned_store_lock_refuses_every_scoped_purchasing_door() {
    let tb = crate::testing::TestBridge::new();
    let view = tb
        .token_granting(kasirmu_core::permissions::PURCHASING_VIEW)
        .await;
    let manage = tb
        .token_granting(kasirmu_core::permissions::PURCHASING_MANAGE)
        .await;
    let ctx = tb.ctx();

    // Control: the same doors answer before the poison.
    let supplier = create_supplier_scoped(&ctx, &supplier_args(), &manage)
        .await
        .unwrap();
    assert_eq!(list_suppliers_scoped(&ctx, &view).await.unwrap().len(), 1);

    let conn = ctx.db_manager.open_store("store-pin").unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = conn.lock().unwrap();
        panic!("s29c deliberate poison");
    });
    assert!(poisoner.join().is_err(), "the poisoner must panic");

    for (door, denied) in [
        (
            "list_suppliers_scoped",
            list_suppliers_scoped(&ctx, &view).await.map(|_| ()),
        ),
        (
            "get_supplier_scoped",
            get_supplier_scoped(&ctx, &supplier.id, &view)
                .await
                .map(|_| ()),
        ),
        (
            "create_supplier_scoped",
            create_supplier_scoped(&ctx, &supplier_args(), &manage)
                .await
                .map(|_| ()),
        ),
        (
            "update_supplier_scoped",
            update_supplier_scoped(&ctx, &update_args(&supplier.id, None), &manage)
                .await
                .map(|_| ()),
        ),
        (
            "list_purchase_orders_scoped",
            list_purchase_orders_scoped(&ctx, &manage).await.map(|_| ()),
        ),
        (
            "get_purchase_order_scoped",
            get_purchase_order_scoped(&ctx, "x", &view)
                .await
                .map(|_| ()),
        ),
        (
            "create_purchase_order_scoped",
            create_purchase_order_scoped(&ctx, &po_args(&supplier.id), &manage)
                .await
                .map(|_| ()),
        ),
        (
            "update_po_status_scoped",
            update_po_status_scoped(
                &ctx,
                &UpdatePoStatusArgs {
                    id: "x".into(),
                    status: "approved".into(),
                },
                &manage,
            )
            .await
            .map(|_| ()),
        ),
        (
            "receive_purchase_order_scoped",
            receive_purchase_order_scoped(&ctx, "x", &manage)
                .await
                .map(|_| ()),
        ),
        (
            "receive_purchase_order_with_lines_scoped",
            receive_purchase_order_with_lines_scoped(&ctx, "x", &[], &manage)
                .await
                .map(|_| ()),
        ),
    ] {
        assert!(
            matches!(&denied, Err(BridgeError::Internal(message)) if message.contains("store db lock")),
            "{door} with a poisoned store lock must refuse Internal, got {denied:?}"
        );
    }
}

#[tokio::test]
async fn s29c_dropped_tables_fault_unscoped_reads_never_empty_or_none() {
    let tb = crate::testing::TestBridge::new();
    let ctx = tb.ctx();
    let supplier = create_supplier(&ctx, &supplier_args()).await.unwrap();
    assert_eq!(list_suppliers(&ctx).await.unwrap().len(), 1);
    assert!(list_purchase_orders(&ctx).await.unwrap().is_empty());

    {
        let db = ctx.lock_global().await;
        db.execute_batch(
            "PRAGMA foreign_keys = OFF; DROP TABLE purchase_order_lines; \
             DROP TABLE purchase_orders; DROP TABLE suppliers;",
        )
        .unwrap();
    }

    // Each read faults: Ok(vec![]) / Ok(None) here would tell the UI the
    // supplier book is empty when the table is simply gone.
    for (door, denied) in [
        ("list_suppliers", list_suppliers(&ctx).await.map(|_| ())),
        (
            "get_supplier",
            get_supplier(&ctx, &supplier.id).await.map(|_| ()),
        ),
        (
            "create_supplier",
            create_supplier(&ctx, &supplier_args()).await.map(|_| ()),
        ),
        (
            "list_purchase_orders",
            list_purchase_orders(&ctx).await.map(|_| ()),
        ),
        (
            "get_purchase_order",
            get_purchase_order(&ctx, "x").await.map(|_| ()),
        ),
    ] {
        assert!(
            matches!(denied, Err(BridgeError::Core { .. })),
            "{door} on a dropped table must fault as Core, got {denied:?}"
        );
    }
}

#[tokio::test]
async fn s29c_duplicate_supplier_code_refuses_and_preserves_both_rows() {
    let tb = crate::testing::TestBridge::new();
    let ctx = tb.ctx();
    let first = create_supplier(&ctx, &supplier_args()).await.unwrap();
    let mut second_args = supplier_args();
    second_args.code = "SUP-OTHER".into();
    second_args.name = "Other Co".into();
    let second = create_supplier(&ctx, &second_args).await.unwrap();

    // Re-using a live code refuses; the original row is untouched.
    assert!(create_supplier(&ctx, &supplier_args()).await.is_err());
    assert_eq!(list_suppliers(&ctx).await.unwrap().len(), 2);
    assert_eq!(
        get_supplier(&ctx, &first.id).await.unwrap().unwrap().name,
        "Slice Four Co"
    );

    // Renaming the second supplier onto the first's code refuses too,
    // and neither row moves.
    let mut steal = update_args(&second.id, None);
    steal.code = first.code.clone();
    assert!(update_supplier(&ctx, &steal).await.is_err());
    assert_eq!(
        get_supplier(&ctx, &second.id).await.unwrap().unwrap().code,
        "SUP-OTHER"
    );
    assert_eq!(
        get_supplier(&ctx, &first.id).await.unwrap().unwrap().code,
        first.code
    );
}

#[tokio::test]
async fn s29c_padded_po_line_sku_is_stored_trimmed_and_receivable() {
    // The store validates the TRIMMED sku against the catalog but used
    // to persist the raw padded text; receiving then resolves the
    // padded sku, finds no product, and the order is permanently
    // unreceivable — the exact trap PO-FREE-TEXT-SKU-01 closed for
    // typo'd SKUs, reopened by whitespace. The bridge boundary trims
    // the sku it hands the store, on both create doors.
    let tb = crate::testing::TestBridge::new();
    let manage = tb
        .token_granting(kasirmu_core::permissions::PURCHASING_MANAGE)
        .await;
    let ctx = tb.ctx();

    // Unscoped door (global catalog).
    let supplier = create_supplier(&ctx, &supplier_args()).await.unwrap();
    {
        let db = ctx.lock_global().await;
        kasirmu_core::db::Store::new(&db)
            .create_product(
                "SKU-S4",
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
    }
    let mut args = po_args(&supplier.id);
    args.lines[0].sku = "  SKU-S4  ".into();
    let po = create_purchase_order(&ctx, &args).await.unwrap();
    assert_eq!(
        po.lines[0].sku, "SKU-S4",
        "the stored line sku must be the catalog sku, not the padded input"
    );
    update_po_status(
        &ctx,
        &UpdatePoStatusArgs {
            id: po.id.clone(),
            status: "approved".into(),
        },
    )
    .await
    .unwrap();
    let received = receive_purchase_order(&ctx, &po.id).await.unwrap();
    assert_eq!(received.status, "received");
    assert_eq!(received.lines[0].received_qty, 3);

    // Scoped twin (store catalog).
    let scoped_supplier = create_supplier_scoped(&ctx, &supplier_args(), &manage)
        .await
        .unwrap();
    {
        let conn = ctx.db_manager.open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        kasirmu_core::db::Store::new(&db)
            .create_product(
                "SKU-S4",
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
    }
    let mut scoped_args = po_args(&scoped_supplier.id);
    scoped_args.po_number = "PO-S29C-PADDED".into();
    scoped_args.lines[0].sku = "\tSKU-S4 ".into();
    let scoped_po = create_purchase_order_scoped(&ctx, &scoped_args, &manage)
        .await
        .unwrap();
    assert_eq!(scoped_po.lines[0].sku, "SKU-S4");
    update_po_status_scoped(
        &ctx,
        &UpdatePoStatusArgs {
            id: scoped_po.id.clone(),
            status: "approved".into(),
        },
        &manage,
    )
    .await
    .unwrap();
    let scoped_received = receive_purchase_order_scoped(&ctx, &scoped_po.id, &manage)
        .await
        .unwrap();
    assert_eq!(scoped_received.status, "received");
}

// ── Slice 35d: view gate, scoped-create fault, scoped broken tables ─
//
// The slice-34 ranking left purchasing.rs one line short: the scoped
// create-supplier store call's closing `)?;`, reached only when that
// write faults (the unscoped twin's duplicate-code pin never crossed
// to the scoped door). The view gate on the scoped reads and the
// broken-table faults on the scoped reads / supplier updates were
// likewise unreached regions.

#[tokio::test]
async fn s35d_purchasing_read_doors_refuse_a_token_without_view() {
    // The view token reads and the manage token writes are pinned;
    // the mirror is a token with neither purchasing permission: the
    // scoped reads must deny rather than answer from the store.
    let tb = crate::testing::TestBridge::new();
    let manage = tb
        .token_granting(kasirmu_core::permissions::PURCHASING_MANAGE)
        .await;
    let no_view = tb
        .token_granting(kasirmu_core::permissions::PRODUCTS_READ)
        .await;
    let ctx = tb.ctx();
    let supplier = create_supplier_scoped(&ctx, &supplier_args(), &manage)
        .await
        .unwrap();

    for (door, result) in [
        (
            "list_suppliers_scoped",
            list_suppliers_scoped(&ctx, &no_view).await.map(|_| ()),
        ),
        (
            "get_supplier_scoped",
            get_supplier_scoped(&ctx, &supplier.id, &no_view)
                .await
                .map(|_| ()),
        ),
        (
            "get_purchase_order_scoped",
            get_purchase_order_scoped(&ctx, "po-x", &no_view)
                .await
                .map(|_| ()),
        ),
    ] {
        assert!(
            matches!(result, Err(BridgeError::PermissionDenied(_))),
            "{door} without purchasing:view must deny: {result:?}"
        );
    }
}

#[tokio::test]
async fn s35d_scoped_create_supplier_duplicate_code_refuses_and_preserves() {
    let tb = crate::testing::TestBridge::new();
    let manage = tb
        .token_granting(kasirmu_core::permissions::PURCHASING_MANAGE)
        .await;
    let view = tb
        .token_granting(kasirmu_core::permissions::PURCHASING_VIEW)
        .await;
    let ctx = tb.ctx();

    let first = create_supplier_scoped(&ctx, &supplier_args(), &manage)
        .await
        .unwrap();
    let mut dupe = supplier_args();
    dupe.name = "Impostor Co".into();
    let err = create_supplier_scoped(&ctx, &dupe, &manage)
        .await
        .expect_err("re-using a live supplier code must refuse on the scoped door");
    assert!(
        matches!(err, BridgeError::Core { .. }),
        "duplicate code must fault as Core: {err:?}"
    );
    let listed = list_suppliers_scoped(&ctx, &view).await.unwrap();
    assert_eq!(listed.len(), 1, "the refused create writes no second row");
    assert_eq!(listed[0].id, first.id);
    assert_eq!(
        listed[0].name, "Slice Four Co",
        "the original row is untouched by the refused create"
    );
}

#[tokio::test]
async fn s35d_broken_tables_fault_scoped_reads_and_supplier_updates() {
    // Scoped twins of the dropped-table pin: with the purchasing
    // tables gone from the session store, the scoped reads fault as
    // Core — never an empty supplier book or a missing order — and
    // the scoped supplier update faults on its existing-row read
    // before it can write anything.
    let tb = crate::testing::TestBridge::new();
    let view = tb
        .token_granting(kasirmu_core::permissions::PURCHASING_VIEW)
        .await;
    let manage = tb
        .token_granting(kasirmu_core::permissions::PURCHASING_MANAGE)
        .await;
    let ctx = tb.ctx();
    let supplier = create_supplier_scoped(&ctx, &supplier_args(), &manage)
        .await
        .unwrap();
    assert_eq!(list_suppliers_scoped(&ctx, &view).await.unwrap().len(), 1);

    {
        let conn = ctx.db_manager.open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch(
            "PRAGMA foreign_keys = OFF; DROP TABLE purchase_order_lines; \
             DROP TABLE purchase_orders; DROP TABLE suppliers;",
        )
        .unwrap();
    }
    for (door, result) in [
        (
            "list_suppliers_scoped",
            list_suppliers_scoped(&ctx, &view).await.map(|_| ()),
        ),
        (
            "get_supplier_scoped",
            get_supplier_scoped(&ctx, &supplier.id, &view)
                .await
                .map(|_| ()),
        ),
        (
            "list_purchase_orders_scoped",
            list_purchase_orders_scoped(&ctx, &manage).await.map(|_| ()),
        ),
        (
            "get_purchase_order_scoped",
            get_purchase_order_scoped(&ctx, "po-x", &view)
                .await
                .map(|_| ()),
        ),
        (
            "update_supplier_scoped",
            update_supplier_scoped(&ctx, &update_args(&supplier.id, None), &manage)
                .await
                .map(|_| ()),
        ),
    ] {
        assert!(
            matches!(result, Err(BridgeError::Core { .. })),
            "{door} over dropped tables must fault as Core: {result:?}"
        );
    }

    // The unscoped update's existing-row read faults the same way
    // over a dropped global suppliers table.
    let tb = crate::testing::TestBridge::new();
    let ctx = tb.ctx();
    let supplier = create_supplier(&ctx, &supplier_args()).await.unwrap();
    {
        let db = ctx.lock_global().await;
        db.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE suppliers;")
            .unwrap();
    }
    let result = update_supplier(&ctx, &update_args(&supplier.id, None)).await;
    assert!(
        matches!(result, Err(BridgeError::Core { .. })),
        "unscoped update over a dropped suppliers table must fault as Core: {result:?}"
    );
}
