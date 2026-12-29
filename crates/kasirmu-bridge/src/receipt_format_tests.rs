//! Tests for the receipt format commands (receipt-format axis).

use super::*;
use crate::testing::TestBridge;
use kasirmu_core::db::receipt_formats::ReceiptSource;
use kasirmu_core::session::SessionContext;

fn seed_owner(conn: &rusqlite::Connection) {
    let store = Store::new(conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
}

fn flow_state(conn: rusqlite::Connection) -> TestBridge {
    TestBridge::new().with_conn(conn)
}

fn owner_session(bridge: &TestBridge, token: &str) {
    bridge.sessions().write().unwrap().insert(
        token.to_string(),
        SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "default".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
}

#[tokio::test]
async fn read_falls_back_to_legacy_keys_with_legacy_provenance() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = flow_state(conn);
    owner_session(&bridge, "owner-tok");
    // Legacy keys live in the STORE db (the one resolve_scope opens), not
    // the global db.
    {
        let store_conn = bridge.db_manager().open_store("default").unwrap();
        let guard = store_conn.lock().unwrap();
        platform_core::settings::Settings::set(&guard, "receipt.footer", "legacy footer").unwrap();
    }
    {
        let store_conn = bridge.db_manager().open_store("default").unwrap();
        let guard = store_conn.lock().unwrap();
        platform_core::settings::Settings::set(&guard, "receipt.paper_width", "narrow").unwrap();
    }

    let eff = get_receipt_format_scoped(
        &bridge.ctx(),
        Some("term-1".into()),
        Some("loc-1".into()),
        "owner-tok",
    )
    .await
    .unwrap();

    assert_eq!(eff.content_source, ReceiptSource::Legacy);
    assert_eq!(eff.content.as_ref().unwrap().footer_text, "legacy footer");
    assert_eq!(eff.layout.paper_width_mm, Some(58));
    assert_eq!(eff.layout_source, ReceiptSource::Legacy);
}

#[tokio::test]
async fn layout_write_scopes_to_the_store_location_and_readback_agrees() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = flow_state(conn);
    owner_session(&bridge, "owner-tok");

    let eff = set_receipt_layout_scoped(
        &bridge.ctx(),
        &ReceiptLayoutArgs {
            paper_width_mm: Some(58),
            margin_top_mm: Some(2),
            margin_bottom_mm: Some(1),
            margin_left_mm: Some(0),
            margin_right_mm: Some(0),
            show_logo: Some(false),
            print_copies: Some(2),
            show_table_number: Some(false),
            footer_note: Some("counter copy".into()),
        },
        "loc-1",
        "owner-tok",
    )
    .await
    .unwrap();

    assert_eq!(eff.layout_source, ReceiptSource::Workspace);
    assert_eq!(eff.layout.paper_width_mm, Some(58));
    assert_eq!(eff.layout.print_copies, Some(2));

    // Readback agrees with the write's read-back.
    let again = get_receipt_format_scoped(&bridge.ctx(), None, Some("loc-1".into()), "owner-tok")
        .await
        .unwrap();
    assert_eq!(again.layout.paper_width_mm, Some(58));
}

#[tokio::test]
async fn layout_write_rejects_nonsense_width_as_validation() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = flow_state(conn);
    owner_session(&bridge, "owner-tok");

    let result = set_receipt_layout_scoped(
        &bridge.ctx(),
        &ReceiptLayoutArgs {
            paper_width_mm: Some(500),
            margin_top_mm: None,
            margin_bottom_mm: None,
            margin_left_mm: None,
            margin_right_mm: None,
            show_logo: None,
            print_copies: None,
            show_table_number: None,
            footer_note: None,
        },
        "loc-1",
        "owner-tok",
    )
    .await;

    match result {
        Err(BridgeError::Core { sub_kind, .. }) => {
            assert!(
                matches!(sub_kind, kasirmu_core::CoreErrorKind::Validation),
                "{sub_kind:?}"
            );
        }
        other => panic!("expected typed Validation rejection, got: {other:?}"),
    }
}

#[tokio::test]
async fn denies_staff_without_settings_edit() {
    let conn = crate::testing::temp_conn();
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
    }
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-lite', 'lite', 'hash', 'Lite User', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let bridge = flow_state(conn);
    bridge.sessions().write().unwrap().insert(
        "lite-tok".into(),
        SessionContext::new(
            "user-lite".into(),
            "role-lite".into(),
            "terminal-1".into(),
            "default".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );

    let result = set_receipt_layout_scoped(
        &bridge.ctx(),
        &ReceiptLayoutArgs {
            paper_width_mm: Some(80),
            margin_top_mm: None,
            margin_bottom_mm: None,
            margin_left_mm: None,
            margin_right_mm: None,
            show_logo: None,
            print_copies: None,
            show_table_number: None,
            footer_note: None,
        },
        "loc-1",
        "lite-tok",
    )
    .await;

    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn content_write_targets_the_linked_entity_and_readback_agrees() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = flow_state(conn);
    owner_session(&bridge, "owner-tok");
    // Content resolves through the store's primary location row. The
    // migrations seed location 'default' with its own legal entity; make
    // it primary so the write path resolves that entity (no FK gymnastics).
    {
        let store_conn = bridge.db_manager().open_store("default").unwrap();
        let guard = store_conn.lock().unwrap();
        guard
            .execute(
                "UPDATE locations SET is_primary = 1 WHERE id = 'default'",
                [],
            )
            .unwrap();
    }

    let eff = set_receipt_content_scoped(
        &bridge.ctx(),
        &ReceiptContentArgs {
            required_fields: vec!["store_name".into(), "tax_id".into(), "total".into()],
            footer_text: "statutory footer".into(),
            show_tax: true,
            show_currency: false,
            decimal_separator: "comma".into(),
            tax_id_label: None,
            tax_regime: None,
        },
        "owner-tok",
    )
    .await
    .unwrap();

    assert_eq!(eff.content_source, ReceiptSource::Entity);
    assert_eq!(
        eff.content.as_ref().unwrap().footer_text,
        "statutory footer"
    );
    assert_eq!(eff.content.as_ref().unwrap().required_fields.len(), 3);

    // Readback agrees with the write's read-back.
    let again = get_receipt_format_scoped(&bridge.ctx(), None, None, "owner-tok")
        .await
        .unwrap();
    assert_eq!(again.content_source, ReceiptSource::Entity);
    assert_eq!(again.content.as_ref().unwrap().decimal_separator, "comma");
}

#[tokio::test]
async fn content_write_fails_closed_without_a_linked_entity() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = flow_state(conn);
    owner_session(&bridge, "owner-tok");

    // The provisioned baseline ships a primary location WITH a linked legal
    // entity (ADR #56 §2.6: provisioning creates both together), so the
    // orphan state this test is about no longer occurs by default — it must be
    // constructed. Detach the entity and unset the primary flag: the write path
    // resolves content through the primary location's entity, so with neither
    // it has nothing to write to and must fail closed rather than invent one.
    {
        let store_conn = bridge.db_manager().open_store("default").unwrap();
        let guard = store_conn.lock().unwrap();
        guard
            .execute(
                "UPDATE locations SET legal_entity_id = NULL, is_primary = 0",
                [],
            )
            .unwrap();
    }

    let result = set_receipt_content_scoped(
        &bridge.ctx(),
        &ReceiptContentArgs {
            required_fields: vec![],
            footer_text: "orphan".into(),
            show_tax: true,
            show_currency: false,
            decimal_separator: "dot".into(),
            tax_id_label: None,
            tax_regime: None,
        },
        "owner-tok",
    )
    .await;

    assert!(result.is_err());
}

// ── Slice 29d: fault doors, entity resolution, content validation ──

fn s29d_owner_bridge() -> TestBridge {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let bridge = flow_state(conn);
    owner_session(&bridge, "owner-tok");
    bridge
}

fn s29d_layout_args() -> ReceiptLayoutArgs {
    ReceiptLayoutArgs {
        paper_width_mm: Some(80),
        margin_top_mm: None,
        margin_bottom_mm: None,
        margin_left_mm: None,
        margin_right_mm: None,
        show_logo: None,
        print_copies: None,
        show_table_number: None,
        footer_note: None,
    }
}

fn s29d_content_args() -> ReceiptContentArgs {
    ReceiptContentArgs {
        required_fields: vec!["store_name".into(), "total".into()],
        footer_text: "statutory footer".into(),
        show_tax: true,
        show_currency: true,
        decimal_separator: "dot".into(),
        tax_id_label: None,
        tax_regime: None,
    }
}

fn s29d_make_primary(bridge: &TestBridge, detach_entity: bool) {
    let store_conn = bridge.db_manager().open_store("default").unwrap();
    let guard = store_conn.lock().unwrap();
    if detach_entity {
        guard
            .execute(
                "UPDATE locations SET is_primary = 1, legal_entity_id = NULL WHERE id = 'default'",
                [],
            )
            .unwrap();
    } else {
        guard
            .execute(
                "UPDATE locations SET is_primary = 1 WHERE id = 'default'",
                [],
            )
            .unwrap();
    }
}

/// A poisoned store lock faults Internal on all three doors — the
/// read must not fall back to a default format, and neither write
/// may report success. The content door reaches the lock through
/// `primary_location_id`, before its resource gate.
#[tokio::test]
async fn s29d_poisoned_store_lock_is_internal_for_every_door() {
    let bridge = s29d_owner_bridge();
    s29d_make_primary(&bridge, false);
    // Control: the same setup answers before the poison.
    get_receipt_format_scoped(&bridge.ctx(), None, None, "owner-tok")
        .await
        .unwrap();
    let store_conn = bridge.db_manager().open_store("default").unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = store_conn.lock().unwrap();
        panic!("poison the store lock for the test");
    });
    assert!(poisoner.join().is_err(), "the poisoner must panic");

    let ctx = bridge.ctx();
    let results: Vec<(&str, Result<(), BridgeError>)> = vec![
        (
            "get",
            get_receipt_format_scoped(&ctx, None, None, "owner-tok")
                .await
                .map(|_| ()),
        ),
        (
            "set_layout",
            set_receipt_layout_scoped(&ctx, &s29d_layout_args(), "loc-1", "owner-tok")
                .await
                .map(|_| ()),
        ),
        (
            "set_content",
            set_receipt_content_scoped(&ctx, &s29d_content_args(), "owner-tok")
                .await
                .map(|_| ()),
        ),
    ];
    for (door, result) in results {
        assert!(
            matches!(&result, Err(BridgeError::Internal(msg))
                if msg.contains("store db lock")),
            "{door} with a poisoned store lock must refuse Internal: {result:?}"
        );
    }
}

/// A dead token refuses all three doors, and a sales-only session
/// refuses the read and the content write (the layout denial is
/// pinned above) — before any format is read or written.
#[tokio::test]
async fn s29d_invalid_session_and_denied_read_and_content() {
    let bridge = s29d_owner_bridge();
    let ctx = bridge.ctx();
    assert!(matches!(
        get_receipt_format_scoped(&ctx, None, None, "bogus").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        set_receipt_layout_scoped(&ctx, &s29d_layout_args(), "loc-1", "bogus").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        set_receipt_content_scoped(&ctx, &s29d_content_args(), "bogus").await,
        Err(BridgeError::InvalidSession)
    ));

    let lite = bridge.token_granting("sales:view").await;
    assert!(matches!(
        get_receipt_format_scoped(&ctx, None, None, &lite).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        set_receipt_content_scoped(&ctx, &s29d_content_args(), &lite).await,
        Err(BridgeError::PermissionDenied(_))
    ));
}

/// Primary location present but no legal entity linked: the content
/// write fails closed naming the missing entity (the case above
/// removes the primary flag too, so it stops one step earlier), and
/// writes nothing the read could mistake for statutory content.
#[tokio::test]
async fn s29d_content_write_names_missing_linked_entity() {
    let bridge = s29d_owner_bridge();
    s29d_make_primary(&bridge, true);

    match set_receipt_content_scoped(&bridge.ctx(), &s29d_content_args(), "owner-tok").await {
        Err(BridgeError::Invalid(msg)) => assert!(
            msg.contains("no legal entity linked to the primary location"),
            "refusal must name the missing entity; got: {msg}"
        ),
        other => panic!("expected Invalid(missing entity), got {other:?}"),
    }
    let eff = get_receipt_format_scoped(&bridge.ctx(), None, None, "owner-tok")
        .await
        .unwrap();
    assert_ne!(
        eff.content_source,
        ReceiptSource::Entity,
        "a refused content write must not mint entity content"
    );
}

/// Tax label/regime ride the content write and read back verbatim;
/// an unknown or duplicate element code, a bad decimal separator,
/// or an over-cap footer then refuse as typed Validation and leave
/// the stored statutory record exactly as it was.
#[tokio::test]
async fn s29d_content_tax_fields_round_trip_and_invalid_content_refuses() {
    let bridge = s29d_owner_bridge();
    s29d_make_primary(&bridge, false);

    let mut args = s29d_content_args();
    args.tax_id_label = Some("NPWP".into());
    args.tax_regime = Some("PB1".into());
    let eff = set_receipt_content_scoped(&bridge.ctx(), &args, "owner-tok")
        .await
        .unwrap();
    let content = eff.content.expect("entity content after write");
    assert_eq!(content.tax_id_label.as_deref(), Some("NPWP"));
    assert_eq!(content.tax_regime.as_deref(), Some("PB1"));
    assert!(content.show_currency);

    let mut bad = s29d_content_args();
    bad.required_fields = vec!["store_name".into(), "loyalty_points".into()];
    let unknown = set_receipt_content_scoped(&bridge.ctx(), &bad, "owner-tok").await;
    bad.required_fields = vec!["total".into(), "total".into()];
    let duplicate = set_receipt_content_scoped(&bridge.ctx(), &bad, "owner-tok").await;
    bad.required_fields = vec!["total".into()];
    bad.decimal_separator = "semicolon".into();
    let separator = set_receipt_content_scoped(&bridge.ctx(), &bad, "owner-tok").await;
    bad.decimal_separator = "dot".into();
    bad.footer_text = "x".repeat(501);
    let footer = set_receipt_content_scoped(&bridge.ctx(), &bad, "owner-tok").await;
    for (case, result) in [
        ("unknown code", unknown),
        ("duplicate code", duplicate),
        ("bad separator", separator),
        ("over-cap footer", footer),
    ] {
        match result {
            Err(BridgeError::Core { sub_kind, .. }) => assert!(
                matches!(sub_kind, kasirmu_core::CoreErrorKind::Validation),
                "{case}: expected typed Validation, got {sub_kind:?}"
            ),
            other => panic!("{case}: expected typed Validation rejection, got {other:?}"),
        }
    }

    let again = get_receipt_format_scoped(&bridge.ctx(), None, None, "owner-tok")
        .await
        .unwrap();
    let content = again.content.expect("stored content survives refusals");
    assert_eq!(content.footer_text, "statutory footer");
    assert_eq!(content.tax_id_label.as_deref(), Some("NPWP"));
    assert_eq!(content.required_fields, vec!["store_name", "total"]);
}

/// An all-`None` layout is a whole-record write of "inherit
/// everything": it succeeds, sources from the workspace layer, and
/// leaves every field unset for the layers below. A negative margin
/// or copy count and an over-cap footer note refuse as Validation.
#[tokio::test]
async fn s29d_layout_all_none_inherits_and_invalid_layout_refuses() {
    let bridge = s29d_owner_bridge();
    let empty = ReceiptLayoutArgs {
        paper_width_mm: None,
        margin_top_mm: None,
        margin_bottom_mm: None,
        margin_left_mm: None,
        margin_right_mm: None,
        show_logo: None,
        print_copies: None,
        show_table_number: None,
        footer_note: None,
    };
    let eff = set_receipt_layout_scoped(&bridge.ctx(), &empty, "loc-1", "owner-tok")
        .await
        .unwrap();
    assert_eq!(eff.layout_source, ReceiptSource::Workspace);
    // Unset fields inherit: paper width falls through to the
    // legacy/default 80mm rather than reporting no width at all.
    assert_eq!(eff.layout.paper_width_mm, Some(80));
    assert_eq!(eff.layout.footer_note, None);

    let mut bad = s29d_layout_args();
    bad.margin_left_mm = Some(-1);
    let margin = set_receipt_layout_scoped(&bridge.ctx(), &bad, "loc-1", "owner-tok").await;
    bad.margin_left_mm = None;
    bad.print_copies = Some(-2);
    let copies = set_receipt_layout_scoped(&bridge.ctx(), &bad, "loc-1", "owner-tok").await;
    bad.print_copies = None;
    bad.footer_note = Some("y".repeat(501));
    let note = set_receipt_layout_scoped(&bridge.ctx(), &bad, "loc-1", "owner-tok").await;
    for (case, result) in [
        ("negative margin", margin),
        ("negative copies", copies),
        ("over-cap footer note", note),
    ] {
        match result {
            Err(BridgeError::Core { sub_kind, .. }) => assert!(
                matches!(sub_kind, kasirmu_core::CoreErrorKind::Validation),
                "{case}: expected typed Validation, got {sub_kind:?}"
            ),
            other => panic!("{case}: expected typed Validation rejection, got {other:?}"),
        }
    }
}

/// Wire shape: layout/content args are camelCase, the tax fields
/// default when absent, and a legacy `statutoryRounding` key from an
/// old client is accepted and dropped rather than refusing the
/// whole content submission.
#[test]
fn s29d_args_deserialize_camel_case_and_drop_legacy_key() {
    let layout: ReceiptLayoutArgs =
        serde_json::from_str(r#"{"paperWidthMm":58,"showLogo":true,"footerNote":"counter"}"#)
            .unwrap();
    assert_eq!(layout.paper_width_mm, Some(58));
    assert_eq!(layout.show_logo, Some(true));
    assert_eq!(layout.footer_note.as_deref(), Some("counter"));
    assert_eq!(layout.print_copies, None);

    let content: ReceiptContentArgs = serde_json::from_str(
        r#"{"requiredFields":["total"],"footerText":"","showTax":true,
            "showCurrency":false,"decimalSeparator":"comma",
            "statutoryRounding":"half_up"}"#,
    )
    .unwrap();
    assert_eq!(content.required_fields, vec!["total"]);
    assert_eq!(content.decimal_separator, "comma");
    assert_eq!(content.tax_id_label, None);
    assert_eq!(content.tax_regime, None);
}

// ── Slice 33c: one primary resolution behind gate and entity ────────
//
// The slice-32 measurement left five uncovered lines in
// receipt_format.rs, all in the content write: its second store lock
// (a poisoned store stops at `primary_location_id`'s lock first) and
// its second primary-location read (whose no-primary refusal the
// first read had just answered). The lock is one shared body now and
// the primary is resolved once, so the resource gate and the entity
// lookup name the same location.

/// The content write lands on the PRIMARY location's entity even
/// when another location with its own entity exists — the decoy
/// entity gets no statutory record, and the read-back agrees.
#[tokio::test]
async fn s33c_content_write_targets_the_primary_entity_not_a_decoy() {
    let bridge = s29d_owner_bridge();
    s29d_make_primary(&bridge, false);
    let primary_entity = {
        let store_conn = bridge.db_manager().open_store("default").unwrap();
        let guard = store_conn.lock().unwrap();
        guard
            .execute_batch(
                "INSERT INTO legal_entities (id, tenant_id, name)
                    VALUES ('ent-s33c-decoy', 'default', 'Decoy Entity');
                 INSERT INTO locations (id, name, tenant_id, legal_entity_id, is_primary)
                    VALUES ('loc-s33c-decoy', 'Decoy Store', 'default', 'ent-s33c-decoy', 0);",
            )
            .unwrap();
        guard
            .query_row(
                "SELECT legal_entity_id FROM locations WHERE id = 'default'",
                [],
                |row| row.get::<_, String>(0),
            )
            .unwrap()
    };

    let eff = set_receipt_content_scoped(&bridge.ctx(), &s29d_content_args(), "owner-tok")
        .await
        .unwrap();
    assert_eq!(eff.content_source, ReceiptSource::Entity);
    assert_eq!(
        eff.content.as_ref().unwrap().footer_text,
        "statutory footer"
    );

    let store_conn = bridge.db_manager().open_store("default").unwrap();
    let guard = store_conn.lock().unwrap();
    let rows_for = |entity: &str| -> i64 {
        guard
            .query_row(
                "SELECT COUNT(*) FROM receipt_formats
                  WHERE scope_type = 'legal_entity' AND scope_id = ?1",
                rusqlite::params![entity],
                |row| row.get(0),
            )
            .unwrap()
    };
    assert_eq!(
        rows_for(&primary_entity),
        1,
        "the statutory record lands on the primary entity"
    );
    assert_eq!(
        rows_for("ent-s33c-decoy"),
        0,
        "a non-primary location's entity is never written"
    );
}

/// No primary location at all: the content write refuses naming
/// that, before any entity lookup — it must not fall back to some
/// other location's entity.
#[tokio::test]
async fn s33c_content_write_without_a_primary_location_names_it() {
    let bridge = s29d_owner_bridge();
    {
        let store_conn = bridge.db_manager().open_store("default").unwrap();
        let guard = store_conn.lock().unwrap();
        guard
            .execute("UPDATE locations SET is_primary = 0", [])
            .unwrap();
    }
    match set_receipt_content_scoped(&bridge.ctx(), &s29d_content_args(), "owner-tok").await {
        Err(BridgeError::Invalid(msg)) => assert!(
            msg.contains("no primary location to resolve the entity from"),
            "refusal must name the missing primary; got: {msg}"
        ),
        other => panic!("expected Invalid(no primary location), got {other:?}"),
    }
}

/// ADR #47 on the read door: `settings:read` alone does not authorise
/// naming a sibling location's workspace layer (or a terminal bound to
/// that sibling, whose entity content the read would surface). The
/// covering location reads normally; the sibling reads are denied.
#[tokio::test]
async fn read_denies_sibling_workspace_and_sibling_bound_terminal() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    conn.execute(
        "INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope, scope_type, scope_id)
         VALUES ('user-owner', 'role-owner', 'global', 'all', 'all', 'location', 'default')",
        [],
    )
    .unwrap();
    let bridge = flow_state(conn);
    owner_session(&bridge, "owner-tok");
    {
        let store_conn = bridge.db_manager().open_store("default").unwrap();
        let guard = store_conn.lock().unwrap();
        guard
            .execute_batch(
                "INSERT INTO locations (id, name, tenant_id, is_primary)
                    VALUES ('sibling-location', 'Sibling Store', 'default', 0);
                 INSERT INTO receipt_formats (id, tenant_id, scope_type, scope_id, config, paper_width_mm, created_at, updated_at)
                    VALUES ('rf-sibling', 'default', 'workspace', 'sibling-location',
                            '{\"footer_note\":\"sibling secret\"}', 80,
                            '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
                 INSERT INTO terminals (id, name, device_id, bound_location_id)
                    VALUES ('term-sibling', 'Sibling Till', 'device-sibling', 'sibling-location');",
            )
            .unwrap();
    }

    // Control: the assignment covers 'default', so that read answers.
    get_receipt_format_scoped(&bridge.ctx(), None, Some("default".into()), "owner-tok")
        .await
        .unwrap();

    let sibling_workspace = get_receipt_format_scoped(
        &bridge.ctx(),
        None,
        Some("sibling-location".into()),
        "owner-tok",
    )
    .await;
    assert!(
        matches!(sibling_workspace, Err(BridgeError::PermissionDenied(_))),
        "a sibling workspace layer must deny: {sibling_workspace:?}"
    );

    let sibling_terminal = get_receipt_format_scoped(
        &bridge.ctx(),
        Some("term-sibling".into()),
        None,
        "owner-tok",
    )
    .await;
    assert!(
        matches!(sibling_terminal, Err(BridgeError::PermissionDenied(_))),
        "a sibling-bound terminal must deny: {sibling_terminal:?}"
    );
}
