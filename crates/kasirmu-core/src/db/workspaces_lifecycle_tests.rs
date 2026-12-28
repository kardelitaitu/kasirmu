//! Unit tests for workspace instance lifecycle — subscription-quota
//! enforcement, instance creation, access tracking, and quota-driven
//! auto-suspend/restore helpers.
//!
//! Coverage: enforce_instance_quota, create_workspace_instance,
//! create_workspace_instance_with_purpose, touch_instance_access,
//! auto_recover_instances, suspend_surplus_instances, archive_instance,
//! update_workspace_instance.

use rusqlite::params;

use super::*;
use crate::db::workspaces::{CreateWorkspaceInstanceArgs, WorkspaceInstanceRow};
use crate::error::CoreError;
use crate::subscription::{SubscriptionTier, TenantSubscription};
use crate::workspace_type::KDS;

// ── Helper: create a Store (migrations already seed workspace_types) ──────

/// Create a fresh Store. Migrations already seed workspace_types and locations.
fn fresh(conn: &rusqlite::Connection) -> Store<'_> {
    Store::new(conn)
}

/// A subscription with the EMPTY quota block — workspace-type
/// entitlement falls back to the tier's static defaults.
fn sub_for_tier(tier: SubscriptionTier) -> TenantSubscription {
    let max_locs = tier.max_locations().unwrap_or(0);
    let max_pos = tier.max_pos_instances().unwrap_or(0);
    TenantSubscription {
        tenant_id: "default".into(),
        tier,
        status: "active".into(),
        expires_at: None,
        max_locations: max_locs,
        max_pos_instances: max_pos,
        allowed_types_json: "[]".into(),
        signature: "test-sig".into(),
        signed_payload: "{}".into(),
        api_key: String::new(),
        updated_at: "2026-01-01T00:00:00Z".into(),
    }
}

// ── enforce_instance_quota tests ────────────────────────────────────────

#[test]
fn enforce_instance_quota_allows_valid_pos_type() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    let store = fresh(&conn);

    let sub = sub_for_tier(SubscriptionTier::Plus);
    // Plus allows POS types
    let result = store.enforce_instance_quota(&sub, "store-pos", "store-1");
    assert!(result.is_ok());
}

#[test]
fn enforce_instance_quota_rejects_disallowed_type() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    let store = fresh(&conn);

    let sub = sub_for_tier(SubscriptionTier::Free);
    // Free tier doesn't allow KDS
    let result = store.enforce_instance_quota(&sub, KDS, "store-1");
    assert!(result.is_err());
    // The error should contain the type not allowed message
    let err_msg = result.unwrap_err().to_string();
    assert!(
        err_msg.contains("requires a higher tier")
            || err_msg.contains("subscription limit exceeded")
    );
}

#[test]
fn enforce_instance_quota_allows_kds_for_pro() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    let store = fresh(&conn);

    let sub = sub_for_tier(SubscriptionTier::Pro);
    // Pro allows KDS
    let result = store.enforce_instance_quota(&sub, KDS, "store-1");
    assert!(result.is_ok());
}

// ── create_workspace_instance validation tests ──────────────────────────────

#[test]
fn create_workspace_instance_validates_empty_id() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    let store = fresh(&conn);

    let result = store.create_workspace_instance(
        "",
        "store-pos",
        "store-1",
        "Test Instance",
        "Description",
        None,
    );
    match result {
        Err(CoreError::Validation { field, .. }) => {
            assert_eq!(field, "id");
        }
        _ => panic!("Expected Validation error for empty id"),
    }
}

#[test]
fn create_workspace_instance_validates_empty_type_key() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    let store = fresh(&conn);

    let result = store.create_workspace_instance(
        "instance-1",
        "",
        "store-1",
        "Test Instance",
        "Description",
        None,
    );
    match result {
        Err(CoreError::Validation { field, .. }) => {
            assert_eq!(field, "type_key");
        }
        _ => panic!("Expected Validation error for empty type_key"),
    }
}

#[test]
fn create_workspace_instance_validates_unknown_type_key() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    let store = fresh(&conn);

    let result = store.create_workspace_instance(
        "instance-1",
        "unknown-type",
        "store-1",
        "Test Instance",
        "Description",
        None,
    );
    match result {
        Err(CoreError::Validation { field, message, .. }) => {
            assert_eq!(field, "type_key");
            assert!(message.contains("unknown workspace type"));
        }
        _ => panic!("Expected Validation error for unknown type_key"),
    }
}

#[test]
fn create_workspace_instance_validates_empty_store_id() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    let store = fresh(&conn);

    let result = store.create_workspace_instance(
        "instance-1",
        "store-pos",
        "",
        "Test Instance",
        "Description",
        None,
    );
    match result {
        Err(CoreError::Validation { field, .. }) => {
            assert_eq!(field, "store_id");
        }
        _ => panic!("Expected Validation error for empty store_id"),
    }
}

#[test]
fn create_workspace_instance_validates_empty_name() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    let store = fresh(&conn);

    let result = store.create_workspace_instance(
        "instance-1",
        "store-pos",
        "store-1",
        "",
        "Description",
        None,
    );
    match result {
        Err(CoreError::Validation { field, .. }) => {
            assert_eq!(field, "name");
        }
        _ => panic!("Expected Validation error for empty name"),
    }
}

#[test]
fn create_workspace_instance_returns_conflict_for_duplicate_id() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    let store = fresh(&conn);

    // Seed a location
    conn.execute_batch(
        "INSERT INTO locations (id, name, is_primary) VALUES ('store-1', 'Store 1', 1)",
    )
    .unwrap();

    // Create first instance
    let _ = store
        .create_workspace_instance(
            "instance-1",
            "store-pos",
            "store-1",
            "First Instance",
            "Description",
            None,
        )
        .unwrap();

    // Try to create duplicate
    let result = store.create_workspace_instance(
        "instance-1",
        "store-pos",
        "store-1",
        "Second Instance",
        "Description",
        None,
    );
    match result {
        Err(CoreError::Conflict { entity, field }) => {
            assert_eq!(entity, "workspace instance");
            assert_eq!(field, "id");
        }
        _ => panic!("Expected Conflict error for duplicate id"),
    }
}

#[test]
fn create_workspace_instance_whitespace_only_id_fails() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    let store = fresh(&conn);

    let result = store.create_workspace_instance(
        "   ",
        "store-pos",
        "store-1",
        "Test Instance",
        "Description",
        None,
    );
    match result {
        Err(CoreError::Validation { field, .. }) => {
            assert_eq!(field, "id");
        }
        _ => panic!("Expected Validation error for whitespace-only id"),
    }
}

#[test]
fn create_workspace_instance_with_purpose_validates_empty_purpose_key() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    let store = fresh(&conn);

    let result = store.create_workspace_instance_with_purpose(CreateWorkspaceInstanceArgs {
        id: "instance-1".to_string(),
        type_key: "store-pos".to_string(),
        store_id: "store-1".to_string(),
        name: "Test Instance".to_string(),
        description: "Description".to_string(),
        colour: None,
        purpose_key: String::new(),
    });
    match result {
        Err(CoreError::Validation { field, .. }) => {
            assert_eq!(field, "purpose_key");
        }
        _ => panic!("Expected Validation error for empty purpose_key"),
    }
}

// ── create_workspace_instance success tests ───────────────────────────────

#[test]
fn create_workspace_instance_success() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    let store = fresh(&conn);

    // First ensure a location exists
    conn.execute_batch(
        "INSERT INTO locations (id, name, is_primary) VALUES ('store-1', 'Store 1', 1)",
    )
    .unwrap();

    let args = CreateWorkspaceInstanceArgs {
        id: "instance-1".to_string(),
        type_key: "store-pos".to_string(),
        store_id: "store-1".to_string(),
        name: "Cashier 1".to_string(),
        description: "Main cashier".to_string(),
        colour: Some("#FF0000".to_string()),
        purpose_key: "general".to_string(),
    };

    let result = store.create_workspace_instance_with_purpose(args);
    assert!(result.is_ok());

    let row = result.unwrap();
    assert_eq!(row.id, "instance-1");
    assert_eq!(row.type_key, "store-pos");
    assert_eq!(row.store_id, "store-1");
    assert_eq!(row.name, "Cashier 1");
    assert_eq!(row.description, "Main cashier");
    assert_eq!(row.colour, Some("#FF0000".to_string()));
    assert_eq!(row.purpose_key, "general");
    assert_eq!(row.status, "active");
    assert!(!row.created_at.is_empty());
    assert!(!row.updated_at.is_empty());
}

#[test]
fn create_workspace_instance_delegates_to_with_purpose() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    let store = fresh(&conn);

    // First ensure a location exists
    conn.execute_batch(
        "INSERT INTO locations (id, name, is_primary) VALUES ('store-1', 'Store 1', 1)",
    )
    .unwrap();

    // The legacy create_workspace_instance delegates to with_purpose
    let result = store.create_workspace_instance(
        "instance-1",
        "store-pos",
        "store-1",
        "Cashier 1",
        "Main cashier",
        Some("#FF0000"),
    );
    assert!(result.is_ok());

    let row = result.unwrap();
    assert_eq!(row.purpose_key, "general");
}

// ── touch_instance_access tests ───────────────────────────────────────────

#[test]
fn touch_instance_access_updates_timestamp() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    let store = fresh(&conn);

    // Seed a location
    conn.execute_batch(
        "INSERT INTO locations (id, name, is_primary) VALUES ('store-1', 'Store 1', 1)",
    )
    .unwrap();

    // Create an instance first
    let _ = store
        .create_workspace_instance(
            "instance-1",
            "store-pos",
            "store-1",
            "Cashier 1",
            "Main cashier",
            None,
        )
        .unwrap();

    // Touch it
    let result = store.touch_instance_access("instance-1");
    assert!(result.is_ok());

    // Verify last_accessed_at was updated
    let row: Option<String> = store
        .conn
        .query_row(
            "SELECT last_accessed_at FROM workspace_instances WHERE id = ?1",
            params!["instance-1"],
            |row| row.get(0),
        )
        .unwrap();
    assert!(row.is_some());
    assert!(!row.unwrap().is_empty());
}

#[test]
fn touch_instance_access_nonexistent_instance_succeeds_silently() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    let store = fresh(&conn);

    // Touch a non-existent instance - should not error (SQLite just affects 0 rows)
    let result = store.touch_instance_access("nonexistent");
    assert!(result.is_ok());
}

// ── archive_instance tests ────────────────────────────────────────────────

#[test]
fn archive_instance_sets_status_to_archived() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    let store = fresh(&conn);

    // Seed a location
    conn.execute_batch(
        "INSERT INTO locations (id, name, is_primary) VALUES ('store-1', 'Store 1', 1)",
    )
    .unwrap();

    // Create an instance first
    let _ = store
        .create_workspace_instance(
            "instance-1",
            "store-pos",
            "store-1",
            "Cashier 1",
            "Main cashier",
            None,
        )
        .unwrap();

    // Archive it
    let result = store.archive_instance("instance-1");
    assert!(result.is_ok());

    // Verify status
    let status: String = store
        .conn
        .query_row(
            "SELECT status FROM workspace_instances WHERE id = ?1",
            params!["instance-1"],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(status, "archived");
}

#[test]
fn archive_instance_returns_not_found_for_nonexistent() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    let store = fresh(&conn);

    let result = store.archive_instance("nonexistent");
    match result {
        Err(CoreError::NotFound { entity, .. }) => {
            assert_eq!(entity, "workspace instance");
        }
        _ => panic!("Expected NotFound error for non-existent instance"),
    }
}

// ── update_workspace_instance tests ──────────────────────────────────────

#[test]
fn update_workspace_instance_updates_name_only() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    let store = fresh(&conn);

    // Seed a location
    conn.execute_batch(
        "INSERT INTO locations (id, name, is_primary) VALUES ('store-1', 'Store 1', 1)",
    )
    .unwrap();

    let _ = store
        .create_workspace_instance(
            "instance-1",
            "store-pos",
            "store-1",
            "Cashier 1",
            "Main cashier",
            None,
        )
        .unwrap();

    let result = store.update_workspace_instance("instance-1", "Updated Name", None, None);
    assert!(result.is_ok());

    let name: String = store
        .conn
        .query_row(
            "SELECT name FROM workspace_instances WHERE id = ?1",
            params!["instance-1"],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(name, "Updated Name");
}

#[test]
fn update_workspace_instance_updates_description_and_colour() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    let store = fresh(&conn);

    // Seed a location
    conn.execute_batch(
        "INSERT INTO locations (id, name, is_primary) VALUES ('store-1', 'Store 1', 1)",
    )
    .unwrap();

    let _ = store
        .create_workspace_instance(
            "instance-1",
            "store-pos",
            "store-1",
            "Cashier 1",
            "Old description",
            None,
        )
        .unwrap();

    let result = store.update_workspace_instance(
        "instance-1",
        "Cashier 1",
        Some("New description"),
        Some("#00FF00"),
    );
    assert!(result.is_ok());

    let row: WorkspaceInstanceRow = store.conn
        .query_row(
            "SELECT id, type_key, location_id, name, description, colour, purpose_key, status, created_at, updated_at FROM workspace_instances WHERE id = ?1",
            params!["instance-1"],
            |row| {
                Ok(WorkspaceInstanceRow {
                    id: row.get(0)?,
                    type_key: row.get(1)?,
                    store_id: row.get(2)?,
                    name: row.get(3)?,
                    description: row.get(4)?,
                    colour: row.get(5)?,
                    purpose_key: row.get(6)?,
                    status: row.get(7)?,
                    created_at: row.get(8)?,
                    updated_at: row.get(9)?,
                })
            },
        )
        .unwrap();
    assert_eq!(row.description, "New description");
    assert_eq!(row.colour, Some("#00FF00".to_string()));
}

#[test]
fn update_workspace_instance_preserves_description_when_none() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    let store = fresh(&conn);

    // Seed a location
    conn.execute_batch(
        "INSERT INTO locations (id, name, is_primary) VALUES ('store-1', 'Store 1', 1)",
    )
    .unwrap();

    let _ = store
        .create_workspace_instance(
            "instance-1",
            "store-pos",
            "store-1",
            "Cashier 1",
            "Original description",
            None,
        )
        .unwrap();

    // Update name only, description should stay
    let result = store.update_workspace_instance("instance-1", "Updated Name", None, None);
    assert!(result.is_ok());

    let description: String = store
        .conn
        .query_row(
            "SELECT description FROM workspace_instances WHERE id = ?1",
            params!["instance-1"],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(description, "Original description");
}

#[test]
fn update_workspace_instance_validates_empty_name() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    let store = fresh(&conn);

    // Seed a location
    conn.execute_batch(
        "INSERT INTO locations (id, name, is_primary) VALUES ('store-1', 'Store 1', 1)",
    )
    .unwrap();

    let _ = store
        .create_workspace_instance(
            "instance-1",
            "store-pos",
            "store-1",
            "Cashier 1",
            "Description",
            None,
        )
        .unwrap();

    let result = store.update_workspace_instance("instance-1", "", None, None);
    match result {
        Err(CoreError::Validation { field, .. }) => {
            assert_eq!(field, "name");
        }
        _ => panic!("Expected Validation error for empty name"),
    }
}

#[test]
fn update_workspace_instance_returns_not_found() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    let store = fresh(&conn);

    let result = store.update_workspace_instance("nonexistent", "Name", None, None);
    match result {
        Err(CoreError::NotFound { entity, .. }) => {
            assert_eq!(entity, "workspace instance");
        }
        _ => panic!("Expected NotFound error for non-existent instance"),
    }
}

// ── auto_recover_instances tests ─────────────────────────────────────────

#[test]
fn auto_recover_instances_restores_suspended_on_unlimited_tier() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    let store = fresh(&conn);

    // Seed a location
    conn.execute_batch(
        "INSERT INTO locations (id, name, is_primary) VALUES ('store-1', 'Store 1', 1)",
    )
    .unwrap();

    // Create some instances, suspend one
    let _ = store
        .create_workspace_instance(
            "instance-1",
            "store-pos",
            "store-1",
            "Cashier 1",
            "Active",
            None,
        )
        .unwrap();

    let _ = store
        .create_workspace_instance(
            "instance-2",
            "store-pos",
            "store-1",
            "Cashier 2",
            "Suspended",
            None,
        )
        .unwrap();

    // Mark instance-2 as quota_suspended
    store
        .conn
        .execute(
            "UPDATE workspace_instances SET status = 'quota_suspended' WHERE id = ?1",
            params!["instance-2"],
        )
        .unwrap();

    // Auto-recover with unlimited tier (Enterprise)
    let count = store
        .auto_recover_instances("store-1", &SubscriptionTier::Enterprise)
        .unwrap();
    assert_eq!(count, 1);

    // Verify instance-2 is now active
    let status: String = store
        .conn
        .query_row(
            "SELECT status FROM workspace_instances WHERE id = ?1",
            params!["instance-2"],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(status, "active");
}

#[test]
fn auto_recover_instances_restores_up_to_limit() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    let store = fresh(&conn);

    // Seed a location
    conn.execute_batch(
        "INSERT INTO locations (id, name, is_primary) VALUES ('store-1', 'Store 1', 1)",
    )
    .unwrap();

    // Pro tier allows 5 POS instances per store
    // Create 6 instances: 3 active, 3 suspended
    for i in 1..=3 {
        let _ = store
            .create_workspace_instance(
                &format!("active-{i}"),
                "store-pos",
                "store-1",
                &format!("Active Cashier {i}"),
                "",
                None,
            )
            .unwrap();
    }

    for i in 1..=3 {
        let _ = store
            .create_workspace_instance(
                &format!("suspended-{i}"),
                "store-pos",
                "store-1",
                &format!("Suspended Cashier {i}"),
                "",
                None,
            )
            .unwrap();
    }

    // Mark suspended instances
    for i in 1..=3 {
        store
            .conn
            .execute(
                "UPDATE workspace_instances SET status = 'quota_suspended' WHERE id = ?1",
                params![format!("suspended-{i}")],
            )
            .unwrap();
    }

    // Pro tier allows 5 instances per store
    // We have 3 active, so we can recover 2 suspended
    let tier = SubscriptionTier::Pro;
    let count = store.auto_recover_instances("store-1", &tier).unwrap();

    // Pro max_pos_instances is 5, so with 3 active we can recover 2
    assert_eq!(count, 2);

    // Check that exactly 5 are active
    let active_count: i64 = store
        .conn
        .query_row(
            "SELECT COUNT(*) FROM workspace_instances WHERE status = 'active'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(active_count, 5);
}

#[test]
fn auto_recover_instances_returns_zero_when_at_limit() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    let store = fresh(&conn);

    // Seed a location
    conn.execute_batch(
        "INSERT INTO locations (id, name, is_primary) VALUES ('store-1', 'Store 1', 1)",
    )
    .unwrap();

    // Pro tier allows 5 POS instances
    // Create 5 active instances
    for i in 1..=5 {
        let _ = store
            .create_workspace_instance(
                &format!("instance-{i}"),
                "store-pos",
                "store-1",
                &format!("Cashier {i}"),
                "",
                None,
            )
            .unwrap();
    }

    // Add 1 suspended
    let _ = store
        .create_workspace_instance("suspended-1", "store-pos", "store-1", "Suspended", "", None)
        .unwrap();
    store
        .conn
        .execute(
            "UPDATE workspace_instances SET status = 'quota_suspended' WHERE id = ?1",
            params!["suspended-1"],
        )
        .unwrap();

    // At limit (5 active), should recover 0
    let tier = SubscriptionTier::Pro;
    let count = store.auto_recover_instances("store-1", &tier).unwrap();
    assert_eq!(count, 0);
}

// ── suspend_surplus_instances tests ───────────────────────────────────────

#[test]
fn suspend_surplus_instances_suspends_excess() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    let store = fresh(&conn);

    // Seed a location
    conn.execute_batch(
        "INSERT INTO locations (id, name, is_primary) VALUES ('store-1', 'Store 1', 1)",
    )
    .unwrap();

    // Pro allows 5 instances
    // Create 7 active instances
    for i in 1..=7 {
        let _ = store
            .create_workspace_instance(
                &format!("instance-{i}"),
                "store-pos",
                "store-1",
                &format!("Cashier {i}"),
                "",
                None,
            )
            .unwrap();
    }

    // Suspend surplus with Pro tier (limit = 5)
    let tier = SubscriptionTier::Pro;
    let count = store.suspend_surplus_instances("store-1", &tier).unwrap();

    // Should suspend 2 (7 - 5 = 2)
    assert_eq!(count, 2);

    // Check that exactly 5 are active
    let active_count: i64 = store
        .conn
        .query_row(
            "SELECT COUNT(*) FROM workspace_instances WHERE status = 'active'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(active_count, 5);

    let suspended_count: i64 = store
        .conn
        .query_row(
            "SELECT COUNT(*) FROM workspace_instances WHERE status = 'quota_suspended'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(suspended_count, 2);
}

#[test]
fn suspend_surplus_instances_suspends_least_recently_used() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    let store = fresh(&conn);

    // Seed a location
    conn.execute_batch(
        "INSERT INTO locations (id, name, is_primary) VALUES ('store-1', 'Store 1', 1)",
    )
    .unwrap();

    // Create 3 instances with different access times
    let _ = store
        .create_workspace_instance("oldest", "store-pos", "store-1", "Oldest", "", None)
        .unwrap();
    let _ = store
        .create_workspace_instance("middle", "store-pos", "store-1", "Middle", "", None)
        .unwrap();
    let _ = store
        .create_workspace_instance("newest", "store-pos", "store-1", "Newest", "", None)
        .unwrap();

    // Set different access times
    store.conn
        .execute_batch(
            "UPDATE workspace_instances SET last_accessed_at = '2026-12-23T10:00:00Z' WHERE id = 'oldest';
             UPDATE workspace_instances SET last_accessed_at = '2026-12-24T10:00:00Z' WHERE id = 'middle';
             UPDATE workspace_instances SET last_accessed_at = '2026-12-25T10:00:00Z' WHERE id = 'newest';",
        )
        .unwrap();

    // Free tier allows only 1 register - should suspend 2
    // The oldest 2 should be suspended
    let tier = SubscriptionTier::Free;
    let count = store.suspend_surplus_instances("store-1", &tier).unwrap();
    assert_eq!(count, 2);

    // Check which are suspended (should be oldest and middle)
    let suspended: Vec<String> = store
        .conn
        .prepare("SELECT id FROM workspace_instances WHERE status = 'quota_suspended' ORDER BY id")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .filter_map(Result::ok)
        .collect();

    assert_eq!(suspended, vec!["middle", "oldest"]); // Ordered alphabetically
}

#[test]
fn suspend_surplus_instances_returns_zero_when_at_limit() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    let store = fresh(&conn);

    // Seed a location
    conn.execute_batch(
        "INSERT INTO locations (id, name, is_primary) VALUES ('store-1', 'Store 1', 1)",
    )
    .unwrap();

    // Create exactly 5 instances (Pro limit)
    for i in 1..=5 {
        let _ = store
            .create_workspace_instance(
                &format!("instance-{i}"),
                "store-pos",
                "store-1",
                &format!("Cashier {i}"),
                "",
                None,
            )
            .unwrap();
    }

    let tier = SubscriptionTier::Pro;
    let count = store.suspend_surplus_instances("store-1", &tier).unwrap();
    assert_eq!(count, 0);
}

#[test]
fn suspend_surplus_instances_no_op_on_unlimited() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    let store = fresh(&conn);

    // Seed a location
    conn.execute_batch(
        "INSERT INTO locations (id, name, is_primary) VALUES ('store-1', 'Store 1', 1)",
    )
    .unwrap();

    // Create 10 instances
    for i in 1..=10 {
        let _ = store
            .create_workspace_instance(
                &format!("instance-{i}"),
                "store-pos",
                "store-1",
                &format!("Cashier {i}"),
                "",
                None,
            )
            .unwrap();
    }

    // Enterprise is unlimited - should suspend nothing
    let tier = SubscriptionTier::Enterprise;
    let count = store.suspend_surplus_instances("store-1", &tier).unwrap();
    assert_eq!(count, 0);
}

/// Minted identities are exact-match keys: a padded or control-carrying
/// spelling must be refused at the writer, never persisted beside the
/// real row as a phantom duplicate (` ws-1 ` next to `ws-1`) that
/// duplicate checks, quota counts and scope matching cannot see.
/// `name` is display text instead: surrounding padding is trimmed and
/// interior spaces kept, but a blank or control-carrying name refuses.
#[test]
fn create_workspace_instance_refuses_padded_or_control_identities() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    let store = fresh(&conn);
    conn.execute_batch(
        "INSERT INTO locations (id, name, is_primary) VALUES ('store-1', 'Store 1', 1)",
    )
    .unwrap();
    store
        .create_workspace_instance("ws-1", "store-pos", "store-1", "POS", "", None)
        .unwrap();
    let rows_before: i64 = conn
        .query_row("SELECT COUNT(*) FROM workspace_instances", [], |r| r.get(0))
        .unwrap();

    let args = |id: &str, type_key: &str, store_id: &str, name: &str, purpose_key: &str| {
        CreateWorkspaceInstanceArgs {
            id: id.to_string(),
            type_key: type_key.to_string(),
            store_id: store_id.to_string(),
            name: name.to_string(),
            description: String::new(),
            colour: None,
            purpose_key: purpose_key.to_string(),
        }
    };
    let cases: [(&str, CreateWorkspaceInstanceArgs); 13] = [
        (
            "id",
            args(" ws-1 ", "store-pos", "store-1", "POS", "general"),
        ),
        ("id", args("ws 2", "store-pos", "store-1", "POS", "general")),
        (
            "id",
            args("ws\u{7}2", "store-pos", "store-1", "POS", "general"),
        ),
        (
            "type_key",
            args("ws-2", " store-pos ", "store-1", "POS", "general"),
        ),
        (
            "type_key",
            args("ws-2", "store-pos\u{7}", "store-1", "POS", "general"),
        ),
        (
            "store_id",
            args("ws-2", "store-pos", " store-1 ", "POS", "general"),
        ),
        (
            "store_id",
            args("ws-2", "store-pos", "store\u{7}1", "POS", "general"),
        ),
        (
            "purpose_key",
            args("ws-2", "store-pos", "store-1", "POS", " general "),
        ),
        (
            "purpose_key",
            args("ws-2", "store-pos", "store-1", "POS", "gen eral"),
        ),
        (
            "purpose_key",
            args("ws-2", "store-pos", "store-1", "POS", "gen\u{7}eral"),
        ),
        (
            "name",
            args("ws-2", "store-pos", "store-1", "POS\u{7}1", "general"),
        ),
        (
            "name",
            args("ws-2", "store-pos", "store-1", "\u{7}", "general"),
        ),
        (
            "name",
            args("ws-2", "store-pos", "store-1", "   ", "general"),
        ),
    ];
    for (field, case) in cases {
        match store.create_workspace_instance_with_purpose(case) {
            Err(CoreError::Validation { field: got, .. }) => {
                assert_eq!(got, field, "refusal must name the {field} field");
            }
            other => panic!("padded/control {field} must refuse as Validation, got {other:?}"),
        }
    }
    let rows_after: i64 = conn
        .query_row("SELECT COUNT(*) FROM workspace_instances", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows_after, rows_before, "no phantom row may persist");

    // Display-name control: padding trims, interior spaces survive.
    let row = store
        .create_workspace_instance_with_purpose(args(
            "ws-2",
            "store-pos",
            "store-1",
            "  Front Counter POS  ",
            "general",
        ))
        .unwrap();
    assert_eq!(row.name, "Front Counter POS");
}

// ── Identity discipline on the update doors ────────────────────────────

/// The mint door refuses padded/control identities; the update doors
/// must too. A padded id can never exact-match the row it almost
/// names, so accepting it would either silently miss (NotFound for a
/// row that exists) or, for the name, persist garbled display text.
/// Every refusal leaves the stored row untouched, an exact unknown id
/// still reads as NotFound, and a padded display name trims.
#[test]
fn workspace_update_doors_refuse_inexact_identities_and_leave_row_unchanged() {
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    crate::migrations::run(&mut conn).unwrap();
    let store = fresh(&conn);
    conn.execute_batch(
        "INSERT INTO locations (id, name, is_primary) VALUES ('store-1', 'Store 1', 1)",
    )
    .unwrap();
    store
        .create_workspace_instance(
            "instance-1",
            "store-pos",
            "store-1",
            "Cashier 1",
            "Main cashier",
            None,
        )
        .unwrap();

    let row = |conn: &rusqlite::Connection| -> (String, String, String) {
        conn.query_row(
            "SELECT name, description, status FROM workspace_instances WHERE id = 'instance-1'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap()
    };
    let before = row(&conn);
    assert_eq!(before.0, "Cashier 1");
    assert_eq!(before.2, "active");

    // Padded / control / blank instance ids on both doors.
    for bad_id in [" instance-1 ", "instance-1\u{7}", "instance 1", "", "   "] {
        match store.update_workspace_instance(bad_id, "Renamed", None, None) {
            Err(CoreError::Validation { field, .. }) => assert_eq!(field, "instance_id"),
            other => panic!("update with id {bad_id:?} must refuse as Validation, got {other:?}"),
        }
        match store.archive_instance(bad_id) {
            Err(CoreError::Validation { field, .. }) => assert_eq!(field, "instance_id"),
            other => panic!("archive with id {bad_id:?} must refuse as Validation, got {other:?}"),
        }
        assert_eq!(
            row(&conn),
            before,
            "refused update/archive must not touch the row"
        );
    }

    // Blank / control display names on the exact id.
    for bad_name in ["", "   ", "Bad\u{7}Name", "\u{7}"] {
        match store.update_workspace_instance("instance-1", bad_name, None, None) {
            Err(CoreError::Validation { field, .. }) => assert_eq!(field, "name"),
            other => panic!("name {bad_name:?} must refuse as Validation, got {other:?}"),
        }
        assert_eq!(row(&conn), before, "refused rename must not touch the row");
    }

    // Exact unknown ids keep their NotFound reading on both doors.
    assert!(matches!(
        store.update_workspace_instance("no-such-instance", "Renamed", None, None),
        Err(CoreError::NotFound {
            entity: "workspace instance",
            ..
        })
    ));
    assert!(matches!(
        store.archive_instance("no-such-instance"),
        Err(CoreError::NotFound {
            entity: "workspace instance",
            ..
        })
    ));
    assert_eq!(row(&conn), before);

    // A padded display name is operator paste noise: it trims, and
    // interior spaces survive.
    store
        .update_workspace_instance("instance-1", "  Front Counter  ", None, None)
        .unwrap();
    assert_eq!(row(&conn).0, "Front Counter");
    assert_eq!(row(&conn).2, "active");
}
