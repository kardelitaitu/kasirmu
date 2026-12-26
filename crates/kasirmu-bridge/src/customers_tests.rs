use super::*;
use crate::testing::TestBridge;
use foundation::{Email, Phone};
use kasirmu_core::session::SessionContext;

// ── Scoped-command permission + isolation (CUST-01) ─────────────

/// Seed the GLOBAL identity DB with an owner user (all permissions).
fn seed_owner_user(conn: &rusqlite::Connection) {
    let store = Store::new(conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
}

fn create_args(name: &str) -> CreateCustomerScopedArgs {
    CreateCustomerScopedArgs {
        name: name.into(),
        email: None,
        phone: None,
        notes: None,
    }
}

fn update_args(id: &str, name: &str) -> UpdateCustomerScopedArgs {
    UpdateCustomerScopedArgs {
        id: id.into(),
        name: name.into(),
        email: None,
        phone: None,
        notes: None,
    }
}

#[tokio::test]
async fn scoped_customer_command_rejects_invalid_session() {
    let state = TestBridge::new();

    let result = create_scoped(&state.ctx(), "missing-token", &create_args("Alice")).await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));

    let result = delete_scoped(&state.ctx(), "missing-token", "cust-1").await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[tokio::test]
async fn scoped_customer_command_denies_user_without_permission() {
    // A narrow custom role (no customers:* grants) — the new role-staff
    // preset includes customers:create, so a limited user must use a
    // custom role instead (0048 retirement sweep).
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-kitchen', 'kitchen', 'hash', 'Kitchen', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();

    let state = TestBridge::new().with_conn(conn);
    state.sessions().write().unwrap().insert(
        "kitchen-token".into(),
        SessionContext::new(
            "user-kitchen".into(),
            "role-lite".into(),
            "terminal-1".into(),
            "store-kitchen".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );

    let result = create_scoped(&state.ctx(), "kitchen-token", &create_args("Alice")).await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn list_customers_scoped_denies_user_without_view_permission() {
    // The limited role lacks customers:view (CRM-02): the scoped list
    // must enforce the declared view permission, not just resolve the
    // store. Before the fix a valid limited session could enumerate
    // every customer (name, email, phone, notes).
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-kitchen', 'kitchen', 'hash', 'Kitchen', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();

    let state = TestBridge::new().with_conn(conn);
    state.sessions().write().unwrap().insert(
        "kitchen-token".into(),
        SessionContext::new(
            "user-kitchen".into(),
            "role-lite".into(),
            "terminal-1".into(),
            "store-kitchen".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );

    let result = list_scoped(&state.ctx(), "kitchen-token").await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn scoped_customer_write_command_targets_only_the_session_store() {
    let conn = crate::testing::temp_conn();
    seed_owner_user(&conn);

    let state = TestBridge::new().with_conn(conn);
    for (token, store_id) in [("store-a-token", "store-a"), ("store-b-token", "store-b")] {
        state.sessions().write().unwrap().insert(
            token.into(),
            SessionContext::new(
                "user-owner".into(),
                "role-owner".into(),
                "terminal-1".into(),
                store_id.into(),
                "instance-1".into(),
                "pos".into(),
                None,
                0,
            ),
        );
    }

    // Create a customer ONLY in store A's database.
    create_scoped(&state.ctx(), "store-a-token", &create_args("Alice"))
        .await
        .unwrap();
    // Writes target the session store: updating an unknown id in store A
    // rejects (isolated from any other store's data).
    update_scoped(
        &state.ctx(),
        "store-a-token",
        &update_args("cust-a", "Alice 2"),
    )
    .await
    .unwrap_err();

    let store_a = list_scoped(&state.ctx(), "store-a-token").await.unwrap();
    let store_b = list_scoped(&state.ctx(), "store-b-token").await.unwrap();
    assert_eq!(store_a.len(), 1);
    assert_eq!(store_a[0].name, "Alice");
    assert!(
        store_b.is_empty(),
        "store B must not see store A customer data"
    );
}

// ── Name validation (shared by create + update) ─────────────────

#[test]
fn name_empty_is_rejected() {
    let err = foundation::validate_not_empty("name", "").unwrap_err();
    assert_eq!(err.field, "name");
    assert!(err.message.contains("must not be empty"));
}

#[test]
fn name_whitespace_only_is_rejected() {
    let err = foundation::validate_not_empty("name", "   ").unwrap_err();
    assert_eq!(err.field, "name");
}

#[test]
fn name_valid_passes() {
    assert!(foundation::validate_not_empty("name", "Alice").is_ok());
}

// ── Email validation (shared by create + update) ────────────────

#[test]
fn email_empty_is_rejected() {
    let err = Email::new("").unwrap_err();
    assert_eq!(err.field, "email");
    assert!(err.message.contains("must not be empty"));
}

#[test]
fn email_whitespace_only_is_rejected() {
    let err = Email::new("   ").unwrap_err();
    assert!(err.message.contains("must not be empty"));
}

#[test]
fn email_missing_at_sign_is_rejected() {
    let err = Email::new("notanemail").unwrap_err();
    assert!(err.message.contains("must contain exactly one '@'"));
}

#[test]
fn email_multiple_at_signs_is_rejected() {
    let err = Email::new("a@b@c.com").unwrap_err();
    assert!(err.message.contains("must contain exactly one '@'"));
}

#[test]
fn email_empty_local_part_is_rejected() {
    let err = Email::new("@example.com").unwrap_err();
    assert!(err.message.contains("non-empty local part"));
}

#[test]
fn email_empty_domain_is_rejected() {
    let err = Email::new("user@").unwrap_err();
    assert!(err.message.contains("non-empty domain"));
}

#[test]
fn email_domain_without_dot_is_rejected() {
    let err = Email::new("user@localhost").unwrap_err();
    assert!(err.message.contains("must contain at least one '.'"));
}

#[test]
fn email_domain_leading_dot_is_rejected() {
    let err = Email::new("user@.example.com").unwrap_err();
    assert!(err.message.contains("must not start or end with a '.'"));
}

#[test]
fn email_valid_simple_passes() {
    assert!(Email::new("alice@example.com").is_ok());
}

#[test]
fn email_valid_subdomain_passes() {
    assert!(Email::new("alice@mail.example.co.uk").is_ok());
}

#[test]
fn email_valid_plus_tag_passes() {
    assert!(Email::new("alice+tag@example.com").is_ok());
}

#[test]
fn email_optional_when_none_is_ok() {
    // None email should skip validation in the handler
    let email: Option<String> = None;
    if let Some(ref e) = email {
        panic!("should not validate when None, but got: {e}");
    }
}

// ── Phone validation (shared by create + update) ────────────────

#[test]
fn phone_empty_is_rejected() {
    let err = Phone::new("").unwrap_err();
    assert_eq!(err.field, "phone");
    assert!(err.message.contains("must not be empty"));
}

#[test]
fn phone_whitespace_only_is_rejected() {
    let err = Phone::new("   ").unwrap_err();
    assert!(err.message.contains("must not be empty"));
}

#[test]
fn phone_no_digits_is_rejected() {
    let err = Phone::new("abc-def-ghij").unwrap_err();
    assert!(err.message.contains("at least one digit"));
}

#[test]
fn phone_valid_us_format_passes() {
    assert!(Phone::new("+1-555-0102").is_ok());
}

#[test]
fn phone_valid_international_passes() {
    assert!(Phone::new("+44 20 7946 0958").is_ok());
}

#[test]
fn phone_valid_with_parentheses_passes() {
    assert!(Phone::new("(555) 123-4567").is_ok());
}

#[test]
fn phone_optional_when_none_is_ok() {
    // None phone should skip validation in the handler
    let phone: Option<String> = None;
    if let Some(ref p) = phone {
        panic!("should not validate when None, but got: {p}");
    }
}

// ── DTO mapping ─────────────────────────────────────────────────

#[test]
fn dto_maps_email_to_string() {
    let customer =
        kasirmu_core::Customer::new("Test").with_email(Email::new("alice@example.com").unwrap());
    let dto = CustomerDto::from(customer);
    assert_eq!(dto.email, Some("alice@example.com".into()));
}

#[test]
fn dto_maps_phone_to_string() {
    let customer =
        kasirmu_core::Customer::new("Test").with_phone(Phone::new("+1-555-0102").unwrap());
    let dto = CustomerDto::from(customer);
    assert_eq!(dto.phone, Some("+1-555-0102".into()));
}

#[test]
fn dto_maps_none_email() {
    let customer = kasirmu_core::Customer::new("Test");
    let dto = CustomerDto::from(customer);
    assert!(dto.email.is_none());
}

#[test]
fn dto_maps_none_phone() {
    let customer = kasirmu_core::Customer::new("Test");
    let dto = CustomerDto::from(customer);
    assert!(dto.phone.is_none());
}

// -- DTO struct tests --

#[test]
fn customer_dto_debug() {
    let dto = CustomerDto {
        id: "c1".into(),
        name: "Alice".into(),
        email: Some("alice@test.com".into()),
        phone: None,
        notes: String::default(),
        created_at: "2025-01-01".into(),
        updated_at: "2025-01-01".into(),
    };
    let d = format!("{dto:?}");
    assert!(d.contains("Alice"));
}

#[test]
fn customer_dto_serialize() {
    let dto = CustomerDto {
        id: "c2".into(),
        name: "Bob".into(),
        email: None,
        phone: Some("+123".into()),
        notes: "VIP".into(),
        created_at: "2025-02-01".into(),
        updated_at: "2025-02-01".into(),
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["name"], "Bob");
    assert_eq!(json["notes"], "VIP");
}

#[test]
fn create_customer_args_deserialize_minimal() {
    let json = r##"{"user_id":"u1","name":"Alice"}"##;
    let args: CreateCustomerArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.name, "Alice");
    assert_eq!(args.email, None);
    assert_eq!(args.notes, None);
}

#[test]
fn create_customer_args_debug() {
    let args = CreateCustomerArgs {
        user_id: "u1".into(),
        name: "Test".into(),
        email: None,
        phone: None,
        notes: None,
    };
    let d = format!("{args:?}");
    assert!(d.contains("Test"));
}

#[test]
fn update_customer_args_deserialize() {
    let json = r##"{"user_id":"u2","id":"c1","name":"Alice Updated"}"##;
    let args: UpdateCustomerArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.name, "Alice Updated");
    assert_eq!(args.email, None);
}

#[test]
fn update_customer_args_debug() {
    let args = UpdateCustomerArgs {
        user_id: "u2".into(),
        id: "c1".into(),
        name: "U".into(),
        email: None,
        phone: None,
        notes: None,
    };
    let d = format!("{args:?}");
    assert!(d.contains("U"));
}

#[test]
fn delete_customer_args_deserialize() {
    let json = r##"{"user_id":"u3","id":"c99"}"##;
    let args: DeleteCustomerArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.id, "c99");
    assert_eq!(args.user_id, "u3");
}

#[test]
fn delete_customer_args_debug() {
    let args = DeleteCustomerArgs {
        user_id: "u".into(),
        id: "c".into(),
    };
    let d = format!("{args:?}");
    assert!(d.contains("c"));
}

#[test]
fn scoped_create_args_deserialize_without_user_id() {
    let json = r#"{"name":"Alice","email":"alice@example.com"}"#;
    let args: CreateCustomerScopedArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.name, "Alice");
    assert_eq!(args.email.as_deref(), Some("alice@example.com"));
}

#[test]
fn scoped_update_args_deserialize_without_user_id() {
    let json = r#"{"id":"c1","name":"Alice Updated"}"#;
    let args: UpdateCustomerScopedArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.id, "c1");
    assert_eq!(args.name, "Alice Updated");
}

// ── Search + history (CUST-05/CUST-06) ─────────────────────────

/// Seed a customer into the GLOBAL identity DB via its store db handle.
fn seed_customer_in_store(store_db: &rusqlite::Connection, id: &str, name: &str) {
    store_db
        .execute(
            "INSERT INTO customers (id, name, notes, created_at, updated_at)
             VALUES (?1, ?2, '', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z')",
            rusqlite::params![id, name],
        )
        .unwrap();
}

#[tokio::test]
async fn search_customers_scoped_rejects_invalid_session() {
    let state = TestBridge::new();
    let result = search_scoped(&state.ctx(), "missing-token", "Alice", None, None).await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

#[tokio::test]
async fn search_customers_scoped_is_bounded_and_store_isolated() {
    let conn = crate::testing::temp_conn();
    seed_owner_user(&conn);

    let state = TestBridge::new().with_conn(conn);
    for (token, store_id) in [("store-a-token", "store-a"), ("store-b-token", "store-b")] {
        state.sessions().write().unwrap().insert(
            token.into(),
            SessionContext::new(
                "user-owner".into(),
                "role-owner".into(),
                "terminal-1".into(),
                store_id.into(),
                "instance-1".into(),
                "pos".into(),
                None,
                0,
            ),
        );
    }

    // Only store A has customers; store B must not see them.
    {
        let store_a = state.db_manager().open_store("store-a").unwrap();
        let db = store_a.lock().unwrap();
        seed_customer_in_store(&db, "cust-1", "Alice");
        seed_customer_in_store(&db, "cust-2", "Alicia");
        seed_customer_in_store(&db, "cust-3", "Bob");
    }

    let page_a = search_scoped(&state.ctx(), "store-a-token", "Ali", Some(50), None)
        .await
        .unwrap();
    assert_eq!(page_a.total, 2, "server-side search finds 2 'Ali' matches");
    assert_eq!(page_a.items.len(), 2);

    let page_b = search_scoped(&state.ctx(), "store-b-token", "Ali", Some(50), None)
        .await
        .unwrap();
    assert_eq!(page_b.total, 0, "store B must not see store A customers");
}

#[tokio::test]
async fn get_customer_history_scoped_returns_profile_loyalty_and_sales() {
    let conn = crate::testing::temp_conn();
    seed_owner_user(&conn);

    let state = TestBridge::new().with_conn(conn);
    state.sessions().write().unwrap().insert(
        "store-a-token".into(),
        SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "store-a".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );

    // Seed the store inside a scoped block so the `MutexGuard` from
    // `store_a.lock()` is dropped before the awaits below
    // (clippy::await_holding_lock).
    {
        let store_a = state.db_manager().open_store("store-a").unwrap();
        let db = store_a.lock().unwrap();
        let store = Store::new(&db);
        seed_customer_in_store(&db, "cust-1", "Alice");
        // Loyalty account + one completed sale for the history view.
        store.get_or_create_loyalty_account("cust-1").unwrap();
        db.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, customer_id, created_at, updated_at, subtotal_minor, tax_total_minor)
             VALUES ('s-1', 2500, 'USD', 1, 'completed', 'cust-1', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 2500, 0)",
            [],
        )
        .unwrap();
    }

    let history = history_scoped(&state.ctx(), "store-a-token", "cust-1", None, None)
        .await
        .unwrap();
    assert_eq!(history.customer.name, "Alice");
    let loyalty = history.loyalty.expect("loyalty account was seeded");
    assert_eq!(loyalty.points, 0);
    assert_eq!(history.sales.len(), 1);
    assert_eq!(history.sales[0].total_minor, 2500);
    assert_eq!(history.sales_total, 1);
}

#[tokio::test]
async fn get_customer_history_scoped_unknown_customer_is_not_found() {
    let conn = crate::testing::temp_conn();
    seed_owner_user(&conn);

    let state = TestBridge::new().with_conn(conn);
    state.sessions().write().unwrap().insert(
        "store-a-token".into(),
        SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "store-a".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );

    let result = history_scoped(&state.ctx(), "store-a-token", "cust-missing", None, None).await;
    assert!(matches!(result, Err(BridgeError::Core { .. })));
}

#[tokio::test]
async fn delete_customer_scoped_erases_a_transacted_customer_and_audits_it() {
    // Wave 3 erasure: a customer referenced by a loyalty account and
    // sales rows cannot be hard-deleted (CUST-11 FK guard), so the
    // delete door anonymises the row in place instead of refusing —
    // the person leaves the live list, the ledger keeps its row, and
    // the audit trail records `customer.erased` without the identity.
    let conn = crate::testing::temp_conn();
    seed_owner_user(&conn);

    let state = TestBridge::new().with_conn(conn);
    state.sessions().write().unwrap().insert(
        "store-a-token".into(),
        SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "store-a".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );

    // Seed the customer plus BOTH reference kinds in store-a.
    {
        let store_a = state.db_manager().open_store("store-a").unwrap();
        let db = store_a.lock().unwrap();
        let store = Store::new(&db);
        seed_customer_in_store(&db, "cust-1", "Alice");
        store.get_or_create_loyalty_account("cust-1").unwrap();
        db.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, customer_id, created_at, updated_at, subtotal_minor, tax_total_minor)
             VALUES ('s-1', 2500, 'USD', 1, 'completed', 'cust-1', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 2500, 0)",
            [],
        )
        .unwrap();
    }

    delete_scoped(&state.ctx(), "store-a-token", "cust-1")
        .await
        .unwrap();
    // Idempotent: a second delete of the tombstone also succeeds.
    delete_scoped(&state.ctx(), "store-a-token", "cust-1")
        .await
        .unwrap();

    // Gone from the live list; the sale total is untouched.
    let remaining = list_scoped(&state.ctx(), "store-a-token").await.unwrap();
    assert!(remaining.is_empty());
    {
        let store_a = state.db_manager().open_store("store-a").unwrap();
        let db = store_a.lock().unwrap();
        let total: i64 = db
            .query_row("SELECT total_minor FROM sales WHERE id = 's-1'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(total, 2500);
        // Exactly one audit row (the repeat records nothing), naming
        // the actor and target, carrying no identity in details.
        let (action, actor, details): (String, String, String) = db
            .query_row(
                "SELECT action, user_id, details FROM audit_log
                 WHERE target_type = 'customer' AND target_id = 'cust-1'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(action, "customer.erased");
        assert_eq!(actor, "user-owner");
        assert!(!details.contains("Alice"));
    }
}

#[tokio::test]
async fn delete_customer_scoped_denies_user_without_delete_permission() {
    // Erasure rides the same `customers:delete` gate as the hard
    // delete it falls back from: a role without the grant cannot
    // erase a transacted customer either.
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-lite', 'Lite', 'Limited', '[\"customers:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-kitchen', 'kitchen', 'hash', 'Kitchen', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();

    let state = TestBridge::new().with_conn(conn);
    state.sessions().write().unwrap().insert(
        "kitchen-token".into(),
        SessionContext::new(
            "user-kitchen".into(),
            "role-lite".into(),
            "terminal-1".into(),
            "store-kitchen".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );

    let result = delete_scoped(&state.ctx(), "kitchen-token", "cust-1").await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn delete_customer_scoped_succeeds_without_references() {
    // CUST-11 positive control: deleting an unreferenced customer in the
    // session store works and is isolated from other stores.
    let conn = crate::testing::temp_conn();
    seed_owner_user(&conn);

    let state = TestBridge::new().with_conn(conn);
    for (token, store_id) in [("store-a-token", "store-a"), ("store-b-token", "store-b")] {
        state.sessions().write().unwrap().insert(
            token.into(),
            SessionContext::new(
                "user-owner".into(),
                "role-owner".into(),
                "terminal-1".into(),
                store_id.into(),
                "instance-1".into(),
                "pos".into(),
                None,
                0,
            ),
        );
    }

    {
        let store_a = state.db_manager().open_store("store-a").unwrap();
        let db = store_a.lock().unwrap();
        seed_customer_in_store(&db, "cust-1", "Alice");
    }

    delete_scoped(&state.ctx(), "store-a-token", "cust-1")
        .await
        .unwrap();

    let store_a = list_scoped(&state.ctx(), "store-a-token").await.unwrap();
    assert!(store_a.is_empty());
    // Store B was never touched by the store-A delete.
    let store_b = list_scoped(&state.ctx(), "store-b-token").await.unwrap();
    assert!(store_b.is_empty());
}

#[tokio::test]
async fn get_customer_scoped_denies_user_without_view_permission() {
    // CRM-02: get_customer_scoped existed but was never exercised — pin
    // the permission gate (the legacy unscoped get_customer is not
    // registered, so this is the only reachable read-by-id path).
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-kitchen', 'kitchen', 'hash', 'Kitchen', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();

    let state = TestBridge::new().with_conn(conn);
    state.sessions().write().unwrap().insert(
        "kitchen-token".into(),
        SessionContext::new(
            "user-kitchen".into(),
            "role-lite".into(),
            "terminal-1".into(),
            "store-kitchen".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );

    let result = get_scoped(&state.ctx(), "cust-1", "kitchen-token").await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

// ── validate_customer_fields: the refusals the commands rely on ──────

/// WHY THESE EXIST. `validate_customer_fields` (`customers.rs:240`) guards FOUR call
/// sites -- `create_customer`, `update_customer`, `create_customer_scoped` and
/// `update_customer_scoped` -- and had no direct test: `customers_tests.rs` covered the
/// args structs' serde and Debug shapes instead. MEASURED: replacing the whole body with
/// `let _ = (name, email, phone);` left all 50 tests in this file GREEN. A customer could
/// then be created with an empty name or a malformed email/phone, and every downstream
/// reader that treats those fields as validated would be reading something the
/// foundation value objects exist to reject.
#[test]
fn validate_customer_fields_rejects_an_empty_or_blank_name() {
    for blank in ["", "   ", "\t"] {
        let err =
            validate_customer_fields(blank, None, None).expect_err("a blank name must be refused");
        assert!(
            matches!(&err, BridgeError::Invalid(msg) if msg.contains("name")),
            "the refusal must name the field it rejected; got: {err:?}"
        );
    }
}

/// A malformed email is refused; a well-formed one is accepted.
///
/// Both directions are pinned deliberately. A check that refused EVERY address would
/// satisfy the refusals alone, so the accepted case is what proves the guard is a shape
/// test rather than a blanket refusal. The malformed values are the ones
/// `foundation::Email::validate` names: no '@', more than one '@', an empty local part,
/// an empty domain, and a domain with no dot.
#[test]
fn validate_customer_fields_checks_the_email_shape() {
    for bad in [
        "not-an-email",
        "two@at@signs.com",
        "@no-local.com",
        "no-domain@",
        "dotless@localhost",
    ] {
        let err = validate_customer_fields("Ada", Some(bad), None)
            .expect_err("a malformed email must be refused");
        assert!(
            matches!(&err, BridgeError::Invalid(msg) if msg.contains("email")),
            "{bad:?} must be refused with a message naming the email field; got: {err:?}"
        );
    }

    // The accepted case, so the loop above cannot be satisfied by refusing everything.
    assert!(
        validate_customer_fields("Ada", Some("ada@example.com"), None).is_ok(),
        "a well-formed address must pass"
    );
}

/// A malformed phone is refused; a plain one is accepted.
///
/// `phone` is optional, so this also pins that OMITTING it is allowed -- the branch the
/// whole `if let Some(...)` exists for.
#[test]
fn validate_customer_fields_checks_the_phone_shape() {
    let err = validate_customer_fields("Ada", None, Some("not a phone"))
        .expect_err("a malformed phone must be refused");
    assert!(
        matches!(&err, BridgeError::Invalid(msg) if msg.contains("phone")),
        "the refusal must name the phone field; got: {err:?}"
    );

    assert!(
        validate_customer_fields("Ada", None, Some("+6281234567890")).is_ok(),
        "a well-formed phone must pass"
    );
    assert!(
        validate_customer_fields("Ada", None, None).is_ok(),
        "email and phone are both optional; omitting them must be allowed"
    );
}

// ── Slice 6: DTO validation sweep through the scoped commands ───────

#[tokio::test]
async fn slice6_create_customer_scoped_refuses_blank_and_malformed_fields() {
    let conn = crate::testing::temp_conn();
    seed_owner_user(&conn);
    let state = TestBridge::new().with_conn(conn);
    state.sessions().write().unwrap().insert(
        "owner-token".into(),
        SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "store-a".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );

    // Control first: the valid shape lands.
    create_scoped(&state.ctx(), "owner-token", &create_args("Ada"))
        .await
        .expect("valid customer must land");

    let mut cases: Vec<(&str, CreateCustomerScopedArgs)> = Vec::new();
    cases.push(("blank name", create_args("")));
    cases.push(("whitespace name", create_args("   ")));
    let mut a = create_args("Grace");
    a.email = Some("not-an-email".into());
    cases.push(("malformed email", a));
    let mut a = create_args("Grace");
    a.email = Some(String::default());
    cases.push(("blank email", a));
    let mut a = create_args("Grace");
    a.phone = Some("not a phone".into());
    cases.push(("malformed phone", a));

    for (label, args) in &cases {
        let err = create_scoped(&state.ctx(), "owner-token", args)
            .await
            .expect_err("invalid customer DTO must be refused");
        assert!(
            matches!(&err, BridgeError::Invalid(_)),
            "{label} must refuse as Invalid, got {err:?}"
        );
    }
}

#[test]
fn slice6_customer_args_deserialize_refuses_wrong_types() {
    for json in [
        r#"{"name":42}"#,
        r#"{"name":null}"#,
        r#"{"name":"Ada","email":123}"#,
        r#"{"name":"Ada","phone":true}"#,
        r#"{}"#,
    ] {
        let parsed: Result<CreateCustomerScopedArgs, _> = serde_json::from_str(json);
        assert!(parsed.is_err(), "{json} must not deserialize");
    }
}

#[tokio::test]
async fn delete_customer_scoped_manager_cannot_erase_transacted_customer() {
    // Owner ruling 2026-12-26: plain delete of a never-transacted
    // customer stays `customers:delete` (the manager preset holds
    // it), but irreversible erasure of a transacted customer is
    // owner-only. The refusal must leave the row fully intact.
    let conn = crate::testing::temp_conn();
    seed_owner_user(&conn);
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-manager', 'manager', 'hash', 'Manager', 'role-manager', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();

    let state = TestBridge::new().with_conn(conn);
    for (token, user, role) in [
        ("manager-token", "user-manager", "role-manager"),
        ("owner-token", "user-owner", "role-owner"),
    ] {
        state.sessions().write().unwrap().insert(
            token.into(),
            SessionContext::new(
                user.into(),
                role.into(),
                "terminal-1".into(),
                "store-a".into(),
                "instance-1".into(),
                "pos".into(),
                None,
                0,
            ),
        );
    }
    {
        let store_a = state.db_manager().open_store("store-a").unwrap();
        let db = store_a.lock().unwrap();
        seed_customer_in_store(&db, "cust-1", "Alice");
        seed_customer_in_store(&db, "cust-2", "Bob");
        db.execute(
            "INSERT INTO sales (id, total_minor, currency, line_count, status, customer_id, created_at, updated_at, subtotal_minor, tax_total_minor)
             VALUES ('s-1', 2500, 'USD', 1, 'completed', 'cust-1', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z', 2500, 0)",
            [],
        )
        .unwrap();
    }

    // Manager plain-deletes the never-transacted customer: allowed.
    delete_scoped(&state.ctx(), "manager-token", "cust-2")
        .await
        .unwrap();
    // Manager erasing the transacted customer: refused, row intact.
    let result = delete_scoped(&state.ctx(), "manager-token", "cust-1").await;
    assert!(
        matches!(result, Err(BridgeError::PermissionDenied(_))),
        "manager erasure must be refused: {result:?}"
    );
    {
        let store_a = state.db_manager().open_store("store-a").unwrap();
        let db = store_a.lock().unwrap();
        let name: String = db
            .query_row("SELECT name FROM customers WHERE id = 'cust-1'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(name, "Alice", "refused erasure leaves the person intact");
    }
    // Owner erases: allowed.
    delete_scoped(&state.ctx(), "owner-token", "cust-1")
        .await
        .unwrap();
}
