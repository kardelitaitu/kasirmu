//! Unit tests for the memo command surface (DTO wire shapes and the
//! 2026-09-07 stop-gate ruling).
//!
//! Relocated from `apps/desktop-client/src/commands/memo_tests.rs`, since renamed to desktop-tauri
//! (Wave F); the tauri `test_state` mock becomes `TestBridge::with_conn`
//! over the seeded global identity DB.

use super::*;

// Memo/ActiveMemo used to reach these tests through super::* while
// the DTO band lived in memo.rs; the DTOs now live in
// foundation::memo_dto, so the domain types are named directly.
use kasirmu_core::memo::{ActiveMemo, Memo};

use crate::testing::TestBridge;
use kasirmu_core::migrations;
use platform_core::StoreDatabaseManager;

fn memo_dto(location_ids: Vec<String>, published_at: Option<String>) -> MemoDto {
    MemoDto {
        id: "m-1".into(),
        tenant_id: "default".into(),
        location_ids,
        author_user_id: "user-1".into(),
        author_role: "role-manager".into(),
        title: "Heads up".into(),
        body: "Close early".into(),
        status: "published".into(),
        duration: "24h".into(),
        revision: 1,
        published_at: published_at.clone(),
        expires_at: published_at.map(|p| {
            // Not a real expiry computation — just a paired non-null value.
            p.replace("2026-09-06", "2026-09-07")
        }),
        created_at: "2026-09-06T00:00:00.000Z".into(),
    }
}

#[test]
fn memo_dto_uses_camel_case_wire_fields() {
    let dto = memo_dto(
        vec!["loc-1".into(), "loc-2".into()],
        Some("2026-09-06T00:00:00.000Z".into()),
    );
    let json = serde_json::to_value(dto).unwrap();
    assert_eq!(json["tenantId"], "default");
    assert_eq!(
        json["locationIds"],
        serde_json::json!(["loc-1", "loc-2"]),
        "the targeting set rides the wire as a locationIds array"
    );
    assert_eq!(json["authorUserId"], "user-1");
    assert_eq!(json["authorRole"], "role-manager");
    assert_eq!(json["publishedAt"], "2026-09-06T00:00:00.000Z");
    assert_eq!(json["expiresAt"], "2026-09-07T00:00:00.000Z");
    assert_eq!(json["createdAt"], "2026-09-06T00:00:00.000Z");
    assert!(json.get("tenant_id").is_none());
    assert!(json.get("location_id").is_none());
    assert!(json.get("location_ids").is_none());
}

#[test]
fn memo_dto_org_scope_serializes_an_empty_location_ids_array() {
    // The empty set IS the Organization audience — it serializes as an empty
    // array, not null, so the UI never has to distinguish null from [].
    let dto = memo_dto(vec![], None);
    let json = serde_json::to_value(dto).unwrap();
    assert_eq!(json["locationIds"], serde_json::json!([]));
    assert!(json["publishedAt"].is_null());
    assert!(json["expiresAt"].is_null());
}

#[test]
fn active_memo_dto_nests_memo_and_delivery_status() {
    let memo = Memo {
        id: "m-3".into(),
        tenant_id: "default".into(),
        location_ids: vec![],
        author_user_id: "user-1".into(),
        author_role: "role-owner".into(),
        title: "T".into(),
        body: "B".into(),
        status: kasirmu_core::memo::MemoStatus::Published,
        duration: kasirmu_core::memo::MemoDuration::Hours24,
        revision: 1,
        published_at: None,
        expires_at: None,
        stopped_at: None,
        stopped_by: None,
        archived_at: None,
        created_at: "2026-09-06T00:00:00.000Z".into(),
        updated_at: "2026-09-06T00:00:00.000Z".into(),
    };
    let active = ActiveMemo {
        memo,
        delivery_status: kasirmu_core::memo::DeliveryStatus::Pending,
    };
    let json = serde_json::to_value(ActiveMemoDto::from(active)).unwrap();
    assert_eq!(json["deliveryStatus"], "pending");
    assert_eq!(json["memo"]["status"], "published");
    assert_eq!(json["memo"]["duration"], "24h");
}

#[test]
fn memo_display_dto_carries_server_issued_cadence() {
    // The display read must serve the cadence alongside the memos so the UI
    // never hardcodes the intervals: the KDS value is derived as 2 × the base
    // in `kasirmu_core::memo`, and this test pins both the envelope shape and the
    // 2× relationship across the wire.
    let dto = MemoDisplayDto {
        memos: vec![],
        cadence: MemoCadenceDto {
            base_interval_secs: kasirmu_core::memo::NOTIFICATION_BASE_INTERVAL_SECS,
            kds_interval_secs: kasirmu_core::memo::kds_notification_interval_secs(),
        },
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["cadence"]["baseIntervalSecs"], 900);
    assert_eq!(json["cadence"]["kdsIntervalSecs"], 1_800);
    assert_eq!(
        json["cadence"]["kdsIntervalSecs"].as_i64().unwrap(),
        2 * json["cadence"]["baseIntervalSecs"].as_i64().unwrap()
    );
    assert!(json["memos"].is_array());
}

#[test]
fn create_args_deserialize_camel_case_and_optional_fields() {
    // Omitted locationIds ⇒ empty targeting set ⇒ Organization Memo.
    let args: CreateMemoArgs = serde_json::from_value(serde_json::json!({
        "title": "Heads up",
        "body": "Close early tonight",
        "duration": "3d"
    }))
    .unwrap();
    assert_eq!(args.title, "Heads up");
    assert_eq!(args.duration.as_deref(), Some("3d"));
    assert_eq!(args.location_ids, [] as [std::string::String; 0]);

    // One or more locationIds ⇒ a Location memo targeting those locations.
    let located: CreateMemoArgs = serde_json::from_value(serde_json::json!({
        "title": "Heads up",
        "body": "Close early tonight",
        "locationIds": ["loc-1", "loc-2"]
    }))
    .unwrap();
    assert_eq!(
        located.location_ids,
        vec!["loc-1".to_string(), "loc-2".to_string()]
    );
}

#[test]
fn create_args_duration_defaults_to_none_when_absent() {
    // Omitted duration ⇒ None ⇒ the command applies DEFAULT_MEMO_DURATION.
    let args: CreateMemoArgs = serde_json::from_value(serde_json::json!({
        "title": "T",
        "body": "B"
    }))
    .unwrap();
    assert_eq!(args.duration, None);
    assert_eq!(
        kasirmu_core::memo::DEFAULT_MEMO_DURATION,
        kasirmu_core::memo::MemoDuration::Hours24
    );
}

#[test]
fn create_args_rejects_missing_required_fields() {
    // title and body are required (no serde default).
    let missing_body: Result<CreateMemoArgs, _> = serde_json::from_value(serde_json::json!({
        "title": "T"
    }));
    assert!(missing_body.is_err());
}

// ── stop_memo_scoped: the A2 author-or-`memo:stop` gate ────────────
//
// The 2026-09-07 ruling: the AUTHOR may always stop their own memo;
// anyone else must hold `memo:stop` (Owner/Admin presets). These tests
// drive the real command through the global identity DB, so the gate
// evaluated is the same one production uses (roles resolved server-side).
//
// Harness notes: the memo tables live in the GLOBAL identity DB, which is
// exactly the DB `TestBridge::with_conn` hands the command — no
// store-DB isolation is needed (unlike the store-scoped customer
// commands). `SessionContext::new(user_id, role_id, terminal, store,
// instance, type_key, token?, expiry)`; the role_id on the session is
// cosmetic, the gate resolves the user's role row.

use kasirmu_core::session::SessionContext;

/// Seed roles + a fixed-id user with the given role on the identity DB.
fn seed_user(conn: &rusqlite::Connection, user_id: &str, role_id: &str) {
    let store = Store::new(conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT OR IGNORE INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES (?1, ?1, 'hash', ?1, ?2, 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        rusqlite::params![user_id, role_id],
    )
    .unwrap();
}

fn session_for(user_id: &str, role_id: &str) -> SessionContext {
    SessionContext::new(
        user_id.into(),
        role_id.into(),
        "term-1".into(),
        "store-a".into(),
        "inst-1".into(),
        "store-pos".into(),
        None,
        0,
    )
}

/// Published memo authored by `user-manager` (the fixed author all stop
/// cases act on).
///
/// Seeds one registered terminal first: publishing refuses a fan-out that
/// resolves zero recipients, and a terminal-less identity DB is exactly the
/// case that refusal exists for. The seeded device is deliberately NOT the
/// device any case logs in as, so a read still has to resolve its own.
fn seed_published_memo(conn: &rusqlite::Connection) -> String {
    // The live author and the staff consumer the consumption sessions
    // stand on: the session-only doors re-read the holder live.
    seed_user(conn, "user-manager", "role-manager");
    seed_user(conn, "user-staff", "role-staff");
    seed_terminal(conn, "term-seed-1", "SEEDED-DEVICE");
    let store = Store::new(conn);
    let draft = store
        .create_memo_draft(&kasirmu_core::memo::NewMemo {
            tenant_id: "default".into(),
            location_ids: vec![],
            author_user_id: "user-manager".into(),
            author_role: "role-manager".into(),
            title: "Heads up".into(),
            body: "Close early".into(),
            duration: kasirmu_core::memo::MemoDuration::Hours24,
        })
        .unwrap();
    store.publish_memo("default", &draft.id).unwrap().id
}

#[tokio::test]
async fn author_can_stop_their_own_memo_without_memo_stop() {
    // A manager author holds only `memo:write` — the author short-circuit
    // must let them stop their own memo (the ruling preserves that right).
    let conn = crate::testing::temp_conn();
    seed_user(&conn, "user-manager", "role-manager");
    let memo_id = seed_published_memo(&conn);
    let tb = TestBridge::new().with_conn(conn);
    tb.sessions()
        .write()
        .unwrap()
        .insert("tok".into(), session_for("user-manager", "role-manager"));
    let dto = stop_memo_scoped(&tb.ctx(), "tok", &memo_id).await.unwrap();
    assert_eq!(dto.status, "stopped");
    assert_eq!(dto.author_user_id, "user-manager");
}

#[tokio::test]
async fn admin_can_stop_another_authors_memo() {
    // `memo:stop` covers stopping anyone's memo (Owner/Admin presets).
    let conn = crate::testing::temp_conn();
    seed_user(&conn, "user-manager", "role-manager");
    seed_user(&conn, "user-admin", "role-admin");
    let memo_id = seed_published_memo(&conn);
    let tb = TestBridge::new().with_conn(conn);
    tb.sessions()
        .write()
        .unwrap()
        .insert("tok".into(), session_for("user-admin", "role-admin"));
    let dto = stop_memo_scoped(&tb.ctx(), "tok", &memo_id).await.unwrap();
    assert_eq!(dto.status, "stopped");
}

#[tokio::test]
async fn peer_manager_cannot_stop_another_managers_memo() {
    // The property the old strict-> rank rule pinned, now enforced by the
    // grant: a manager holds `memo:write` but NOT `memo:stop`, so stopping
    // another manager's memo denies even though the caller could author.
    let conn = crate::testing::temp_conn();
    seed_user(&conn, "user-manager", "role-manager");
    seed_user(&conn, "user-peer", "role-manager");
    let memo_id = seed_published_memo(&conn);
    let tb = TestBridge::new().with_conn(conn);
    tb.sessions()
        .write()
        .unwrap()
        .insert("tok".into(), session_for("user-peer", "role-manager"));
    let result = stop_memo_scoped(&tb.ctx(), "tok", &memo_id).await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn staff_cannot_stop_any_memo_even_their_own_claim_is_checked() {
    // Staff holds neither memo key. Stopping a memo they did not author
    // must deny — and because the denial comes from the permission gate,
    // not the author check, this also proves an unknown/unrelated user
    // cannot ride the author short-circuit.
    let conn = crate::testing::temp_conn();
    seed_user(&conn, "user-manager", "role-manager");
    seed_user(&conn, "user-staff", "role-staff");
    let memo_id = seed_published_memo(&conn);
    let tb = TestBridge::new().with_conn(conn);
    tb.sessions()
        .write()
        .unwrap()
        .insert("tok".into(), session_for("user-staff", "role-staff"));
    let result = stop_memo_scoped(&tb.ctx(), "tok", &memo_id).await;
    assert!(matches!(result, Err(BridgeError::PermissionDenied(_))));
}

#[tokio::test]
async fn stop_rejects_invalid_session() {
    let tb = TestBridge::new().with_conn(crate::testing::temp_conn());
    let result = stop_memo_scoped(&tb.ctx(), "missing-token", "memo-1").await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

// ── Consumption path: device identity → `terminals.id` ──────────────
//
// A real login session carries the DEVICE identity (`create_session` persists
// whatever `get_device_id()` returned — the hostname), while `terminals.id` is
// a UUID and `memo_recipients.terminal_id` is an enforced foreign key to it.
// `session_for` above hardcodes "term-1" for both roles, which is exactly the
// coincidence that hid the mismatch, so these cases build the session the way
// the login flow does and assert the read and the ack reach the right row.

/// A registered terminal in the shape every real registration produces:
/// UUID row id, hostname device id (`Terminal::new`).
///
/// Idempotent, because `seed_published_memo` seeds one too.
fn seed_terminal(conn: &rusqlite::Connection, id: &str, device: &str) {
    conn.execute(
        "INSERT INTO terminals (id, name, device_id) VALUES (?1, ?1, ?2)
         ON CONFLICT (id) DO NOTHING",
        rusqlite::params![id, device],
    )
    .unwrap();
}

/// A login-shaped session: `terminal_id` is the device identity, not a row id.
fn session_for_device(user_id: &str, role_id: &str, device: &str) -> SessionContext {
    SessionContext::new(
        user_id.into(),
        role_id.into(),
        device.into(),
        "store-a".into(),
        "inst-1".into(),
        "restaurant-pos".into(),
        None,
        0,
    )
}

#[tokio::test]
async fn read_reaches_the_recipient_row_behind_the_session_device() {
    let conn = crate::testing::temp_conn();
    seed_terminal(&conn, "term-uuid-1", "RESTAURANT-POS");
    let memo_id = seed_published_memo(&conn);
    let tb = TestBridge::new().with_conn(conn);
    tb.sessions().write().unwrap().insert(
        "tok".into(),
        session_for_device("user-staff", "role-staff", "RESTAURANT-POS"),
    );

    let dto = list_active_memos_scoped(&tb.ctx(), "tok").await.unwrap();

    assert_eq!(
        dto.memos.len(),
        1,
        "the session's hostname must resolve to the terminal row the fan-out wrote"
    );
    assert_eq!(dto.memos[0].memo.id, memo_id);
    assert_eq!(dto.memos[0].delivery_status, "pending");
    assert_eq!(
        dto.cadence.base_interval_secs,
        NOTIFICATION_BASE_INTERVAL_SECS
    );
}

#[tokio::test]
async fn read_of_a_location_memo_resolves_the_same_way() {
    // Location targeting fans out through `memo_locations` → bound terminals,
    // and the read must resolve the device identity for that branch too.
    let conn = crate::testing::temp_conn();
    conn.execute_batch("INSERT INTO locations (id, name) VALUES ('loc-1', 'Front')")
        .unwrap();
    conn.execute(
        "INSERT INTO terminals (id, name, device_id, bound_location_id)
         VALUES ('term-uuid-1', 'Front POS', 'RESTAURANT-POS', 'loc-1')",
        [],
    )
    .unwrap();
    seed_user(&conn, "user-staff", "role-staff");
    let memo_id = {
        let store = Store::new(&conn);
        let draft = store
            .create_memo_draft(&NewMemo {
                tenant_id: "default".into(),
                location_ids: vec!["loc-1".into()],
                author_user_id: "user-manager".into(),
                author_role: "role-manager".into(),
                title: "Heads up".into(),
                body: "Close early".into(),
                duration: kasirmu_core::memo::MemoDuration::Hours24,
            })
            .unwrap();
        store.publish_memo("default", &draft.id).unwrap().id
    };
    let tb = TestBridge::new().with_conn(conn);
    tb.sessions().write().unwrap().insert(
        "tok".into(),
        session_for_device("user-staff", "role-staff", "RESTAURANT-POS"),
    );

    let dto = list_active_memos_scoped(&tb.ctx(), "tok").await.unwrap();

    assert_eq!(dto.memos.len(), 1);
    assert_eq!(dto.memos[0].memo.id, memo_id);
}

#[tokio::test]
async fn read_is_empty_not_an_error_for_a_device_without_a_terminal_row() {
    // The memo was delivered to the fixture's seeded terminal; THIS device has
    // no row at all, so nothing is addressed to it — an empty list, and the
    // cadence still served so the banner keeps polling instead of dying on a
    // missing identity.
    let conn = crate::testing::temp_conn();
    seed_published_memo(&conn);
    let tb = TestBridge::new().with_conn(conn);
    tb.sessions().write().unwrap().insert(
        "tok".into(),
        session_for_device("user-staff", "role-staff", "UNREGISTERED-DEVICE"),
    );

    let dto = list_active_memos_scoped(&tb.ctx(), "tok").await.unwrap();

    assert!(dto.memos.is_empty());
    assert_eq!(
        dto.cadence.kds_interval_secs,
        kds_notification_interval_secs()
    );
}

#[tokio::test]
async fn read_is_empty_for_the_empty_device_identity_login_falls_back_to() {
    // `WorkspaceContext` sends `terminal_id: await getDeviceId().catch(() => "")`,
    // so "" is a live input. It must match nothing — never every memo.
    let conn = crate::testing::temp_conn();
    seed_terminal(&conn, "term-uuid-1", "RESTAURANT-POS");
    seed_published_memo(&conn);
    let tb = TestBridge::new().with_conn(conn);
    tb.sessions().write().unwrap().insert(
        "tok".into(),
        session_for_device("user-staff", "role-staff", ""),
    );

    let dto = list_active_memos_scoped(&tb.ctx(), "tok").await.unwrap();

    assert!(dto.memos.is_empty());
}

#[tokio::test]
async fn recipient_identity_is_the_row_id_an_id_or_a_device_resolves_to() {
    // This helper is what the tablet's cloud query and the local fallback both
    // ask, so its three outcomes are pinned here rather than twice per leg: the
    // device identity a session carries resolves to the row, a row id resolves
    // to itself (a caller that already holds one is not sent astray), and an
    // unresolved value stays `None` — never handed back as a terminal id.
    let conn = crate::testing::temp_conn();
    seed_terminal(&conn, "term-uuid-1", "RESTAURANT-POS");
    let tb = TestBridge::new().with_conn(conn);

    for identity in ["RESTAURANT-POS", "term-uuid-1"] {
        assert_eq!(
            resolve_recipient_terminal_id(
                &tb.ctx(),
                &session_for_device("user-staff", "role-staff", identity)
            )
            .await
            .unwrap()
            .as_deref(),
            Some("term-uuid-1"),
            "identity '{identity}' must resolve to the recipient row id"
        );
    }
    assert_eq!(
        resolve_recipient_terminal_id(
            &tb.ctx(),
            &session_for_device("user-staff", "role-staff", "UNREGISTERED-DEVICE")
        )
        .await
        .unwrap(),
        None,
        "an unresolved device must not be sent anywhere as a terminal id"
    );
}

#[tokio::test]
async fn ack_writes_the_recipient_row_behind_the_session_device() {
    let conn = crate::testing::temp_conn();
    seed_terminal(&conn, "term-uuid-1", "RESTAURANT-POS");
    let memo_id = seed_published_memo(&conn);
    let tb = TestBridge::new().with_conn(conn);
    tb.sessions().write().unwrap().insert(
        "tok".into(),
        session_for_device("user-staff", "role-staff", "RESTAURANT-POS"),
    );
    let ctx = tb.ctx();

    acknowledge_memo_scoped(&ctx, "tok", &memo_id)
        .await
        .unwrap();

    let db = ctx.lock_global().await;
    let (terminal_id, status, acknowledged_by): (String, String, Option<String>) = db
        .query_row(
            "SELECT terminal_id, delivery_status, acknowledged_by
             FROM memo_recipients WHERE memo_id = ?1 AND terminal_id = 'term-uuid-1'",
            rusqlite::params![&memo_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(
        terminal_id, "term-uuid-1",
        "the ack must key the row id, not the hostname"
    );
    assert_eq!(status, "acknowledged");
    assert_eq!(acknowledged_by.as_deref(), Some("user-staff"));
    // And only that recipient: the fan-out's other row is untouched, so an ack
    // can never clear a memo for a terminal that never read it.
    let other: String = db
        .query_row(
            "SELECT delivery_status FROM memo_recipients
             WHERE memo_id = ?1 AND terminal_id = 'term-seed-1'",
            rusqlite::params![&memo_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        other, "pending",
        "an ack is per recipient, never a broadcast"
    );
}

// ── End to end: a terminal registered in the STORE db ────────────────
//
// Registration has two homes and only one of them is addressable by the memo
// tables. `register_terminal_scoped` (Settings → Terminals per-store) writes the
// row into `store-<store_id>.sqlite`, while the memo tables live in the global
// identity DB, where `memo_recipients.terminal_id` carries an enforced FK to ITS
// `terminals(id)`. The published fan-out used to read only the global table, so
// on such an installation it resolved zero recipients and reported the success
// of a memo no terminal could receive. These cases drive the real commands on
// both sides of that split for every store whose terminals the publish touches.

use crate::terminals::{RegisterTerminalArgs, register_terminal_scoped};

#[tokio::test]
async fn publish_reaches_a_terminal_registered_through_the_store_db() {
    let conn = crate::testing::temp_conn();
    seed_user(&conn, "user-manager", "role-manager");
    seed_user(&conn, "user-staff", "role-staff");
    let tb = TestBridge::new().with_conn(conn);
    // Both sides log into `store-a` (the store `session_for_device` names), and
    // the reader carries the DEVICE identity the renderer sends, exactly as in
    // the resolution cases above.
    tb.sessions().write().unwrap().insert(
        "author-tok".into(),
        session_for_device("user-manager", "role-manager", "DESKTOP-AUTHOR"),
    );

    // The real registration command: writes into the STORE database.
    let registered = register_terminal_scoped(
        &tb.ctx(),
        "author-tok",
        RegisterTerminalArgs {
            name: "Front POS".into(),
            device_id: "RESTAURANT-POS".into(),
            terminal_secret: None,
            metadata: None,
        },
    )
    .await;
    // Broken-seed fallback, not a profile fork: since 19-09-26 the seeded Free
    // row verifies in BOTH profiles, so a terminal is registered below in both
    // and the delivery half runs in both. This arm is reached only when the row
    // exists but does not verify - then no terminal is registered and the
    // delivery half has nothing to test.
    if !crate::testing::seeded_row_loads() {
        crate::testing::assert_refused_by_the_seeded_row(&tb, registered, "free").await;
        return;
    }
    let registered = registered.expect("a manager holds `terminals:register`");

    // The premise of this case: the row is NOT in the global identity DB, so a
    // fan-out that reads only this table cannot see it.
    {
        let db = tb.ctx().lock_global().await;
        let global_terminals: i64 = db
            .query_row("SELECT COUNT(*) FROM terminals", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            global_terminals, 0,
            "`register_terminal_scoped` must write the store db, or this case proves nothing"
        );
    }

    let memo_id = publish_org_memo(&tb, "author-tok").await;

    // The recipient row the fan-out had to be able to write: the STORE
    // terminal's row id, mirrored into the global table the FK points at.
    {
        let db = tb.ctx().lock_global().await;
        let recipient: String = db
            .query_row(
                "SELECT terminal_id FROM memo_recipients WHERE memo_id = ?1",
                rusqlite::params![&memo_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            recipient, registered.id,
            "the recipient must key the store-registered terminal's row id"
        );
    }

    // And the banner's read, on the recipient's own login.
    tb.sessions().write().unwrap().insert(
        "reader-tok".into(),
        session_for_device("user-staff", "role-staff", "RESTAURANT-POS"),
    );
    let dto = list_active_memos_scoped(&tb.ctx(), "reader-tok")
        .await
        .unwrap();
    assert_eq!(
        dto.memos.len(),
        1,
        "a memo published on this store must reach the terminal registered in it"
    );
    assert_eq!(dto.memos[0].memo.id, memo_id);
}

#[tokio::test]
async fn publish_reaches_terminals_from_both_registration_homes() {
    // The production shape: this device was auto-registered in the global
    // identity db by `set_features` (MultiTerminal), while the other POS was
    // registered through Settings → Terminals into the per-store db. A publish
    // must address both, each by its own row id.
    let conn = crate::testing::temp_conn();
    seed_user(&conn, "user-manager", "role-manager");
    seed_user(&conn, "user-staff", "role-staff");
    let auto = Terminal::new("DESKTOP-AUTHOR (auto)", "DESKTOP-AUTHOR");
    Store::new(&conn).create_terminal(&auto).unwrap();
    let tb = TestBridge::new().with_conn(conn);
    tb.sessions().write().unwrap().insert(
        "author-tok".into(),
        session_for_device("user-manager", "role-manager", "DESKTOP-AUTHOR"),
    );

    let registered = register_terminal_scoped(
        &tb.ctx(),
        "author-tok",
        RegisterTerminalArgs {
            name: "Front POS".into(),
            device_id: "RESTAURANT-POS".into(),
            terminal_secret: None,
            metadata: None,
        },
    )
    .await;
    // Broken-seed fallback, not a profile fork - the seeded Free row verifies in
    // BOTH profiles since 19-09-26, so the second home registers below in both.
    // This arm is reached only when the row exists but does not verify (see the
    // case above for the full reason).
    if !crate::testing::seeded_row_loads() {
        crate::testing::assert_refused_by_the_seeded_row(&tb, registered, "free").await;
        return;
    }
    let registered = registered.expect("a manager holds `terminals:register`");

    let memo_id = publish_org_memo(&tb, "author-tok").await;

    let recipients: Vec<String> = {
        let db = tb.ctx().lock_global().await;
        let mut stmt = db
            .prepare(
                "SELECT terminal_id FROM memo_recipients WHERE memo_id = ?1 ORDER BY terminal_id",
            )
            .unwrap();
        let rows = stmt
            .query_map(rusqlite::params![&memo_id], |r| r.get::<_, String>(0))
            .unwrap();
        rows.collect::<Result<Vec<_>, _>>().unwrap()
    };
    let mut expected = vec![auto.id.clone(), registered.id.clone()];
    expected.sort();
    assert_eq!(
        recipients, expected,
        "one recipient per registered terminal, whichever home registered it"
    );

    // And each device's own read finds it, on the same two identities.
    for (token, device) in [
        ("auto-tok", "DESKTOP-AUTHOR"),
        ("reader-tok", "RESTAURANT-POS"),
    ] {
        tb.sessions().write().unwrap().insert(
            token.into(),
            session_for_device("user-staff", "role-staff", device),
        );
        let dto = list_active_memos_scoped(&tb.ctx(), token).await.unwrap();
        assert_eq!(
            dto.memos.len(),
            1,
            "{device} must see the memo it was made a recipient for"
        );
        assert_eq!(dto.memos[0].memo.id, memo_id);
    }
}

#[tokio::test]
async fn publish_refuses_when_no_terminal_can_receive() {
    // A terminal-less identity DB is not hypothetical: it is what a fresh
    // installation looks like before Settings → Terminals has registered
    // anything, and it is where the old silent success lived. The refusal must
    // be a failure the author can act on, and the draft must survive it.
    let conn = crate::testing::temp_conn();
    seed_user(&conn, "user-manager", "role-manager");
    let tb = TestBridge::new().with_conn(conn);
    tb.sessions().write().unwrap().insert(
        "author-tok".into(),
        session_for_device("user-manager", "role-manager", "DESKTOP-AUTHOR"),
    );
    let draft = create_memo_scoped(
        &tb.ctx(),
        "author-tok",
        CreateMemoArgs {
            location_ids: vec![],
            title: "Heads up".into(),
            body: "Close early".into(),
            duration: None,
        },
    )
    .await
    .expect("a manager holds `memo:write`");

    let result = publish_memo_scoped(&tb.ctx(), "author-tok", &draft.id).await;

    match result {
        Err(BridgeError::Core {
            sub_kind: kasirmu_core::CoreErrorKind::Validation,
            message,
        }) => assert!(
            message.contains("terminal"),
            "the refusal must name what is missing, got: {message}"
        ),
        other => panic!("expected the zero-recipient refusal, got {other:?}"),
    }
    let db = tb.ctx().lock_global().await;
    let status: String = db
        .query_row(
            "SELECT status FROM memos WHERE id = ?1",
            rusqlite::params![&draft.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        status, "draft",
        "a refused publish must roll back to the draft the author can fix"
    );
}

/// Create and publish an Organization Memo through the real commands,
/// returning the memo id.
async fn publish_org_memo(tb: &TestBridge, token: &str) -> String {
    let draft = create_memo_scoped(
        &tb.ctx(),
        token,
        CreateMemoArgs {
            location_ids: vec![],
            title: "Heads up".into(),
            body: "Close early".into(),
            duration: None,
        },
    )
    .await
    .expect("a manager holds `memo:write`");
    publish_memo_scoped(&tb.ctx(), token, &draft.id)
        .await
        .expect("a store with a registered terminal has a recipient")
        .id
}

#[tokio::test]
async fn ack_without_a_terminal_row_is_a_typed_failure_not_a_silent_ok() {
    // The caller drops the memo from view optimistically and swallows the
    // error, so a success here would hide an ack that never landed.
    let conn = crate::testing::temp_conn();
    seed_terminal(&conn, "term-uuid-1", "RESTAURANT-POS");
    let memo_id = seed_published_memo(&conn);
    let tb = TestBridge::new().with_conn(conn);
    tb.sessions().write().unwrap().insert(
        "tok".into(),
        session_for_device("user-staff", "role-staff", "UNREGISTERED-DEVICE"),
    );

    let result = acknowledge_memo_scoped(&tb.ctx(), "tok", &memo_id).await;

    assert!(
        matches!(
            result,
            Err(BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::NotFound,
                ..
            })
        ),
        "expected an unknown-recipient NotFound, got {result:?}"
    );
}

// ── Terminal-scoped ack credentials ([resolve_ack_client_credentials]) ──
//
// The pairing is the credential leg's identity: client_id IS the resolved row
// id, so the token's terminal_id claim keys the same recipient row the read
// and the local write name. These cases drive the helper against a scripted
// server and against the settings table directly (no network for the
// stored-pairing path).

#[tokio::test]
async fn stored_pairing_is_reused_only_while_it_names_this_devices_row() {
    let conn = crate::testing::temp_conn();
    seed_terminal(&conn, "terminal-1", "dev-terminal-1");
    let tb = TestBridge::new().with_conn(conn);
    let session = session_for_device("user-staff", "role-staff", "dev-terminal-1");

    // A pairing stored under the CURRENT row id is reused without any network
    // I/O: the helper answers before it would ever reach register/mint.
    {
        let conn = tb.ctx().lock_global().await;
        let store = Store::new(&conn);
        Settings::set_sync_terminal_id(store.conn(), "terminal-1").unwrap();
        Settings::set_sync_terminal_secret(store.conn(), "devsec-kept").unwrap();
    }
    let resolved = resolve_ack_client_credentials(&tb.ctx(), &session, "http://127.0.0.1:1")
        .await
        .expect("a stored pairing resolves without touching the (dead) server");
    assert_eq!(
        resolved,
        Some(("terminal-1".into(), "devsec-kept".into())),
        "the pairing must ride the resolved ROW id, never the device id"
    );

    // A pairing stored under a STALE row id is discarded: re-registration
    // produced a new row, so the old claim no longer answers for this device
    // and the helper re-pairs rather than minting with the old identity. The
    // server URL is the dead endpoint, so the re-pair attempt fails closed and
    // the fallback (None) is what reaches the caller — the point is that the
    // STALE pair was not returned.
    {
        let conn = tb.ctx().lock_global().await;
        let store = Store::new(&conn);
        Settings::set_sync_terminal_id(store.conn(), "terminal-REPLACED").unwrap();
    }
    let resolved = resolve_ack_client_credentials(&tb.ctx(), &session, "http://127.0.0.1:1")
        .await
        .expect("a stale pairing is an answer, not an error");
    assert_eq!(
        resolved, None,
        "a pairing whose row id no longer resolves must not be handed out"
    );
}

#[tokio::test]
async fn an_unresolved_device_never_pairs_and_falls_back_to_the_stored_key() {
    let conn = crate::testing::temp_conn();
    seed_terminal(&conn, "terminal-1", "dev-terminal-1");
    let tb = TestBridge::new().with_conn(conn);
    let session = session_for_device("user-staff", "role-staff", "UNREGISTERED-DEVICE");

    // No server is reachable at port 1, so any pairing attempt would hang or
    // fail; either way the helper must answer None BEFORE dialing — a device
    // with no terminal row has no claim to pair under.
    let resolved = resolve_ack_client_credentials(&tb.ctx(), &session, "http://127.0.0.1:1")
        .await
        .unwrap();
    assert_eq!(resolved, None);

    // And nothing was persisted: a half-pairing would look like a good one on
    // the next run.
    let conn = tb.ctx().lock_global().await;
    let store = Store::new(&conn);
    assert_eq!(Settings::get_sync_terminal_id(store.conn()).unwrap(), None);
    assert_eq!(
        Settings::get_sync_terminal_secret(store.conn()).unwrap(),
        None
    );
}
// -- End to end: the PRODUCTION wiring, where the store database does not
// exist yet. Every case above builds its bridge with `TestBridge::new()`,
// whose `provisioned_store_manager()` takes an EMPTY directory and immediately
// calls `open_store(default)` to seed the baseline. That one call CREATES
// `<dir>/store-default.sqlite`, so the store database always exists by the time
// a command runs and the `store_db_exists` guard in
// `store_registered_terminals` is always satisfied.
//
// Production does not do that. `AppState::setup` seeds its baseline into the
// GLOBAL identity DB (`seed_primary_store` writes the `locations` row into
// `kasir.db`), while `StoreDatabaseManager` for that same install is handed the
// same directory and names its files `store-<id>.sqlite`. The two are different
// files, and nothing creates the second one before the first scoped command.
//
// The case below reproduces production: a global DB carrying the seeded
// baseline, a store manager over the same directory with nothing opened yet.
#[tokio::test]
async fn publish_resolves_the_store_terminals_when_the_store_db_is_not_open_yet() {
    // Global identity DB: migrated + `seed_provisioned_baseline`, exactly what
    // `AppState::setup` leaves behind (`migrations::run` then `seed_primary_store`).
    let conn = crate::testing::temp_conn();
    seed_user(&conn, "user-manager", "role-manager");
    seed_user(&conn, "user-staff", "role-staff");

    // The store manager of the SAME install: a directory that already exists
    // (as `app_data_dir()` does) but holds no store database yet.
    let (store_dir, scratch) = crate::testing::unique_store_dir();
    std::fs::create_dir_all(&store_dir).unwrap();
    let manager = StoreDatabaseManager::new(store_dir, migrations::ALL);
    let store_db = manager.store_db_path("store-a");
    assert!(
        !store_db.exists(),
        "the premise: nothing has opened this store yet"
    );

    let tb = TestBridge::new()
        .with_conn(conn)
        .with_db_manager_scratch(manager, scratch);
    tb.sessions().write().unwrap().insert(
        "author-tok".into(),
        session_for_device("user-manager", "role-manager", "DESKTOP-AUTHOR"),
    );

    // The real registration command writes into `store-store-a.sqlite` --
    // creating it, because a user just asked for a terminal.
    let registered = register_terminal_scoped(
        &tb.ctx(),
        "author-tok",
        RegisterTerminalArgs {
            name: "Front POS".into(),
            device_id: "RESTAURANT-POS".into(),
            terminal_secret: None,
            metadata: None,
        },
    )
    .await;
    if !crate::testing::seeded_row_loads() {
        crate::testing::assert_refused_by_the_seeded_row(&tb, registered, "free").await;
        return;
    }
    let registered = registered.expect("a manager holds `terminals:register`");
    assert!(store_db.exists(), "registration creates the store db");

    let memo_id = publish_org_memo(&tb, "author-tok").await;

    let recipients: Vec<String> = {
        let db = tb.ctx().lock_global().await;
        let mut s = db
            .prepare("SELECT terminal_id FROM memo_recipients WHERE memo_id = ?1")
            .unwrap();
        s.query_map(rusqlite::params![&memo_id], |r| r.get::<_, String>(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    };
    assert_eq!(
        recipients,
        vec![registered.id.clone()],
        "a terminal registered in the store db must receive the memo: the fan-out only addresses the global `terminals` table, so the publish has to mirror it there first -- and it only knows about it if the store db is read",
    );
}
// -- The window the `store_db_exists` guard actually creates. --
//
// `store_registered_terminals` returns an empty list WITHOUT opening anything
// when the session's store database is not on disk. That is the right call for
// the memo read path (opening would create the file), but it also means a
// publish from such a store reads no store terminals and mirrors none. If the
// global identity DB already holds terminals, the fan-out still resolves them
// and the memo is delivered -- so nothing is lost. This case pins that,
// because the guard is the kind of early return that could start dropping
// recipients if the fan-out ever moved off the global table.
#[tokio::test]
async fn publishing_from_a_store_whose_db_is_absent_still_reaches_global_terminals() {
    let conn = crate::testing::temp_conn();
    seed_user(&conn, "user-manager", "role-manager");
    seed_terminal(&conn, "term-global-1", "DESKTOP-AUTHOR");

    let (store_dir, scratch) = crate::testing::unique_store_dir();
    let manager = StoreDatabaseManager::new(store_dir, migrations::ALL);
    let tb = TestBridge::new()
        .with_conn(conn)
        .with_db_manager_scratch(manager, scratch);
    tb.sessions().write().unwrap().insert(
        "author-tok".into(),
        session_for_device("user-manager", "role-manager", "DESKTOP-AUTHOR"),
    );
    let store_id = tb.ctx().resolve_session("author-tok").unwrap().store_id;
    assert!(
        !tb.ctx().db_manager.store_db_exists(&store_id),
        "premise: the session's store db is absent",
    );

    let memo_id = publish_org_memo(&tb, "author-tok").await;
    let recipients: Vec<String> = {
        let db = tb.ctx().lock_global().await;
        let mut s = db
            .prepare("SELECT terminal_id FROM memo_recipients WHERE memo_id = ?1")
            .unwrap();
        s.query_map(rusqlite::params![&memo_id], |r| r.get::<_, String>(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    };
    assert_eq!(
        recipients,
        vec!["term-global-1".to_string()],
        "a terminal already in the global table must receive the memo even when the session's own store db has never been created",
    );
}

// ── Slice 13c: scoped-door refusal matrix ───────────────────────────
//
// Every memo door's gate order, pinned exactly: session resolution
// first, then the named permission (`memo:write` authoring,
// author-or-`memo:stop` stopping, none for consumption), then the
// store. Denial MESSAGES are asserted, not just variants — a door
// wired to the wrong permission key denies with that key's name, and
// a variant-only assertion would stay green through the swap.

/// Register a live session for `user_id`/`role_id` under `token`, on the
/// login-shaped device identity the consumption cases use.
fn insert_memo_session(tb: &TestBridge, token: &str, user_id: &str, role_id: &str) {
    tb.sessions().write().unwrap().insert(
        token.into(),
        session_for_device(user_id, role_id, "DESKTOP-AUTHOR"),
    );
}

/// Assert a result is the exact permission denial for `permission` held
/// against `role_name`.
fn assert_memo_denied<T: std::fmt::Debug>(
    result: Result<T, BridgeError>,
    permission: &str,
    role_name: &str,
) {
    match result {
        Err(BridgeError::PermissionDenied(message)) => assert_eq!(
            message,
            format!("permission denied: '{permission}' — role '{role_name}' lacks this permission"),
            "the denial must name the exact gate"
        ),
        other => panic!("expected the {permission} denial for {role_name}, got {other:?}"),
    }
}

/// Assert a result is a core error of exactly `kind` with exactly
/// `message` — the store's typed refusal, un-reworded by the bridge.
fn assert_core_error<T: std::fmt::Debug>(
    result: Result<T, BridgeError>,
    kind: kasirmu_core::CoreErrorKind,
    message: &str,
) {
    match result {
        Err(BridgeError::Core {
            sub_kind,
            message: got,
        }) => {
            assert_eq!(
                format!("{sub_kind:?}"),
                format!("{kind:?}"),
                "core sub-kind"
            );
            assert_eq!(got, message, "core message");
        }
        other => panic!("expected Core/{kind:?} {message:?}, got {other:?}"),
    }
}

fn memo_create_args(body: &str, duration: Option<&str>) -> CreateMemoArgs {
    CreateMemoArgs {
        location_ids: vec![],
        title: "Heads up".into(),
        body: body.into(),
        duration: duration.map(str::to_owned),
    }
}

#[tokio::test]
async fn memo_doors_reject_an_invalid_session_before_gates_and_lookups() {
    // Every door, one bogus token, and inputs that would each fail a
    // LATER check differently (bad duration, unknown memo id): the
    // session failure must win everywhere, or a door is looking things
    // up for an unauthenticated caller.
    let tb = TestBridge::new().with_conn(crate::testing::temp_conn());
    let ctx = tb.ctx();
    assert!(matches!(
        create_memo_scoped(&ctx, "bogus", memo_create_args("Body", Some("fortnight"))).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        publish_memo_scoped(&ctx, "bogus", "memo-missing").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        list_active_memos_scoped(&ctx, "bogus").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        acknowledge_memo_scoped(&ctx, "bogus", "memo-missing").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        list_authored_memos_scoped(&ctx, "bogus").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        stop_memo_scoped(&ctx, "bogus", "memo-missing").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        revise_memo_scoped(
            &ctx,
            "bogus",
            "memo-missing",
            ReviseMemoArgs {
                title: "T".into(),
                body: "B".into(),
            },
        )
        .await,
        Err(BridgeError::InvalidSession)
    ));
}

#[tokio::test]
async fn memo_doors_reject_an_expired_session() {
    let conn = crate::testing::temp_conn();
    seed_user(&conn, "user-manager", "role-manager");
    let tb = TestBridge::new().with_conn(conn);
    tb.sessions().write().unwrap().insert(
        "expired-tok".into(),
        SessionContext::new(
            "user-manager".into(),
            "role-manager".into(),
            "DESKTOP-AUTHOR".into(),
            "store-a".into(),
            "inst-1".into(),
            "restaurant-pos".into(),
            Some(1),
            0,
        ),
    );
    let ctx = tb.ctx();
    assert!(matches!(
        create_memo_scoped(&ctx, "expired-tok", memo_create_args("Body", None)).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        list_active_memos_scoped(&ctx, "expired-tok").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        list_authored_memos_scoped(&ctx, "expired-tok").await,
        Err(BridgeError::InvalidSession)
    ));
}

#[tokio::test]
async fn staff_is_denied_memo_write_exactly_on_every_authoring_door() {
    let conn = crate::testing::temp_conn();
    seed_user(&conn, "user-manager", "role-manager");
    seed_user(&conn, "user-staff", "role-staff");
    seed_terminal(&conn, "term-uuid-1", "RESTAURANT-POS");
    let tb = TestBridge::new().with_conn(conn);
    insert_memo_session(&tb, "manager-tok", "user-manager", "role-manager");
    insert_memo_session(&tb, "staff-tok", "user-staff", "role-staff");
    let ctx = tb.ctx();

    let published = publish_org_memo(&tb, "manager-tok").await;
    let draft = create_memo_scoped(&ctx, "manager-tok", memo_create_args("Draft body", None))
        .await
        .unwrap();

    assert_memo_denied(
        create_memo_scoped(&ctx, "staff-tok", memo_create_args("Staff memo", None)).await,
        "memo:write",
        "Staff",
    );
    assert_memo_denied(
        publish_memo_scoped(&ctx, "staff-tok", &draft.id).await,
        "memo:write",
        "Staff",
    );
    assert_memo_denied(
        list_authored_memos_scoped(&ctx, "staff-tok").await,
        "memo:write",
        "Staff",
    );
    assert_memo_denied(
        revise_memo_scoped(
            &ctx,
            "staff-tok",
            &published,
            ReviseMemoArgs {
                title: "Staff edit".into(),
                body: "Staff body".into(),
            },
        )
        .await,
        "memo:write",
        "Staff",
    );

    // Nothing moved: no staff memo exists, the draft is still a draft,
    // and the published memo is still revision 1 with its own body.
    let authored = list_authored_memos_scoped(&ctx, "manager-tok")
        .await
        .unwrap();
    assert_eq!(authored.len(), 2, "a denied create must not leave a row");
    let draft_after = authored.iter().find(|m| m.id == draft.id).unwrap();
    assert_eq!(
        draft_after.status, "draft",
        "a denied publish must not publish"
    );
    let published_after = authored.iter().find(|m| m.id == published).unwrap();
    assert_eq!(
        published_after.revision, 1,
        "a denied revise must not revise"
    );
    assert_eq!(published_after.body, "Close early");
}

#[tokio::test]
async fn create_gate_runs_before_duration_parsing_and_body_validation() {
    let conn = crate::testing::temp_conn();
    seed_user(&conn, "user-manager", "role-manager");
    seed_user(&conn, "user-staff", "role-staff");
    let tb = TestBridge::new().with_conn(conn);
    insert_memo_session(&tb, "manager-tok", "user-manager", "role-manager");
    insert_memo_session(&tb, "staff-tok", "user-staff", "role-staff");
    let ctx = tb.ctx();

    // Staff + an unparseable duration: the permission denial wins, so
    // argument validation never runs for an unauthorized author.
    assert_memo_denied(
        create_memo_scoped(
            &ctx,
            "staff-tok",
            memo_create_args("Body", Some("fortnight")),
        )
        .await,
        "memo:write",
        "Staff",
    );

    // Manager + each unparseable duration shape: the bridge's own
    // Invalid, naming the offending value verbatim (case and padding
    // are not normalized away).
    for bad in ["fortnight", "", "24H", " 24h"] {
        match create_memo_scoped(&ctx, "manager-tok", memo_create_args("Body", Some(bad))).await {
            Err(BridgeError::Invalid(message)) => {
                assert_eq!(message, format!("invalid memo duration '{bad}'"));
            }
            other => panic!("duration {bad:?} must be refused, got {other:?}"),
        }
    }

    // A blank body is the store's typed validation, and no row lands.
    assert_core_error(
        create_memo_scoped(&ctx, "manager-tok", memo_create_args("   ", None)).await,
        kasirmu_core::CoreErrorKind::Validation,
        "validation error on body: must not be empty",
    );
    assert!(
        list_authored_memos_scoped(&ctx, "manager-tok")
            .await
            .unwrap()
            .is_empty(),
        "refused creates must leave no drafts behind"
    );
}

#[tokio::test]
async fn create_normalizes_targeting_and_trims_content() {
    let conn = crate::testing::temp_conn();
    seed_user(&conn, "user-manager", "role-manager");
    conn.execute_batch("INSERT INTO locations (id, name) VALUES ('loc-1', 'Front')")
        .unwrap();
    let tb = TestBridge::new().with_conn(conn);
    insert_memo_session(&tb, "manager-tok", "user-manager", "role-manager");
    let ctx = tb.ctx();

    let dto = create_memo_scoped(
        &ctx,
        "manager-tok",
        CreateMemoArgs {
            location_ids: vec![" loc-1 ".into(), "loc-1".into(), "  ".into()],
            title: "   ".into(),
            body: "  Close early  ".into(),
            duration: Some("12h".into()),
        },
    )
    .await
    .unwrap();
    assert_eq!(dto.tenant_id, DEFAULT_TENANT_ID);
    assert_eq!(dto.location_ids, vec!["loc-1".to_string()]);
    assert_eq!(dto.author_user_id, "user-manager");
    assert_eq!(dto.author_role, "role-manager");
    assert_eq!(dto.title, "", "a blank title is allowed and trimmed");
    assert_eq!(dto.body, "Close early");
    assert_eq!(dto.status, "draft");
    assert_eq!(dto.duration, "12h");
    assert_eq!(dto.revision, 1);
    assert!(dto.published_at.is_none());
    assert!(dto.expires_at.is_none());

    // Omitted duration applies the 24h default.
    let defaulted = create_memo_scoped(&ctx, "manager-tok", memo_create_args("Body", None))
        .await
        .unwrap();
    assert_eq!(defaulted.duration, "24h");
    assert!(
        defaulted.location_ids.is_empty(),
        "empty targeting is the org audience"
    );
}

#[tokio::test]
async fn create_with_an_unknown_location_rolls_the_draft_back() {
    let conn = crate::testing::temp_conn();
    seed_user(&conn, "user-manager", "role-manager");
    let tb = TestBridge::new().with_conn(conn);
    insert_memo_session(&tb, "manager-tok", "user-manager", "role-manager");
    let ctx = tb.ctx();

    let result = create_memo_scoped(
        &ctx,
        "manager-tok",
        CreateMemoArgs {
            location_ids: vec!["loc-missing".into()],
            title: "Heads up".into(),
            body: "Close early".into(),
            duration: None,
        },
    )
    .await;
    match result {
        Err(BridgeError::Core {
            sub_kind: kasirmu_core::CoreErrorKind::Db,
            message,
        }) => assert!(
            message.contains("FOREIGN KEY"),
            "the unknown location must fail its foreign key, got: {message}"
        ),
        other => panic!("expected the FK refusal, got {other:?}"),
    }
    assert!(
        list_authored_memos_scoped(&ctx, "manager-tok")
            .await
            .unwrap()
            .is_empty(),
        "the draft insert and its targeting rows are one transaction"
    );
}

#[tokio::test]
async fn publish_refuses_unknown_republished_and_stopped_memos_exactly() {
    let conn = crate::testing::temp_conn();
    seed_user(&conn, "user-manager", "role-manager");
    seed_terminal(&conn, "term-uuid-1", "RESTAURANT-POS");
    let tb = TestBridge::new().with_conn(conn);
    insert_memo_session(&tb, "manager-tok", "user-manager", "role-manager");
    let ctx = tb.ctx();

    assert_core_error(
        publish_memo_scoped(&ctx, "manager-tok", "memo-missing").await,
        kasirmu_core::CoreErrorKind::NotFound,
        "not found: memo memo-missing",
    );

    let memo_id = publish_org_memo(&tb, "manager-tok").await;
    assert_core_error(
        publish_memo_scoped(&ctx, "manager-tok", &memo_id).await,
        kasirmu_core::CoreErrorKind::Validation,
        "validation error on status: cannot publish a memo in state 'published'",
    );

    stop_memo_scoped(&ctx, "manager-tok", &memo_id)
        .await
        .unwrap();
    assert_core_error(
        publish_memo_scoped(&ctx, "manager-tok", &memo_id).await,
        kasirmu_core::CoreErrorKind::Validation,
        "validation error on status: cannot publish a memo in state 'stopped'",
    );
}

#[tokio::test]
async fn publish_location_memo_without_a_bound_terminal_refuses_recipients() {
    // Recipient resolution, location branch: a terminal exists, but it
    // is bound to a DIFFERENT location, so this memo's fan-out resolves
    // nobody and the publish must refuse rather than report success.
    let conn = crate::testing::temp_conn();
    seed_user(&conn, "user-manager", "role-manager");
    conn.execute_batch(
        "INSERT INTO locations (id, name) VALUES ('loc-1', 'Front'), ('loc-2', 'Back');
         INSERT INTO terminals (id, name, device_id, bound_location_id)
         VALUES ('term-back', 'Back POS', 'BACK-POS', 'loc-2')",
    )
    .unwrap();
    let tb = TestBridge::new().with_conn(conn);
    insert_memo_session(&tb, "manager-tok", "user-manager", "role-manager");
    let ctx = tb.ctx();

    let draft = create_memo_scoped(
        &ctx,
        "manager-tok",
        CreateMemoArgs {
            location_ids: vec!["loc-1".into()],
            title: "Heads up".into(),
            body: "Close early".into(),
            duration: None,
        },
    )
    .await
    .unwrap();
    assert_core_error(
        publish_memo_scoped(&ctx, "manager-tok", &draft.id).await,
        kasirmu_core::CoreErrorKind::Validation,
        "validation error on recipients: no terminal is registered to receive this memo",
    );
    let authored = list_authored_memos_scoped(&ctx, "manager-tok")
        .await
        .unwrap();
    assert_eq!(
        authored[0].status, "draft",
        "the refused publish rolls back"
    );
}

#[tokio::test]
async fn list_authored_filters_by_authorship_not_by_role() {
    let conn = crate::testing::temp_conn();
    seed_user(&conn, "user-manager", "role-manager");
    seed_user(&conn, "user-peer", "role-manager");
    seed_user(&conn, "user-admin", "role-admin");
    seed_terminal(&conn, "term-uuid-1", "RESTAURANT-POS");
    let tb = TestBridge::new().with_conn(conn);
    insert_memo_session(&tb, "manager-tok", "user-manager", "role-manager");
    insert_memo_session(&tb, "peer-tok", "user-peer", "role-manager");
    insert_memo_session(&tb, "admin-tok", "user-admin", "role-admin");
    let ctx = tb.ctx();

    let mine_draft = create_memo_scoped(&ctx, "manager-tok", memo_create_args("Mine", None))
        .await
        .unwrap();
    let mine_published = publish_org_memo(&tb, "manager-tok").await;
    let peers = create_memo_scoped(&ctx, "peer-tok", memo_create_args("Peer memo", None))
        .await
        .unwrap();

    let mut mine: Vec<String> = list_authored_memos_scoped(&ctx, "manager-tok")
        .await
        .unwrap()
        .into_iter()
        .map(|m| m.id)
        .collect();
    mine.sort();
    let mut expected = vec![mine_draft.id, mine_published];
    expected.sort();
    assert_eq!(
        mine, expected,
        "drafts and published, but only the author's"
    );

    let peers_list = list_authored_memos_scoped(&ctx, "peer-tok").await.unwrap();
    assert_eq!(peers_list.len(), 1);
    assert_eq!(peers_list[0].id, peers.id);

    // Admin holds memo:write yet authored nothing: the management read
    // is authorship-scoped, never an org-wide view by role.
    assert!(
        list_authored_memos_scoped(&ctx, "admin-tok")
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn list_active_excludes_expired_stopped_and_draft_rows() {
    let conn = crate::testing::temp_conn();
    seed_terminal(&conn, "term-uuid-1", "RESTAURANT-POS");
    let memo_id = seed_published_memo(&conn);
    let tb = TestBridge::new().with_conn(conn);
    tb.sessions().write().unwrap().insert(
        "tok".into(),
        session_for_device("user-staff", "role-staff", "RESTAURANT-POS"),
    );
    let ctx = tb.ctx();
    assert_eq!(
        list_active_memos_scoped(&ctx, "tok")
            .await
            .unwrap()
            .memos
            .len(),
        1
    );

    // Each ended state in turn, with the recipient row left in place:
    // the read's own status/expiry predicates are what exclude it.
    for (label, sql) in [
        (
            "expired by the clock, sweep or no sweep",
            "UPDATE memos SET expires_at = '2020-01-01T00:00:00.000Z' WHERE id = ?1",
        ),
        (
            "stopped",
            "UPDATE memos SET status = 'stopped', expires_at = '2999-01-01T00:00:00.000Z' WHERE id = ?1",
        ),
        ("draft", "UPDATE memos SET status = 'draft' WHERE id = ?1"),
    ] {
        {
            let db = ctx.lock_global().await;
            db.execute(sql, rusqlite::params![&memo_id]).unwrap();
        }
        let dto = list_active_memos_scoped(&ctx, "tok").await.unwrap();
        assert!(dto.memos.is_empty(), "a {label} memo must not display");
        assert_eq!(
            dto.cadence.base_interval_secs, NOTIFICATION_BASE_INTERVAL_SECS,
            "the cadence is served even when nothing displays"
        );
    }
}

#[tokio::test]
async fn ack_refuses_unknown_memos_and_non_recipients_exactly() {
    // Publish first (only the seeded terminal is a recipient), THEN
    // register this device: it resolves to a real row that simply is
    // not a recipient of this memo.
    let conn = crate::testing::temp_conn();
    let memo_id = seed_published_memo(&conn);
    seed_terminal(&conn, "term-uuid-1", "RESTAURANT-POS");
    let tb = TestBridge::new().with_conn(conn);
    tb.sessions().write().unwrap().insert(
        "tok".into(),
        session_for_device("user-staff", "role-staff", "RESTAURANT-POS"),
    );
    let ctx = tb.ctx();

    assert_core_error(
        acknowledge_memo_scoped(&ctx, "tok", &memo_id).await,
        kasirmu_core::CoreErrorKind::NotFound,
        &format!("not found: memo_recipient {memo_id}/term-uuid-1"),
    );
    assert_core_error(
        acknowledge_memo_scoped(&ctx, "tok", "memo-missing").await,
        kasirmu_core::CoreErrorKind::NotFound,
        "not found: memo_recipient memo-missing/term-uuid-1",
    );
}

#[tokio::test]
async fn ack_unresolved_device_names_the_device_and_repeat_ack_keeps_the_first() {
    let conn = crate::testing::temp_conn();
    seed_terminal(&conn, "term-uuid-1", "RESTAURANT-POS");
    let memo_id = seed_published_memo(&conn);
    seed_user(&conn, "user-first", "role-staff");
    seed_user(&conn, "user-second", "role-staff");
    let tb = TestBridge::new().with_conn(conn);
    tb.sessions().write().unwrap().insert(
        "unresolved-tok".into(),
        session_for_device("user-staff", "role-staff", "UNREGISTERED-DEVICE"),
    );
    // Two users on the SAME device: the ack keys the terminal, so the
    // second ack is an idempotent no-op that must not rewrite who
    // acknowledged first.
    tb.sessions().write().unwrap().insert(
        "first-tok".into(),
        session_for_device("user-first", "role-staff", "RESTAURANT-POS"),
    );
    tb.sessions().write().unwrap().insert(
        "second-tok".into(),
        session_for_device("user-second", "role-staff", "RESTAURANT-POS"),
    );
    let ctx = tb.ctx();

    assert_core_error(
        acknowledge_memo_scoped(&ctx, "unresolved-tok", &memo_id).await,
        kasirmu_core::CoreErrorKind::NotFound,
        &format!("not found: memo_recipient {memo_id}/UNREGISTERED-DEVICE"),
    );

    acknowledge_memo_scoped(&ctx, "first-tok", &memo_id)
        .await
        .unwrap();
    acknowledge_memo_scoped(&ctx, "second-tok", &memo_id)
        .await
        .expect("a repeat ack is an idempotent success");
    let db = ctx.lock_global().await;
    let acknowledged_by: Option<String> = db
        .query_row(
            "SELECT acknowledged_by FROM memo_recipients
             WHERE memo_id = ?1 AND terminal_id = 'term-uuid-1'",
            rusqlite::params![&memo_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        acknowledged_by.as_deref(),
        Some("user-first"),
        "the first acknowledger is the audit record"
    );
}

#[tokio::test]
async fn recipient_resolution_prefers_the_row_id_and_rejects_blank_and_foreign_rows() {
    let conn = crate::testing::temp_conn();
    // The collision: one terminal's ROW ID is another's DEVICE id. The
    // row-id match must win, or a session carrying that value acks the
    // wrong terminal's recipient row.
    seed_terminal(&conn, "shared-id", "DEVICE-A");
    seed_terminal(&conn, "term-b", "shared-id");
    // Another tenant's terminal: its device must not resolve here.
    conn.execute(
        "INSERT INTO terminals (id, name, device_id, tenant_id)
         VALUES ('term-foreign', 'Foreign POS', 'FOREIGN-DEVICE', 'other-tenant')",
        [],
    )
    .unwrap();
    let tb = TestBridge::new().with_conn(conn);
    let ctx = tb.ctx();

    for (identity, expected) in [
        ("shared-id", Some("shared-id")),
        ("DEVICE-A", Some("shared-id")),
        ("FOREIGN-DEVICE", None),
        ("term-foreign", None),
        ("   ", None),
    ] {
        assert_eq!(
            resolve_recipient_terminal_id(
                &ctx,
                &session_for_device("user-staff", "role-staff", identity)
            )
            .await
            .unwrap()
            .as_deref(),
            expected,
            "identity {identity:?} must resolve to {expected:?}"
        );
    }
    // A padded spelling is not the blank absent spelling above: the
    // core resolve door refuses inexact identity outright, so it must
    // neither trim-resolve to DEVICE-A's row nor read as merely
    // unresolved.
    assert_core_error(
        resolve_recipient_terminal_id(
            &ctx,
            &session_for_device("user-staff", "role-staff", " DEVICE-A "),
        )
        .await,
        kasirmu_core::CoreErrorKind::Validation,
        "validation error on identity: terminal identity must be exact, not blank/padded/control",
    );
}

#[tokio::test]
async fn stop_unknown_memo_is_invalid_before_the_permission_gate() {
    // The scope-checked read runs first, so even a caller with no memo
    // keys at all gets the not-found Invalid — never a permission
    // denial that would imply the memo exists.
    let conn = crate::testing::temp_conn();
    seed_user(&conn, "user-manager", "role-manager");
    seed_user(&conn, "user-staff", "role-staff");
    let tb = TestBridge::new().with_conn(conn);
    insert_memo_session(&tb, "manager-tok", "user-manager", "role-manager");
    insert_memo_session(&tb, "staff-tok", "user-staff", "role-staff");
    let ctx = tb.ctx();

    for token in ["manager-tok", "staff-tok"] {
        match stop_memo_scoped(&ctx, token, "memo-missing").await {
            Err(BridgeError::Invalid(message)) => {
                assert_eq!(message, "memo not found: memo-missing");
            }
            other => panic!("{token}: expected the not-found Invalid, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn stop_refuses_draft_double_stop_and_expired_states_exactly() {
    let conn = crate::testing::temp_conn();
    seed_user(&conn, "user-manager", "role-manager");
    seed_terminal(&conn, "term-uuid-1", "RESTAURANT-POS");
    let tb = TestBridge::new().with_conn(conn);
    insert_memo_session(&tb, "manager-tok", "user-manager", "role-manager");
    let ctx = tb.ctx();

    let draft = create_memo_scoped(&ctx, "manager-tok", memo_create_args("Body", None))
        .await
        .unwrap();
    assert_core_error(
        stop_memo_scoped(&ctx, "manager-tok", &draft.id).await,
        kasirmu_core::CoreErrorKind::Validation,
        "validation error on status: cannot stop a memo in state 'draft'",
    );

    let memo_id = publish_memo_scoped(&ctx, "manager-tok", &draft.id)
        .await
        .unwrap()
        .id;
    stop_memo_scoped(&ctx, "manager-tok", &memo_id)
        .await
        .unwrap();
    assert_core_error(
        stop_memo_scoped(&ctx, "manager-tok", &memo_id).await,
        kasirmu_core::CoreErrorKind::Validation,
        "validation error on status: cannot stop a memo in state 'stopped'",
    );

    {
        let db = ctx.lock_global().await;
        db.execute(
            "UPDATE memos SET status = 'expired' WHERE id = ?1",
            rusqlite::params![&memo_id],
        )
        .unwrap();
    }
    assert_core_error(
        stop_memo_scoped(&ctx, "manager-tok", &memo_id).await,
        kasirmu_core::CoreErrorKind::Validation,
        "validation error on status: cannot stop a memo in state 'expired'",
    );
}

#[tokio::test]
async fn stop_peer_denial_names_memo_stop_and_a_staff_author_stops_their_own() {
    // The exact non-author gate, plus the author short-circuit at its
    // weakest: a STAFF author (neither memo key) may still stop the
    // memo they authored — authorship, not rank, is the right.
    let conn = crate::testing::temp_conn();
    seed_user(&conn, "user-manager", "role-manager");
    seed_user(&conn, "user-peer", "role-manager");
    seed_user(&conn, "user-staff", "role-staff");
    seed_terminal(&conn, "term-uuid-1", "RESTAURANT-POS");
    let staff_memo = {
        let store = Store::new(&conn);
        let draft = store
            .create_memo_draft(&NewMemo {
                tenant_id: "default".into(),
                location_ids: vec![],
                author_user_id: "user-staff".into(),
                author_role: "role-staff".into(),
                title: "Heads up".into(),
                body: "Close early".into(),
                duration: kasirmu_core::memo::MemoDuration::Hours24,
            })
            .unwrap();
        store.publish_memo("default", &draft.id).unwrap().id
    };
    let manager_memo = seed_published_memo(&conn);
    let tb = TestBridge::new().with_conn(conn);
    insert_memo_session(&tb, "peer-tok", "user-peer", "role-manager");
    insert_memo_session(&tb, "staff-tok", "user-staff", "role-staff");
    let ctx = tb.ctx();

    assert_memo_denied(
        stop_memo_scoped(&ctx, "peer-tok", &manager_memo).await,
        "memo:stop",
        "Manager",
    );
    let stopped = stop_memo_scoped(&ctx, "staff-tok", &staff_memo)
        .await
        .unwrap();
    assert_eq!(stopped.status, "stopped");
    assert_eq!(stopped.author_user_id, "user-staff");
}

#[tokio::test]
async fn revise_bumps_the_revision_and_preserves_the_memo_lifetime() {
    let conn = crate::testing::temp_conn();
    seed_user(&conn, "user-manager", "role-manager");
    seed_user(&conn, "user-peer", "role-manager");
    seed_terminal(&conn, "term-uuid-1", "RESTAURANT-POS");
    let tb = TestBridge::new().with_conn(conn);
    insert_memo_session(&tb, "manager-tok", "user-manager", "role-manager");
    insert_memo_session(&tb, "peer-tok", "user-peer", "role-manager");
    let ctx = tb.ctx();

    let draft = create_memo_scoped(&ctx, "manager-tok", memo_create_args("Close early", None))
        .await
        .unwrap();
    let published = publish_memo_scoped(&ctx, "manager-tok", &draft.id)
        .await
        .unwrap();

    // A correction may blank the title; both fields trim like create.
    let revised = revise_memo_scoped(
        &ctx,
        "manager-tok",
        &published.id,
        ReviseMemoArgs {
            title: "   ".into(),
            body: "  Close at nine  ".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(revised.revision, 2);
    assert_eq!(revised.title, "");
    assert_eq!(revised.body, "Close at nine");
    assert_eq!(revised.status, "published");
    assert_eq!(
        revised.published_at, published.published_at,
        "a correction does not restart the memo's life"
    );
    assert_eq!(revised.expires_at, published.expires_at);

    // A peer holding memo:write may also correct: the gate is the
    // authoring key, and the actor lands on the revision row.
    let peer_revised = revise_memo_scoped(
        &ctx,
        "peer-tok",
        &published.id,
        ReviseMemoArgs {
            title: "Correction".into(),
            body: "Close at ten".into(),
        },
    )
    .await
    .unwrap();
    assert_eq!(peer_revised.revision, 3);

    let db = ctx.lock_global().await;
    let (revisions, last_actor): (i64, String) = db
        .query_row(
            "SELECT COUNT(*), (SELECT published_by FROM memo_revisions
                               WHERE memo_id = ?1 ORDER BY revision DESC LIMIT 1)
             FROM memo_revisions WHERE memo_id = ?1",
            rusqlite::params![&published.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(revisions, 3, "every correction is its own immutable row");
    assert_eq!(last_actor, "user-peer");
}

#[tokio::test]
async fn revise_refuses_blank_unknown_draft_and_stopped_exactly() {
    let conn = crate::testing::temp_conn();
    seed_user(&conn, "user-manager", "role-manager");
    seed_terminal(&conn, "term-uuid-1", "RESTAURANT-POS");
    let tb = TestBridge::new().with_conn(conn);
    insert_memo_session(&tb, "manager-tok", "user-manager", "role-manager");
    let ctx = tb.ctx();
    let args = |body: &str| ReviseMemoArgs {
        title: "Correction".into(),
        body: body.into(),
    };

    // Body validation runs before the lookup: blank + unknown is the
    // validation refusal, not the not-found one.
    assert_core_error(
        revise_memo_scoped(&ctx, "manager-tok", "memo-missing", args("   ")).await,
        kasirmu_core::CoreErrorKind::Validation,
        "validation error on body: must not be empty",
    );
    assert_core_error(
        revise_memo_scoped(&ctx, "manager-tok", "memo-missing", args("New body")).await,
        kasirmu_core::CoreErrorKind::NotFound,
        "not found: memo memo-missing",
    );

    let draft = create_memo_scoped(&ctx, "manager-tok", memo_create_args("Body", None))
        .await
        .unwrap();
    assert_core_error(
        revise_memo_scoped(&ctx, "manager-tok", &draft.id, args("New body")).await,
        kasirmu_core::CoreErrorKind::Validation,
        "validation error on status: can only revise a published memo, not 'draft'",
    );

    let memo_id = publish_memo_scoped(&ctx, "manager-tok", &draft.id)
        .await
        .unwrap()
        .id;
    stop_memo_scoped(&ctx, "manager-tok", &memo_id)
        .await
        .unwrap();
    assert_core_error(
        revise_memo_scoped(&ctx, "manager-tok", &memo_id, args("New body")).await,
        kasirmu_core::CoreErrorKind::Validation,
        "validation error on status: can only revise a published memo, not 'stopped'",
    );
}

#[test]
fn cloud_memo_maps_onto_the_display_dto_with_the_read_invariants() {
    let dto = ActiveMemoDto::from(ActiveMemoCloud {
        id: "m-cloud".into(),
        location_ids: vec!["loc-1".into()],
        author_user_id: "user-manager".into(),
        author_role: "role-manager".into(),
        title: "Heads up".into(),
        body: "Close early".into(),
        duration: "3d".into(),
        revision: 2,
        published_at: Some("2026-09-06T00:00:00.000Z".into()),
        expires_at: Some("2026-09-09T00:00:00.000Z".into()),
        created_at: "2026-09-06T00:00:00.000Z".into(),
        delivery_status: "delivered".into(),
    });
    assert_eq!(dto.memo.id, "m-cloud");
    assert_eq!(
        dto.memo.tenant_id, DEFAULT_TENANT_ID,
        "the claim-scoped cloud read echoes no tenant; the sentinel fills it"
    );
    assert_eq!(
        dto.memo.status, "published",
        "the cloud query only returns published rows"
    );
    assert_eq!(dto.memo.location_ids, vec!["loc-1".to_string()]);
    assert_eq!(dto.memo.revision, 2);
    assert_eq!(dto.delivery_status, "delivered");

    let args: ReviseMemoArgs = serde_json::from_value(serde_json::json!({
        "title": "Correction",
        "body": "Close at nine"
    }))
    .unwrap();
    assert_eq!(args.title, "Correction");
    assert_eq!(args.body, "Close at nine");
}

#[tokio::test]
async fn a_partial_stored_pairing_is_never_reused_as_ack_credentials() {
    // Half a pairing (the row id stored, the secret missing) is not a
    // credential: the helper must fall through to re-pairing, and with
    // the server unreachable that answer is the stored-key fallback —
    // never the half-pair handed out as if it could mint.
    let conn = crate::testing::temp_conn();
    seed_terminal(&conn, "terminal-1", "dev-terminal-1");
    let tb = TestBridge::new().with_conn(conn);
    let session = session_for_device("user-staff", "role-staff", "dev-terminal-1");
    {
        let conn = tb.ctx().lock_global().await;
        let store = Store::new(&conn);
        Settings::set_sync_terminal_id(store.conn(), "terminal-1").unwrap();
    }

    let resolved = resolve_ack_client_credentials(&tb.ctx(), &session, "http://127.0.0.1:1")
        .await
        .expect("a partial pairing is an answer, not an error");
    assert_eq!(resolved, None);

    let conn = tb.ctx().lock_global().await;
    let store = Store::new(&conn);
    assert_eq!(
        Settings::get_sync_terminal_secret(store.conn()).unwrap(),
        None,
        "the failed re-pair must not persist a half-credential"
    );
}

/// Argument-trust residual: `location_ids` is caller-supplied targeting,
/// so create must resource-gate every named location and the empty
/// (organization-wide) set must require organization coverage; publish
/// must re-gate the stored targeting and refuse a non-author, however
/// much `memo:write` the caller holds.
#[tokio::test]
async fn memo_create_and_publish_gate_locations_and_authorship() {
    use kasirmu_core::db::assignments::{AssignmentSpec, ScopeMode, ScopeType};

    let conn = crate::testing::temp_conn();
    seed_user(&conn, "user-manager", "role-manager");
    seed_user(&conn, "user-peer", "role-manager");
    conn.execute_batch(
        "INSERT INTO locations (id, name) VALUES ('loc-1', 'Front'), ('loc-2', 'Back');
         INSERT INTO terminals (id, name, device_id, bound_location_id)
         VALUES ('term-front', 'Front POS', 'FRONT-POS', 'loc-1');",
    )
    .unwrap();
    Store::new(&conn)
        .set_assignment(
            "user-manager",
            "role-manager",
            &AssignmentSpec {
                scope_mode: ScopeMode::Scoped,
                branches_all: false,
                branches: vec!["store-a".into()],
                workspaces_all: true,
                workspaces: vec![],
                scope_type: ScopeType::Location,
                scope_id: Some("loc-1".into()),
            },
        )
        .unwrap();
    let tb = TestBridge::new().with_conn(conn);
    insert_memo_session(&tb, "manager-tok", "user-manager", "role-manager");
    insert_memo_session(&tb, "peer-tok", "user-peer", "role-manager");
    let ctx = tb.ctx();
    let args = |location_ids: Vec<&str>| CreateMemoArgs {
        location_ids: location_ids.into_iter().map(str::to_string).collect(),
        title: "Heads up".into(),
        body: "Close early".into(),
        duration: None,
    };

    // Another location, a mixed set containing one, and the empty
    // organization-wide set all refuse for a location-scoped author.
    for location_ids in [vec!["loc-2"], vec!["loc-1", "loc-2"], vec![]] {
        assert!(
            matches!(
                create_memo_scoped(&ctx, "manager-tok", args(location_ids)).await,
                Err(BridgeError::PermissionDenied(_))
            ),
            "memo targeting outside assignment must refuse"
        );
    }
    // Control: the author's own location lands.
    let draft = create_memo_scoped(&ctx, "manager-tok", args(vec!["loc-1"]))
        .await
        .unwrap();

    // A peer holding memo:write still may not publish another author's
    // draft.
    assert!(
        matches!(
            publish_memo_scoped(&ctx, "peer-tok", &draft.id).await,
            Err(BridgeError::PermissionDenied(_))
        ),
        "publish must refuse a non-author"
    );
    // The author publishes their own in-scope draft.
    let published = publish_memo_scoped(&ctx, "manager-tok", &draft.id)
        .await
        .unwrap();
    assert_eq!(published.status, "published");

    // Publish re-gates stored targeting: a draft authored by the manager
    // but targeting another location (seeded past the create gate, as a
    // pre-narrowing draft would be) must not publish.
    let foreign_draft = {
        let global = ctx.lock_global().await;
        Store::new(&global)
            .create_memo_draft(&kasirmu_core::memo::NewMemo {
                tenant_id: "default".into(),
                location_ids: vec!["loc-2".into()],
                author_user_id: "user-manager".into(),
                author_role: "role-manager".into(),
                title: "Heads up".into(),
                body: "Close early".into(),
                duration: kasirmu_core::memo::MemoDuration::Hours24,
            })
            .unwrap()
    };
    assert!(
        matches!(
            publish_memo_scoped(&ctx, "manager-tok", &foreign_draft.id).await,
            Err(BridgeError::PermissionDenied(_))
        ),
        "publish must resource-gate the stored location_ids"
    );
}

// ── Slice 27d: the fresh-pairing leg and store-db fault arms ───────
//
// `resolve_ack_client_credentials` was pinned for the stored pairing,
// the stale pairing, the partial pairing and the unresolved device —
// but never for the leg that actually pairs: register, mint, and only
// then persist. These cases drive that leg against a scripted
// loopback server (the sync_tests pattern) and assert the wire
// identity as well as the outcome: the registration's terminal_id is
// the resolved ROW id, never the device identity, and a refused mint
// persists nothing.

/// Scripted two-request sync server for the pairing leg: answers the
/// registration POST, then the token POST with `token_status` /
/// `token_body`, and returns both raw requests for wire assertions.
async fn s27d_pairing_server(
    token_status: &'static str,
    token_body: &'static str,
) -> (String, tokio::task::JoinHandle<Vec<String>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_url = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let register_body = r#"{"terminal_id":"terminal-1","device_secret":"devsec-fresh"}"#;
        let responses = [("200 OK", register_body), (token_status, token_body)];
        let mut requests = Vec::new();
        for (status, body) in responses {
            let Ok((mut socket, _)) = listener.accept().await else {
                break;
            };
            // Read one complete request: headers, then the
            // Content-Length body, however TCP segments it.
            let mut buffer = Vec::new();
            let mut chunk = [0_u8; 4096];
            loop {
                let read = socket.read(&mut chunk).await.unwrap_or(0);
                if read == 0 {
                    break;
                }
                buffer.extend_from_slice(&chunk[..read]);
                let text = String::from_utf8_lossy(&buffer);
                if let Some(head_end) = text.find("\r\n\r\n") {
                    let content_length = text[..head_end]
                        .lines()
                        .find_map(|line| {
                            line.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .and_then(|value| value.trim().parse::<usize>().ok())
                        })
                        .unwrap_or(0);
                    if buffer.len() >= head_end + 4 + content_length {
                        break;
                    }
                }
            }
            requests.push(String::from_utf8_lossy(&buffer).to_string());
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
        }
        requests
    });
    (server_url, server)
}

#[tokio::test]
async fn s27d_fresh_pairing_registers_mints_and_persists_the_row_id() {
    let conn = crate::testing::temp_conn();
    seed_terminal(&conn, "terminal-1", "dev-terminal-1");
    let tb = TestBridge::new().with_conn(conn);
    let session = session_for_device("user-staff", "role-staff", "dev-terminal-1");
    let (server_url, server) =
        s27d_pairing_server("200 OK", r#"{"token":{"token":"jwt-1","expires_at":null}}"#).await;

    let resolved = resolve_ack_client_credentials(&tb.ctx(), &session, &server_url)
        .await
        .expect("a fresh pairing resolves");
    assert_eq!(
        resolved,
        Some(("terminal-1".into(), "devsec-fresh".into())),
        "the pairing hands out the registered row id and its secret"
    );

    // Persisted only after the mint succeeded, under the same pair.
    let conn = tb.ctx().lock_global().await;
    let store = Store::new(&conn);
    assert_eq!(
        Settings::get_sync_terminal_id(store.conn()).unwrap(),
        Some("terminal-1".into())
    );
    assert_eq!(
        Settings::get_sync_terminal_secret(store.conn()).unwrap(),
        Some("devsec-fresh".into())
    );
    drop(conn);

    // The wire identity is the ROW id on both legs — the device
    // identity must never reach the server as a terminal id, or the
    // minted claim would key a recipient row that cannot exist.
    let requests = server.await.expect("the scripted server finishes");
    assert_eq!(requests.len(), 2, "register, then mint: {requests:?}");
    assert!(
        requests[0].contains("POST /api/v1/terminals")
            && requests[0].contains(r#""terminal_id":"terminal-1""#)
            && !requests[0].contains("dev-terminal-1"),
        "registration must name the row id, got {}",
        requests[0]
    );
    assert!(
        requests[1].contains("POST /api/v1/tokens")
            && requests[1].contains(r#""client_id":"terminal-1""#)
            && requests[1].contains(r#""client_secret":"devsec-fresh""#),
        "the mint must present the fresh pairing, got {}",
        requests[1]
    );
}

#[tokio::test]
async fn s27d_refused_mint_persists_no_pairing_and_falls_back() {
    // Registration succeeds but the mint refuses: the half-finished
    // pair must NOT be persisted (it would look like a good pairing
    // on the next run) and the caller falls back to the stored key.
    let conn = crate::testing::temp_conn();
    seed_terminal(&conn, "terminal-1", "dev-terminal-1");
    let tb = TestBridge::new().with_conn(conn);
    let session = session_for_device("user-staff", "role-staff", "dev-terminal-1");
    let (server_url, server) =
        s27d_pairing_server("403 Forbidden", r#"{"error":"mint refused"}"#).await;

    let resolved = resolve_ack_client_credentials(&tb.ctx(), &session, &server_url)
        .await
        .expect("a refused mint is an answer, not an error");
    assert_eq!(resolved, None);

    let conn = tb.ctx().lock_global().await;
    let store = Store::new(&conn);
    assert_eq!(
        Settings::get_sync_terminal_id(store.conn()).unwrap(),
        None,
        "a pairing whose mint refused must not be persisted"
    );
    assert_eq!(
        Settings::get_sync_terminal_secret(store.conn()).unwrap(),
        None
    );
    drop(conn);
    let requests = server.await.expect("the scripted server finishes");
    assert_eq!(requests.len(), 2, "the mint really was attempted");
}

#[test]
fn s27d_store_registered_terminals_faults_are_errors_not_empty() {
    // Publishing reads the store db's terminals to mirror them. A
    // store db that exists but cannot be read must fault — an empty
    // list would under-deliver silently — and a poisoned store lock
    // is an Internal fault, not an empty fan-out either.
    let conn = crate::testing::temp_conn();
    let tb = TestBridge::new().with_conn(conn);
    let session = session_for_device("user-manager", "role-manager", "DESKTOP-AUTHOR");
    let ctx = tb.ctx();

    // Control: an existing, readable store db with one bound
    // terminal resolves it with its location binding.
    let store_conn = ctx.db_manager.open_store("store-a").unwrap();
    {
        let db = store_conn.lock().unwrap();
        db.execute_batch(
            "INSERT INTO locations (id, name) VALUES ('loc-1', 'Front');
             INSERT INTO terminals (id, name, device_id, bound_location_id)
             VALUES ('term-store-1', 'Front POS', 'FRONT-POS', 'loc-1');",
        )
        .unwrap();
    }
    let registered = store_registered_terminals(&ctx, &session).expect("readable store db");
    assert_eq!(registered.len(), 1);
    assert_eq!(registered[0].0.id, "term-store-1");
    assert_eq!(registered[0].1.as_deref(), Some("loc-1"));

    // The bound-location read faults: propagate, do not drop the
    // binding and mirror the terminal unbound.
    {
        let db = store_conn.lock().unwrap();
        db.execute_batch(
            "ALTER TABLE terminals RENAME COLUMN bound_location_id TO bound_location_away;",
        )
        .unwrap();
    }
    let fault = store_registered_terminals(&ctx, &session);
    assert!(
        matches!(
            &fault,
            Err(BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Db,
                ..
            })
        ),
        "an unreadable bound location must fault, got {fault:?}"
    );

    // A poisoned store lock is Internal, naming the lock.
    let poisoner = std::thread::spawn(move || {
        let _guard = store_conn.lock().unwrap();
        panic!("scripted store db lock poison");
    });
    assert!(poisoner.join().is_err());
    let fault = store_registered_terminals(&ctx, &session);
    assert!(
        matches!(&fault, Err(BridgeError::Internal(msg)) if msg.contains("store db lock")),
        "a poisoned store lock must fault as Internal, got {fault:?}"
    );
}

// ── Slice 34d: registration answers without a full pairing ─────────

#[test]
fn s34d_registration_credentials_require_ok_and_both_fields() {
    // The pairing is only usable whole: a refused registration, or an
    // ok answer missing either half, must fall back rather than mint
    // a token bound to half a credential.
    let answer = |ok: bool, terminal_id: Option<&str>, secret: Option<&str>| {
        sync_client::TerminalRegistrationResult {
            ok,
            terminal_id: terminal_id.map(str::to_string),
            device_secret: secret.map(str::to_string),
            status: "scripted".into(),
        }
    };
    assert_eq!(
        registration_credentials(answer(true, Some("terminal-1"), Some("devsec-1"))),
        Some(("terminal-1".into(), "devsec-1".into())),
        "an ok answer with both fields is the pairing, in order"
    );
    assert_eq!(
        registration_credentials(answer(true, Some("terminal-1"), None)),
        None,
        "ok without a secret is not a pairing"
    );
    assert_eq!(
        registration_credentials(answer(true, None, Some("devsec-1"))),
        None,
        "ok without a terminal id is not a pairing"
    );
    assert_eq!(
        registration_credentials(answer(true, None, None)),
        None,
        "ok with neither field is not a pairing"
    );
    assert_eq!(
        registration_credentials(answer(false, Some("terminal-1"), Some("devsec-1"))),
        None,
        "a refused registration hands out nothing, fields or not"
    );
}

// ── live-roster gate: session-only memo doors ──────────────────────

/// Consumption (`list_active`, `acknowledge`) names no permission and
/// the stop author short-circuit names none either, while
/// `resolve_session` revalidation is windowed and skips a token's
/// first resolve. A trashed-but-active or deactivated holder could
/// therefore read memos, ack them, and stop their own (or, holding
/// `memo:stop`, anyone's) on first use. Every one of those doors must
/// refuse `InvalidSession` directly, persist nothing, and admit the
/// same holders once restored live. Dead phases run first with fresh
/// tokens so first-resolve revalidation cannot mask a missing gate.
#[tokio::test]
async fn memo_session_only_doors_refuse_trashed_and_deactivated_holders() {
    let conn = crate::testing::temp_conn();
    seed_user(&conn, "user-manager", "role-manager");
    seed_user(&conn, "user-admin", "role-admin");
    seed_terminal(&conn, "term-uuid-1", "RESTAURANT-POS");
    let memo_id = seed_published_memo(&conn);
    let tb = TestBridge::new().with_conn(conn);
    let ctx = tb.ctx();

    for (phase, update) in [
        (
            "trashed",
            "UPDATE users SET deleted_at = '2026-12-29T00:00:00.000Z', is_active = 1",
        ),
        (
            "deactivated",
            "UPDATE users SET deleted_at = NULL, is_active = 0",
        ),
    ] {
        {
            let global = ctx.lock_global().await;
            global.execute(update, []).unwrap();
        }
        tb.sessions().write().unwrap().insert(
            format!("author-{phase}"),
            session_for_device("user-manager", "role-manager", "RESTAURANT-POS"),
        );
        tb.sessions().write().unwrap().insert(
            format!("admin-{phase}"),
            session_for_device("user-admin", "role-admin", "RESTAURANT-POS"),
        );
        let author = format!("author-{phase}");
        let admin = format!("admin-{phase}");
        assert!(
            matches!(
                list_active_memos_scoped(&ctx, &author).await,
                Err(BridgeError::InvalidSession)
            ),
            "{phase} holder must not list memos"
        );
        assert!(
            matches!(
                acknowledge_memo_scoped(&ctx, &author, &memo_id).await,
                Err(BridgeError::InvalidSession)
            ),
            "{phase} holder must not ack a memo"
        );
        assert!(
            matches!(
                stop_memo_scoped(&ctx, &author, &memo_id).await,
                Err(BridgeError::InvalidSession)
            ),
            "{phase} author must not stop their own memo"
        );
        assert!(
            matches!(
                stop_memo_scoped(&ctx, &admin, &memo_id).await,
                Err(BridgeError::InvalidSession)
            ),
            "{phase} memo:stop holder must not stop a memo"
        );
        let global = ctx.lock_global().await;
        let (status, delivery): (String, String) = global
            .query_row(
                "SELECT m.status, r.delivery_status FROM memos m \
                 JOIN memo_recipients r ON r.memo_id = m.id \
                 WHERE m.id = ?1 AND r.terminal_id = 'term-uuid-1'",
                [&memo_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(
            (status.as_str(), delivery.as_str()),
            ("published", "pending"),
            "{phase} refusals must persist nothing"
        );
    }

    // Live control: the same author lists, acks and stops.
    {
        let global = ctx.lock_global().await;
        global
            .execute("UPDATE users SET deleted_at = NULL, is_active = 1", [])
            .unwrap();
    }
    tb.sessions().write().unwrap().insert(
        "author-live".into(),
        session_for_device("user-manager", "role-manager", "RESTAURANT-POS"),
    );
    let listed = list_active_memos_scoped(&ctx, "author-live")
        .await
        .expect("live holder lists");
    assert_eq!(listed.memos.len(), 1);
    assert_eq!(listed.memos[0].memo.id, memo_id);
    acknowledge_memo_scoped(&ctx, "author-live", &memo_id)
        .await
        .expect("live holder acks");
    let stopped = stop_memo_scoped(&ctx, "author-live", &memo_id)
        .await
        .expect("live author stops");
    assert_eq!(stopped.status, "stopped");
}
