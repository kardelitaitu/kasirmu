//! Tests for the workspace DTOs — sibling test file per AGENTS.md,
//! wired from `workspace_dto.rs`.
//!
//! The contract under test is the serialized field naming the frontend
//! reads off `WorkspaceDto`, including the absent-colour case staying
//! `null` rather than an invented empty string.

use super::*;

#[test]
fn workspace_dto_serializes_with_stable_field_names() {
    let dto = WorkspaceDto {
        instance_id: "ws-dt-cashier-1".into(),
        type_key: crate::workspace_type::STORE_POS.into(),
        store_id: "store-1".into(),
        store_name: "Downtown".into(),
        purpose_key: "general".into(),
        name: "Cashier 1".into(),
        description: String::default(),
        icon: "store".into(),
        layout_mode: "sidebar".into(),
        colour: None,
        is_default: true,
    };
    let json = serde_json::to_value(&dto).expect("serialize workspace dto");
    assert_eq!(json["instance_id"], "ws-dt-cashier-1");
    assert_eq!(json["type_key"], "store-pos");
    assert_eq!(json["is_default"], true);
    assert!(json["colour"].is_null());
}

#[test]
fn row_shapes_carry_their_keys_verbatim() {
    let row = WorkspaceRow {
        key: "store-pos".into(),
        name: "Store POS".into(),
        description: "Retail counter".into(),
        icon: "store".into(),
    };
    let screen = WorkspaceScreenRow {
        screen_key: "pos".into(),
        sort_order: 1,
    };
    let type_row = WorkspaceTypeRow {
        key: row.key.clone(),
        name: row.name.clone(),
        description: row.description.clone(),
        layout_mode: "sidebar".into(),
        icon: row.icon.clone(),
        sort_order: 0,
        accent_colour: "#147EFB".into(),
    };
    let instance = WorkspaceInstanceRow {
        id: "default-store-pos".into(),
        type_key: type_row.key.clone(),
        store_id: "store-1".into(),
        name: "Downtown - Cashier 1".into(),
        description: String::default(),
        colour: None,
        purpose_key: "general".into(),
        status: "active".into(),
        created_at: "2026-01-02T03:04:05Z".into(),
        updated_at: "2026-01-02T03:04:05Z".into(),
    };
    let args = CreateWorkspaceInstanceArgs {
        id: instance.id.clone(),
        type_key: instance.type_key.clone(),
        store_id: instance.store_id.clone(),
        name: instance.name.clone(),
        description: String::default(),
        colour: None,
        purpose_key: "general".into(),
    };
    assert_eq!(screen.screen_key, "pos");
    assert_eq!(args.type_key, "store-pos");
    assert_eq!(instance.status, "active");
}
