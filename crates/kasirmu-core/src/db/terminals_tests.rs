use super::*;
use crate::migrations;
use rusqlite::Connection;

/// A provisioned store database.
///
/// ADR #56 §2.6 stopped the baseline migration seeding the `Default Store`
/// location, the five `default-*` workspaces and the BOOTSTRAP_FREE
/// subscription — `provision_device` creates them now, in one transaction.
/// These tests exercise layers BELOW provisioning, so they run against what
/// provisioning produces. See `migrations::seed_provisioned_baseline`.
fn fresh() -> Connection {
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    conn
}

fn store(conn: &Connection) -> Store<'_> {
    Store::new(conn)
}

fn make_terminal(id: &str, name: &str, device_id: &str) -> Terminal {
    Terminal {
        id: id.to_owned(),
        name: name.to_owned(),
        device_id: device_id.to_owned(),
        terminal_secret: Some("secret-ABC".to_string()),
        is_active: true,
        last_seen_at: None,
        metadata: Some("{}".to_string()),
        created_at: "2025-01-01T00:00:00.000Z".to_string(),
        updated_at: "2025-01-01T00:00:00.000Z".to_string(),
    }
}

fn seed_terminals(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO terminals (id, name, device_id, terminal_secret, is_active, metadata, created_at, updated_at) VALUES
            ('term-1', 'Front Register', 'dev-001', 'secret-1', 1, '{}', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
            ('term-2', 'Back Office',    'dev-002', 'secret-2', 1, '{}', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z'),
            ('term-3', 'Kiosk',          'dev-003', 'secret-3', 0, '{\"model\":\"kiosk-v2\"}', '2025-01-01T00:00:00.000Z', '2025-01-01T00:00:00.000Z');"
    ).unwrap();
}

// ── List ────────────────────────────────────────────────────────

#[test]
fn list_terminals_empty_db() {
    let conn = fresh();
    let terminals = store(&conn).list_terminals().unwrap();
    assert_eq!(terminals, []);
}

#[test]
fn list_terminals_returns_all_ordered_by_name() {
    let conn = fresh();
    seed_terminals(&conn);
    let terminals = store(&conn).list_terminals().unwrap();
    assert_eq!(terminals.len(), 3);
    assert_eq!(terminals[0].name, "Back Office");
    assert_eq!(terminals[1].name, "Front Register");
    assert_eq!(terminals[2].name, "Kiosk");
}

#[test]
fn list_terminals_includes_inactive() {
    let conn = fresh();
    seed_terminals(&conn);
    let terminals = store(&conn).list_terminals().unwrap();
    let kiosk = terminals.iter().find(|t| t.id == "term-3").unwrap();
    assert!(!kiosk.is_active);
    assert_eq!(kiosk.metadata.as_deref(), Some("{\"model\":\"kiosk-v2\"}"));
}

// ── Get ─────────────────────────────────────────────────────────

#[test]
fn get_terminal_found() {
    let conn = fresh();
    seed_terminals(&conn);
    let t = store(&conn).get_terminal("term-1").unwrap().unwrap();
    assert_eq!(t.name, "Front Register");
    assert_eq!(t.device_id, "dev-001");
    assert_eq!(t.terminal_secret.as_deref(), Some("secret-1"));
    assert!(t.is_active);
}

#[test]
fn get_terminal_not_found() {
    let conn = fresh();
    let t = store(&conn).get_terminal("nonexistent").unwrap();
    assert!(t.is_none());
}

#[test]
fn get_terminal_by_device_id_found() {
    let conn = fresh();
    seed_terminals(&conn);
    let t = store(&conn)
        .get_terminal_by_device_id("dev-002")
        .unwrap()
        .unwrap();
    assert_eq!(t.name, "Back Office");
    assert_eq!(t.id, "term-2");
}

#[test]
fn get_terminal_by_device_id_not_found() {
    let conn = fresh();
    let t = store(&conn)
        .get_terminal_by_device_id("unknown-device")
        .unwrap();
    assert!(t.is_none());
}

// ── resolve_terminal_row_id ─────────────────────────────────────
//
// The key translation the memo read/ack depend on: a session carries the
// DEVICE identity (`get_device_id` = hostname) while dependent tables store
// `terminals.id` (a UUID).

#[test]
fn resolve_terminal_row_id_accepts_both_row_id_and_device_id() {
    let conn = fresh();
    seed_terminals(&conn);
    let store = store(&conn);
    assert_eq!(
        store.resolve_terminal_row_id("default", "term-1").unwrap(),
        Some("term-1".to_string()),
        "a row id resolves to itself"
    );
    assert_eq!(
        store.resolve_terminal_row_id("default", "dev-002").unwrap(),
        Some("term-2".to_string()),
        "the hostname a real session carries resolves to the row id"
    );
    assert_eq!(
        store.resolve_terminal_row_id("default", "dev-003").unwrap(),
        Some("term-3".to_string()),
        "an inactive terminal still resolves — activity is not the key"
    );
}

#[test]
fn resolve_terminal_row_id_is_none_for_unknown_or_empty_identity() {
    let conn = fresh();
    seed_terminals(&conn);
    let store = store(&conn);
    assert_eq!(
        store
            .resolve_terminal_row_id("default", "unknown-device")
            .unwrap(),
        None
    );
    // `WorkspaceContext` falls back to "" when `get_device_id` fails, so the
    // empty identity is a real input and must not match anything.
    assert_eq!(store.resolve_terminal_row_id("default", "").unwrap(), None);
    assert_eq!(
        store.resolve_terminal_row_id("default", "   ").unwrap(),
        None
    );
}

#[test]
fn resolve_terminal_row_id_prefers_the_id_over_another_rows_device_id() {
    // Both columns are unique, but not unique *across* each other: an id that
    // spells another row's device_id must resolve to the id's own row, because
    // that is the row a dependent foreign key can point at.
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO terminals (id, name, device_id) VALUES
            ('x-1', 'By id',  'dev-9'),
            ('x-2', 'By dev', 'x-1');",
    )
    .unwrap();
    assert_eq!(
        store(&conn)
            .resolve_terminal_row_id("default", "x-1")
            .unwrap(),
        Some("x-1".to_string())
    );
}

#[test]
fn resolve_terminal_row_id_does_not_cross_tenants() {
    // Resolving another tenant's terminal would hand the caller an id whose
    // dependent rows cannot exist, i.e. an empty result dressed up as a hit.
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO terminals (id, name, device_id, tenant_id) VALUES
            ('term-b', 'Other tenant', 'dev-b', 'tenant-b');",
    )
    .unwrap();
    let store = store(&conn);
    assert_eq!(
        store.resolve_terminal_row_id("default", "dev-b").unwrap(),
        None
    );
    assert_eq!(
        store.resolve_terminal_row_id("tenant-b", "dev-b").unwrap(),
        Some("term-b".to_string())
    );
}

// ── ensure_terminal_addressable (memo delivery across the two homes) ──

#[test]
fn ensure_terminal_addressable_inserts_once_and_carries_no_credential() {
    let conn = fresh();
    seed_terminals(&conn);
    conn.execute_batch("INSERT INTO locations (id, name) VALUES ('loc-1', 'Front')")
        .unwrap();
    let store = store(&conn);
    let source = make_terminal("term-9", "Back POS", "dev-009");

    assert!(
        store
            .ensure_terminal_addressable(&source, "default", Some("loc-1"))
            .unwrap(),
        "first call inserts the mirror"
    );
    assert!(
        !store
            .ensure_terminal_addressable(&source, "default", Some("loc-1"))
            .unwrap(),
        "second call is a no-op"
    );

    assert_eq!(store.count_terminals().unwrap(), 4, "exactly one row added");
    let mirrored = store.get_terminal("term-9").unwrap().unwrap();
    assert_eq!(mirrored.device_id, "dev-009");
    assert!(
        mirrored.terminal_secret.is_none(),
        "a credential belongs to the database that minted it"
    );
    // The two things delivery needs: the device resolves to this row, and a
    // Location Memo can reach it through its binding.
    assert_eq!(
        store.resolve_terminal_row_id("default", "dev-009").unwrap(),
        Some("term-9".to_string())
    );
    assert_eq!(
        store.get_terminal_bound_location("term-9").unwrap(),
        Some("loc-1".to_string())
    );
    let tenant: String = conn
        .query_row(
            "SELECT tenant_id FROM terminals WHERE id = 'term-9'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        tenant, "default",
        "written under the tenant the fan-out filters on"
    );
}

#[test]
fn ensure_terminal_addressable_reuses_the_row_that_already_covers_the_device() {
    // Addressability is per DEVICE: the MultiTerminal auto-register path may
    // already have created this device's row under a different id, and a second
    // row would both violate the device_id UNIQUE constraint and split delivery
    // from the read (which resolves by device identity).
    let conn = fresh();
    conn.execute(
        "INSERT INTO terminals (id, name, device_id) VALUES ('global-1', 'Auto', 'dev-1')",
        [],
    )
    .unwrap();
    let store = store(&conn);
    let store_row = make_terminal("store-1", "Settings POS", "dev-1");

    assert!(
        !store
            .ensure_terminal_addressable(&store_row, "default", None)
            .unwrap(),
        "one device never gets two rows"
    );
    assert_eq!(store.count_terminals().unwrap(), 1);
    assert_eq!(
        store.resolve_terminal_row_id("default", "dev-1").unwrap(),
        Some("global-1".to_string()),
        "delivery uses the row that already exists"
    );
}

#[test]
fn ensure_terminal_addressable_binds_a_row_that_was_already_mirrored() {
    // A device mirrored before any location was known (the sync bootstrap does
    // exactly that) still owns the row delivery resolves, so a Location Memo
    // could never reach it unless the binding is refreshed in place later.
    // Without this the terminal is permanently unbindable and every Location
    // Memo publish refuses with "no terminal is registered to receive this memo".
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO locations (id, name) VALUES ('loc-1', 'Front');
         INSERT INTO terminals (id, name, device_id) VALUES ('global-1', 'Auto', 'dev-1')",
    )
    .unwrap();
    let store = store(&conn);
    let store_row = make_terminal("store-1", "Settings POS", "dev-1");

    assert!(
        !store
            .ensure_terminal_addressable(&store_row, "default", Some("loc-1"))
            .unwrap(),
        "still no insert — one device never gets two rows"
    );
    assert_eq!(store.count_terminals().unwrap(), 1);
    assert_eq!(
        store.get_terminal_bound_location("global-1").unwrap(),
        Some("loc-1".to_string()),
        "the binding reaches the row delivery actually resolves"
    );

    // A caller that does not know a location yet must not wipe it.
    assert!(
        !store
            .ensure_terminal_addressable(&store_row, "default", None)
            .unwrap()
    );
    assert_eq!(
        store.get_terminal_bound_location("global-1").unwrap(),
        Some("loc-1".to_string()),
        "None preserves the binding that is already there"
    );
}

#[test]
fn get_terminal_bound_location_is_none_for_unknown_and_unbound() {
    let conn = fresh();
    seed_terminals(&conn);
    let store = store(&conn);
    assert_eq!(store.get_terminal_bound_location("term-1").unwrap(), None);
    assert_eq!(store.get_terminal_bound_location("nobody").unwrap(), None);
}

// ── Create ──────────────────────────────────────────────────────

#[test]
fn create_terminal_persists() {
    let conn = fresh();
    let t = make_terminal("term-new", "New Register", "dev-999");
    store(&conn).create_terminal(&t).unwrap();

    let loaded = store(&conn).get_terminal("term-new").unwrap().unwrap();
    assert_eq!(loaded.name, "New Register");
    assert_eq!(loaded.device_id, "dev-999");
    assert_eq!(loaded.terminal_secret.as_deref(), Some("secret-ABC"));
    assert!(loaded.is_active);
}

#[test]
fn create_terminal_with_metadata() {
    let conn = fresh();
    let t = Terminal {
        id: "term-meta".to_string(),
        name: "Meta Terminal".to_string(),
        device_id: "dev-meta".to_string(),
        terminal_secret: Some("sec-meta".to_string()),
        is_active: false,
        last_seen_at: None,
        metadata: Some("{\"location\":\"warehouse\"}".to_string()),
        created_at: "2025-01-01T00:00:00.000Z".to_string(),
        updated_at: "2025-01-01T00:00:00.000Z".to_string(),
    };
    store(&conn).create_terminal(&t).unwrap();

    let loaded = store(&conn).get_terminal("term-meta").unwrap().unwrap();
    assert!(!loaded.is_active);
    assert_eq!(
        loaded.metadata.as_deref(),
        Some("{\"location\":\"warehouse\"}")
    );
}

#[test]
fn create_duplicate_terminal_id_fails() {
    let conn = fresh();
    let t = make_terminal("term-dup", "First", "dev-1");
    store(&conn).create_terminal(&t).unwrap();
    let dup = make_terminal("term-dup", "Second", "dev-2");
    let result = store(&conn).create_terminal(&dup);
    assert!(result.is_err());
}

// ── Update ──────────────────────────────────────────────────────

#[test]
fn update_terminal_basic() {
    let conn = fresh();
    seed_terminals(&conn);

    let updated = Terminal {
        id: "term-1".to_string(),
        name: "Front Register v2".to_string(),
        device_id: "dev-001-new".to_string(),
        terminal_secret: Some("new-secret".to_string()),
        is_active: true,
        last_seen_at: None,
        metadata: Some("{\"version\":2}".to_string()),
        created_at: String::default(),
        updated_at: String::default(),
    };
    store(&conn).update_terminal(&updated).unwrap();

    let loaded = store(&conn).get_terminal("term-1").unwrap().unwrap();
    assert_eq!(loaded.name, "Front Register v2");
    assert_eq!(loaded.device_id, "dev-001-new");
    assert_eq!(loaded.terminal_secret.as_deref(), Some("new-secret"));
    assert_eq!(loaded.metadata.as_deref(), Some("{\"version\":2}"));
    assert!(loaded.updated_at.as_str() > "2025-01-01");
}

#[test]
fn update_terminal_not_found() {
    let conn = fresh();
    let t = make_terminal("nope", "X", "dev-x");
    let err = store(&conn).update_terminal(&t).unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "terminal"));
}

#[test]
fn update_terminal_deactivate() {
    let conn = fresh();
    seed_terminals(&conn);

    let updated = Terminal {
        id: "term-1".to_string(),
        name: "Front Register".to_string(),
        device_id: "dev-001".to_string(),
        terminal_secret: Some("secret-1".to_string()),
        is_active: false,
        last_seen_at: None,
        metadata: Some("{}".to_string()),
        created_at: String::default(),
        updated_at: String::default(),
    };
    store(&conn).update_terminal(&updated).unwrap();

    let loaded = store(&conn).get_terminal("term-1").unwrap().unwrap();
    assert!(!loaded.is_active);
}

// ── Ping ────────────────────────────────────────────────────────

#[test]
fn ping_terminal_updates_timestamps() {
    let conn = fresh();
    seed_terminals(&conn);

    store(&conn).ping_terminal("term-1").unwrap();

    let loaded = store(&conn).get_terminal("term-1").unwrap().unwrap();
    assert!(loaded.last_seen_at.is_some(), "last_seen_at should be set");
    assert!(!loaded.updated_at.is_empty(), "updated_at should be set");
}

#[test]
fn ping_terminal_not_found() {
    let conn = fresh();
    let err = store(&conn).ping_terminal("nonexistent").unwrap_err();
    assert!(matches!(err, CoreError::NotFound { entity, .. } if entity == "terminal"));
}

// ── Delete ──────────────────────────────────────────────────────

#[test]
fn delete_terminal_removes() {
    let conn = fresh();
    seed_terminals(&conn);
    store(&conn).delete_terminal("term-3").unwrap();
    let t = store(&conn).get_terminal("term-3").unwrap();
    assert!(t.is_none());
}

#[test]
fn delete_terminal_not_found() {
    let conn = fresh();
    let err = store(&conn).delete_terminal("nope").unwrap_err();
    assert!(matches!(err, CoreError::NotFound { .. }));
}

// ── Binding ──────────────────────────────────────────────────────

#[test]
fn update_terminal_binding_basic() {
    let conn = fresh();
    seed_terminals(&conn);
    store(&conn)
        .update_terminal_binding("term-1", "default", "instance-1", "sig-abc")
        .unwrap();

    let binding = store(&conn).get_terminal_binding("term-1").unwrap();
    assert_eq!(
        binding,
        Some((
            "default".to_string(),
            "instance-1".to_string(),
            "sig-abc".to_string()
        ))
    );
}

#[test]
fn update_terminal_binding_overwrites() {
    let conn = fresh();
    seed_terminals(&conn);
    store(&conn)
        .update_terminal_binding("term-1", "default", "old-instance", "old-sig")
        .unwrap();
    store(&conn)
        .update_terminal_binding("term-2", "default", "new-instance", "new-sig")
        .unwrap();

    let binding = store(&conn).get_terminal_binding("term-1").unwrap();
    // Should NOT have changed term-2's update affected term-1
    assert_eq!(
        binding,
        Some((
            "default".to_string(),
            "old-instance".to_string(),
            "old-sig".to_string()
        ))
    );

    let binding2 = store(&conn).get_terminal_binding("term-2").unwrap();
    assert_eq!(
        binding2,
        Some((
            "default".to_string(),
            "new-instance".to_string(),
            "new-sig".to_string()
        ))
    );
}

#[test]
fn update_terminal_binding_not_found() {
    let conn = fresh();
    let err = store(&conn).update_terminal_binding("nope", "default", "i", "s");
    assert!(matches!(err, Err(CoreError::NotFound { entity, .. }) if entity == "terminal"));
}

#[test]
fn get_terminal_binding_found() {
    let conn = fresh();
    seed_terminals(&conn);
    store(&conn)
        .update_terminal_binding("term-3", "default", "inst-kiosk", "sig-kiosk")
        .unwrap();

    let binding = store(&conn).get_terminal_binding("term-3").unwrap();
    let (store_id, instance_id, sig) = binding.unwrap();
    assert_eq!(store_id, "default");
    assert_eq!(instance_id, "inst-kiosk");
    assert_eq!(sig, "sig-kiosk");
}

#[test]
fn get_terminal_binding_on_unbound_terminal() {
    let conn = fresh();
    seed_terminals(&conn);
    // term-1 has no binding set
    let binding = store(&conn).get_terminal_binding("term-1").unwrap();
    assert!(binding.is_none(), "unbound terminal should return None");
}

#[test]
fn get_terminal_binding_not_found() {
    let conn = fresh();
    let err = store(&conn).get_terminal_binding("nope");
    assert!(matches!(err, Err(CoreError::NotFound { entity, .. }) if entity == "terminal"));
}

#[test]
fn clear_terminal_binding_removes() {
    let conn = fresh();
    seed_terminals(&conn);
    store(&conn)
        .update_terminal_binding("term-1", "default", "inst", "sig")
        .unwrap();

    // Clear it
    store(&conn).clear_terminal_binding("term-1").unwrap();

    let binding = store(&conn).get_terminal_binding("term-1").unwrap();
    assert!(binding.is_none(), "binding should be cleared");
}

#[test]
fn clear_terminal_binding_not_found() {
    let conn = fresh();
    let err = store(&conn).clear_terminal_binding("nope");
    assert!(matches!(err, Err(CoreError::NotFound { entity, .. }) if entity == "terminal"));
}

// ── Validation ─────────────────────────────────────────────────

#[test]
fn create_terminal_empty_name_rejected() {
    let conn = fresh();
    let t = make_terminal("v1", "", "dev-001");
    let err = store(&conn).create_terminal(&t).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "name"));
}

#[test]
fn create_terminal_whitespace_name_rejected() {
    let conn = fresh();
    let t = make_terminal("v2", "   ", "dev-001");
    let err = store(&conn).create_terminal(&t).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "name"));
}

#[test]
fn create_terminal_empty_device_id_rejected() {
    let conn = fresh();
    let t = make_terminal("v3", "Valid Name", "");
    let err = store(&conn).create_terminal(&t).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "device_id"));
}

#[test]
fn update_terminal_empty_name_rejected() {
    let conn = fresh();
    seed_terminals(&conn);
    let mut t = store(&conn).get_terminal("term-1").unwrap().unwrap();
    t.name = String::default();
    let err = store(&conn).update_terminal(&t).unwrap_err();
    assert!(matches!(err, CoreError::Validation { field, .. } if field == "name"));
}

#[test]
fn enforce_terminal_quota_allows_within_tier_limit() {
    let conn = fresh();
    let s = store(&conn);
    // 0 terminals: Free allows 1
    assert!(s.enforce_terminal_quota(&SubscriptionTier::Free).is_ok());
    assert!(s.enforce_terminal_quota(&SubscriptionTier::Plus).is_ok());
    assert!(s.enforce_terminal_quota(&SubscriptionTier::Pro).is_ok());
    assert!(
        s.enforce_terminal_quota(&SubscriptionTier::Enterprise)
            .is_ok()
    );
}

#[test]
fn enforce_terminal_quota_blocks_at_limit() {
    let conn = fresh();
    let s = store(&conn);
    s.create_terminal(&make_terminal("t1", "Term 1", "dev-1"))
        .unwrap();

    // 1 terminal: Free (limit 1) is blocked; Plus (limit 2) allows it
    let err_free = s
        .enforce_terminal_quota(&SubscriptionTier::Free)
        .unwrap_err();
    assert!(matches!(
        err_free,
        CoreError::SubscriptionLimitExceeded(msg) if msg.contains("1 registers")
    ));
    assert!(s.enforce_terminal_quota(&SubscriptionTier::Plus).is_ok());

    // 2 terminals: Plus (limit 2) is blocked; Pro (limit 5) allows it
    s.create_terminal(&make_terminal("t2", "Term 2", "dev-2"))
        .unwrap();
    let err_plus = s
        .enforce_terminal_quota(&SubscriptionTier::Plus)
        .unwrap_err();
    assert!(matches!(
        err_plus,
        CoreError::SubscriptionLimitExceeded(msg) if msg.contains("2 registers")
    ));
    assert!(s.enforce_terminal_quota(&SubscriptionTier::Pro).is_ok());
}

#[test]
fn create_terminal_tx_veto_closes_limit_race() {
    // W7-B: mirror of the locations/products veto (9264b8f67). The gate arms
    // the tier; create_terminal consumes it inside its own transaction, so a
    // registration that lands over the cap is refused in-tx and never commits.
    // Filling to the cap happens un-armed on purpose: the pre-tx fast path has
    // its own suites, and this test must pin the door, not the gate.
    let conn = fresh();
    let s = store(&conn);
    let tier = SubscriptionTier::Free;
    let limit = QuotaDimension::PosRegisters.limit_for(&tier).unwrap();
    let baseline = s.count_terminals().unwrap();
    assert!(
        baseline < limit,
        "the fixture must start under the cap (baseline {baseline}, limit {limit})"
    );
    for i in baseline..limit {
        s.create_terminal(&make_terminal(
            &format!("term-{i}"),
            "Register",
            &format!("device-{i}"),
        ))
        .unwrap();
    }
    assert_eq!(s.count_terminals().unwrap(), limit);
    s.arm_creation_quota(QuotaDimension::PosRegisters, tier.clone());
    let err = s
        .create_terminal(&make_terminal("term-over", "Over", "device-over"))
        .unwrap_err();
    assert!(
        matches!(err, CoreError::SubscriptionLimitExceeded(_)),
        "Free at the register cap must be refused in-tx: {err:?}"
    );
    assert_eq!(
        s.count_terminals().unwrap(),
        limit,
        "the over-cap register must not persist"
    );
}

#[test]
fn ensure_terminal_addressable_follows_the_device_identity_when_the_id_is_taken() {
    // TERMINAL-LOOKUP-AMBIGUOUS-OR-01: the existence probe was
    // `WHERE id = ?1 OR device_id = ?2 LIMIT 1`. When the two arms match
    // DIFFERENT rows — the ordinary "same device, new id" case this method's
    // own doc describes — SQLite picked whichever row its scan reached first
    // and the location binding landed on the wrong terminal.
    let conn = fresh();
    seed_terminals(&conn);
    conn.execute_batch("INSERT INTO locations (id, name) VALUES ('loc-1', 'Front')")
        .unwrap();
    let store = store(&conn);

    // The session carries term-1's id but term-2's device identity: one
    // physical device re-registered under a new id.
    let source = make_terminal("term-1", "Back Office", "dev-002");
    let inserted = store
        .ensure_terminal_addressable(&source, "default", Some("loc-1"))
        .unwrap();

    assert!(!inserted, "an existing device must not mint a second row");
    assert_eq!(store.count_terminals().unwrap(), 3, "no row added");
    assert_eq!(
        store.get_terminal_bound_location("term-2").unwrap(),
        Some("loc-1".to_string()),
        "the DEVICE identity decides, because that is what the session carries"
    );
    assert_eq!(
        store.get_terminal_bound_location("term-1").unwrap(),
        None,
        "the id-only match must not be rebound — a different device owns term-1"
    );
}

#[test]
fn create_terminal_refuses_padded_or_control_identities() {
    // A padded device_id persists beside the real one: device_id UNIQUE
    // sees two spellings, while boot/binding lookups trim the candidate
    // and exact-match, so the padded row is a phantom no device resolves
    // to and the duplicate-device guard is bypassed. Control spellings
    // are garbled material no mint door produces. The row id and the
    // display name take the same refusal (name keeps interior spaces).
    let conn = fresh();
    let s = store(&conn);
    s.create_terminal(&make_terminal("term-real", "Front Register", "dev-1"))
        .unwrap();
    for (id, name, device, field) in [
        ("term-pad", "Pad", " dev-1 ", "device_id"),
        ("term-ctl", "Ctl", "dev\u{7}1", "device_id"),
        ("term-tab", "Tab", "\tdev-2", "device_id"),
        (" term-pad-id ", "Pad Id", "dev-3", "id"),
        ("term-pad-name", " Front ", "dev-4", "name"),
        ("term-ctl-name", "Front\u{7}", "dev-5", "name"),
    ] {
        let err = s
            .create_terminal(&make_terminal(id, name, device))
            .unwrap_err();
        assert!(
            matches!(&err, CoreError::Validation { field: f, .. } if *f == field),
            "{id:?}/{name:?}/{device:?} must refuse as {field}: {err:?}"
        );
    }
    assert_eq!(s.count_terminals().unwrap(), 1, "no phantom row persists");
    assert_eq!(
        s.get_terminal_by_device_id("dev-1").unwrap().unwrap().id,
        "term-real",
        "the exact device identity still resolves to the real row"
    );
    // Interior spaces are part of the value (display name, hostname-style
    // device identity): the mint doors keep them, so the writer must too.
    s.create_terminal(&make_terminal("term-spaced", "Back Counter", "back pc"))
        .unwrap();
    assert_eq!(
        s.get_terminal_by_device_id("back pc").unwrap().unwrap().id,
        "term-spaced"
    );
}

#[test]
fn update_terminal_refuses_inexact_identities_and_keeps_the_row() {
    // The update door must take create_terminal's exact guard: a padded
    // device_id would replace the real identity with a phantom spelling
    // exact-match lookups cannot resolve, and blank/control spellings are
    // garbled material no mint door produces.
    let conn = fresh();
    seed_terminals(&conn);
    let s = store(&conn);
    let before = s.get_terminal("term-1").unwrap().unwrap();

    for (id, name, device, field) in [
        (" term-1 ", "Front Register", "dev-001", "id"),
        ("term\u{7}-1", "Front Register", "dev-001", "id"),
        ("", "Front Register", "dev-001", "id"),
        ("   ", "Front Register", "dev-001", "id"),
        ("term-1", " Front Register ", "dev-001", "name"),
        ("term-1", "Front\u{7}Register", "dev-001", "name"),
        ("term-1", "", "dev-001", "name"),
        ("term-1", "   ", "dev-001", "name"),
        ("term-1", "Front Register", " dev-001 ", "device_id"),
        ("term-1", "Front Register", "dev\u{7}001", "device_id"),
        ("term-1", "Front Register", "", "device_id"),
        ("term-1", "Front Register", "   ", "device_id"),
    ] {
        let err = s
            .update_terminal(&make_terminal(id, name, device))
            .unwrap_err();
        assert!(
            matches!(&err, CoreError::Validation { field: f, .. } if *f == field),
            "{id:?}/{name:?}/{device:?} must refuse as {field}: {err:?}"
        );
    }
    let after = s.get_terminal("term-1").unwrap().unwrap();
    assert_eq!(after.name, before.name, "a refused update must not land");
    assert_eq!(after.device_id, before.device_id);
    assert_eq!(after.updated_at, before.updated_at);

    // An exact but unknown id is still NotFound, not a validation refusal.
    let err = s
        .update_terminal(&make_terminal("term-ghost", "Ghost", "dev-ghost"))
        .unwrap_err();
    assert!(
        matches!(&err, CoreError::NotFound { entity, id } if *entity == "terminal" && id == "term-ghost"),
        "{err:?}"
    );

    // Interior spaces are part of the value and still update exactly.
    s.update_terminal(&make_terminal("term-1", "Front Counter", "front pc"))
        .unwrap();
    let loaded = s.get_terminal("term-1").unwrap().unwrap();
    assert_eq!(loaded.name, "Front Counter");
    assert_eq!(loaded.device_id, "front pc");
}

#[test]
fn update_terminal_binding_refuses_inexact_identities_and_keeps_the_binding() {
    // Every binding column is matched verbatim at boot, so a padded,
    // blank, whitespace-bearing or control spelling can never name the
    // store/instance/signature it almost spells.
    let conn = fresh();
    seed_terminals(&conn);
    let s = store(&conn);
    s.update_terminal_binding("term-1", "default", "instance-1", "sig-abc")
        .unwrap();

    for (terminal, store_id, instance, signature, field) in [
        (
            " term-1 ",
            "default",
            "instance-1",
            "sig-abc",
            "terminal_id",
        ),
        (
            "term\u{7}-1",
            "default",
            "instance-1",
            "sig-abc",
            "terminal_id",
        ),
        ("", "default", "instance-1", "sig-abc", "terminal_id"),
        (
            "term-1",
            " default ",
            "instance-1",
            "sig-abc",
            "bound_store_id",
        ),
        (
            "term-1",
            "def\u{7}ault",
            "instance-1",
            "sig-abc",
            "bound_store_id",
        ),
        ("term-1", "", "instance-1", "sig-abc", "bound_store_id"),
        (
            "term-1",
            "default",
            " instance-1 ",
            "sig-abc",
            "bound_instance_id",
        ),
        (
            "term-1",
            "default",
            "instance\u{7}1",
            "sig-abc",
            "bound_instance_id",
        ),
        ("term-1", "default", "", "sig-abc", "bound_instance_id"),
        (
            "term-1",
            "default",
            "instance-1",
            " sig-abc ",
            "binding_signature",
        ),
        (
            "term-1",
            "default",
            "instance-1",
            "sig\u{7}abc",
            "binding_signature",
        ),
        ("term-1", "default", "instance-1", "", "binding_signature"),
        (
            "term-1",
            "default",
            "instance-1",
            "sig abc",
            "binding_signature",
        ),
    ] {
        let err = s
            .update_terminal_binding(terminal, store_id, instance, signature)
            .unwrap_err();
        assert!(
            matches!(&err, CoreError::Validation { field: f, .. } if *f == field),
            "{terminal:?}/{store_id:?}/{instance:?}/{signature:?} must refuse as {field}: {err:?}"
        );
    }
    assert_eq!(
        s.get_terminal_binding("term-1").unwrap(),
        Some((
            "default".to_string(),
            "instance-1".to_string(),
            "sig-abc".to_string()
        )),
        "a refused binding update must not land"
    );

    // An exact but unknown terminal is still NotFound.
    let err = s
        .update_terminal_binding("term-ghost", "default", "instance-1", "sig-abc")
        .unwrap_err();
    assert!(
        matches!(&err, CoreError::NotFound { entity, id } if *entity == "terminal" && id == "term-ghost"),
        "{err:?}"
    );
}

/// Twin of the modules-terminal lookup refusal: the core doors project
/// `terminal_secret`, so resolving a blank/padded/control identity hands
/// every such caller the same shared terminal identity, secret included.
/// `ensure_terminal_addressable` is the write twin: a blank device identity
/// would match (and re-bind) that shared row, or mint a blank mirror row
/// later blank callers resolve through. Interior plain space stays
/// exact-matchable for a legacy identity carrying one.
#[test]
fn core_terminal_lookup_and_mirror_refuse_inexact_identity() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO locations (id, name) VALUES ('loc-1', 'Front');
         INSERT INTO terminals (id, name, device_id, terminal_secret, is_active) VALUES
            ('', 'POS-blank', '', 'shared-secret', 1),
            ('term-pad', 'POS-padded', ' dev-pad', 'padded-secret', 1),
            ('term legacy', 'POS-legacy', 'dev legacy', NULL, 1);",
    )
    .unwrap();
    let store = store(&conn);

    for id in ["", "   ", " term-pad", "term-pad ", "term\u{1}pad"] {
        let err = store.get_terminal(id).unwrap_err();
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "id"),
            "id {id:?}: expected Validation on id, got {err:?}"
        );
    }
    for device_id in ["", "   ", " dev-pad", "dev-pad ", "dev\u{1}pad"] {
        let err = store.get_terminal_by_device_id(device_id).unwrap_err();
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "device_id"),
            "device_id {device_id:?}: expected Validation on device_id, got {err:?}"
        );
    }
    // Interior-space legacy identities still exact-match.
    assert_eq!(
        store.get_terminal("term legacy").unwrap().unwrap().name,
        "POS-legacy"
    );
    assert_eq!(
        store
            .get_terminal_by_device_id("dev legacy")
            .unwrap()
            .unwrap()
            .id,
        "term legacy"
    );

    // The mirror door refuses instead of binding the shared blank row.
    let blank_device = make_terminal("term-new", "New POS", "");
    let err = store
        .ensure_terminal_addressable(&blank_device, "default", Some("loc-1"))
        .unwrap_err();
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "device_id"),
        "blank device mirror: expected Validation on device_id, got {err:?}"
    );
    let bound: Option<String> = conn
        .query_row(
            "SELECT bound_location_id FROM terminals WHERE id = ''",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(bound, None, "the shared blank row must not be re-bound");

    // ... and refuses to mint a blank-id mirror for a fresh device.
    let blank_id = make_terminal("", "New POS", "dev-new");
    let err = store
        .ensure_terminal_addressable(&blank_id, "default", None)
        .unwrap_err();
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "id"),
        "blank id mirror: expected Validation on id, got {err:?}"
    );
    assert_eq!(store.count_terminals().unwrap(), 3, "no mirror row minted");
}

/// A blank terminal secret is no secret, on every core door: the
/// modules-terminal twin already reads a blank stored secret as
/// absent (1c16d8a8c), but core `row_to_terminal` presented
/// `Some("")` — a credential any blank presentation matches — and
/// create/update persisted the blank verbatim, so the row was
/// mintable through the register/update doors. Blank (empty or
/// whitespace-only) must read as absent from get/list/by-device and
/// must not persist as a stored value; a padded real secret is exact
/// credential material and round-trips verbatim, never trimmed.
#[test]
fn blank_terminal_secret_is_absent_on_read_and_write_doors() {
    let conn = fresh();
    for (id, secret) in [
        ("t-empty", ""),
        ("t-spaces", "   "),
        ("t-tabs", "\t\n"),
        ("t-padded", " s3cret "),
    ] {
        conn.execute(
            "INSERT INTO terminals (id, name, device_id, terminal_secret, is_active) VALUES (?1, 'POS', ?2, ?3, 1)",
            rusqlite::params![id, format!("dev-{id}"), secret],
        )
        .unwrap();
    }
    let store = store(&conn);
    for id in ["t-empty", "t-spaces", "t-tabs"] {
        assert_eq!(
            store.get_terminal(id).unwrap().unwrap().terminal_secret,
            None,
            "blank stored secret for {id} must read as absent"
        );
        assert_eq!(
            store
                .get_terminal_by_device_id(&format!("dev-{id}"))
                .unwrap()
                .unwrap()
                .terminal_secret,
            None,
            "blank stored secret for {id} must read as absent by device"
        );
    }
    let listed = store.list_terminals().unwrap();
    for id in ["t-empty", "t-spaces", "t-tabs"] {
        assert_eq!(
            listed.iter().find(|t| t.id == id).unwrap().terminal_secret,
            None,
            "blank stored secret for {id} must list as absent"
        );
    }
    assert_eq!(
        store
            .get_terminal("t-padded")
            .unwrap()
            .unwrap()
            .terminal_secret
            .as_deref(),
        Some(" s3cret "),
        "a padded real secret is exact credential material, kept verbatim"
    );

    // Write doors: a blank secret is the clear/absent spelling the
    // bridge update door already accepts; it must land as NULL, not
    // as a stored empty credential.
    let mut minted = make_terminal("t-minted", "Minted POS", "dev-minted");
    minted.terminal_secret = Some("  ".to_string());
    store.create_terminal(&minted).unwrap();
    let raw: Option<String> = conn
        .query_row(
            "SELECT terminal_secret FROM terminals WHERE id = 't-minted'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(raw, None, "create must not persist a blank secret");

    let mut cleared = store.get_terminal("t-padded").unwrap().unwrap();
    cleared.terminal_secret = Some(String::default());
    store.update_terminal(&cleared).unwrap();
    let raw: Option<String> = conn
        .query_row(
            "SELECT terminal_secret FROM terminals WHERE id = 't-padded'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(raw, None, "update must not persist a blank secret");
}

/// Twin of the modules-terminal stored-identity refusal (81fdef90d):
/// the core argument doors refuse inexact identities, but the stored
/// row was projected unchecked — `get_terminal` by an exact id handed
/// back a terminal whose stored `device_id` is the shared blank (or
/// padded/control) spelling, secret included, so a binding check
/// against a blank device id passes for anyone; symmetrically
/// `get_terminal_by_device_id` projected a blank/padded stored id,
/// and `list_terminals` projected both. The mint doors refuse such
/// identities, so the row is legacy/mirrored material and every
/// projection door must refuse it. Interior plain space stays exact.
#[test]
fn core_terminal_projection_refuses_stored_inexact_identity() {
    let conn = fresh();
    for (id, device) in [
        ("t-blank-device", ""),
        ("t-spaces-device", "   "),
        ("t-padded-device", " dev-1"),
        ("t-trailing-device", "dev-2 "),
        ("t-control-device", "dev\u{1}3"),
        ("", "dev-blank-id"),
        (" term-padded-id", "dev-padded-id"),
        ("t-legacy-device", "POS host 1"),
    ] {
        conn.execute(
            "INSERT INTO terminals (id, name, device_id, terminal_secret, is_active) VALUES (?1, 'POS', ?2, 'shared-secret', 1)",
            rusqlite::params![id, device],
        )
        .unwrap();
    }
    let store = store(&conn);

    for id in [
        "t-blank-device",
        "t-spaces-device",
        "t-padded-device",
        "t-trailing-device",
        "t-control-device",
    ] {
        let err = store.get_terminal(id).unwrap_err();
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "device_id"),
            "{id}: expected Validation on device_id, got {err:?}"
        );
    }
    for device_id in ["dev-blank-id", "dev-padded-id"] {
        let err = store.get_terminal_by_device_id(device_id).unwrap_err();
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "id"),
            "{device_id}: expected Validation on id, got {err:?}"
        );
    }
    let err = store.list_terminals().unwrap_err();
    assert!(
        matches!(&err, CoreError::Validation { field, .. } if *field == "id" || *field == "device_id"),
        "list: expected Validation on a stored identity, got {err:?}"
    );

    // Interior-space legacy device id still resolves on both doors.
    assert_eq!(
        store
            .get_terminal("t-legacy-device")
            .unwrap()
            .unwrap()
            .device_id,
        "POS host 1"
    );
    assert_eq!(
        store
            .get_terminal_by_device_id("POS host 1")
            .unwrap()
            .unwrap()
            .id,
        "t-legacy-device"
    );
}

/// The non-projection identity doors are the auth chain
/// (`resolve_terminal_row_id` -> bound location -> binding in bridge
/// session creation) plus the receipt index/code read. The projection
/// doors refuse blank/padded/control stored identity, but these doors
/// resolved and returned it verbatim: a padded claim exact-matched the
/// padded stored device, an exact device claim handed back a padded
/// row id as the session terminal identity, and blank/padded stored
/// binding columns came back as a usable binding (the session check
/// compares store/instance only, so a blank pair matches a blank
/// claim). Every door must refuse inexact claimed and stored identity
/// with the same Validation shape; blank resolve identity stays the
/// pinned absent spelling, and interior-space legacy identity stays
/// exact-matchable.
#[test]
fn core_terminal_nonprojection_doors_refuse_inexact_identity() {
    let conn = fresh();
    // Legacy/mirrored material: seed past the FK the mint doors enforce.
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         INSERT INTO locations (id, name) VALUES ('loc-1', 'Front');
         INSERT INTO terminals (id, name, device_id, is_active, tenant_id,
                                bound_location_id, bound_instance_id,
                                binding_signature, index_id) VALUES
            ('term-ok', 'POS', 'dev-ok', 1, 'default', 'loc-1', 'inst-1', 'sig-1', 1),
            (' term-pad-id', 'POS', 'dev-pad-id', 1, 'default', 'loc-1', 'inst-1', 'sig-1', 2),
            ('term-pad-device', 'POS', ' dev-pad', 1, 'default', 'loc-1', 'inst-1', 'sig-1', 3),
            ('term-blank-device', 'POS', '', 1, 'default', 'loc-1', 'inst-1', 'sig-1', 4),
            ('term-pad-bound', 'POS', 'dev-pad-bound', 1, 'default', ' loc-1 ', 'inst-1', 'sig-1', 5),
            ('term-blank-binding', 'POS', 'dev-blank-binding', 1, 'default', '', '', '', 6),
            ('term-tenant-pad', 'POS', 'dev-tenant-pad', 1, ' default ', 'loc-1', 'inst-1', 'sig-1', 7),
            ('term legacy', 'POS', 'dev legacy', 1, 'default', 'loc-1', 'inst-1', 'sig-1', 8);
         PRAGMA foreign_keys = ON;",
    )
    .unwrap();
    let store = store(&conn);
    let validation = |err: CoreError, field: &str| {
        assert!(
            matches!(&err, CoreError::Validation { field: f, .. } if *f == field),
            "expected Validation on {field}, got {err:?}"
        );
    };

    // Resolve: inexact claim, inexact tenant, and inexact stored row.
    validation(
        store
            .resolve_terminal_row_id("default", " dev-pad")
            .unwrap_err(),
        "identity",
    );
    validation(
        store
            .resolve_terminal_row_id(" default ", "dev-tenant-pad")
            .unwrap_err(),
        "tenant_id",
    );
    validation(
        store
            .resolve_terminal_row_id("default", "dev-pad-id")
            .unwrap_err(),
        "id",
    );
    validation(
        store
            .resolve_terminal_row_id("default", "term-pad-device")
            .unwrap_err(),
        "device_id",
    );
    // Blank identity stays absent; interior-space legacy still resolves.
    assert_eq!(
        store.resolve_terminal_row_id("default", "  ").unwrap(),
        None
    );
    assert_eq!(
        store
            .resolve_terminal_row_id("default", "dev legacy")
            .unwrap(),
        Some("term legacy".to_string())
    );

    // Bound location: inexact claim, stored bound, and stored device.
    validation(
        store.get_terminal_bound_location(" term-ok").unwrap_err(),
        "id",
    );
    validation(store.get_terminal_bound_location("").unwrap_err(), "id");
    validation(
        store
            .get_terminal_bound_location("term-pad-bound")
            .unwrap_err(),
        "bound_location_id",
    );
    validation(
        store
            .get_terminal_bound_location("term-blank-device")
            .unwrap_err(),
        "device_id",
    );
    assert_eq!(
        store.get_terminal_bound_location("term-ok").unwrap(),
        Some("loc-1".to_string())
    );

    // Binding: inexact claim and blank stored binding columns.
    validation(store.get_terminal_binding(" term-ok").unwrap_err(), "id");
    validation(
        store
            .get_terminal_binding("term-blank-binding")
            .unwrap_err(),
        "bound_location_id",
    );
    validation(
        store.get_terminal_binding("term-blank-device").unwrap_err(),
        "device_id",
    );
    assert_eq!(
        store.get_terminal_binding("term-ok").unwrap(),
        Some((
            "loc-1".to_string(),
            "inst-1".to_string(),
            "sig-1".to_string()
        ))
    );

    // Index/code: inexact claim and inexact stored device.
    validation(store.get_terminal_index_id(" term-ok").unwrap_err(), "id");
    validation(store.get_terminal_code("").unwrap_err(), "id");
    validation(
        store
            .get_terminal_index_id("term-blank-device")
            .unwrap_err(),
        "device_id",
    );
    assert_eq!(store.get_terminal_index_id("term-ok").unwrap(), Some(1));
}

/// The mirror door's remaining verbatim writes: `tenant_id` and
/// `bound_location_id` were persisted unchecked, and an existing row
/// was rebound without asking whose it is. A padded tenant mints a
/// phantom mirror no exact tenant claim resolves, yet its device
/// UNIQUE blocks the later correct mirror forever; a padded bound
/// location is a binding the bound-location read refuses and the
/// fan-out exact match never reaches; and a device row owned by
/// another tenant was silently rebound to the caller's location
/// while the caller was told the terminal is addressable, although
/// the tenant-scoped resolve finds no row for the caller — the other
/// tenant loses its binding and this tenant's memos still reach
/// nobody. The id arm likewise rebound the shared blank-device
/// legacy row. Every case must refuse Validation and write nothing.
#[test]
fn ensure_terminal_addressable_refuses_inexact_tenant_bound_and_foreign_row() {
    let conn = fresh();
    conn.execute_batch(
        "INSERT INTO locations (id, name) VALUES ('loc-1', 'Front'), ('loc-b', 'Other');
         INSERT INTO terminals (id, name, device_id, is_active, tenant_id, bound_location_id)
         VALUES ('term-b', 'Other POS', 'dev-b', 1, 'tenant-b', 'loc-b'),
                ('term-blank', 'Legacy POS', '', 1, 'default', NULL);",
    )
    .unwrap();
    let store = store(&conn);
    let validation = |err: CoreError, field: &str| {
        assert!(
            matches!(&err, CoreError::Validation { field: f, .. } if *f == field),
            "expected Validation on {field}, got {err:?}"
        );
    };

    // Inexact tenant / bound location mint nothing; the exact retry
    // still lands, so no phantom blocks the device.
    let source = make_terminal("term-9", "Back POS", "dev-009");
    for tenant in ["", " default ", "def\u{1}ault"] {
        validation(
            store
                .ensure_terminal_addressable(&source, tenant, Some("loc-1"))
                .unwrap_err(),
            "tenant_id",
        );
    }
    for bound in ["", " loc-1 ", "loc\u{1}1"] {
        validation(
            store
                .ensure_terminal_addressable(&source, "default", Some(bound))
                .unwrap_err(),
            "bound_location_id",
        );
    }
    assert_eq!(store.count_terminals().unwrap(), 2, "no phantom mirror");
    assert!(
        store
            .ensure_terminal_addressable(&source, "default", Some("loc-1"))
            .unwrap(),
        "exact mirror still inserts after refusals"
    );

    // An inexact bound must not refresh an existing row either.
    validation(
        store
            .ensure_terminal_addressable(&source, "default", Some(" loc-b "))
            .unwrap_err(),
        "bound_location_id",
    );
    assert_eq!(
        store.get_terminal_bound_location("term-9").unwrap(),
        Some("loc-1".to_string()),
        "refused refresh leaves the binding untouched"
    );

    // Another tenant's device row: no rebind, no false addressable.
    let foreign = make_terminal("term-new", "New POS", "dev-b");
    validation(
        store
            .ensure_terminal_addressable(&foreign, "default", Some("loc-1"))
            .unwrap_err(),
        "tenant_id",
    );
    assert_eq!(
        store.get_terminal_bound_location("term-b").unwrap(),
        Some("loc-b".to_string()),
        "the other tenant keeps its binding"
    );
    assert_eq!(
        store.resolve_terminal_row_id("default", "dev-b").unwrap(),
        None,
        "the caller never had an addressable row for this device"
    );
    assert_eq!(store.count_terminals().unwrap(), 3, "no row minted");

    // The id arm must not rebind the shared blank-device legacy row.
    let blank_row = make_terminal("term-blank", "New POS", "dev-new");
    validation(
        store
            .ensure_terminal_addressable(&blank_row, "default", Some("loc-1"))
            .unwrap_err(),
        "device_id",
    );
    let bound: Option<String> = conn
        .query_row(
            "SELECT bound_location_id FROM terminals WHERE id = 'term-blank'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(bound, None, "the shared blank row must not be re-bound");
}

/// A stored `is_active` outside {0, 1} must refuse on every core
/// projection door, never read as active: writers land
/// `i64::from(bool)` and the 20261229 CHECK refuses such a row at
/// write, so a 2 / -1 row is tampered/restored material. Reading any nonzero as active
/// presents — secret included — a terminal the exact-match
/// eligibility gate (`terminals.is_active = 1`, stock-transfer
/// destination) treats as inactive, so the doors disagree about
/// whether the terminal may act. Twin of the modules-terminal
/// refusal; this is the production-reachable core projection.
#[test]
fn terminal_projections_refuse_stored_non_boolean_is_active() {
    let conn = fresh();
    // Boolean B CHECK now refuses planting a corrupt row; bypass it
    // to prove the exact door still refuses a tampered/restored one.
    conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
        .unwrap();
    for (id, is_active) in [("t-two", 2_i64), ("t-negative", -1_i64)] {
        conn.execute(
            "INSERT INTO terminals (id, name, device_id, terminal_secret, is_active) VALUES (?1, 'POS', ?2, 'shared-secret', ?3)",
            rusqlite::params![id, format!("dev-{id}"), is_active],
        )
        .unwrap();
    }
    conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
        .unwrap();
    let store = store(&conn);
    let validation = |err: CoreError| {
        assert!(
            matches!(&err, CoreError::Validation { field, .. } if *field == "is_active"),
            "expected Validation on is_active, got {err:?}"
        );
    };

    for id in ["t-two", "t-negative"] {
        validation(store.get_terminal(id).unwrap_err());
        validation(
            store
                .get_terminal_by_device_id(&format!("dev-{id}"))
                .unwrap_err(),
        );
    }
    validation(store.list_terminals().unwrap_err());
}
