use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::picker;
use crate::testing::TestBridge;
use crate::testing::seeded_row_reaches_a_paid_tier;
use crate::testing::{assert_refused_by_the_seeded_row, seeded_row_loads};

/// No bridge module may derive a credential timestamp from a DEFAULTED clock.
///
/// `.duration_since(UNIX_EPOCH).unwrap_or_default()` supplies `0` on an unreadable
/// clock, and `0` is the one value that must never be assumed here: a picker-ticket
/// expiry compared against it is never in the past (so an EXPIRED ticket verifies),
/// and an expiry computed from it lands in 1970 (so a fresh ticket is born expired).
///
/// This exists because the fix DID stop at a module boundary. `now_unix_secs` was
/// private to `auth`, so the round-171 repair converted its three local callers and
/// left five elsewhere: two picker-ticket verifies in `workspaces.rs`, a ticket mint
/// in `staff.rs`, a ticket refresh back in `auth.rs`, and the STAFF-06 timing mask in
/// `auth/session.rs`. That is the ADR-49 duplicate problem in miniature, and it is
/// why the helper is now `pub(crate)` and why this test sweeps the WHOLE crate rather
/// than the modules someone remembered.
///
/// Whitespace-insensitive, because the formatter reflows the call chain onto separate
/// lines and a literal search then silently matches nothing (measured on the tablet
/// twin, where the first version of this assertion passed WITH the defect restored).
#[test]
fn no_bridge_module_timestamps_a_credential_from_a_defaulted_clock() {
    let sources = [
        ("auth.rs", include_str!("auth.rs")),
        ("auth/session.rs", include_str!("auth/session.rs")),
        ("workspaces.rs", include_str!("workspaces.rs")),
        ("staff.rs", include_str!("staff.rs")),
        ("picker.rs", include_str!("picker.rs")),
    ];

    for (name, source) in sources {
        let compact: String = source.split_whitespace().collect();
        assert!(
            !compact.contains("duration_since(UNIX_EPOCH).unwrap_or_default()")
                && !compact.contains("duration_since(std::time::UNIX_EPOCH).unwrap_or_default()"),
            "{name} derives a timestamp from a defaulted clock; call crate::auth::now_unix_secs instead"
        );
    }
}

/// No bridge module may answer a failed LEDGER read with the wall clock.
///
/// `compute_max_ledger_timestamp` exists so subscription time comes from the database
/// ledger rather than the OS clock, and it propagates its read errors ON PURPOSE — see
/// its doc at `crates/kasirmu-core/src/subscription.rs:305-312`: answering a failed read
/// with `Utc::now()` makes "the guard compare the OS clock against itself and pass",
/// which is the rollback bypass MSL-32 closed. Every core caller fails CLOSED on that
/// error (`is_within_grace_period_for_connection` -> `false`, `effective_tier_for_connection`
/// -> `Free`, `:390` and `:671`).
///
/// `auth.rs`'s pre-expiry window (ADR #58 §2.3) undid that at the outermost caller: on
/// `Err(_)` it substituted `chrono::Utc::now()`, so a tenant with a rolled-back OS clock
/// never entered the window and the re-auth verdict never reached the device. It now
/// skips the window and warns, which is the conservative direction and removes no lock —
/// §2.3 only makes the status REFRESH happen, while the two checks that refuse a session
/// (§2.4a.2's cached device verdict, §2.5's tenant revocation) sit outside it.
///
/// SCOPE, stated honestly: this is a SOURCE assertion because the arm cannot be reached
/// from a test. Reaching §2.3 needs a PAID, non-expired tenant, and a paid tier cannot be
/// minted by a test — the schema-seeded row is `free` and any paid `tier_key` falls
/// through to RSA verification against the release public key (`testing.rs:251`, and
/// `seeded_row_reaches_a_paid_tier` documents the two routes that can). So this pins the
/// shape that must not return, rather than claiming coverage of the branch.
///
/// Whitespace-insensitive for the formatter-reflow reason recorded on the sweeps above.
#[test]
fn no_bridge_module_answers_an_unreadable_ledger_with_the_wall_clock() {
    let source = include_str!("auth.rs");
    let compact: String = source.split_whitespace().collect();

    assert!(
        !compact.contains("compute_max_ledger_timestamp(&db){Ok(ts)=>chrono::DateTime::parse_from_rfc3339(&ts).map(|dt|dt.with_timezone(&chrono::Utc)).unwrap_or_else(|_|chrono::Utc::now()),Err(_)=>chrono::Utc::now(),}"),
        "the pre-expiry window must not fall back to the wall clock when the ledger is unreadable"
    );
    // The positive half: the two arms must still be present and must skip, so this
    // cannot be satisfied by deleting the window entirely.
    assert!(
        compact.contains("ledgerclockunreadable;skippingthepre-expiryre-authwindow")
            && compact.contains("ledgertimestampisunparseable;skippingthepre-expiryre-authwindow"),
        "both unreadable-ledger arms must still skip the window and say so"
    );
}

/// The timing mask's TWO copies must both degrade to a non-constant seed.
///
/// WHY THIS EXISTS. `auth/session.rs` carries the STAFF-06 timing mask and its own
/// comment names the copy in `apps/mobile-tauri/src/commands/auth.rs` as a twin that
/// "must stay in step" (ADR-49 duplicates). Nothing asserted that. MEASURED: replacing
/// the tablet's per-attempt fallback with a bare `return 12345;` — the exact thing the
/// shared comment says "would defeat the mask, which is this line's whole purpose" —
/// left the whole `kasirmu-mobile` suite GREEN at 720 passed. So one half of a
/// documented invariant could regress in silence.
///
/// WHAT IT ASSERTS, and why not a text comparison. The two copies already differ in
/// their COMMENT WORDING, so pinning their source text would be brittle and would fail
/// on a harmless reflow — the mistake the guards above record being fixed twice. What
/// must hold is the INVARIANT: each copy seeds its fallback from a process-local
/// counter that changes per attempt, never a constant. That is checked structurally:
/// each file must contain the fallback counter and must NOT contain an arm that yields
/// a literal, which is what a "simplification" to a constant looks like.
///
/// A SOURCE assertion, deliberately. The fallback arm needs a system clock set BEFORE
/// the UNIX epoch, which no test can arrange in-process, so the branch is unreachable —
/// the honest scope is the shape, not the behaviour. Same reasoning as the ledger guard
/// above, and stated for the same reason.
///
/// Whitespace-insensitive, per the formatter-reflow note on this file's other sweeps.
#[test]
fn timing_mask_degrades_to_a_non_constant_seed() {
    // Mobile auth deletion slices 0-5 removed the tablet twin; the bridge
    // copy is now the single implementation both shells delegate to.
    let copies = [("auth/session.rs", include_str!("auth/session.rs"))];

    for (name, source) in copies {
        let compact: String = source.split_whitespace().collect();

        // The mask itself must be present, or this assertion is vacuous for that copy.
        assert!(
            compact.contains("|d|d.subsec_nanos()"),
            "{name} no longer computes the STAFF-06 timing mask from subsec_nanos; if the mask \
             moved, move this assertion with it rather than deleting it"
        );

        // The fallback must seed from the advancing counter.
        assert!(
            compact.contains("staticFALLBACK_SEQ:AtomicU32") && compact.contains("fetch_add("),
            "{name} lost the per-attempt counter fallback. A CONSTANT seed would defeat the \
             mask, which is the whole reason this fallback exists"
        );

        // And the arm must not RETURN anything directly. Checked as "no return statement
        // inside the arm" rather than against a guessed literal, because my first version
        // matched `|_|{return` and a mutation that put the return AFTER the warn --
        // `|_|{tracing::warn!(...);return12345;` -- walked straight past it. Asserting the
        // ABSENCE of the construct is what makes this robust to where the statement sits.
        let arm_start = compact
            .find(".map_or_else(|_|{")
            .unwrap_or_else(|| panic!("{name} has no .map_or_else(|_|{{ ... }}) clock arm"));
        // TAKE A FIXED WINDOW, not "up to the first `);`" — my first attempt searched for
        // the arm's close and stopped at the `);` that ends the `tracing::warn!` INSIDE
        // it, truncating the slice before the injected `return`. A fixed window past the
        // warn is enough to see every statement this arm is allowed to contain, and it
        // cannot be fooled by an early close.
        let arm_rest = &compact[arm_start..];
        let arm = &arm_rest[..arm_rest.len().min(360)];
        assert!(
            !arm.contains("return"),
            "{name} RETURNS from the clock fallback arm. The arm must produce a value whose \
             seed still differs per attempt; a return hands back whatever the statement \
             computed, and the shared comment records that a CONSTANT here defeats the mask. \
             Arm was: {arm}"
        );
    }
}

/// No bridge module may resolve a deduction location through a DEFAULTED fallback.
///
/// `resolve_primary_location` already returns tier 4 (the canonical default) for a
/// workspace with genuinely no binding — that is its documented fall-through. So an
/// `.unwrap_or_else(|_| get_default_location_id())` at a call site can only ever catch
/// a READ FAILURE, and it makes that failure indistinguishable from "unbound": the
/// sale then deducts stock from the canonical default location while reporting success.
///
/// This exists for the same reason as the clock sweep above, and it earned its place
/// the hard way: the claim that every caller propagated was made from INSPECTION and
/// was WRONG twice in one round. `pos/cart.rs` propagated in the `Some` arm of a match
/// and swallowed in the `None` arm beside it — a split WITHIN one match, where the two
/// arms differ only in where the instance id comes from — and the swallow was on the
/// `None` arm, which is the one real deployments take. `pos/checkout.rs` swallowed on
/// the explicit-stock-locations branch. Reading the `resolve_primary_location(` line
/// showed a `?` in both cases; only reading the whole expression showed the rest.
///
/// `pos/cart.rs` and `pos/checkout.rs` are the only bridge files that call the resolver
/// (verified by grep over the crate), and both are swept below. Whitespace-insensitive
/// for the formatter-reflow reason recorded above.
#[test]
fn no_bridge_module_defaults_a_deduction_location() {
    let sources = [
        ("pos/cart.rs", include_str!("pos/cart.rs")),
        ("pos/checkout.rs", include_str!("pos/checkout.rs")),
    ];

    for (name, source) in sources {
        let compact: String = source.split_whitespace().collect();
        assert!(
            !compact.contains("resolve_primary_location(..None,)||get_default_location_id()")
                && !compact.contains("get_default_location_id()),"),
            "{name} defaults a deduction location on a failed resolve; propagate the error"
        );
        // The precise shape guarded, stated separately so a reformat cannot hollow the
        // assertion above out: a `?` immediately closing the resolver call.
        assert!(
            !compact.contains(")||get_default_location_id()"),
            "{name} still carries a defaulted-location fallback"
        );
    }
}

// The release leg for a command this file drives through the subscription gate.
//-- The release leg for these sessions lives in crate::testing (RULE at assert_refused_by_the_seeded_row) --

/// The picker-ticket HMAC key the desktop's AppState::for_test_with_conn seeds
/// (apps/desktop-tauri/src/state.rs:826), so tickets minted and verified here
/// round-trip against the very secret the shell carried before the relocation.
const TEST_PICKER_SECRET: &[u8] = b"test-picker-ticket-secret";

/// A headless bridge over a caller-supplied global identity DB - the TestBridge
/// stand-in for the desktop's mocked AppState.
fn test_app(conn: rusqlite::Connection) -> TestBridge {
    TestBridge::new()
        .with_conn(conn)
        .with_picker_ticket_secret(TEST_PICKER_SECRET.to_vec())
}

/// Test helper: sign a picker ticket for the given user using the test secret.
fn test_picker_ticket(user_id: &str) -> String {
    let secret = b"test-picker-ticket-secret";
    let expiry = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
        + 300; // 5 min from now
    picker::sign_picker_ticket(secret, user_id, expiry)
}

// ── StaffLoginArgs ──────────────────────────────────────────────────

#[test]
fn staff_login_args_deserialize() {
    let json = r##"{"username":"jdoe","pin":"1234"}"##;
    let args: StaffLoginArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.username, "jdoe");
    assert_eq!(args.pin, "1234");
}

#[test]
fn staff_login_args_debug() {
    let args = StaffLoginArgs {
        username: "u".into(),
        pin: "0000".into(),
        device_id: Some("term-1".into()),
    };
    let d = format!("{args:?}");
    assert!(d.contains('u'));
}

#[test]
fn staff_login_args_device_id_defaults_none() {
    // `device_id` is optional — legacy JSON without it must deserialize.
    let json = r##"{"username":"jdoe","pin":"1234"}"##;
    let args: StaffLoginArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.device_id, None);
}

#[test]
fn staff_login_args_device_id_deserializes() {
    let json = r##"{"username":"jdoe","pin":"1234","device_id":"term-7"}"##;
    let args: StaffLoginArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.device_id.as_deref(), Some("term-7"));
}

// ── StaffLoginArgs edge cases ────────────────────────────────────────

#[test]
fn staff_login_args_whitespace_username() {
    let json = r##"{"username":"   ","pin":"1234"}"##;
    let args: StaffLoginArgs = serde_json::from_str(json).unwrap();
    // After trimming in staff_login, this becomes empty
    assert_eq!(args.username, "   ");
    assert_eq!(args.pin, "1234");
}

#[test]
fn staff_login_args_empty_pin() {
    let json = r##"{"username":"jdoe","pin":""}"##;
    let args: StaffLoginArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.username, "jdoe");
    assert_eq!(args.pin, "");
}

#[test]
fn staff_login_args_long_pin() {
    let json = r##"{"username":"jdoe","pin":"12345678901234567890"}"##;
    let args: StaffLoginArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.pin.len(), 20);
}

// ── StaffLoginResult ────────────────────────────────────────────────

#[test]
fn staff_login_result_serialize() {
    let session = LoginSession {
        user_id: "u1".into(),
        display_name: "John".into(),
        role_name: "Manager".into(),
        role_id: "r1".into(),
        permissions: vec!["analytics:view".into()],
    };
    let result = StaffLoginResult {
        session,
        picker_ticket: String::default(),
        device_id: "dev-serialize".into(),
    };
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["session"]["user_id"], "u1");
    assert_eq!(json["session"]["role_name"], "Manager");
    assert_eq!(
        json["device_id"], "dev-serialize",
        "the issued device id must reach the client"
    );
}

#[test]
fn staff_login_result_debug() {
    let session = LoginSession {
        user_id: "u2".into(),
        display_name: "Alice".into(),
        role_name: "Cashier".into(),
        role_id: "r2".into(),
        permissions: vec![],
    };
    let result = StaffLoginResult {
        session,
        picker_ticket: String::default(),
        device_id: "dev-debug".into(),
    };
    let d = format!("{result:?}");
    assert!(d.contains("Alice"));
}

// ── Error mapping edge cases ────────────────────────────────────────

#[test]
fn staff_login_result_empty_display_name() {
    let session = LoginSession {
        user_id: "u3".into(),
        display_name: "".into(),
        role_name: "Cashier".into(),
        role_id: "r3".into(),
        permissions: vec![],
    };
    let result = StaffLoginResult {
        session,
        picker_ticket: String::default(),
        device_id: "dev-empty".into(),
    };
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["session"]["display_name"], "");
}

#[test]
fn staff_login_result_null_role_id() {
    let session = LoginSession {
        user_id: "u4".into(),
        display_name: "Bob".into(),
        role_name: "".into(),
        role_id: "".into(),
        permissions: vec![],
    };
    let result = StaffLoginResult {
        session,
        picker_ticket: String::default(),
        device_id: "dev-nullrole".into(),
    };
    let json = serde_json::to_value(&result).unwrap();
    assert_eq!(json["session"]["role_name"], "");
    assert_eq!(json["session"]["role_id"], "");
}

// ── Session-mint authorization gate (audit-open-findings residual) ───────────
//
// TDD red: `create_session` must fail closed when the caller claims an
// identity it has not authenticated — unknown user, or a role_id that
// does not match the user's actual database role. Previously the gate
// (kasirmu_core `Store::verify_instance_access`) trusted the claimed role
// and never resolved the user, so a caller who knew an owner's user id
// could mint a session as that owner and inherit every permission.

/// Seed the built-in roles plus one owner user in the GLOBAL identity DB.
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

#[tokio::test]
async fn staff_login_mints_verifiable_picker_ticket() {
    // audit-open-findings: the picker ticket returned by a successful login must
    // verify against the process secret and bind the authenticated user.
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    let hash = kasirmu_core::auth::hash_pin("1234").unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', ?1, 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [hash],
    )
    .unwrap();
    let app = test_app(conn);

    let result = staff_login(
        &app.ctx(),
        &StaffLoginArgs {
            username: "owner".into(),
            pin: "1234".into(),
            device_id: None,
        },
    )
    .await
    .unwrap();

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    assert_eq!(
        picker::verify_picker_ticket(TEST_PICKER_SECRET, &result.picker_ticket, now).as_deref(),
        Some("user-owner"),
        "login must mint a ticket bound to the authenticated user"
    );
}

#[tokio::test]
async fn staff_login_returns_granted_permission_keys() {
    // The session carries the role's granted keys verbatim so UI gates
    // can mirror the backend registry. Owner's preset grants the global
    // `"*"` wildcard — the DTO must surface it as-is.
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    let hash = kasirmu_core::auth::hash_pin("1234").unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', ?1, 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [hash],
    )
    .unwrap();
    let app = test_app(conn);

    let result = staff_login(
        &app.ctx(),
        &StaffLoginArgs {
            username: "owner".into(),
            pin: "1234".into(),
            device_id: None,
        },
    )
    .await
    .unwrap();

    assert_eq!(
        result.session.permissions,
        vec!["*".to_string()],
        "owner login must carry the role's granted keys (global wildcard)"
    );
}

#[tokio::test]
async fn staff_login_with_a_trashed_role_carries_no_permissions() {
    // A trashed role grants nothing: the holder still authenticates
    // (the account is live and the PIN correct), but the session must
    // not carry the trashed role's keys for UI gates to mirror.
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    let hash = kasirmu_core::auth::hash_pin("1234").unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', ?1, 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [hash],
    )
    .unwrap();
    conn.execute(
        "UPDATE roles SET deleted_at = '2026-08-01T00:00:00.000Z' WHERE id = 'role-owner'",
        [],
    )
    .unwrap();
    let app = test_app(conn);
    let result = staff_login(
        &app.ctx(),
        &StaffLoginArgs {
            username: "owner".into(),
            pin: "1234".into(),
            device_id: None,
        },
    )
    .await
    .unwrap();
    assert!(
        result.session.permissions.is_empty(),
        "trashed role must carry no keys, got {:?}",
        result.session.permissions
    );
}

#[tokio::test]
async fn create_session_rejects_forged_role_id() {
    // A staff user whose REAL role is role-staff claims role-owner.
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-cashier', 'cashier', 'hash', 'Cashier', 'role-staff', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let app = test_app(conn);

    let result = create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: "user-cashier".into(),
            role_id: "role-owner".into(), // forged
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket("user-cashier"),
            org_id: None,
        },
    )
    .await;
    assert!(
        matches!(result, Err(BridgeError::Invalid(_))),
        "forged role must not mint a session"
    );
    assert_eq!(
        app.sessions().read().unwrap().len(),
        0,
        "no session token may be created for a forged role"
    );
}

/// MEASURED 2026-10-08: the DESKTOP has the same gap the tablet had.
/// `locations::create_location_profile` calls `db_manager.create_store_db`
/// (`locations.rs:290`) — "file-only, zero rows" by its own comment — and the
/// bridge's `create_session` never replicated the session user into the store
/// DB, so the first scoped command on a freshly created store would answer
/// `PermissionDenied("user not found")` exactly as the tablet did.
#[tokio::test]
async fn create_session_replicates_the_user_into_the_store_db() {
    // `temp_conn()` is already provisioned (it seeds the baseline itself).
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let app = test_app(conn);

    let result = create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: "user-owner".into(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket("user-owner"),
            org_id: None,
        },
    )
    .await
    .expect("owner session must mint");
    let _ = result;

    // The invariant: the store DB authorizes the session user afterwards.
    let ctx = app.ctx();
    let conn_arc = ctx
        .db_manager
        .open_store("default")
        .expect("store db opens");
    let guard = conn_arc.lock().expect("store db lock");
    let store = Store::new(&guard);
    store
        .require_permission("user-owner", kasirmu_core::permissions::SETTINGS_READ)
        .expect("the session user must be authorized in the store DB after mint");
}

#[tokio::test]
async fn create_session_rejects_unknown_user() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = test_app(conn);

    let result = create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: "ghost-user".into(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket("ghost-user"),
            org_id: None,
        },
    )
    .await;
    assert!(
        matches!(result, Err(BridgeError::Invalid(_))),
        "unknown user must not be able to open a session"
    );
    assert_eq!(app.sessions().read().unwrap().len(), 0);
}

#[tokio::test]
async fn create_session_allows_real_owner() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = test_app(conn);

    let settled = create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: "user-owner".into(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket("user-owner"),
            org_id: None,
        },
    )
    .await;
    // Broken-seed fallback, not a profile fork: since 19-09-26 the seeded Free
    // row verifies in BOTH profiles, so the session below is minted in both and
    // this arm is reached only when the row exists but does not verify. See
    // `seeded_row_loads`.
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&app, settled, "free").await;
        return;
    }
    let result = settled.unwrap();
    assert_eq!(result.context.role_id, "role-owner");
    assert_eq!(result.context.user_id, "user-owner");
    assert_eq!(app.sessions().read().unwrap().len(), 1);
}

/// Mint attempt for the seeded owner after one roster mutation.
async fn create_session_after_owner_update(
    update: &str,
) -> (TestBridge, Result<CreateSessionResult, BridgeError>) {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    conn.execute(update, []).unwrap();
    let app = test_app(conn);
    let result = create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: "user-owner".into(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket("user-owner"),
            org_id: None,
        },
    )
    .await;
    (app, result)
}

#[tokio::test]
async fn create_session_refuses_trashed_but_active_ticket_holder() {
    // Trashing sets deleted_at but leaves is_active = 1, and get_user
    // never selects deleted_at, so verify_instance_access passed and a
    // still-valid picker ticket minted a usable session (replication
    // copied the row into the store DB first). The mint door itself
    // must judge the live roster row.
    let (app, result) = create_session_after_owner_update(
        "UPDATE users SET deleted_at = '2026-07-31T01:00:00.000Z' WHERE id = 'user-owner'",
    )
    .await;
    assert!(
        matches!(result, Err(BridgeError::Invalid(_))),
        "trashed-but-active ticket holder must not mint, got {result:?}"
    );
    assert_eq!(app.sessions().read().unwrap().len(), 0);
    let ctx = app.ctx();
    let conn_arc = ctx
        .db_manager
        .open_store("default")
        .expect("store db opens");
    let guard = conn_arc.lock().expect("store db lock");
    let replicated: i64 = guard
        .query_row(
            "SELECT COUNT(*) FROM users WHERE id = 'user-owner'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(replicated, 0, "no replication row may land in the store DB");
}

#[tokio::test]
async fn create_session_refuses_deactivated_ticket_holder() {
    let (app, result) =
        create_session_after_owner_update("UPDATE users SET is_active = 0 WHERE id = 'user-owner'")
            .await;
    assert!(
        matches!(result, Err(BridgeError::Invalid(_))),
        "deactivated ticket holder must not mint, got {result:?}"
    );
    assert_eq!(app.sessions().read().unwrap().len(), 0);
}

// ── Session scope derivation (Wave5 IPC residuals) ──────────────────
//
// type_key and terminal_id arrive as caller arguments, but neither is
// the caller's to choose: type_key is a property of the workspace
// instance row (claiming an entitled type for an unentitled instance
// walked straight past the ADR #5 tier gate), and terminal_id is the
// device identity the shell resolved, optionally pinned to a store /
// instance by the terminal binding. Mismatched claims must refuse.

fn owner_session_args(instance_id: &str, type_key: &str, terminal_id: &str) -> CreateSessionArgs {
    CreateSessionArgs {
        user_id: "user-owner".into(),
        role_id: "role-owner".into(),
        store_id: "default".into(),
        instance_id: instance_id.into(),
        type_key: type_key.into(),
        terminal_id: terminal_id.into(),
        picker_ticket: test_picker_ticket("user-owner"),
        org_id: None,
    }
}

#[tokio::test]
async fn create_session_refuses_a_forged_type_key_for_an_unentitled_instance() {
    // The instance row says kds (Free tier: not entitled); the caller
    // claims store-pos. Before derivation, the tier gate judged the
    // CLAIM and minted a kds session on a Free tenant.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = test_app(conn);

    let result = create_session(
        &app.ctx(),
        &owner_session_args("default-kds", "store-pos", "terminal-1"),
    )
    .await;
    assert!(
        matches!(result, Err(BridgeError::Invalid(_))),
        "a type_key that disagrees with the instance row must not mint, got {result:?}"
    );
    assert_eq!(app.sessions().read().unwrap().len(), 0);
}

#[tokio::test]
async fn create_session_refuses_a_mismatched_type_key_on_an_entitled_instance() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = test_app(conn);

    let result = create_session(
        &app.ctx(),
        &owner_session_args("default-restaurant-pos", "admin", "terminal-1"),
    )
    .await;
    assert!(
        matches!(result, Err(BridgeError::Invalid(_))),
        "the session type must come from the instance row, not the caller, got {result:?}"
    );
    assert_eq!(app.sessions().read().unwrap().len(), 0);
}

#[tokio::test]
async fn create_session_refuses_a_terminal_bound_to_another_instance() {
    // The claimed device is a registered terminal pinned by its binding
    // to the store-pos instance; opening a restaurant-pos session under
    // that identity is a forged terminal claim.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    conn.execute(
        "INSERT INTO terminals (id, name, device_id, bound_location_id, bound_instance_id, binding_signature)
         VALUES ('term-bound', 'Bound', 'dev-bound', 'default', 'default-store-pos', 'sig')",
        [],
    )
    .unwrap();
    let app = test_app(conn);

    let result = create_session(
        &app.ctx(),
        &owner_session_args("default-restaurant-pos", "restaurant-pos", "dev-bound"),
    )
    .await;
    assert!(
        matches!(result, Err(BridgeError::Invalid(_))),
        "a terminal bound elsewhere must not mint here, got {result:?}"
    );
    assert_eq!(app.sessions().read().unwrap().len(), 0);
}

#[tokio::test]
async fn create_session_refuses_a_terminal_the_shell_did_not_resolve() {
    // The shell resolved this device's identity into the bridge context
    // (mobile get_device_id cache / desktop multi-terminal registration);
    // a caller naming a different terminal is forging the attribution
    // every sale and audit row will carry.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = test_app(conn).with_terminal_id("device-real");

    let result = create_session(
        &app.ctx(),
        &owner_session_args("default-restaurant-pos", "restaurant-pos", "device-forged"),
    )
    .await;
    assert!(
        matches!(result, Err(BridgeError::Invalid(_))),
        "a terminal_id the shell did not resolve must not mint, got {result:?}"
    );
    assert_eq!(app.sessions().read().unwrap().len(), 0);
}

#[tokio::test]
async fn create_session_derives_type_and_canonical_terminal_from_the_rows() {
    // Claiming the DEVICE id of a registered, correctly bound terminal
    // mints a session carrying the terminal ROW id and the instance
    // row's type_key — the derived values, not the caller's spellings.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    conn.execute(
        "INSERT INTO terminals (id, name, device_id, bound_location_id, bound_instance_id, binding_signature)
         VALUES ('term-registered', 'Registered', 'dev-registered', 'default', 'default-restaurant-pos', 'sig')",
        [],
    )
    .unwrap();
    let app = test_app(conn);

    let settled = create_session(
        &app.ctx(),
        &owner_session_args("default-restaurant-pos", "restaurant-pos", "dev-registered"),
    )
    .await;
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&app, settled, "free").await;
        return;
    }
    let result = settled.unwrap();
    assert_eq!(result.context.type_key, "restaurant-pos");
    assert_eq!(
        result.context.terminal_id, "term-registered",
        "the session must carry the terminal row id, not the claimed device id"
    );
}

#[tokio::test]
async fn create_session_denies_tier_disallowed_workspace_type() {
    // ADR #5: the tenant subscription gates which workspace types a
    // session may open. The default tenant is on the Free tier, which
    // allows only store-pos / restaurant-pos / admin — `kds` is NOT
    // entitled. Even though the owner role can access the kds instance
    // (verify_instance_access), opening a session into it must fail
    // closed: a downgraded tenant must not keep working in workspace
    // types their subscription no longer covers.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = test_app(conn);

    let result = create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: "user-owner".into(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-kds".into(),
            type_key: "kds".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket("user-owner"),
            org_id: None,
        },
    )
    .await;

    let err = result.expect_err("Free tier must not open a kds session");
    // Broken-seed fallback, not a profile fork: since 19-09-26 the seeded Free
    // row verifies in BOTH profiles, so the tier gate is what refuses below in
    // both - the propagated Core arm this arm asserts is reached only when the
    // row exists but does not verify. The match below runs in both profiles.
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&app, Err::<(), BridgeError>(err), "free").await;
        return;
    }
    match err {
        BridgeError::Invalid(msg) => {
            assert!(
                msg.contains("not entitled") || msg.contains("subscription"),
                "error must name the tier gate, got: {msg}"
            );
        }
        other => panic!("expected BridgeError::Invalid, got {other:?}"),
    }
}

#[tokio::test]
async fn create_session_denies_a_revoked_device() {
    // ADR #58 §2.4a.2: a device a tenant admin revoked must not open a
    // session. The verdict is the cached server answer in
    // `keys::DEVICE_REVOKED`, written only by `check_license_status` from a
    // server response.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    kasirmu_core::Settings::set(&conn, platform_core::settings::keys::DEVICE_REVOKED, "true")
        .expect("seed the cached revocation verdict");
    let app = test_app(conn);

    let result = create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: "user-owner".into(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-store-pos".into(),
            type_key: "store-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket("user-owner"),
            org_id: None,
        },
    )
    .await;

    match result.expect_err("a revoked device must not open a session") {
        BridgeError::Invalid(msg) => assert!(
            msg.contains("revoked"),
            "error must name the revocation, got: {msg}"
        ),
        other => panic!("expected BridgeError::Invalid, got {other:?}"),
    }
}

// ── ADR #58 §2.5: the tenant-level lock ─────────────────────────────

/// Mark the tenant's subscription `revoked` server-side.
///
/// The row's signature covers `signed_payload` only, never `status`, so
/// rewriting this column keeps the row loadable and changes only the lifecycle
/// state — which is what makes these tests about the GATE rather than about
/// signature verification.
fn set_subscription_status(conn: &rusqlite::Connection, status: &str) {
    conn.execute(
        "UPDATE tenant_subscription SET status = ?1 WHERE tenant_id = 'default'",
        [status],
    )
    .unwrap();
}

#[tokio::test]
async fn create_session_denies_a_revoked_tenant() {
    // ADR #58 §2.5: "Locked" means no session, therefore no app. This is the
    // tenant-level arm and it is deliberately separate from §2.4a.2's
    // per-device check: revoking ONE tablet must not end a multi-terminal
    // business, and revoking the TENANT must end all of them.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    set_subscription_status(&conn, "revoked");
    let app = test_app(conn);

    let result = create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: "user-owner".into(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-store-pos".into(),
            type_key: "store-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket("user-owner"),
            org_id: None,
        },
    )
    .await;

    match result.expect_err("a revoked tenant must not open a session") {
        BridgeError::Invalid(msg) => assert!(
            msg.contains("revoked"),
            "error must name the revocation, got: {msg}"
        ),
        other => panic!("expected BridgeError::Invalid, got {other:?}"),
    }
}

#[tokio::test]
async fn create_session_allows_a_canceled_tenant() {
    // The counterpart, and the reason §2.1 split the arm: a CANCELED tenant
    // keeps trading on the degraded (Free) tier. If revocation and cancellation
    // shared a state, either a ban would be escapable by not paying or a
    // lapsed customer would be locked out — both wrong, and this test is what
    // stops the two from being re-merged by a later refactor.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    set_subscription_status(&conn, "canceled");
    let app = test_app(conn);

    create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: "user-owner".into(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-store-pos".into(),
            type_key: "store-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket("user-owner"),
            org_id: None,
        },
    )
    .await
    .expect("a canceled tenant must still be able to sell");
}

#[tokio::test]
async fn create_session_outside_pre_expiry_window_operates_locally() {
    // ADR #58 §2.3: Outside the 3-day window, a paid tenant operates locally on its
    // stored signature without requiring an online check. The tier is
    // PAID on purpose: on the seeded Free row this case never evaluated
    // the window at all (slice 21a).
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    set_tier(&conn, "premium");
    // 30 days in the future (well outside the 3-day window)
    let future_expiry = (chrono::Utc::now() + chrono::Duration::days(30)).to_rfc3339();
    conn.execute(
        "UPDATE tenant_subscription SET expires_at = ?1 WHERE tenant_id = 'default'",
        [&future_expiry],
    )
    .unwrap();
    let app = test_app(conn);

    let res = create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: "user-owner".into(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-store-pos".into(),
            type_key: "store-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket("user-owner"),
            org_id: None,
        },
    )
    .await;

    if !seeded_row_reaches_a_paid_tier() {
        assert_refused_by_the_seeded_row(&app, res, "premium").await;
        return;
    }
    assert!(
        res.is_ok(),
        "session creation succeeds locally outside the 3-day window"
    );
    // The check never ran, and no fingerprint was written. (Since
    // slice24d an unactivated status check also writes none, so this
    // assertion alone no longer separates the two doors; the window
    // polling itself is pinned at the injected-future seam by the
    // s21a_pre_expiry cases.)
    let db = app.ctx().lock_global().await;
    assert_eq!(
        Settings::get(&db, platform_core::settings::keys::HARDWARE_FINGERPRINT).unwrap(),
        None,
        "outside the window no online check may run"
    );
}

#[tokio::test]
async fn create_session_inside_pre_expiry_window_fails_open_on_transport_failure() {
    // ADR #58 §2.3 / §2.4: Inside the 3-day window, a check is triggered, but transport failure
    // fails open so offline merchants can still open sessions. Paid
    // tier on purpose, as above: Free never enters the window.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    set_tier(&conn, "premium");
    // 1 day in the future (inside the 3-day window)
    let near_expiry = (chrono::Utc::now() + chrono::Duration::days(1)).to_rfc3339();
    conn.execute(
        "UPDATE tenant_subscription SET expires_at = ?1 WHERE tenant_id = 'default'",
        [&near_expiry],
    )
    .unwrap();
    let app = test_app(conn);

    let res = create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: "user-owner".into(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-store-pos".into(),
            type_key: "store-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket("user-owner"),
            org_id: None,
        },
    )
    .await;

    if !seeded_row_reaches_a_paid_tier() {
        assert_refused_by_the_seeded_row(&app, res, "premium").await;
        return;
    }
    assert!(
        res.is_ok(),
        "session creation fails open within the 3-day window when server is unreachable"
    );
    // No licence is activated in the harness, so the status check the
    // window triggers refuses as unactivated — and since slice24d
    // that refusal is side-effect free: it must not mint (and
    // persist) a hardware fingerprint on the way out. The old
    // observable here was exactly that mint; window entry itself is
    // pinned at the injected-future seam by the s21a_pre_expiry
    // cases, and this door pins fail-open plus the absent mint.
    let db = app.ctx().lock_global().await;
    assert_eq!(
        Settings::get(&db, platform_core::settings::keys::HARDWARE_FINGERPRINT).unwrap(),
        None,
        "an unactivated status check inside the window must not mint a fingerprint"
    );
}

#[tokio::test]
async fn invalidate_all_sessions_drops_every_live_session() {
    // ADR #58 §2.5: "Live sessions must be invalidated on revocation." Refusing
    // only NEW sessions would leave a banned tenant selling for up to the
    // session TTL after the verdict arrived.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = test_app(conn);

    // Three live sessions, as a multi-terminal store would have.
    for user in ["user-a", "user-b", "user-c"] {
        app.sessions().write().unwrap().insert(
            user.to_string(),
            kasirmu_core::session::SessionContext::new(
                user.into(),
                "role-owner".into(),
                "terminal-1".into(),
                "default".into(),
                "default-store-pos".into(),
                "store-pos".into(),
                None,
                0,
            ),
        );
    }
    assert_eq!(app.sessions().read().unwrap().len(), 3);

    let dropped = invalidate_all_sessions(&app.ctx());
    assert_eq!(dropped, 3, "every live session must be dropped");
    assert!(
        app.sessions().read().unwrap().is_empty(),
        "the store must be empty after a revocation sweep"
    );
}

#[tokio::test]
async fn create_session_allows_a_device_when_the_verdict_is_absent() {
    // The fail-open direction §2.4 requires: an absent cache (a server that
    // predates the field, or a failed write) must NOT lock the till. This is
    // the test that stops the gate from becoming a lockout on missing data.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = test_app(conn);

    let settled = create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: "user-owner".into(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-store-pos".into(),
            type_key: "store-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket("user-owner"),
            org_id: None,
        },
    )
    .await;

    assert!(
        settled.is_ok(),
        "an absent device verdict must fail open, got {settled:?}"
    );
}

#[tokio::test]
async fn create_session_rejects_tampered_subscription_signature() {
    // Parity with create_staff_scoped (and every other subscription-
    // trusting command): the tenant_subscription row's RSA signature must
    // be verified before its tier/allowed-types are honored. A tampered
    // row (tier_key -> pro, allowed_types_json -> +kds) with an invalid
    // signature must fail closed — not silently open a kds session.
    let conn = crate::testing::temp_conn();
    // Replace the bootstrap Free row with a forged higher-tier row whose
    // signature is NOT the debug-only BOOTSTRAP_FREE sentinel.
    conn.execute(
        "UPDATE tenant_subscription
         SET tier_key = 'pro',
             allowed_types_json = '[\"store-pos\",\"restaurant-pos\",\"admin\",\"kds\"]',
             signature = 'TAMPERED_SIGNATURE'
         WHERE tenant_id = 'default'",
        [],
    )
    .unwrap();
    seed_owner(&conn);
    let app = test_app(conn);

    let result = create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: "user-owner".into(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-kds".into(),
            type_key: "kds".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket("user-owner"),
            org_id: None,
        },
    )
    .await;

    let err = result.expect_err("tampered subscription must not open a kds session");
    match err {
        BridgeError::Invalid(msg) => {
            assert!(
                msg.contains("signature")
                    || msg.contains("subscription")
                    || msg.contains("entitled"),
                "error must name the signature/tier gate, got: {msg}"
            );
        }
        BridgeError::Core { .. } => {}
        other => panic!("expected BridgeError::Invalid/Core, got {other:?}"),
    }
}

/// A DEACTIVATED account must not be able to launder its token into a fresh
/// picker ticket.
///
/// This is the hole a sync fn opens. `resolve_session` does verify the account
/// is still live, but only from the SECOND resolve onward and at most once per
/// 30s — and the first resolve of any token deliberately spends no query. So a
/// token minted before a manager deactivated the account kept resolving here,
/// and this call turned it into a fresh 5-minute picker ticket. The ticket is a
/// bearer credential for the pre-session workspace picker, and it carries no
/// account state, so nothing downstream could re-check it.
///
/// The probe that found it: the ORIGINAL token was refused by a real command
/// (`list_staff_scoped` → `PermissionDenied("user is inactive")`) at the very
/// moment `refresh_picker_ticket` was handing out a signed ticket, so the two
/// disagreed about whether the account existed. Deactivation and trashing are
/// the same fact to this check, exactly as `revalidate_account` treats them.
#[tokio::test]
async fn refresh_picker_ticket_is_refused_for_a_deactivated_account() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = test_app(conn);

    let settled = create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: "user-owner".into(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket("user-owner"),
            org_id: None,
        },
    )
    .await;
    if !seeded_row_loads() {
        return;
    }
    let session_token = settled.unwrap().session_token;

    // A manager deactivates the account. The token stays in the in-memory map
    // until its TTL, which is the whole point.
    {
        let db = app.ctx().lock_global().await;
        Store::new(&db)
            .update_user("user-owner", "owner", "Owner", "role-owner", false)
            .unwrap();
    }

    // The live roster no longer admits this account — a real command says so.
    let denied = crate::staff::list_staff_scoped(&app.ctx(), &session_token)
        .await
        .expect_err("a deactivated account must not run commands");
    assert!(
        matches!(denied, BridgeError::PermissionDenied(_)),
        "got: {denied:?}"
    );

    // So the ticket grant must be refused too — with the SAME error a dead or
    // unknown token gets, so a deactivated account learns nothing new.
    let refreshed = refresh_picker_ticket(&app.ctx(), &session_token);
    assert!(
        matches!(refreshed, Err(BridgeError::InvalidSession)),
        "a deactivated account must not mint a picker ticket: {refreshed:?}"
    );
}

/// A dead holder must not keep its session alive forever.
///
/// `session_keepalive` extended expiry from the in-memory map alone, with
/// no account re-read — unlike `refresh_picker_ticket` above. A token
/// minted before deactivation/trashing could be pinged indefinitely, so
/// it never reached the expiry that was its only death, and its first
/// real command still got resolve_session's query-free first-resolve
/// window. Keepalive must refuse with InvalidSession and evict, for a
/// deactivated account and for a trashed-but-still-active one alike.
#[test]
fn session_keepalive_is_refused_for_a_dead_holder() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = TestBridge::new().with_conn(conn).with_session_ttl(3600);
    let expiry = now_unix_secs().unwrap() + 60;

    // Live control: the same fixture keepalives fine before the death.
    s19a_insert_session(&app, "tok-live", "user-owner", Some(expiry));
    session_keepalive(&app.ctx(), "tok-live").unwrap();

    for (token, kill) in [
        (
            "tok-deactivated",
            "UPDATE users SET is_active = 0 WHERE id = 'user-owner'",
        ),
        (
            "tok-trashed",
            "UPDATE users SET is_active = 1, deleted_at = '2026-12-29T00:00:00.000Z' WHERE id = 'user-owner'",
        ),
    ] {
        {
            let db = app.ctx().db.try_lock().unwrap();
            db.execute_batch(kill).unwrap();
        }
        s19a_insert_session(&app, token, "user-owner", Some(expiry));
        let err = session_keepalive(&app.ctx(), token)
            .expect_err("a dead holder must not keep its session alive");
        assert!(matches!(err, BridgeError::InvalidSession), "got {err:?}");
        assert!(
            !app.sessions().read().unwrap().contains_key(token),
            "the dead holder's session is evicted, not left to resolve again"
        );
    }
}

// ── refresh_picker_ticket ───────────────────────────────────────────

#[tokio::test]
async fn refresh_picker_ticket_returns_fresh_ticket() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = test_app(conn);

    // Create a session first.
    let settled = create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: "user-owner".into(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket("user-owner"),
            org_id: None,
        },
    )
    .await;
    // Broken-seed fallback, not a profile fork: since 19-09-26 the seeded Free
    // row verifies in BOTH profiles, so the session below is minted in both and
    // this arm is reached only when the row exists but does not verify. See
    // `seeded_row_loads`.
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&app, settled, "free").await;
        return;
    }
    let session_token = settled.unwrap().session_token;

    let result = refresh_picker_ticket(&app.ctx(), &session_token).unwrap();

    // The fresh ticket must be a valid, non-empty HMAC ticket.
    assert_ne!(result.picker_ticket, "");

    // Verify it against the process secret — must bind the same user.
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64;
    assert_eq!(
        picker::verify_picker_ticket(TEST_PICKER_SECRET, &result.picker_ticket, now,).as_deref(),
        Some("user-owner"),
        "refreshed ticket must bind the session user"
    );
}

#[tokio::test]
async fn refresh_picker_ticket_rejects_invalid_session() {
    let conn = crate::testing::temp_conn();
    let app = test_app(conn);

    let result = refresh_picker_ticket(&app.ctx(), "nonexistent-token");
    assert!(
        matches!(result, Err(BridgeError::InvalidSession)),
        "invalid session must be rejected"
    );
}

#[tokio::test]
async fn refresh_picker_ticket_rejects_expired_session() {
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    let hash = kasirmu_core::auth::hash_pin("1234").unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', ?1, 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [hash],
    )
    .unwrap();
    let app = test_app(conn);

    // Manually insert an expired session.
    {
        let sessions = app.sessions();
        let mut session_store = sessions.write().unwrap();
        let ctx = SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "default".into(),
            "default-restaurant-pos".into(),
            "restaurant-pos".into(),
            Some(-1), // already expired
            0,
        );
        session_store.insert("expired-session-token".into(), ctx);
    }

    let result = refresh_picker_ticket(&app.ctx(), "expired-session-token");
    assert!(
        matches!(result, Err(BridgeError::InvalidSession)),
        "expired session must be rejected"
    );
}

#[tokio::test]
async fn refreshed_picker_ticket_can_be_used_for_create_session() {
    // End-to-end: login → refresh ticket → create_session with refreshed ticket.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = test_app(conn);

    // Step 1: Create a session.
    let settled = create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: "user-owner".into(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket("user-owner"),
            org_id: None,
        },
    )
    .await;
    // Broken-seed fallback, not a profile fork: since 19-09-26 the seeded Free
    // row verifies in BOTH profiles, so the session below is minted in both and
    // this arm is reached only when the row exists but does not verify. See
    // `seeded_row_loads`.
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&app, settled, "free").await;
        return;
    }
    let session_token = settled.unwrap().session_token;

    // Step 2: Refresh the picker ticket.
    let refresh_result = refresh_picker_ticket(&app.ctx(), &session_token).unwrap();

    // Step 3: Use the refreshed ticket to create ANOTHER session.
    let result = create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: "user-owner".into(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: refresh_result.picker_ticket,
            org_id: None,
        },
    )
    .await
    .unwrap();

    assert_eq!(result.context.user_id, "user-owner");
    assert_eq!(result.context.role_id, "role-owner");
    assert_ne!(result.session_token, "");
}

// ── S1: PIN minimum length enforcement ──────────────────────────────

#[tokio::test]
async fn staff_login_rejects_short_pin() {
    // S1: A 3-digit PIN must be rejected with a clear error message,
    // even if the user exists and the hash would match.
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    let hash = kasirmu_core::auth::hash_pin("123").unwrap(); // 3 digits
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-1', 'testuser', ?1, 'Test User', 'role-staff', 1, '2026-08-30T00:00:00.000Z', '2026-08-30T00:00:00.000Z')",
        [hash],
    )
    .unwrap();
    let app = test_app(conn);

    let result = staff_login(
        &app.ctx(),
        &StaffLoginArgs {
            username: "testuser".into(),
            pin: "123".into(),
            device_id: None,
        },
    )
    .await;

    assert!(
        matches!(result, Err(BridgeError::Invalid(ref msg)) if msg.contains("at least 4 digits")),
        "3-digit PIN must be rejected with 'at least 4 digits' error, got: {result:?}"
    );
}

#[tokio::test]
async fn staff_login_rejects_empty_pin() {
    // S1: An empty PIN must be rejected.
    let conn = crate::testing::temp_conn();
    let app = test_app(conn);

    let result = staff_login(
        &app.ctx(),
        &StaffLoginArgs {
            username: "anyone".into(),
            pin: "".into(),
            device_id: None,
        },
    )
    .await;

    assert!(
        matches!(result, Err(BridgeError::Invalid(ref msg)) if msg.contains("at least 4 digits")),
        "empty PIN must be rejected, got: {result:?}"
    );
}

#[tokio::test]
async fn staff_login_accepts_exactly_4_digit_pin() {
    // S1: A 4-digit PIN should pass the length check (even if wrong password).
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    let hash = kasirmu_core::auth::hash_pin("5678").unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-1', 'testuser', ?1, 'Test User', 'role-staff', 1, '2026-08-30T00:00:00.000Z', '2026-08-30T00:00:00.000Z')",
        [hash],
    )
    .unwrap();
    let app = test_app(conn);

    let result = staff_login(
        &app.ctx(),
        &StaffLoginArgs {
            username: "testuser".into(),
            pin: "1234".into(), // 4 digits but wrong
            device_id: None,
        },
    )
    .await;

    // Should NOT be rejected for length — should be rejected for wrong PIN
    assert!(
        matches!(result, Err(BridgeError::Invalid(ref msg)) if msg.contains("invalid username or PIN")),
        "4-digit wrong PIN should get 'invalid username or PIN', not length error, got: {result:?}"
    );
}
// ── Basic security events on the auth paths (todo-global-saas-2.md P1) ─
//
// The audit baseline promises paid tiers keep basic security events. These
// pin that staff_login and destroy_session actually WRITE them — the core
// recorder has its own suite in kasirmu-core; what is proven here is the wiring,
// including the desktop debug_upgrade divergence, which is the one place the
// two clients are allowed to disagree.

/// Move the seeded subscription onto another tier. The signature covers
/// `signed_payload` only, never `tier_key`, so this keeps the row loaded and
/// changes only the projected tier.
fn set_tier(conn: &rusqlite::Connection, tier_key: &str) {
    conn.execute(
        "UPDATE tenant_subscription SET tier_key = ?1 WHERE tenant_id = 'default'",
        [tier_key],
    )
    .unwrap();
}

/// A global DB with built-in roles, one PIN-able owner, and an optional tier.
fn login_app(tier_key: Option<&str>) -> TestBridge {
    let conn = crate::testing::temp_conn();
    if let Some(tier) = tier_key {
        set_tier(&conn, tier);
    }
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
    }
    let hash = kasirmu_core::auth::hash_pin("1234").unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', ?1, 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [hash],
    )
    .unwrap();
    test_app(conn)
}

/// Every audit row in the global DB.
async fn audit_rows(app: &TestBridge) -> Vec<(String, String, String, String, String)> {
    let db = app.ctx().lock_global().await;
    let mut stmt = db
        .prepare(
            "SELECT user_id, action, outcome, COALESCE(target_id,''), COALESCE(details,'{}')
             FROM audit_log ORDER BY created_at ASC",
        )
        .unwrap();
    stmt.query_map([], |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
    })
    .unwrap()
    .map(|r| r.unwrap())
    .collect()
}

#[tokio::test]
async fn staff_login_records_a_success_event_for_a_paid_tier() {
    let app = login_app(Some("premium"));
    let result = staff_login(
        &app.ctx(),
        &StaffLoginArgs {
            username: "owner".into(),
            pin: "1234".into(),
            device_id: Some("term-4".into()),
        },
    )
    .await
    .unwrap();

    let rows = audit_rows(&app).await;
    assert_eq!(rows.len(), 1, "one login event, got {rows:?}");
    let (user_id, action, outcome, target_id, details) = &rows[0];
    assert_eq!(user_id, "user-owner");
    assert_eq!(action, "login", "the value auditCatalog.ts already labels");
    assert_eq!(outcome, "success");
    assert_eq!(target_id, "user-owner");
    // L3: "term-4" was never registered to this account, so the door issued its
    // own id and recorded THAT one — the presented string is not an identity.
    assert_ne!(result.device_id, "term-4", "the claim must not be adopted");
    assert!(
        details.contains(&result.device_id),
        "the server-issued device id is what gets recorded: {details}"
    );
    assert!(
        !details.contains("term-4"),
        "an unregistered claim must not reach the audit row: {details}"
    );
    assert!(
        !details.contains("1234"),
        "the PIN must never reach the table"
    );
}

#[tokio::test]
async fn staff_login_records_a_failure_event_with_its_classifier() {
    let app = login_app(Some("premium"));
    let err = staff_login(
        &app.ctx(),
        &StaffLoginArgs {
            username: "owner".into(),
            pin: "9999".into(),
            device_id: Some("term-4".into()),
        },
    )
    .await
    .unwrap_err();
    assert!(
        err.to_string().contains("invalid username or PIN"),
        "the client still gets the uniform message, got {err}"
    );

    let rows = audit_rows(&app).await;
    assert_eq!(rows.len(), 1);
    let (user_id, action, outcome, _, details) = &rows[0];
    assert_eq!(action, "login.failed");
    assert_eq!(outcome, "failure");
    assert_eq!(
        user_id, "user-owner",
        "the account DID resolve on a wrong PIN"
    );
    assert!(
        details.contains("wrong_pin"),
        "classifier recorded: {details}"
    );
}

#[tokio::test]
async fn staff_login_records_an_unknown_account_against_the_attempted_name() {
    let app = login_app(Some("premium"));
    staff_login(
        &app.ctx(),
        &StaffLoginArgs {
            username: "ghost".into(),
            pin: "1234".into(),
            device_id: None,
        },
    )
    .await
    .unwrap_err();

    let rows = audit_rows(&app).await;
    assert_eq!(rows.len(), 1);
    let (user_id, action, _, target_id, details) = &rows[0];
    assert_eq!(action, "login.failed");
    assert_eq!(user_id, "system", "no users row exists to reference");
    assert_eq!(target_id, "ghost", "the probe is still groupable by name");
    assert!(details.contains("unknown_user"), "got {details}");
}

/// Run the recorder itself over a confirmed-Free tenant, once WITH the desktop's
/// dev promotion and once without, and return each verdict (`true` = written).
///
/// A side database, so neither call pollutes the audit rows of the app under
/// test. This is the narrow function behind
/// `staff_login_on_free_records_only_because_a_debug_build_promotes_it`: the
/// command reaches it through `record_security_event` (auth.rs:159-169).
fn free_tenant_recorder_verdicts() -> (bool, bool) {
    let conn = crate::testing::temp_conn();
    set_tier(&conn, "free");
    let store = Store::new(&conn);
    let promoted = store
        .record_security_event(
            &SecurityEvent::login_success("user-x", "x", None::<String>),
            true,
        )
        .unwrap();
    let plain = store
        .record_security_event(
            &SecurityEvent::login_success("user-y", "y", None::<String>),
            false,
        )
        .unwrap();
    (promoted, plain)
}

#[tokio::test]
async fn staff_login_on_free_records_only_because_a_debug_build_promotes_it() {
    // The desktop passes debug_upgrade: true to its tier reads, matching
    // require_audit_tier. apply_debug_upgrade is cfg!(debug_assertions)-gated,
    // so the promotion only exists in a test/dev build.
    //
    // The row count now DIFFERS by profile, and the 19-09-26 ruling is why.
    //
    // `Store::record_security_event` skips on `ent.loaded &&
    // tier.audit_retention_days().is_none()` (db/audit_security.rs:82-84).
    // That is the documented rule that **Free keeps no tenant-facing audit
    // records; paid tiers keep them** (db/audit_security.rs:34-35) — so the
    // skip needs a CONFIRMED Free row, not merely an unverifiable one.
    //
    // Before the ruling release had no confirmed row at all: the
    // migration-seeded BOOTSTRAP_FREE signature never verified, `loaded` was
    // false, and the recorder wrote ON PURPOSE — the deliberate fail-open
    // asymmetry at db/audit_security.rs:47-57 ("an attacker who corrupts one
    // row" must not be able to switch the security trail off, and "a stray
    // audit row costs nothing, while a missing security event costs the
    // evidence"). Release therefore produced 1 too, and this test could not
    // tell the two reasons apart.
    //
    // Release now loads that row, so it IS a confirmed Free row and the skip
    // fires: 0 rows, which is the entitlement the tenant actually bought rather
    // than a lost trail — the bootstrap tenant now behaves like any real signed
    // Free tenant instead of like a corrupted one. Debug still reaches 1 by the
    // other route: the verified Free row is promoted to Premium, which carries
    // 365 days. The count therefore separates the two reasons now, and this
    // test's name is true literally rather than only in spirit.
    let app = login_app(Some("free"));
    staff_login(
        &app.ctx(),
        &StaffLoginArgs {
            username: "owner".into(),
            pin: "1234".into(),
            device_id: None,
        },
    )
    .await
    .unwrap();
    let paid_tier_reachable = seeded_row_reaches_a_paid_tier();
    assert_eq!(
        audit_rows(&app).await.len(),
        usize::from(paid_tier_reachable),
        "a Free tenant's login is recorded in debug (promoted to Premium, 365 days) \
         and skipped in release (a confirmed Free row carries no audit retention) — \
         the fork below is about WHY, and now the count says it too"
    );

    let (promoted, plain) = free_tenant_recorder_verdicts();
    if paid_tier_reachable {
        // Debug: the row verifies, so the promotion is load-bearing — with the
        // flag off the confirmed Free row is refused, which is the whole claim
        // in this test's name.
        assert!(
            promoted,
            "with debug_upgrade the verified Free row must reach the table: {promoted}"
        );
        assert!(
            !plain,
            "without the promotion a CONFIRMED Free row must be skipped — that is \
             what the dev upgrade is buying: {plain}"
        );
    } else {
        // Release: `apply_debug_upgrade` is cfg-gated off, so there is nothing
        // left to promote and both reads land on the same confirmed Free row.
        // Both are skipped by the retention gate — the tier answer, not a lost
        // security trail and not the old fail-open write.
        assert!(
            !promoted && !plain,
            "a confirmed Free row carries no audit retention, so the recorder skips \
             with the promotion on and off alike: promoted={promoted} plain={plain}"
        );
    }
}

#[tokio::test]
async fn destroy_session_records_a_logout_for_a_paid_tier() {
    let app = login_app(Some("premium"));
    {
        app.sessions().write().unwrap().insert(
            "tok-1".into(),
            SessionContext::new(
                "user-owner".into(),
                "role-owner".into(),
                "term-2".into(),
                "default".into(),
                "instance-1".into(),
                "pos".into(),
                None,
                0,
            ),
        );
    }

    destroy_session(&app.ctx(), "tok-1").await.unwrap();

    let rows = audit_rows(&app).await;
    assert_eq!(rows.len(), 1, "one logout event, got {rows:?}");
    let (user_id, action, outcome, target_id, details) = &rows[0];
    assert_eq!(action, "logout");
    assert_eq!(outcome, "success", "a logout is not a failure");
    assert_eq!(user_id, "user-owner");
    assert_eq!(target_id, "user-owner");
    assert!(
        details.contains("owner"),
        "username resolved for the event: {details}"
    );
}

#[tokio::test]
async fn destroy_session_with_an_unknown_token_records_nothing() {
    // A replayed or already-evicted logout must not manufacture phantom
    // events — and it must still return Ok, exactly as it did before this
    // wiring.
    let app = login_app(Some("premium"));
    destroy_session(&app.ctx(), "never-issued").await.unwrap();
    assert_eq!(audit_rows(&app).await, []);
}

#[tokio::test]
async fn a_rejected_login_leaves_exactly_one_event() {
    // Guards against double-recording: the unknown-account arm returns early,
    // so it must not also fall through to the wrong-PIN arm.
    let app = login_app(Some("enterprise"));
    staff_login(
        &app.ctx(),
        &StaffLoginArgs {
            username: "nobody".into(),
            pin: "0000".into(),
            device_id: None,
        },
    )
    .await
    .unwrap_err();
    assert_eq!(audit_rows(&app).await.len(), 1);
}
// ── SaaS-3 L194: multi-Organization switching — isolation suite ────────
//
// Mirrors the impersonation isolation suite's leak-class coverage. The
// defining property of switch_organization is that the OLD token is dead
// BEFORE any new session exists (invalidate-then-mint), and the new session
// re-derives its authority purely from the user assignment — no credential
// carryover, no grant merge. org_label is display-only and never an auth input.
//
// These tests seed legal_entities (the device-local Organization enumeration)
// and override the user assignment directly. They do NOT touch core
// SessionContext — org_label lives only on SessionContextDto, so the
// fail-closed authority path is exercised end to end.

use kasirmu_core::db::assignments::{AssignmentSpec, ScopeMode};

/// Seed a legal entity owned by `tenant_id` with the given id and name.
fn seed_legal_entity(conn: &rusqlite::Connection, tenant_id: &str, id: &str, name: &str) {
    conn.execute(
        "INSERT INTO legal_entities (id, tenant_id, name, legal_name, status)
         VALUES (?1, ?2, ?3, ?4, 'active')",
        rusqlite::params![id, tenant_id, name, name],
    )
    .unwrap();
}

/// Override a user's single effective assignment: `None` -> Organization-wide
/// (covers every legal entity); `Some(org_id)` -> a single LegalEntity scope
/// covering only that org. This is the authoritative grant the org switch gate
/// reads via `assignment_covers_resource`.
fn set_user_assignment(
    conn: &rusqlite::Connection,
    user_id: &str,
    role_id: &str,
    org_id: Option<&str>,
) {
    let store = Store::new(conn);
    let spec = AssignmentSpec {
        scope_mode: ScopeMode::Global,
        branches_all: true,
        branches: vec![],
        workspaces_all: true,
        workspaces: vec![],
        scope_type: match org_id {
            Some(_) => ScopeType::LegalEntity,
            None => ScopeType::Organization,
        },
        scope_id: org_id.map(|s| s.to_string()),
    };
    store.set_assignment(user_id, role_id, &spec).unwrap();
}

/// Build an app with an owner (role-owner) whose assignment is scoped by
/// `org_scope` (None = org-wide, Some(id) = single LegalEntity). Returns the
/// app and the real uuid user_id (needed to sign the picker ticket).
fn l194_app_with(conn: rusqlite::Connection, org_scope: Option<&str>) -> (TestBridge, String) {
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    let hash = kasirmu_core::auth::hash_pin("1234").unwrap();
    let user = store
        .create_user("alice", &hash, "Alice", "role-owner")
        .unwrap();
    let user_id = user.id.clone();
    set_user_assignment(&conn, &user_id, "role-owner", org_scope);
    let app = test_app(conn);
    (app, user_id)
}

#[tokio::test]
async fn l194_list_organizations_device_local_only() {
    // enumerated-list-only: only the device tenant's legal_entities surface.
    let conn = crate::testing::temp_conn();
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    seed_legal_entity(&conn, "default", "org-b", "Bravo Co");
    let (app, _uid) = l194_app_with(conn, None);

    let orgs = list_organizations(&app.ctx()).await.unwrap();
    let ids: Vec<&String> = orgs.iter().map(|o| &o.id).collect();
    assert!(
        ids.iter().any(|i| *i == "org-a"),
        "org-a must surface: {ids:?}"
    );
    assert!(
        ids.iter().any(|i| *i == "org-b"),
        "org-b must surface: {ids:?}"
    );
    assert!(
        !ids.iter().any(|i| i.starts_with("other:")),
        "no foreign-tenant entity may surface: {ids:?}"
    );
    assert!(orgs.iter().any(|o| o.name == "Alpha Co"));
    assert!(orgs.iter().any(|o| o.name == "Bravo Co"));
}

#[tokio::test]
async fn l194_list_organizations_excludes_other_tenant() {
    // cross-tenant escape blocked: a legal_entity in another tenant is never
    // offered as a switch target on this device.
    let conn = crate::testing::temp_conn();
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    seed_legal_entity(&conn, "other", "org-x", "Cross-Tenant");
    let (app, _uid) = l194_app_with(conn, None);

    let orgs = list_organizations(&app.ctx()).await.unwrap();
    let ids: Vec<&String> = orgs.iter().map(|o| &o.id).collect();
    assert!(
        ids.iter().any(|i| *i == "org-a"),
        "device-tenant entity must surface"
    );
    assert!(
        !ids.iter().any(|i| *i == "org-x"),
        "cross-tenant entity must not surface"
    );
    assert!(
        !ids.iter().any(|i| i.starts_with("other:")),
        "no foreign-tenant entity may surface"
    );
}

#[tokio::test]
async fn l194_create_session_org_wide_user_gets_label() {
    // assignment-covers happy path at login: an org-wide user may open a
    // session scoped to any device-local org and receives org_label.
    let conn = crate::testing::temp_conn();
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    let (app, uid) = l194_app_with(conn, None);

    let settled = create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: uid.clone(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket(&uid),
            org_id: Some("org-a".into()),
        },
    )
    .await;
    // Broken-seed fallback, not a profile fork: since 19-09-26 the seeded Free
    // row verifies in BOTH profiles, so the session below is minted in both and
    // this arm is reached only when the row exists but does not verify. See
    // `seeded_row_loads`.
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&app, settled, "free").await;
        return;
    }
    let result = settled.unwrap();

    assert_eq!(result.context.org_label.as_deref(), Some("Alpha Co"));
    assert_eq!(app.sessions().read().unwrap().len(), 1);
}

#[tokio::test]
async fn l194_create_session_org_denied_without_assignment_coverage() {
    // fail-closed: a user whose assignment covers only org-a cannot open a
    // session against org-b. No token is minted.
    let conn = crate::testing::temp_conn();
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    seed_legal_entity(&conn, "default", "org-b", "Bravo Co");
    let (app, uid) = l194_app_with(conn, Some("org-a"));

    let result = create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: uid.clone(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket(&uid),
            org_id: Some("org-b".into()),
        },
    )
    .await;

    assert!(
        matches!(result, Err(BridgeError::Invalid(_))),
        "org-b is outside the user's assignment — must be refused"
    );
    assert_eq!(
        app.sessions().read().unwrap().len(),
        0,
        "no session token may be created without assignment coverage"
    );
}

#[tokio::test]
async fn l194_switch_organization_old_token_dead() {
    // the defining invariant: after a successful switch the OLD token is dead
    // before the new session exists (invalidate-then-mint).
    let conn = crate::testing::temp_conn();
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    let (app, uid) = l194_app_with(conn, None);

    let settled = create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: uid.clone(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket(&uid),
            org_id: None,
        },
    )
    .await;
    // Broken-seed fallback, not a profile fork: since 19-09-26 the seeded Free
    // row verifies in BOTH profiles, so the session below is minted in both and
    // this arm is reached only when the row exists but does not verify. See
    // `seeded_row_loads`.
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&app, settled, "free").await;
        return;
    }
    let login = settled.unwrap();
    let old_token = login.session_token.clone();
    assert!(
        app.ctx().resolve_session(&old_token).is_ok(),
        "old token live before switch"
    );

    let switched = switch_organization(&app.ctx(), &old_token, "org-a", "1234")
        .await
        .unwrap();
    let new_token = switched.session_token.clone();

    assert_eq!(
        switched.context.org_label.as_deref(),
        Some("Alpha Co"),
        "switched session carries the target org label"
    );
    assert!(
        app.ctx().resolve_session(&old_token).is_err(),
        "old token must be dead after switch"
    );
    assert!(
        app.ctx().resolve_session(&new_token).is_ok(),
        "new token must be live after switch"
    );
    assert_eq!(app.sessions().read().unwrap().len(), 1);
}

#[tokio::test]
async fn l194_switch_organization_records_an_org_switch_event() {
    // todo-global-saas-3.md L227 follow-up: a successful organization
    // switch is a session-lifecycle security event — the operator
    // re-authenticated in full and re-scoped their data authority. The
    // row names the actor in user_id and the TARGET ORG in target_id,
    // so an investigator can answer "who entered which org" without
    // parsing the details blob.
    let conn = crate::testing::temp_conn();
    // A paid tier, so the recording is deterministic rather than riding the
    // desktop helper's debug Free->Premium promotion.
    set_tier(&conn, "premium");
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    let (app, uid) = l194_app_with(conn, None);

    let settled = create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: uid.clone(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket(&uid),
            org_id: None,
        },
    )
    .await;
    // Release: this fixture re-stamps the row to a PAID tier (`premium`), which
    // the bootstrap sentinel cannot carry in release — it is honoured only on a
    // free-tier row — so create_session propagates the failed signature check
    // (the terminals.rs:432 shape) and no session exists to assert on. Debug
    // takes the sentinel and mints the session. See `seeded_row_reaches_a_paid_tier`.
    if !seeded_row_reaches_a_paid_tier() {
        assert_refused_by_the_seeded_row(&app, settled, "premium").await;
        return;
    }
    let login = settled.unwrap();

    switch_organization(&app.ctx(), &login.session_token, "org-a", "1234")
        .await
        .unwrap();

    let rows = audit_rows(&app).await;
    let hit = rows
        .iter()
        .find(|(_, action, ..)| {
            *action == kasirmu_core::db::audit_security::SECURITY_ACTION_ORG_SWITCH
        })
        .expect("a successful switch must record an org.switch row");
    let (user_id, action, outcome, target_id, _details) = hit;
    assert_eq!(
        action,
        &kasirmu_core::db::audit_security::SECURITY_ACTION_ORG_SWITCH
    );
    assert_eq!(outcome, &"success");
    assert_eq!(user_id, &uid, "the row names the operator who switched");
    assert_eq!(target_id, &"org-a", "target_id carries the org entered");
}

#[tokio::test]
async fn l194_switch_organization_wrong_pin_keeps_old_token() {
    // full re-auth, no credential carryover: a wrong PIN must refuse the
    // switch and leave the old session intact.
    let conn = crate::testing::temp_conn();
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    let (app, uid) = l194_app_with(conn, None);

    let settled = create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: uid.clone(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket(&uid),
            org_id: None,
        },
    )
    .await;
    // Broken-seed fallback, not a profile fork: since 19-09-26 the seeded Free
    // row verifies in BOTH profiles, so the session below is minted in both and
    // this arm is reached only when the row exists but does not verify. See
    // `seeded_row_loads`.
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&app, settled, "free").await;
        return;
    }
    let login = settled.unwrap();
    let old_token = login.session_token.clone();

    let result = switch_organization(
        &app.ctx(),
        &old_token,
        "org-a",
        "0000", // wrong PIN
    )
    .await;

    assert!(
        matches!(result, Err(BridgeError::Invalid(_))),
        "wrong PIN must not switch"
    );
    assert!(
        app.ctx().resolve_session(&old_token).is_ok(),
        "old session must survive a failed switch"
    );
    assert_eq!(app.sessions().read().unwrap().len(), 1);
}

#[tokio::test]
async fn l194_switch_organization_enumerated_list_only() {
    // enumerated-list-only: requesting an org not present on this device is
    // refused and the live session is untouched.
    let conn = crate::testing::temp_conn();
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    let (app, uid) = l194_app_with(conn, None);

    let settled = create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: uid.clone(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket(&uid),
            org_id: None,
        },
    )
    .await;
    // Broken-seed fallback, not a profile fork: since 19-09-26 the seeded Free
    // row verifies in BOTH profiles, so the session below is minted in both and
    // this arm is reached only when the row exists but does not verify. See
    // `seeded_row_loads`.
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&app, settled, "free").await;
        return;
    }
    let login = settled.unwrap();
    let old_token = login.session_token.clone();

    let result = switch_organization(
        &app.ctx(),
        &old_token,
        "org-z", // not seeded on this device
        "1234",
    )
    .await;

    assert!(
        matches!(result, Err(BridgeError::Invalid(_))),
        "org not in device-local enumerated set must be refused"
    );
    assert!(
        app.ctx().resolve_session(&old_token).is_ok(),
        "old session must survive a refused switch"
    );
}

#[tokio::test]
async fn l194_switch_organization_requires_assignment_coverage() {
    // fail-closed at switch: a user assigned only to org-a cannot switch to
    // org-b, and the old session stays live.
    let conn = crate::testing::temp_conn();
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    seed_legal_entity(&conn, "default", "org-b", "Bravo Co");
    let (app, uid) = l194_app_with(conn, Some("org-a"));

    let settled = create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: uid.clone(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket(&uid),
            org_id: None,
        },
    )
    .await;
    // Broken-seed fallback, not a profile fork: since 19-09-26 the seeded Free
    // row verifies in BOTH profiles, so the session below is minted in both and
    // this arm is reached only when the row exists but does not verify. See
    // `seeded_row_loads`.
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&app, settled, "free").await;
        return;
    }
    let login = settled.unwrap();
    let old_token = login.session_token.clone();

    let result = switch_organization(&app.ctx(), &old_token, "org-b", "1234").await;

    assert!(
        matches!(result, Err(BridgeError::Invalid(_))),
        "switch to an uncovered org must be refused"
    );
    assert!(
        app.ctx().resolve_session(&old_token).is_ok(),
        "old session must survive a refused switch"
    );
}

#[tokio::test]
async fn l194_switch_organization_no_grant_carryover() {
    // no grant carryover: the new session's authority is derived FRESH from
    // the user assignment, not copied from the old session. The old session
    // had org_label = None (no org at login); after switching, the new token
    // carries the label only because the assignment is re-checked.
    let conn = crate::testing::temp_conn();
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    let (app, uid) = l194_app_with(conn, None);

    let settled = create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: uid.clone(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket(&uid),
            org_id: None,
        },
    )
    .await;
    // Broken-seed fallback, not a profile fork: since 19-09-26 the seeded Free
    // row verifies in BOTH profiles, so the session below is minted in both and
    // this arm is reached only when the row exists but does not verify. See
    // `seeded_row_loads`.
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&app, settled, "free").await;
        return;
    }
    let login = settled.unwrap();
    assert_eq!(login.context.org_label, None, "login session had no org");
    let old_token = login.session_token.clone();

    let switched = switch_organization(&app.ctx(), &old_token, "org-a", "1234")
        .await
        .unwrap();

    assert_eq!(
        switched.context.org_label.as_deref(),
        Some("Alpha Co"),
        "new session org_label is computed from the assignment, not copied"
    );
}

#[tokio::test]
async fn l194_switch_organization_rejects_tampered_db() {
    // defense-in-depth: switch_organization re-runs check_tenant_integrity on
    // the open tenant DB. A foreign-tenant row (tamper) makes the switch fail
    // and leaves the live session untouched.
    let conn = crate::testing::temp_conn();
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    let (app, uid) = l194_app_with(conn, None);

    let settled = create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: uid.clone(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket(&uid),
            org_id: None,
        },
    )
    .await;
    // Broken-seed fallback, not a profile fork: since 19-09-26 the seeded Free
    // row verifies in BOTH profiles, so the session below is minted in both and
    // this arm is reached only when the row exists but does not verify. See
    // `seeded_row_loads`.
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&app, settled, "free").await;
        return;
    }
    let login = settled.unwrap();
    let old_token = login.session_token.clone();

    // Tamper: inject a foreign-tenant user row so check_tenant_integrity fails.
    {
        let db = app.ctx().lock_global().await;
        db.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, tenant_id, created_at, updated_at)
             VALUES ('evil-uuid', 'evil', 'hash', 'Evil', 'role-owner', 'evil', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z')",
            [],
        )
        .unwrap();
    }

    let result = switch_organization(&app.ctx(), &old_token, "org-a", "1234").await;

    assert!(
        result.is_err(),
        "switch must refuse when tenant integrity is violated"
    );
    assert!(
        app.ctx().resolve_session(&old_token).is_ok(),
        "live session must survive a refused switch"
    );
}

#[tokio::test]
async fn l194_switch_organization_happy_path_returns_label_and_token() {
    // assignment-covers happy path at switch returns a fresh token and the
    // target org_label.
    let conn = crate::testing::temp_conn();
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    let (app, uid) = l194_app_with(conn, None);

    let settled = create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: uid.clone(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket(&uid),
            org_id: None,
        },
    )
    .await;
    // Broken-seed fallback, not a profile fork: since 19-09-26 the seeded Free
    // row verifies in BOTH profiles, so the session below is minted in both and
    // this arm is reached only when the row exists but does not verify. See
    // `seeded_row_loads`.
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&app, settled, "free").await;
        return;
    }
    let login = settled.unwrap();

    let switched = switch_organization(&app.ctx(), &login.session_token, "org-a", "1234")
        .await
        .unwrap();

    assert_ne!(switched.session_token, "");
    assert_eq!(switched.context.org_label.as_deref(), Some("Alpha Co"));
    assert_eq!(app.sessions().read().unwrap().len(), 1);
    assert!(
        app.sessions()
            .read()
            .unwrap()
            .contains_key(&switched.session_token)
    );
}

/// MEASURED 2026-12-10: `provision_device` step 5c writes the wizard tax preset
/// (`PPN 11%` and friends) into the GLOBAL identity DB, but the POS computes
/// tax from the STORE DB. A fresh LOCAL install therefore held one tax rate in
/// the global DB and zero in the store, so every completed sale carried
/// `tax_total = 0` while the wizard had promised PPN 11%.
///
/// The invariant: a LOCAL session seeds the store from the provisioned preset,
/// once, and a second login is a no-op.
#[tokio::test]
async fn create_session_seeds_the_provisioned_tax_preset_into_the_store_db() {
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    // What the setup wizard writes: the provisioning row plus the PPN preset in
    // the global DB.
    store
        .provision_terminal(&kasirmu_core::db::provisioning::ProvisioningRecord {
            terminal_id: "terminal-1".into(),
            tenant_id: None,
            location_id: None,
            owner_user_id: None,
            device_id: None,
            mode: kasirmu_core::db::provisioning::ProvisioningMode::Local,
            home_region: "global".into(),
            provisioned_at: "2026-12-10T00:00:00.000Z".into(),
        })
        .unwrap();
    conn.execute(
        "INSERT INTO tax_rates (id, name, rate_bps, is_default, is_inclusive)
         VALUES ('rate-ppn11', 'PPN 11%', 1100, 1, 0)",
        [],
    )
    .unwrap();
    let app = test_app(conn);

    create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: "user-owner".into(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket("user-owner"),
            org_id: None,
        },
    )
    .await
    .expect("owner session must mint");

    let ctx = app.ctx();
    let store_conn = ctx
        .db_manager
        .open_store("default")
        .expect("store db opens");
    let guard = store_conn.lock().expect("store db lock");
    let (count, rate_bps): (i64, i64) = guard
        .query_row(
            "SELECT COUNT(*), COALESCE(MAX(rate_bps), -1) FROM tax_rates",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .expect("reading the store tax rates");
    assert_eq!(
        count, 1,
        "a local session must carry the provisioned tax preset into the store DB"
    );
    assert_eq!(
        rate_bps, 1100,
        "the store must sell at the PPN 11% the wizard promised"
    );
}

/// The other half of the mode gate: a LINKED terminal receives the licence
/// snapshot, which upserts the tenant authoritative `tax_rates` by id and never
/// deletes. Seeding the wizard preset beside those rows would leave two
/// `is_default = 1` rows, and `get_default_tax_rate` has no ORDER BY.
#[tokio::test]
async fn create_session_leaves_a_linked_store_to_the_licence_snapshot() {
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    store
        .provision_terminal(&kasirmu_core::db::provisioning::ProvisioningRecord {
            terminal_id: "terminal-1".into(),
            tenant_id: Some("tenant-1".into()),
            location_id: None,
            owner_user_id: None,
            mode: kasirmu_core::db::provisioning::ProvisioningMode::Linked,
            device_id: Some("dev-1".into()),
            home_region: "global".into(),
            provisioned_at: "2026-12-10T00:00:00.000Z".into(),
        })
        .unwrap();
    conn.execute(
        "INSERT INTO tax_rates (id, name, rate_bps, is_default, is_inclusive)
         VALUES ('rate-ppn11', 'PPN 11%', 1100, 1, 0)",
        [],
    )
    .unwrap();
    let app = test_app(conn);

    create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: "user-owner".into(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket("user-owner"),
            org_id: None,
        },
    )
    .await
    .expect("owner session must mint");

    let ctx = app.ctx();
    let store_conn = ctx
        .db_manager
        .open_store("default")
        .expect("store db opens");
    let guard = store_conn.lock().expect("store db lock");
    let count: i64 = guard
        .query_row("SELECT COUNT(*) FROM tax_rates", [], |r| r.get(0))
        .expect("counting the store tax rates");
    assert_eq!(
        count, 0,
        "a linked store must keep the licence snapshot as its only tax authority"
    );
}
/// MEASURED 2026-12-10 (the currency half of the F14a/TAX-01 seam): the setup
/// wizard writes the default currency into the GLOBAL identity DB, but every
/// store-scoped currency reader reads the STORE DB. A fresh install therefore
/// lost the merchant answer: the store settings card fell back to a hardcoded
/// IDR, the receipt renderer lost its IDR digit grouping, and the receivables
/// and payables aging reports were labelled IDR. No producer ever wrote
/// currency.default into a store DB.
///
/// The invariant: opening a session copies the provisioned currency into the
/// store, once.
#[tokio::test]
async fn create_session_seeds_the_provisioned_currency_into_the_store_db() {
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    store
        .provision_terminal(&kasirmu_core::db::provisioning::ProvisioningRecord {
            terminal_id: "terminal-1".into(),
            tenant_id: None,
            location_id: None,
            owner_user_id: None,
            device_id: None,
            mode: kasirmu_core::db::provisioning::ProvisioningMode::Local,
            home_region: "global".into(),
            provisioned_at: "2026-12-10T00:00:00.000Z".into(),
        })
        .unwrap();
    // What the setup wizard writes right after the tax preset: the merchant
    // currency answer, into the GLOBAL identity DB.
    kasirmu_core::Settings::set_default_currency(&conn, "SGD").unwrap();
    let app = test_app(conn);

    create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: "user-owner".into(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket("user-owner"),
            org_id: None,
        },
    )
    .await
    .expect("owner session must mint");

    let ctx = app.ctx();
    let store_conn = ctx
        .db_manager
        .open_store("default")
        .expect("store db opens");
    let guard = store_conn.lock().expect("store db lock");
    let currency =
        kasirmu_core::Settings::get_default_currency(&guard).expect("reading store currency");
    assert_eq!(
        currency.as_deref(),
        Some("SGD"),
        "a fresh session must carry the provisioned currency into the store DB"
    );
}

/// The empty-store guard: a store whose currency the operator already set is
/// configured, and a second login must leave it exactly as it is.
#[tokio::test]
async fn create_session_leaves_a_configured_store_currency_alone() {
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    store
        .provision_terminal(&kasirmu_core::db::provisioning::ProvisioningRecord {
            terminal_id: "terminal-1".into(),
            tenant_id: None,
            location_id: None,
            owner_user_id: None,
            device_id: None,
            mode: kasirmu_core::db::provisioning::ProvisioningMode::Local,
            home_region: "global".into(),
            provisioned_at: "2026-12-10T00:00:00.000Z".into(),
        })
        .unwrap();
    kasirmu_core::Settings::set_default_currency(&conn, "USD").unwrap();
    let app = test_app(conn);
    {
        let ctx = app.ctx();
        let store_conn = ctx
            .db_manager
            .open_store("default")
            .expect("store db opens");
        let guard = store_conn.lock().expect("store db lock");
        kasirmu_core::Settings::set_default_currency(&guard, "EUR").unwrap();
    }

    create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: "user-owner".into(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket("user-owner"),
            org_id: None,
        },
    )
    .await
    .expect("owner session must mint");

    let ctx = app.ctx();
    let store_conn = ctx
        .db_manager
        .open_store("default")
        .expect("store db opens");
    let guard = store_conn.lock().expect("store db lock");
    let currency =
        kasirmu_core::Settings::get_default_currency(&guard).expect("reading store currency");
    assert_eq!(
        currency.as_deref(),
        Some("EUR"),
        "a configured store currency must never be overwritten by the seed"
    );
}

/// MEASURED 2026-12-10 (the LOCATION half of the F14a/TAX-01 seam, LOC-01):
/// the setup wizard writes the merchant location into the GLOBAL identity DB,
/// but every store-scoped reader reads the STORE DB, whose baseline row is
/// `Default Store` / `USD` / `UTC` (the column defaults). `Store::tz_modifier`
/// resolves the reporting day from that store row, so a Jakarta install
/// bucketed every report at +00:00.
///
/// The invariant: opening a session copies the provisioned location name,
/// currency and timezone into a store that is still the untouched baseline.
#[tokio::test]
async fn create_session_carries_the_provisioned_location_into_the_store_db() {
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    // What the setup wizard writes: the location row in the GLOBAL identity DB,
    // and the provisioning row that binds this terminal to it.
    conn.execute(
        "INSERT INTO locations (id, name, currency, timezone, is_primary, tenant_id)
         VALUES ('wizard-loc', 'Toko Utama', 'IDR', 'Asia/Jakarta', 0, 'default')",
        [],
    )
    .unwrap();
    store
        .provision_terminal(&kasirmu_core::db::provisioning::ProvisioningRecord {
            terminal_id: "terminal-1".into(),
            tenant_id: None,
            location_id: Some("wizard-loc".into()),
            owner_user_id: None,
            device_id: None,
            mode: kasirmu_core::db::provisioning::ProvisioningMode::Local,
            home_region: "global".into(),
            provisioned_at: "2026-12-10T00:00:00.000Z".into(),
        })
        .unwrap();
    let app = test_app(conn);

    create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: "user-owner".into(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket("user-owner"),
            org_id: None,
        },
    )
    .await
    .expect("owner session must mint");

    let ctx = app.ctx();
    let store_conn = ctx
        .db_manager
        .open_store("default")
        .expect("store db opens");
    let guard = store_conn.lock().expect("store db lock");
    let (name, currency, timezone): (String, String, String) = guard
        .query_row(
            "SELECT name, currency, timezone FROM locations WHERE is_primary = 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .expect("reading the store primary location");
    assert_eq!(
        name, "Toko Utama",
        "a fresh session must carry the provisioned location name into the store DB"
    );
    assert_eq!(
        timezone, "Asia/Jakarta",
        "the store must report the business day the wizard promised, not UTC"
    );
    assert_eq!(
        currency, "IDR",
        "the location market fact must match the wizard"
    );
}

/// The configured-store guard: a store location the operator has renamed is
/// theirs, and a later login must not undo it.
#[tokio::test]
async fn create_session_leaves_a_configured_store_location_alone() {
    let conn = crate::testing::temp_conn();
    let store = Store::new(&conn);
    store.seed_default_roles().unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO locations (id, name, currency, timezone, is_primary, tenant_id)
         VALUES ('wizard-loc', 'Toko Utama', 'IDR', 'Asia/Jakarta', 0, 'default')",
        [],
    )
    .unwrap();
    store
        .provision_terminal(&kasirmu_core::db::provisioning::ProvisioningRecord {
            terminal_id: "terminal-1".into(),
            tenant_id: None,
            location_id: Some("wizard-loc".into()),
            owner_user_id: None,
            device_id: None,
            mode: kasirmu_core::db::provisioning::ProvisioningMode::Local,
            home_region: "global".into(),
            provisioned_at: "2026-12-10T00:00:00.000Z".into(),
        })
        .unwrap();
    let app = test_app(conn);
    {
        let ctx = app.ctx();
        let store_conn = ctx
            .db_manager
            .open_store("default")
            .expect("store db opens");
        let guard = store_conn.lock().expect("store db lock");
        guard
            .execute(
                "UPDATE locations SET name = 'Cabang' WHERE id = 'default'",
                [],
            )
            .expect("renaming the store location");
    }

    create_session(
        &app.ctx(),
        &CreateSessionArgs {
            user_id: "user-owner".into(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            picker_ticket: test_picker_ticket("user-owner"),
            org_id: None,
        },
    )
    .await
    .expect("owner session must mint");

    let ctx = app.ctx();
    let store_conn = ctx
        .db_manager
        .open_store("default")
        .expect("store db opens");
    let guard = store_conn.lock().expect("store db lock");
    let name: String = guard
        .query_row("SELECT name FROM locations WHERE id = 'default'", [], |r| {
            r.get(0)
        })
        .expect("reading the store location name");
    assert_eq!(
        name, "Cabang",
        "a renamed store location must never be overwritten by the seed"
    );
}

// ── Slice 12b: auth door refusals and the session-mint primitive ────
//
// The tests above pin the happy doors and the audit classifiers; the
// refusal arms of `staff_login` / `create_session` / `verify_pin` and
// the whole `insert_session` eviction/prune machinery had no direct
// pin. Every case below drives the real door and asserts the error
// VARIANT (plus, where uniformity itself is the contract, that the
// three credential failures are indistinguishable).

fn slice12b_login_args(username: &str, pin: &str) -> StaffLoginArgs {
    StaffLoginArgs {
        username: username.into(),
        pin: pin.into(),
        device_id: Some("term-12b".into()),
    }
}

fn slice12b_create_args() -> CreateSessionArgs {
    CreateSessionArgs {
        user_id: "user-owner".into(),
        role_id: "role-owner".into(),
        store_id: "default".into(),
        instance_id: "default-restaurant-pos".into(),
        type_key: "restaurant-pos".into(),
        terminal_id: "terminal-1".into(),
        picker_ticket: test_picker_ticket("user-owner"),
        org_id: None,
    }
}

#[tokio::test]
async fn staff_login_refuses_a_blank_username() {
    // Whitespace trims to empty and must refuse before any lookup —
    // a blank name must never reach the rate limiter or the user table.
    let app = login_app(None);
    let err = staff_login(&app.ctx(), &slice12b_login_args("   ", "1234"))
        .await
        .expect_err("a blank username must not log in");
    assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");
}

#[tokio::test]
async fn staff_login_credential_failures_are_uniform() {
    // STAFF-06: unknown account, deactivated account and wrong PIN are
    // the SAME refusal to the caller; only the audit classifier (pinned
    // above) may tell them apart. Asserting equality of the three
    // messages is the point here, not any one wording.
    let unknown = staff_login(
        &login_app(None).ctx(),
        &slice12b_login_args("ghost", "1234"),
    )
    .await
    .expect_err("unknown account must refuse");

    let app = login_app(None);
    {
        let db = app.ctx().lock_global().await;
        Store::new(&db)
            .update_user("user-owner", "owner", "Owner", "role-owner", false)
            .unwrap();
    }
    let inactive = staff_login(&app.ctx(), &slice12b_login_args("owner", "1234"))
        .await
        .expect_err("deactivated account must refuse even with the right PIN");

    let wrong_pin = staff_login(
        &login_app(None).ctx(),
        &slice12b_login_args("owner", "9999"),
    )
    .await
    .expect_err("wrong PIN must refuse");

    for err in [&unknown, &inactive, &wrong_pin] {
        assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");
    }
    assert_eq!(unknown.to_string(), inactive.to_string());
    assert_eq!(unknown.to_string(), wrong_pin.to_string());
}

#[tokio::test]
async fn staff_login_lockout_refuses_even_the_correct_pin() {
    // Per-account limit is 3 attempts per window and the limiter
    // re-checks after recording, so the third wrong PIN is itself
    // the lockout refusal; the fourth attempt is refused BEFORE the
    // PIN is compared — the correct PIN must not clear a lockout it
    // never reached.
    let app = login_app(None);
    for _ in 0..3 {
        staff_login(&app.ctx(), &slice12b_login_args("owner", "9999"))
            .await
            .expect_err("wrong PIN must refuse");
    }
    let err = staff_login(&app.ctx(), &slice12b_login_args("owner", "1234"))
        .await
        .expect_err("a locked-out account must refuse even the correct PIN");
    assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");
}

#[tokio::test]
async fn staff_login_with_a_dangling_role_is_internal_not_a_session() {
    // The PIN verifies but the role row is gone: that is a data fault
    // (Internal), never a login with invented permissions.
    let conn = crate::testing::temp_conn();
    Store::new(&conn).seed_default_roles().unwrap();
    let hash = kasirmu_core::auth::hash_pin("1234").unwrap();
    conn.execute_batch(&format!(
        "PRAGMA foreign_keys = OFF;
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-orphan', 'orphan', '{hash}', 'Orphan', 'role-ghost', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');"
    ))
    .unwrap();
    let app = test_app(conn);
    let err = staff_login(&app.ctx(), &slice12b_login_args("orphan", "1234"))
        .await
        .expect_err("a dangling role must not log in");
    assert!(matches!(err, BridgeError::Internal(_)), "got {err:?}");
}

#[tokio::test]
async fn staff_login_survives_a_broken_audit_table() {
    // record_security_event is deliberately infallible from the
    // caller's side: a failed audit write logs and drops, it must not
    // refuse a correct PIN. Dropping the audit table forces the Err
    // arm of the sink on the success path.
    let app = login_app(Some("premium"));
    {
        let db = app.ctx().lock_global().await;
        db.execute_batch("DROP TABLE audit_log").unwrap();
    }
    let result = staff_login(&app.ctx(), &slice12b_login_args("owner", "1234"))
        .await
        .expect("a broken audit table must not refuse a correct PIN");
    assert_eq!(result.session.user_id, "user-owner");
}

#[tokio::test]
async fn verify_pin_refuses_an_unknown_token() {
    let app = login_app(None);
    let err = verify_pin(&app.ctx(), "never-issued", "1234")
        .await
        .expect_err("an unknown token must not verify a PIN");
    assert!(matches!(err, BridgeError::InvalidSession), "got {err:?}");
}

#[tokio::test]
async fn verify_pin_wrong_then_correct_then_lockout() {
    // Wrong PIN is Ok(false), not an error; the correct PIN is
    // Ok(true) and clears the counter. The limiter (5/60s) re-checks
    // after recording, so the fifth fresh failure is itself the
    // lockout refusal, and the correct PIN after it is refused as
    // Invalid rather than compared.
    let app = login_app(None);
    app.sessions().write().unwrap().insert(
        "tok-verify".into(),
        SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "default".into(),
            "default-restaurant-pos".into(),
            "restaurant-pos".into(),
            None,
            0,
        ),
    );
    assert!(!verify_pin(&app.ctx(), "tok-verify", "9999").await.unwrap());
    assert!(verify_pin(&app.ctx(), "tok-verify", "1234").await.unwrap());
    for _ in 0..4 {
        assert!(!verify_pin(&app.ctx(), "tok-verify", "9999").await.unwrap());
    }
    let err = verify_pin(&app.ctx(), "tok-verify", "9999")
        .await
        .expect_err("the fifth failure reaches the limit and locks out");
    assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");
    let err = verify_pin(&app.ctx(), "tok-verify", "1234")
        .await
        .expect_err("the verify_pin limiter must refuse once armed");
    assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");
}

#[tokio::test]
async fn verify_pin_session_for_a_missing_user_is_invalid() {
    // A live token whose account row is gone: Invalid (user not
    // found), never Ok(false) — false would tell the caller the PIN
    // was merely wrong and invite retries against a dead account.
    let app = login_app(None);
    app.sessions().write().unwrap().insert(
        "tok-ghost".into(),
        SessionContext::new(
            "user-ghost".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "default".into(),
            "default-restaurant-pos".into(),
            "restaurant-pos".into(),
            None,
            0,
        ),
    );
    let err = verify_pin(&app.ctx(), "tok-ghost", "1234")
        .await
        .expect_err("a session for a missing user must not verify");
    assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");
}

#[tokio::test]
async fn verify_pin_refuses_a_dead_account_inside_the_revalidation_window() {
    // resolve_session only re-reads the account row once per window
    // (and skips the first resolve), so this door must re-check the
    // live roster itself — the switch_organization posture, where a
    // deactivated account is missing. Trashed is the same fact even
    // if is_active was never cleared (refresh_picker_ticket checks
    // both columns). A dead account is refused as Invalid before the
    // limiter, exactly like a missing user: no PIN is compared, so
    // there is no guess to count and nothing to clear.
    for (case, kill) in [
        (
            "deactivated",
            "UPDATE users SET is_active = 0 WHERE id = 'user-owner'",
        ),
        (
            "trashed",
            "UPDATE users SET deleted_at = '2026-07-31T00:00:00.000Z' WHERE id = 'user-owner'",
        ),
    ] {
        let app = login_app(None);
        s19a_insert_session(&app, "tok-dead", "user-owner", None);
        assert!(
            verify_pin(&app.ctx(), "tok-dead", "1234").await.unwrap(),
            "{case}: the live account verifies first (control)"
        );
        {
            let db = app.ctx().lock_global().await;
            db.execute(kill, []).unwrap();
        }
        let err = verify_pin(&app.ctx(), "tok-dead", "1234")
            .await
            .expect_err("a dead account must not verify its correct PIN");
        assert!(
            matches!(err, BridgeError::Invalid(_)),
            "{case}: got {err:?}"
        );
        let db = app.ctx().lock_global().await;
        let attempts: i64 = db
            .query_row("SELECT COUNT(*) FROM login_attempts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(attempts, 0, "{case}: the refusal precedes the limiter");
    }
}

#[tokio::test]
async fn create_session_refuses_empty_ids() {
    // H-3: each required id refuses on its own, before the ticket is
    // even consulted, and no session is minted on any leg.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = test_app(conn);
    for blank in ["store_id", "instance_id", "user_id"] {
        let mut args = slice12b_create_args();
        match blank {
            "store_id" => args.store_id = String::default(),
            "instance_id" => args.instance_id = String::default(),
            _ => args.user_id = String::default(),
        }
        let err = create_session(&app.ctx(), &args)
            .await
            .expect_err("an empty required id must refuse");
        assert!(
            matches!(err, BridgeError::Invalid(_)),
            "blank {blank}: got {err:?}"
        );
    }
    assert_eq!(app.sessions().read().unwrap().len(), 0);
}

#[tokio::test]
async fn create_session_refuses_garbage_and_expired_tickets() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = test_app(conn);

    let mut args = slice12b_create_args();
    args.picker_ticket = "not-a-ticket".into();
    let err = create_session(&app.ctx(), &args)
        .await
        .expect_err("a garbage ticket must refuse");
    assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");

    // Correctly signed, correctly bound — but expired. The signature
    // alone must never be enough.
    let past = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
        - 10;
    args.picker_ticket = picker::sign_picker_ticket(TEST_PICKER_SECRET, "user-owner", past);
    let err = create_session(&app.ctx(), &args)
        .await
        .expect_err("an expired ticket must refuse");
    assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");
    assert_eq!(app.sessions().read().unwrap().len(), 0);
}

#[tokio::test]
async fn create_session_refuses_a_ticket_bound_to_another_user() {
    // The ticket authenticates its bound user; claiming a different
    // user_id beside a valid ticket is the impersonation shape and
    // refuses with the same Invalid as a bad ticket.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = test_app(conn);
    let mut args = slice12b_create_args();
    args.picker_ticket = test_picker_ticket("user-someone-else");
    let err = create_session(&app.ctx(), &args)
        .await
        .expect_err("a ticket bound to another user must refuse");
    assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");
    assert_eq!(app.sessions().read().unwrap().len(), 0);
}

#[tokio::test]
async fn create_session_refuses_an_unknown_organization() {
    // L194: an org_id outside the device-local enumerated set refuses
    // fail-closed, before instance access is considered.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = test_app(conn);
    let mut args = slice12b_create_args();
    args.org_id = Some("org-ghost".into());
    let err = create_session(&app.ctx(), &args)
        .await
        .expect_err("an unknown organization must refuse");
    assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");
    assert_eq!(app.sessions().read().unwrap().len(), 0);
}

#[tokio::test]
async fn create_session_empty_org_id_is_no_org_scope() {
    // The other side of the filter: an empty org_id is the UI's
    // "no organization chosen" and mints an unscoped session with no
    // label, rather than refusing as an unknown organization.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = test_app(conn);
    let mut args = slice12b_create_args();
    args.org_id = Some(String::default());
    let settled = create_session(&app.ctx(), &args).await;
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&app, settled, "free").await;
        return;
    }
    let result = settled.expect("an empty org_id must mint an unscoped session");
    assert_eq!(result.context.org_label, None);
    assert_eq!(app.sessions().read().unwrap().len(), 1);
}

#[tokio::test]
async fn refresh_picker_ticket_refuses_a_trashed_account_and_empty_token() {
    // Trashing is the same fact as deactivation to the live-roster
    // check (deleted_at IS NULL), and an empty token is just an
    // unknown token: both answer InvalidSession.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = test_app(conn);
    let settled = create_session(&app.ctx(), &slice12b_create_args()).await;
    if !seeded_row_loads() {
        assert_refused_by_the_seeded_row(&app, settled, "free").await;
        return;
    }
    let session_token = settled.expect("owner session must mint").session_token;
    {
        let db = app.ctx().lock_global().await;
        db.execute(
            "UPDATE users SET deleted_at = '2026-07-31T00:00:00.000Z' WHERE id = 'user-owner'",
            [],
        )
        .unwrap();
    }
    let err = refresh_picker_ticket(&app.ctx(), &session_token)
        .expect_err("a trashed account must not mint a picker ticket");
    assert!(matches!(err, BridgeError::InvalidSession), "got {err:?}");
    let err = refresh_picker_ticket(&app.ctx(), "")
        .expect_err("an empty token must not mint a picker ticket");
    assert!(matches!(err, BridgeError::InvalidSession), "got {err:?}");
}

#[test]
fn insert_session_ttl_arms_and_explicit_expiry() {
    // Positive TTL expires at now+ttl; zero/negative/absurd TTL must
    // never mint an immortal (or overflow-wrapped) session -- it falls
    // back to the 24h default / 366d ceiling; insert_session_at keeps
    // the caller's pinned expiry verbatim (the impersonation mint).
    let app = TestBridge::new()
        .with_conn(crate::testing::temp_conn())
        .with_session_ttl(3600);
    let token = insert_session(
        &app.ctx(),
        "user-owner",
        "role-owner",
        "terminal-1",
        "default",
        "instance-1",
        "store-pos",
        1_000,
    )
    .unwrap();
    {
        let sessions = app.sessions();
        let map = sessions.read().unwrap();
        let ctx = map.get(&token).expect("the minted token must resolve");
        assert_eq!(ctx.expires_at, Some(4_600));
        assert_eq!(ctx.created_at, 1_000);
        assert_eq!(ctx.user_id, "user-owner");
        assert_eq!(ctx.store_id, "default");
    }

    for (ttl, want) in [
        (0, 1_000 + 86_400),
        (-5, 1_000 + 86_400),
        (i64::MAX, 1_000 + 366 * 86_400),
    ] {
        let app = TestBridge::new()
            .with_conn(crate::testing::temp_conn())
            .with_session_ttl(ttl);
        let token = insert_session(
            &app.ctx(),
            "user-owner",
            "role-owner",
            "terminal-1",
            "default",
            "instance-1",
            "store-pos",
            1_000,
        )
        .unwrap();
        let sessions = app.sessions();
        let map = sessions.read().unwrap();
        assert_eq!(
            map.get(&token).unwrap().expires_at,
            Some(want),
            "ttl {ttl} must fail closed to a bounded expiry"
        );
    }

    let app = test_app(crate::testing::temp_conn());
    let token = insert_session_at(
        &app.ctx(),
        "user-owner",
        "role-owner",
        "terminal-1",
        "default",
        "instance-1",
        "store-pos",
        2_000,
        Some(2_120),
    )
    .unwrap();
    let sessions = app.sessions();
    let map = sessions.read().unwrap();
    assert_eq!(map.get(&token).unwrap().expires_at, Some(2_120));
}

#[test]
fn insert_session_lazy_prunes_expired_sessions_at_capacity() {
    // At 200 entries the mint first sweeps expired sessions, so a
    // store full of dead tokens collapses instead of evicting live
    // ones or growing without bound.
    let app = test_app(crate::testing::temp_conn());
    {
        let sessions = app.sessions();
        let mut map = sessions.write().unwrap();
        for n in 0..200 {
            map.insert(
                format!("dead-{n}"),
                SessionContext::new(
                    "user-owner".into(),
                    "role-owner".into(),
                    "terminal-1".into(),
                    "default".into(),
                    "instance-1".into(),
                    "store-pos".into(),
                    Some(1), // expired in 1970
                    n,
                ),
            );
        }
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let token = insert_session(
        &app.ctx(),
        "user-owner",
        "role-owner",
        "terminal-1",
        "default",
        "instance-1",
        "store-pos",
        now,
    )
    .unwrap();
    let sessions = app.sessions();
    let map = sessions.read().unwrap();
    assert_eq!(map.len(), 1, "every expired session must be pruned");
    assert!(map.contains_key(&token));
}

#[test]
fn insert_session_evicts_the_oldest_at_max_sessions() {
    // Deterministic LRU: at 256 live sessions the mint evicts the
    // oldest by created_at — exactly that one — and the store stays
    // at the cap with the new token present.
    let app = test_app(crate::testing::temp_conn());
    {
        let sessions = app.sessions();
        let mut map = sessions.write().unwrap();
        for n in 0..256 {
            map.insert(
                format!("live-{n}"),
                SessionContext::new(
                    "user-owner".into(),
                    "role-owner".into(),
                    "terminal-1".into(),
                    "default".into(),
                    "instance-1".into(),
                    "store-pos".into(),
                    None,
                    n,
                ),
            );
        }
    }
    let token = insert_session(
        &app.ctx(),
        "user-owner",
        "role-owner",
        "terminal-1",
        "default",
        "instance-1",
        "store-pos",
        10_000,
    )
    .unwrap();
    let sessions = app.sessions();
    let map = sessions.read().unwrap();
    assert_eq!(map.len(), 256, "the cap holds after eviction");
    assert!(!map.contains_key("live-0"), "the oldest is evicted");
    assert!(map.contains_key("live-1"), "only the oldest is evicted");
    assert!(map.contains_key(&token), "the new session is present");
}

#[test]
fn insert_session_poisoned_lock_is_internal() {
    // A poisoned session map is a fault, not a denial: Internal, so
    // the shell surfaces it as such instead of a credential refusal.
    let app = test_app(crate::testing::temp_conn());
    let sessions = app.sessions();
    let poisoner = std::thread::spawn(move || {
        let _guard = sessions.write().unwrap();
        panic!("poison the session map for the test");
    });
    assert!(poisoner.join().is_err());
    let err = insert_session(
        &app.ctx(),
        "user-owner",
        "role-owner",
        "terminal-1",
        "default",
        "instance-1",
        "store-pos",
        1_000,
    )
    .expect_err("a poisoned session map must not mint");
    assert!(matches!(err, BridgeError::Internal(_)), "got {err:?}");
}

// ── L3: uniform failure COST and server-issued device ids ───────────
//
// The tests above pin the wording of the uniform refusal. These pin what the
// wording cannot show: that the unknown-account arm pays the same argon2
// verification a real account pays (so the door cannot be timed to enumerate
// usernames), and that the device id recorded and returned is the server's,
// not the caller's.

/// A PinVerifier that counts calls and then does the real argon2 check.
///
/// Wall-clock timing is not a stable CI assertion, but "the comparison ran, and
/// against which hash" is exactly the property equalisation promises — so that
/// is the thing measured here. Delegating (rather than returning a canned bool)
/// keeps the door's own control flow honest under the seam.
#[derive(Default)]
struct CountingVerifier {
    calls: AtomicUsize,
    hashes: Mutex<Vec<String>>,
}

impl CountingVerifier {
    /// How many verifications were attempted.
    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    /// The PHC strings those verifications were run against, in order.
    fn hashes(&self) -> Vec<String> {
        self.hashes.lock().unwrap().clone()
    }
}

impl PinVerifier for CountingVerifier {
    fn verify(&self, pin: &str, phc_hash: &str) -> Result<bool, BridgeError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.hashes.lock().unwrap().push(phc_hash.to_owned());
        kasirmu_core::auth::verify_pin(pin, phc_hash)
            .map_err(|e| BridgeError::Internal(format!("PIN verification failed: {e}")))
    }
}

#[tokio::test]
async fn staff_login_unknown_account_still_runs_a_pin_verification() {
    let verifier = CountingVerifier::default();
    let app = login_app(None);
    let err = staff_login_with(&app.ctx(), &slice12b_login_args("ghost", "1234"), &verifier)
        .await
        .expect_err("an unknown account must refuse");

    assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");
    assert_eq!(
        verifier.calls(),
        1,
        "the unknown-account arm must do the argon2 work, not skip it"
    );
    assert_eq!(
        verifier.hashes(),
        vec![DUMMY_PIN_HASH.to_owned()],
        "and it must be the fixed dummy hash — same algorithm, same parameters"
    );
}

#[tokio::test]
async fn staff_login_wrong_pin_runs_exactly_one_verification_against_its_own_hash() {
    let verifier = CountingVerifier::default();
    let app = login_app(None);
    let wrong = staff_login_with(&app.ctx(), &slice12b_login_args("owner", "9999"), &verifier)
        .await
        .expect_err("a wrong PIN must refuse");

    assert_eq!(
        verifier.calls(),
        1,
        "one comparison, exactly like the unknown arm"
    );
    let hashes = verifier.hashes();
    assert_eq!(hashes.len(), 1);
    assert_ne!(
        hashes[0], DUMMY_PIN_HASH,
        "a known account is compared against its own stored hash"
    );

    // Same variant, same message — the two arms are indistinguishable to a caller.
    let unknown = staff_login(
        &login_app(None).ctx(),
        &slice12b_login_args("ghost", "1234"),
    )
    .await
    .expect_err("unknown account must refuse");
    assert_eq!(wrong.to_string(), unknown.to_string());
}

#[tokio::test]
async fn staff_login_deactivated_account_also_pays_the_dummy_verification() {
    // Deactivation is the third credential-failure arm and used to return
    // before any hashing: it must not become the cheap oracle the others lost.
    let verifier = CountingVerifier::default();
    let app = login_app(None);
    {
        let db = app.ctx().lock_global().await;
        Store::new(&db)
            .update_user("user-owner", "owner", "Owner", "role-owner", false)
            .unwrap();
    }
    let err = staff_login_with(&app.ctx(), &slice12b_login_args("owner", "1234"), &verifier)
        .await
        .expect_err("a deactivated account must refuse even with the right PIN");

    assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");
    assert_eq!(verifier.calls(), 1);
    assert_eq!(verifier.hashes(), vec![DUMMY_PIN_HASH.to_owned()]);
}

/// Login args for the device-id tests.
fn device_args(device: Option<&str>) -> StaffLoginArgs {
    StaffLoginArgs {
        username: "owner".into(),
        pin: "1234".into(),
        device_id: device.map(str::to_owned),
    }
}

#[tokio::test]
async fn staff_login_replaces_an_unregistered_device_id_and_returns_the_new_one() {
    let app = login_app(Some("premium"));

    let first = staff_login(&app.ctx(), &device_args(Some("stolen-device-id")))
        .await
        .unwrap();
    assert_ne!(
        first.device_id, "stolen-device-id",
        "a caller-supplied id must never be adopted as identity"
    );
    assert!(
        !first.device_id.is_empty(),
        "the client needs an id to persist"
    );

    let rows = audit_rows(&app).await;
    assert_eq!(rows.len(), 1, "one login event, got {rows:?}");
    let details = &rows[0].4;
    assert!(
        details.contains(&first.device_id),
        "the issued id is the one recorded: {details}"
    );
    assert!(
        !details.contains("stolen-device-id"),
        "the spoofed claim must not reach the audit row: {details}"
    );

    // The issued id is now registered against this account, so presenting it
    // back is the one case where a caller's id IS accepted — unchanged.
    let second = staff_login(&app.ctx(), &device_args(Some(&first.device_id)))
        .await
        .unwrap();
    assert_eq!(
        second.device_id, first.device_id,
        "a registered id keeps its pairing across logins"
    );
}

#[tokio::test]
async fn staff_login_never_adopts_another_users_registered_device_id() {
    let app = login_app(Some("premium"));
    let hash = kasirmu_core::auth::hash_pin("1234").unwrap();
    {
        let db = app.ctx().lock_global().await;
        db.execute(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
             VALUES ('user-second', 'second', ?1, 'Second', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
            [hash],
        )
        .unwrap();
    }

    let owner = staff_login(&app.ctx(), &device_args(None)).await.unwrap();
    let second = staff_login(
        &app.ctx(),
        &StaffLoginArgs {
            username: "second".into(),
            pin: "1234".into(),
            device_id: Some(owner.device_id.clone()),
        },
    )
    .await
    .unwrap();

    assert_ne!(
        second.device_id, owner.device_id,
        "one user's device must not become another user's identity"
    );
}

// ── Slice 19a: auth/session doors the suite never reached ───────────
//
// check_username / has_users / session_keepalive had no direct test at
// all, and the impersonation refusal arms, the device-registry
// recovery arms and the security-event sink's skip/failure arms were
// exercised only incidentally. These pin the behaviour, not the shape:
// uniform pre-auth answers, keepalive expiry arithmetic and eviction,
// poisoned-lock postures per door, and fail-closed impersonation.

fn s19a_insert_session(app: &TestBridge, token: &str, user_id: &str, expires_at: Option<i64>) {
    app.sessions().write().unwrap().insert(
        token.into(),
        SessionContext::new(
            user_id.into(),
            "role-owner".into(),
            "terminal-1".into(),
            "default".into(),
            "default-restaurant-pos".into(),
            "restaurant-pos".into(),
            expires_at,
            0,
        ),
    );
}

fn s19a_poison_sessions(app: &TestBridge) {
    let sessions = app.sessions();
    let poisoner = std::thread::spawn(move || {
        let _guard = sessions.write().unwrap();
        panic!("poison the session map for the test");
    });
    assert!(poisoner.join().is_err());
}

#[tokio::test]
async fn s19a_check_username_is_uniform_for_known_inactive_and_unknown() {
    // STAFF-06: the pre-auth door must not be an enumeration oracle —
    // an active account, a deactivated account and no account at all
    // all answer proceed:true, and case/whitespace variants of a real
    // name answer the same as the canonical spelling.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-off', 'dormant', 'hash', 'Dormant', 'role-owner', 0, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let app = test_app(conn);

    for username in ["owner", "  OWNER ", "dormant", "no-such-user"] {
        let result = check_username(
            &app.ctx(),
            &CheckUsernameArgs {
                username: username.into(),
            },
        )
        .await
        .unwrap_or_else(|e| panic!("{username:?} must proceed uniformly: {e:?}"));
        assert!(result.proceed, "{username:?} must answer proceed:true");
    }

    // The one refusal is syntactic: a blank username is Invalid, and
    // it is refused before any lookup could leak existence.
    for blank in ["", "   "] {
        let err = check_username(
            &app.ctx(),
            &CheckUsernameArgs {
                username: blank.into(),
            },
        )
        .await
        .expect_err("a blank username must be refused");
        assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");
    }
}

#[tokio::test]
async fn s19a_has_users_tracks_the_roster_and_propagates_db_failure() {
    // Startup chooses bootstrap-vs-login on this answer, so both
    // directions matter: an empty roster is false, one account is true.
    let conn = crate::testing::temp_conn();
    let app = test_app(conn);
    assert!(
        !has_users(&app.ctx()).await.unwrap().has_users,
        "a fresh device has no users and must offer bootstrap"
    );

    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = test_app(conn);
    assert!(
        has_users(&app.ctx()).await.unwrap().has_users,
        "one seeded account flips the answer"
    );

    // A broken roster is a Core fault, never a false that would offer
    // owner bootstrap over an existing install.
    let conn = crate::testing::temp_conn();
    conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE users;")
        .unwrap();
    let app = test_app(conn);
    let err = has_users(&app.ctx())
        .await
        .expect_err("an unreadable roster must not answer false");
    assert!(matches!(err, BridgeError::Core { .. }), "got {err:?}");
}

#[test]
fn s19a_session_keepalive_extends_evicts_and_refuses() {
    // Live session, positive TTL: expiry moves to now+ttl in both the
    // answer and the stored row.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = TestBridge::new().with_conn(conn).with_session_ttl(3600);
    let before = now_unix_secs().unwrap();
    s19a_insert_session(&app, "live-tok", "user-owner", Some(before + 60));
    let result = session_keepalive(&app.ctx(), "live-tok").unwrap();
    let after = now_unix_secs().unwrap();
    let expires = result.expires_at.expect("positive TTL sets an expiry");
    assert!(
        (before + 3600..=after + 3600).contains(&expires),
        "expiry must be now+ttl: {expires} not in [{}, {}]",
        before + 3600,
        after + 3600
    );
    assert_eq!(
        app.sessions()
            .read()
            .unwrap()
            .get("live-tok")
            .unwrap()
            .expires_at,
        Some(expires),
        "the stored session carries the refreshed expiry"
    );

    // Unknown token: the same InvalidSession every command returns.
    let err = session_keepalive(&app.ctx(), "never-issued")
        .expect_err("an unknown token must not keep alive");
    assert!(matches!(err, BridgeError::InvalidSession), "got {err:?}");

    // Expired token: refused AND evicted, so it cannot be revived by
    // a later keepalive racing the sweep.
    s19a_insert_session(&app, "dead-tok", "user-owner", Some(1));
    let err = session_keepalive(&app.ctx(), "dead-tok")
        .expect_err("an expired token must not keep alive");
    assert!(matches!(err, BridgeError::InvalidSession), "got {err:?}");
    assert!(
        !app.sessions().read().unwrap().contains_key("dead-tok"),
        "the expired session is evicted, not left to resolve again"
    );

    // Zero/negative TTL: keepalive must stamp the 24h default, never
    // clear the expiry into an immortal session.
    for ttl in [0, -30] {
        let conn = crate::testing::temp_conn();
        seed_owner(&conn);
        let app = TestBridge::new().with_conn(conn).with_session_ttl(ttl);
        s19a_insert_session(&app, "live-tok", "user-owner", Some(i64::MAX / 2));
        let before = now_unix_secs().unwrap();
        let result = session_keepalive(&app.ctx(), "live-tok").unwrap();
        let after = now_unix_secs().unwrap();
        let expires = result
            .expires_at
            .unwrap_or_else(|| panic!("ttl {ttl} must still expire"));
        assert!(
            (before + 86_400..=after + 86_400).contains(&expires),
            "ttl {ttl}: expiry {expires} must be now+24h"
        );
        assert_eq!(
            app.sessions()
                .read()
                .unwrap()
                .get("live-tok")
                .unwrap()
                .expires_at,
            Some(expires),
            "ttl {ttl} stamps the bounded expiry"
        );
    }
}

#[tokio::test]
async fn s19a_poisoned_session_map_posture_per_door() {
    // Each door's poison posture is deliberate and different:
    // keepalive/destroy report Internal (a fault, not a credential
    // refusal), while the revocation sweep reports 0 dropped rather
    // than failing the verdict that triggered it.
    let app = test_app(crate::testing::temp_conn());
    s19a_insert_session(&app, "tok-1", "user-owner", None);
    s19a_poison_sessions(&app);

    let err =
        session_keepalive(&app.ctx(), "tok-1").expect_err("keepalive on a poisoned map must fault");
    assert!(matches!(err, BridgeError::Internal(_)), "got {err:?}");

    let err = destroy_session(&app.ctx(), "tok-1")
        .await
        .expect_err("destroy on a poisoned map must fault");
    assert!(matches!(err, BridgeError::Internal(_)), "got {err:?}");

    assert_eq!(
        invalidate_all_sessions(&app.ctx()),
        0,
        "the revocation sweep never fails its caller"
    );
}

#[tokio::test]
async fn s19a_destroy_session_for_a_vanished_user_still_logs_out() {
    // The account row is gone (deleted by another host) but the token
    // is live: logout must still succeed and evict, recording the
    // event with an empty username rather than failing the door.
    let app = login_app(Some("premium"));
    s19a_insert_session(&app, "ghost-tok", "user-vanished", None);

    destroy_session(&app.ctx(), "ghost-tok").await.unwrap();
    assert!(
        !app.sessions().read().unwrap().contains_key("ghost-tok"),
        "the token is evicted even though its user row is gone"
    );
    let rows = audit_rows(&app).await;
    assert_eq!(rows.len(), 1, "the logout is still recorded: {rows:?}");
    assert_eq!(rows[0].1, "logout");
    assert_eq!(rows[0].0, "user-vanished");
}

#[tokio::test]
async fn s19a_impersonate_refuses_dead_blank_unknown_and_out_of_scope() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-lite', 'lite', 'hash', 'Lite', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-off', 'dormant', 'hash', 'Dormant', 'role-owner', 0, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let app = test_app(conn);
    s19a_insert_session(&app, "op-tok", "user-owner", None);

    // Dead operator token first: no capability check is even reached.
    let err = impersonate_user_scoped(&app.ctx(), "never-issued", "user-lite")
        .await
        .expect_err("a dead operator token must not impersonate");
    assert!(matches!(err, BridgeError::InvalidSession), "got {err:?}");

    // Blank target is a syntactic refusal.
    for blank in ["", "   "] {
        let err = impersonate_user_scoped(&app.ctx(), "op-tok", blank)
            .await
            .expect_err("a blank target must be refused");
        assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");
    }

    // Unknown target names no user.
    let err = impersonate_user_scoped(&app.ctx(), "op-tok", "user-ghost")
        .await
        .expect_err("an unknown target must be refused");
    assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");

    // A target the operator's instance does not reach — a lite user
    // with no workspace assignment — is a tenant-scope denial.
    let err = impersonate_user_scoped(&app.ctx(), "op-tok", "user-lite")
        .await
        .expect_err("an out-of-scope target must be denied");
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "got {err:?}"
    );

    // A deactivated target is dead, and dead reads as missing (the
    // verify_pin / switch_organization posture), not as a scope denial.
    let err = impersonate_user_scoped(&app.ctx(), "op-tok", "user-off")
        .await
        .expect_err("a deactivated target must be refused");
    assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");
    assert_eq!(
        app.sessions().read().unwrap().len(),
        1,
        "only the operator session exists; refusals mint nothing"
    );
}

#[tokio::test]
async fn impersonate_refuses_a_dead_target_and_records_nothing() {
    // get_user selects no deleted_at and verify_instance_access checks
    // is_active only, so a trashed-but-active target used to mint a
    // session resolve_session would honour on first use (its account
    // revalidation skips the first resolve). Dead must read as missing
    // before the audit event and the mint, for both death shapes.
    let app = s30a_impersonate_app().await;
    impersonate_user_scoped(&app.ctx(), "op-tok", "user-target")
        .await
        .expect("the live target impersonates first (control)");

    for (case, kill) in [
        (
            "trashed",
            "UPDATE users SET deleted_at = '2026-07-31T00:00:00.000Z' WHERE id = 'user-target'",
        ),
        (
            "deactivated",
            "UPDATE users SET is_active = 0 WHERE id = 'user-target'",
        ),
    ] {
        let app = s30a_impersonate_app().await;
        {
            let db = app.ctx().lock_global().await;
            db.execute(kill, []).unwrap();
        }
        let err = impersonate_user_scoped(&app.ctx(), "op-tok", "user-target")
            .await
            .expect_err("a dead target must not be impersonated");
        assert!(
            matches!(err, BridgeError::Invalid(_)),
            "{case}: got {err:?}"
        );
        assert_eq!(
            app.sessions().read().unwrap().len(),
            1,
            "{case}: only the operator session exists; the refusal minted nothing"
        );
        assert!(
            audit_rows(&app).await.is_empty(),
            "{case}: a refused impersonation records no impersonate.start event"
        );
    }
}

#[tokio::test]
async fn impersonate_refuses_a_dead_operator_and_records_nothing() {
    // The mirror of the dead-target door: only the target's liveness
    // and the session's validity were judged, while the operator's
    // own roster row was read through get_user (no deleted_at) by
    // the capability gate, and resolve_session's account
    // revalidation skips the first resolve and then windows for
    // 30s. A trashed-but-active operator holding a still-valid
    // session could therefore impersonate a live target, writing
    // the audit event and minting the session. A deactivated
    // operator is already denied by the capability gate; both
    // death shapes must refuse before the audit and the mint.
    let app = s30a_impersonate_app().await;
    impersonate_user_scoped(&app.ctx(), "op-tok", "user-target")
        .await
        .expect("the live operator impersonates first (control)");

    for (case, kill) in [
        (
            "trashed",
            "UPDATE users SET deleted_at = '2026-07-31T00:00:00.000Z' WHERE id = 'user-owner'",
        ),
        (
            "deactivated",
            "UPDATE users SET is_active = 0 WHERE id = 'user-owner'",
        ),
    ] {
        let app = s30a_impersonate_app().await;
        {
            let db = app.ctx().lock_global().await;
            db.execute(kill, []).unwrap();
        }
        let err = impersonate_user_scoped(&app.ctx(), "op-tok", "user-target")
            .await
            .expect_err("a dead operator must not impersonate");
        assert!(
            matches!(err, BridgeError::PermissionDenied(_)),
            "{case}: got {err:?}"
        );
        assert_eq!(
            app.sessions().read().unwrap().len(),
            1,
            "{case}: only the operator session exists; the refusal minted nothing"
        );
        assert!(
            audit_rows(&app).await.is_empty(),
            "{case}: a refused impersonation records no impersonate.start event"
        );
    }
}

#[tokio::test]
async fn s19a_switch_organization_missing_user_keeps_old_token() {
    // The assignment still covers the org but the user row vanished:
    // the switch refuses as Invalid and — critically — the old token
    // is NOT invalidated, because invalidation happens only after
    // every check has passed.
    let conn = crate::testing::temp_conn();
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    let (app, uid) = l194_app_with(conn, None);
    s19a_insert_session(&app, "switch-tok", &uid, None);
    {
        let db = app.ctx().lock_global().await;
        db.execute_batch("PRAGMA foreign_keys = OFF;").unwrap();
        db.execute("DELETE FROM users WHERE id = ?1", [&uid])
            .unwrap();
    }

    let err = switch_organization(&app.ctx(), "switch-tok", "org-a", "1234")
        .await
        .expect_err("a vanished user must not switch organization");
    assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");
    assert!(
        app.sessions().read().unwrap().contains_key("switch-tok"),
        "a refused switch leaves the old token live"
    );
}

#[tokio::test]
async fn switch_organization_refuses_a_dead_account_inside_the_revalidation_window() {
    // resolve_session only re-reads the account row once per window
    // (and skips the first resolve), so this re-authentication door
    // must re-check the live roster itself, exactly as verify_pin
    // does: deactivated is missing, and trashed is the same fact
    // even if is_active was never cleared. A dead account must not
    // trade its pre-death token plus PIN for a FRESH session. The
    // refusal precedes the limiter (no PIN is compared, so there
    // is no guess to count) and leaves the old token live, like
    // every other refused switch.
    for (case, kill) in [
        (
            "deactivated",
            "UPDATE users SET is_active = 0 WHERE id = ?1",
        ),
        (
            "trashed-but-active",
            "UPDATE users SET deleted_at = '2026-07-31T00:00:00.000Z' WHERE id = ?1",
        ),
    ] {
        let conn = crate::testing::temp_conn();
        seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
        let (app, uid) = l194_app_with(conn, None);
        s19a_insert_session(&app, "switch-tok", &uid, None);
        {
            let db = app.ctx().lock_global().await;
            db.execute(kill, [&uid]).unwrap();
        }

        let err = switch_organization(&app.ctx(), "switch-tok", "org-a", "1234")
            .await
            .expect_err("a dead account must not switch organization");
        assert!(
            matches!(&err, BridgeError::Invalid(msg) if msg == "user not found"),
            "{case}: dead = missing, got {err:?}"
        );
        assert!(
            app.sessions().read().unwrap().contains_key("switch-tok"),
            "{case}: a refused switch leaves the old token live"
        );
        assert_eq!(
            app.sessions().read().unwrap().len(),
            1,
            "{case}: no replacement session was minted"
        );
        let db = app.ctx().lock_global().await;
        let attempts: i64 = db
            .query_row("SELECT COUNT(*) FROM login_attempts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(attempts, 0, "{case}: the refusal precedes the limiter");
    }
}

#[test]
fn s19a_device_registry_recovers_from_malformed_and_missing_rows() {
    let conn = crate::testing::temp_conn();

    // Nothing registered yet.
    assert_eq!(
        read_registered_device_ids(&conn, "user-owner"),
        [] as [std::string::String; 0]
    );
    assert_eq!(accept_registered_device(&conn, "user-owner", None), None);
    assert_eq!(
        accept_registered_device(&conn, "user-owner", Some("dev-1")),
        None,
        "an unregistered claim is never accepted"
    );

    // A malformed registry value reads as empty (the safe direction:
    // mint fresh, never adopt), and issuing over it repairs the row.
    Settings::set(&conn, &device_registry_key("user-owner"), "not-json{").unwrap();
    assert_eq!(
        read_registered_device_ids(&conn, "user-owner"),
        [] as [std::string::String; 0]
    );
    let minted = issue_device_id(&conn, "user-owner");
    assert_eq!(
        read_registered_device_ids(&conn, "user-owner"),
        vec![minted.clone()],
        "issuing over a malformed registry starts a clean list"
    );
    assert_eq!(
        accept_registered_device(&conn, "user-owner", Some(&minted)),
        Some(minted),
        "the issued id is accepted when presented back"
    );
    // Another account's registry does not vouch for this id.
    assert_eq!(
        accept_registered_device(&conn, "user-other", Some("dev-1")),
        None
    );
}

#[test]
fn s19a_device_registry_caps_at_eight_evicting_the_oldest() {
    let conn = crate::testing::temp_conn();
    // Literal 8, not MAX_REGISTERED_DEVICE_IDS: seeding and asserting
    // through the constant would let a cap change pass unnoticed.
    let seeded: Vec<String> = (0..8).map(|n| format!("dev-{n}")).collect();
    Settings::set(
        &conn,
        &device_registry_key("user-owner"),
        &serde_json::to_string(&seeded).unwrap(),
    )
    .unwrap();

    let minted = issue_device_id(&conn, "user-owner");
    let ids = read_registered_device_ids(&conn, "user-owner");
    assert_eq!(ids.len(), 8, "the cap holds at eight registered devices");
    assert_eq!(
        ids.first().map(String::as_str),
        Some("dev-1"),
        "oldest evicted"
    );
    assert_eq!(ids.last(), Some(&minted), "the minted id is newest");
    assert!(
        !ids.iter().any(|id| id == "dev-0"),
        "the evicted id is no longer registered"
    );
}

#[test]
fn s19a_device_registry_survives_a_broken_settings_table() {
    // Registration is best-effort: with the settings table gone the
    // read answers empty and issuing still returns a usable id
    // instead of failing the login that asked for it.
    let conn = crate::testing::temp_conn();
    conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE settings;")
        .unwrap();
    assert_eq!(
        read_registered_device_ids(&conn, "user-owner"),
        [] as [std::string::String; 0]
    );
    let minted = issue_device_id(&conn, "user-owner");
    assert!(!minted.is_empty(), "a device id is still issued");
}

#[test]
fn s19a_record_security_event_skip_write_and_failure_arms() {
    // Free tier: the recorder skips silently and writes nothing.
    let conn = crate::testing::temp_conn();
    {
        let store = Store::new(&conn);
        record_security_event(
            &store,
            &SecurityEvent::logout("user-owner", "owner", Some("term-1")),
            false,
        );
        let rows: i64 = conn
            .query_row("SELECT COUNT(*) FROM audit_log", [], |r| r.get(0))
            .unwrap();
        assert_eq!(rows, 0, "a Free tenant keeps no security trail");
    }

    // Paid tier: the event lands.
    let conn = crate::testing::temp_conn();
    set_tier(&conn, "premium");
    {
        let store = Store::new(&conn);
        record_security_event(
            &store,
            &SecurityEvent::logout("user-owner", "owner", Some("term-1")),
            false,
        );
        let rows: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM audit_log WHERE action = 'logout'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(rows, 1, "a paid tenant records the event");
    }

    // Broken audit table on a paid tier: the failure is swallowed —
    // authentication must never fail because its audit write did.
    let conn = crate::testing::temp_conn();
    set_tier(&conn, "premium");
    conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE audit_log;")
        .unwrap();
    let store = Store::new(&conn);
    record_security_event(
        &store,
        &SecurityEvent::logout("user-owner", "owner", Some("term-1")),
        false,
    );
}

#[tokio::test]
async fn s19a_staff_login_empty_device_claim_is_no_claim() {
    // An empty-string device_id is filtered before the registry
    // lookup, so the login is issued a fresh registered id exactly
    // as if the client presented none.
    let app = login_app(Some("premium"));
    let result = staff_login(&app.ctx(), &device_args(Some("")))
        .await
        .unwrap();
    assert_ne!(result.device_id, "");
    let second = staff_login(&app.ctx(), &device_args(Some(&result.device_id)))
        .await
        .unwrap();
    assert_eq!(
        second.device_id, result.device_id,
        "the issued id was registered and is accepted back"
    );
}

#[tokio::test]
async fn s19a_create_session_refuses_terminal_bound_to_another_store() {
    // Bound-location arm (distinct from the bound-instance arm): a
    // registered terminal pinned to another store cannot open a
    // session here even when it carries no instance binding.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    conn.execute_batch(
        "INSERT INTO locations (id, name) VALUES ('store-other', 'Other Store');
         INSERT INTO terminals (id, name, device_id, bound_location_id)
         VALUES ('term-elsewhere', 'Elsewhere', 'dev-elsewhere', 'store-other');",
    )
    .unwrap();
    let app = test_app(conn);

    let result = create_session(
        &app.ctx(),
        &owner_session_args("default-restaurant-pos", "restaurant-pos", "dev-elsewhere"),
    )
    .await;
    assert!(
        matches!(result, Err(BridgeError::Invalid(_))),
        "a terminal bound to another store must not mint here, got {result:?}"
    );
    assert_eq!(app.sessions().read().unwrap().len(), 0);
}

#[tokio::test]
async fn s19a_create_session_shell_terminal_spellings_both_match() {
    // The shell identity and the claim may spell the same terminal
    // two ways — row id vs device id — and either direction must
    // match, while the session always carries the row id.
    for (shell, claim) in [
        ("term-registered", "dev-registered"),
        ("dev-registered", "term-registered"),
    ] {
        let conn = crate::testing::temp_conn();
        seed_owner(&conn);
        conn.execute(
            "INSERT INTO terminals (id, name, device_id, bound_location_id, bound_instance_id, binding_signature)
             VALUES ('term-registered', 'Registered', 'dev-registered', 'default', 'default-restaurant-pos', 'sig')",
            [],
        )
        .unwrap();
        let app = test_app(conn).with_terminal_id(shell);

        let settled = create_session(
            &app.ctx(),
            &owner_session_args("default-restaurant-pos", "restaurant-pos", claim),
        )
        .await;
        if !seeded_row_loads() {
            assert_refused_by_the_seeded_row(&app, settled, "free").await;
            continue;
        }
        let result = settled
            .unwrap_or_else(|e| panic!("shell {shell:?} claim {claim:?} name one terminal: {e:?}"));
        assert_eq!(result.context.terminal_id, "term-registered");
    }
}

#[tokio::test]
async fn s19a_create_session_without_subscription_row_defaults_to_free() {
    // No tenant_subscription row at all (a store DB that predates
    // provisioning): the gate defaults to Free rather than refusing,
    // so a Free-entitled workspace still opens.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    conn.execute("DELETE FROM tenant_subscription", []).unwrap();
    let app = test_app(conn);

    let result = create_session(
        &app.ctx(),
        &owner_session_args("default-restaurant-pos", "restaurant-pos", "terminal-1"),
    )
    .await;
    assert!(
        result.is_ok(),
        "an absent subscription row defaults to Free, got {result:?}"
    );
}

#[test]
fn s19a_refresh_picker_ticket_busy_identity_db_fails_open() {
    // Documented posture: the liveness re-check is a downgrade guard,
    // so a busy identity DB must not become a new failure mode — the
    // ticket mints even for an account deactivated since login, and
    // create_session re-derives authority on the next step. With the
    // lock free the same account is refused (pinned elsewhere).
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    conn.execute("UPDATE users SET is_active = 0 WHERE id = 'user-owner'", [])
        .unwrap();
    let app = test_app(conn);
    s19a_insert_session(&app, "tok-1", "user-owner", None);

    let ctx = app.ctx();
    let _busy = ctx.db.try_lock().expect("identity DB starts free");
    let result = refresh_picker_ticket(&ctx, "tok-1")
        .expect("a busy identity DB must not refuse the refresh");
    let now = now_unix_secs().unwrap();
    assert_eq!(
        picker::verify_picker_ticket(TEST_PICKER_SECRET, &result.picker_ticket, now).as_deref(),
        Some("user-owner"),
        "the minted ticket stays bound to the session user"
    );
}

// ── Slice 20a: auth/session gate order, ghost ids, edge spellings ───
//
// The s19a slice pinned the doors that had no direct test; this slice
// pins the arms around them: which refusal wins when two apply (gate
// order), what a ghost id does to state that must survive, and which
// spellings are canonicalised versus taken literally. Every refusal
// asserts the error variant (and Core sub-kind where one exists) plus
// the state that must be untouched, never the message alone.

#[tokio::test]
async fn s20a_pre_auth_doors_broken_db_is_core_never_a_default_answer() {
    // A blank username is refused syntactically BEFORE the roster is
    // read, so it stays Invalid even when the users table is gone;
    // a well-formed name on the same broken DB is a Core fault, never
    // a uniform proceed that would hide a dead identity DB.
    let conn = crate::testing::temp_conn();
    conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE users;")
        .unwrap();
    let app = test_app(conn);
    let err = check_username(
        &app.ctx(),
        &CheckUsernameArgs {
            username: "   ".into(),
        },
    )
    .await
    .expect_err("a blank username must refuse before any lookup");
    assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");
    let err = check_username(
        &app.ctx(),
        &CheckUsernameArgs {
            username: "owner".into(),
        },
    )
    .await
    .expect_err("an unreadable roster must not answer proceed");
    assert!(
        matches!(
            err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Db,
                ..
            }
        ),
        "got {err:?}"
    );

    // list_organizations: an empty enumeration is an honest empty
    // list, but a broken table is Core — an empty list on a fault
    // would silently offer no org to switch to.
    let conn = crate::testing::temp_conn();
    conn.execute_batch("PRAGMA foreign_keys = OFF; DELETE FROM legal_entities;")
        .unwrap();
    let app = test_app(conn);
    assert!(
        list_organizations(&app.ctx()).await.unwrap().is_empty(),
        "no device-local entities means an empty enumeration"
    );
    let conn = crate::testing::temp_conn();
    conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE legal_entities;")
        .unwrap();
    let app = test_app(conn);
    let err = list_organizations(&app.ctx())
        .await
        .expect_err("a broken entity table must not answer empty");
    assert!(
        matches!(
            err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Db,
                ..
            }
        ),
        "got {err:?}"
    );
}

#[tokio::test]
async fn s20a_destroy_session_is_idempotent_and_leaves_peers_live() {
    // Logout replay must be a no-op: the second destroy of the same
    // token, an empty token and a never-issued token all succeed,
    // record nothing, and leave the peer session untouched. Exactly
    // one logout event exists at the end.
    let app = login_app(Some("premium"));
    s19a_insert_session(&app, "tok-a", "user-owner", None);
    s19a_insert_session(&app, "tok-b", "user-owner", None);

    destroy_session(&app.ctx(), "tok-a").await.unwrap();
    destroy_session(&app.ctx(), "tok-a").await.unwrap();
    destroy_session(&app.ctx(), "").await.unwrap();
    destroy_session(&app.ctx(), "never-issued").await.unwrap();

    {
        let sessions = app.sessions();
        let sessions = sessions.read().unwrap();
        assert_eq!(sessions.len(), 1, "only the peer session survives");
        assert!(sessions.contains_key("tok-b"), "the peer stays live");
    }
    let rows = audit_rows(&app).await;
    assert_eq!(
        rows.len(),
        1,
        "one real logout, no phantom events: {rows:?}"
    );
    assert_eq!(rows[0].1, "logout");
}

#[tokio::test]
async fn s20a_invalidate_all_on_empty_then_every_door_refuses() {
    // The revocation sweep on an empty map drops 0 (not an error),
    // and after a real sweep the dropped tokens are dead at every
    // door that resolves them, while destroy stays a quiet no-op.
    let app = login_app(None);
    assert_eq!(invalidate_all_sessions(&app.ctx()), 0);
    s19a_insert_session(&app, "tok-1", "user-owner", None);
    s19a_insert_session(&app, "tok-2", "user-owner", None);
    assert_eq!(invalidate_all_sessions(&app.ctx()), 2);
    assert_eq!(
        invalidate_all_sessions(&app.ctx()),
        0,
        "a second sweep has nothing left to drop"
    );

    let err =
        session_keepalive(&app.ctx(), "tok-1").expect_err("a swept token must not keep alive");
    assert!(matches!(err, BridgeError::InvalidSession), "got {err:?}");
    let err = refresh_picker_ticket(&app.ctx(), "tok-2")
        .expect_err("a swept token must not mint a picker ticket");
    assert!(matches!(err, BridgeError::InvalidSession), "got {err:?}");
    destroy_session(&app.ctx(), "tok-1").await.unwrap();
    assert!(app.sessions().read().unwrap().is_empty());
}

#[tokio::test]
async fn s20a_switch_organization_refusals_keep_the_old_token() {
    // Dead token, blank org, an org that exists only in another
    // tenant, and a blank PIN: four different refusals, and the live
    // session survives every one — invalidation happens only after
    // all checks pass, so a refused switch never strands the user.
    let conn = crate::testing::temp_conn();
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    seed_legal_entity(&conn, "other", "org-x", "Cross Tenant Co");
    let (app, uid) = l194_app_with(conn, None);
    s19a_insert_session(&app, "switch-tok", &uid, None);

    let err = switch_organization(&app.ctx(), "never-issued", "org-a", "1234")
        .await
        .expect_err("a dead token must not switch");
    assert!(matches!(err, BridgeError::InvalidSession), "got {err:?}");

    for (org_id, pin) in [
        ("", "1234"),
        ("   ", "1234"),
        ("org-x", "1234"),
        ("org-a", ""),
    ] {
        let err = switch_organization(&app.ctx(), "switch-tok", org_id, pin)
            .await
            .expect_err("a refused switch case must refuse");
        assert!(
            matches!(err, BridgeError::Invalid(_)),
            "org {org_id:?}: got {err:?}"
        );
        assert!(
            app.sessions().read().unwrap().contains_key("switch-tok"),
            "a refused switch (org {org_id:?}) leaves the old token live"
        );
    }
    assert_eq!(
        app.sessions().read().unwrap().len(),
        1,
        "no refusal minted a replacement session"
    );
}

#[tokio::test]
async fn switch_organization_wrong_pins_arm_the_shared_login_limiter() {
    // switch_organization re-authenticates by PIN, so it is a PIN
    // guessing door exactly like verify_pin: failures must land in
    // the same per-account bucket (keyed by username), the fifth
    // failure must lock out, and the correct PIN must then be
    // refused without comparison on BOTH doors. Before this pin the
    // switch compared PINs with no limiter at all, so a live token
    // bought unlimited guesses at the re-authentication barrier.
    let conn = crate::testing::temp_conn();
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    let (app, uid) = l194_app_with(conn, None);
    s19a_insert_session(&app, "switch-tok", &uid, None);

    for attempt in 1..=4 {
        let err = switch_organization(&app.ctx(), "switch-tok", "org-a", "9999")
            .await
            .expect_err("a wrong PIN must not switch");
        assert!(
            matches!(&err, BridgeError::Invalid(m) if m == "invalid PIN"),
            "attempt {attempt} is a plain wrong PIN, got {err:?}"
        );
    }
    let err = switch_organization(&app.ctx(), "switch-tok", "org-a", "9999")
        .await
        .expect_err("the fifth failure reaches the limit and locks out");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.starts_with("Too many attempts")),
        "got {err:?}"
    );
    let err = switch_organization(&app.ctx(), "switch-tok", "org-a", "1234")
        .await
        .expect_err("the correct PIN must be refused once the limiter is armed");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.starts_with("Too many attempts")),
        "got {err:?}"
    );
    // Same bucket, not a switch-only allowance: verify_pin for the
    // same account is locked out too.
    let err = verify_pin(&app.ctx(), "switch-tok", "1234")
        .await
        .expect_err("switch failures must arm the shared verify_pin limiter");
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.starts_with("Too many attempts")),
        "got {err:?}"
    );
    assert!(
        app.sessions().read().unwrap().contains_key("switch-tok"),
        "lockout refusals leave the old token live"
    );
    assert_eq!(app.sessions().read().unwrap().len(), 1);
}

#[tokio::test]
async fn s20a_verify_pin_edge_pins_are_false_and_share_the_login_limiter() {
    // verify_pin has no length gate of its own (unlike staff_login):
    // a short, empty or padded PIN is simply a wrong PIN — Ok(false),
    // not Invalid — and each failure lands in the SAME per-account
    // bucket staff_login reads, so three verify failures lock the
    // login door even for the correct PIN.
    let app = login_app(None);
    s19a_insert_session(&app, "tok-verify", "user-owner", None);

    for pin in ["", "123", " 1234"] {
        assert!(
            !verify_pin(&app.ctx(), "tok-verify", pin).await.unwrap(),
            "pin {pin:?} is wrong, not malformed"
        );
    }
    let err = staff_login(&app.ctx(), &slice12b_login_args("owner", "1234"))
        .await
        .expect_err("verify_pin failures must arm the staff_login limiter");
    assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");
    assert!(
        app.sessions().read().unwrap().contains_key("tok-verify"),
        "the lockout refuses the login, it does not kill the live session"
    );
}

#[tokio::test]
async fn s20a_staff_login_canonicalises_username_but_not_the_device_claim() {
    // The username is trimmed and lower-cased before lookup, so the
    // padded upper-case spelling logs in as the same account. A
    // whitespace device claim is not the empty claim: it is an
    // unregistered id, replaced by a minted one that is then
    // registered and accepted back verbatim.
    let app = login_app(None);
    let result = staff_login(
        &app.ctx(),
        &StaffLoginArgs {
            username: "  OWNER ".into(),
            pin: "1234".into(),
            device_id: Some("   ".into()),
        },
    )
    .await
    .unwrap();
    assert_eq!(result.session.user_id, "user-owner");
    assert_ne!(
        result.device_id, "   ",
        "a whitespace claim is never adopted as the device identity"
    );
    assert_ne!(result.device_id.trim(), "");

    let second = staff_login(
        &app.ctx(),
        &StaffLoginArgs {
            username: "owner".into(),
            pin: "1234".into(),
            device_id: Some(result.device_id.clone()),
        },
    )
    .await
    .unwrap();
    assert_eq!(
        second.device_id, result.device_id,
        "the minted id was registered and is accepted back"
    );
}

#[tokio::test]
async fn s20a_create_session_literal_spellings_refuse_without_minting() {
    // Only the EMPTY org_id means "no org scope" (pinned in slice
    // 12b); a whitespace org is a lookup that finds nothing. Role
    // and type_key are taken literally too — padded spellings do
    // not match the rows, and none of these refusals mints.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = test_app(conn);

    let mut args = slice12b_create_args();
    args.org_id = Some("   ".into());
    let err = create_session(&app.ctx(), &args)
        .await
        .expect_err("a whitespace org_id is an unknown organization");
    assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");

    for role_id in ["", " role-owner "] {
        let mut args = slice12b_create_args();
        args.role_id = role_id.into();
        let err = create_session(&app.ctx(), &args)
            .await
            .expect_err("a literal role spelling has no instance access");
        assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");
    }

    let mut args = slice12b_create_args();
    args.type_key = " restaurant-pos ".into();
    let err = create_session(&app.ctx(), &args)
        .await
        .expect_err("a padded type_key disagrees with the instance row");
    assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");

    assert_eq!(
        app.sessions().read().unwrap().len(),
        0,
        "no literal-spelling refusal minted a session"
    );
}

#[tokio::test]
async fn s20a_create_session_device_revoked_spellings() {
    // The cached revocation verdict is matched case-insensitively
    // but literally: "TRUE" locks the device, while a padded or
    // non-boolean value is the documented fail-open arm (an
    // unparseable cache must never brick a till) and mints.
    for (verdict, mints) in [
        ("TRUE", false),
        ("True", false),
        (" true ", true),
        ("1", true),
        ("yes", true),
        ("false", true),
    ] {
        let conn = crate::testing::temp_conn();
        seed_owner(&conn);
        Settings::set(
            &conn,
            platform_core::settings::keys::DEVICE_REVOKED,
            verdict,
        )
        .unwrap();
        let app = test_app(conn);
        let result = create_session(&app.ctx(), &slice12b_create_args()).await;
        if mints {
            assert!(
                result.is_ok(),
                "verdict {verdict:?} is not a revocation and must mint: {result:?}"
            );
            assert_eq!(app.sessions().read().unwrap().len(), 1);
        } else {
            let err = result.expect_err("a revoked verdict must refuse");
            assert!(
                matches!(err, BridgeError::Invalid(_)),
                "verdict {verdict:?}: got {err:?}"
            );
            assert_eq!(app.sessions().read().unwrap().len(), 0);
        }
    }
}

#[tokio::test]
async fn s20a_refresh_picker_ticket_ghost_user_is_invalid_session() {
    // A live token whose account row never existed (or was purged)
    // fails the live-roster re-check exactly like a deactivated
    // account: InvalidSession, and no ticket. The control session
    // for a real account still refreshes and stays bound to it.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = test_app(conn);
    s19a_insert_session(&app, "ghost-tok", "user-ghost", None);
    s19a_insert_session(&app, "owner-tok", "user-owner", None);

    let err = refresh_picker_ticket(&app.ctx(), "ghost-tok")
        .expect_err("a ghost account must not mint a picker ticket");
    assert!(matches!(err, BridgeError::InvalidSession), "got {err:?}");

    let refreshed = refresh_picker_ticket(&app.ctx(), "owner-tok").unwrap();
    let now = now_unix_secs().unwrap();
    assert_eq!(
        picker::verify_picker_ticket(TEST_PICKER_SECRET, &refreshed.picker_ticket, now).as_deref(),
        Some("user-owner"),
        "the control refresh stays bound to the session user"
    );
}

// ── Slice 21a: auth doors behind unreachable arms ───────────────────
//
// The uncovered remainder of auth.rs was concentrated in arms a door
// test cannot reach: a pre-epoch clock, a session-token collision, a
// verifier library failure, the pre-expiry window's unreadable-ledger
// and successful-refresh legs (validate_clock_rollback refuses first
// at the door; a successful check needs a licence server), and the
// non-fatal seed failures inside create_session. Each seam below
// injects exactly that one unreachable input; everything else runs
// the real door.

#[test]
fn s21a_clock_refusal_arms_never_default() {
    // A readable clock passes through in whole seconds.
    assert_eq!(
        unix_secs_from(Ok(std::time::Duration::from_secs(42))),
        Some(42)
    );
    // A pre-epoch clock refuses: None, never 0 — 0 is the value that
    // would make every expired picker ticket verify.
    let before_epoch = UNIX_EPOCH
        .checked_sub(std::time::Duration::from_secs(1))
        .expect("one second before the epoch is representable");
    assert_eq!(
        unix_secs_from(before_epoch.duration_since(UNIX_EPOCH)),
        None
    );
    // A duration beyond i64 seconds refuses instead of wrapping into
    // a negative (already-expired, or worse, far-future) timestamp.
    assert_eq!(
        unix_secs_from(Ok(std::time::Duration::from_secs(u64::MAX))),
        None
    );

    // The door-facing refusal: the caller's exact text as Internal,
    // and a readable reading passes through untouched.
    assert_eq!(now_or_refuse_from(Some(7), "refused").unwrap(), 7);
    match now_or_refuse_from(None, "refused") {
        Err(BridgeError::Internal(message)) => assert_eq!(message, "refused"),
        other => panic!("expected the clock refusal as Internal, got {other:?}"),
    }
    assert!(
        now_unix_secs().is_some_and(|now| now > 1_700_000_000),
        "the real clock reads as a current Unix second"
    );
}

#[test]
fn s21a_insert_session_token_collision_overwrites_the_old_context() {
    // A minted token collides only with astronomical improbability,
    // but the arm's behaviour is pinned: the new context replaces
    // the old under the same token, the map does not grow, and the
    // returned token is the colliding one.
    let app = test_app(crate::testing::temp_conn());
    let first = insert_session_with_token(
        &app.ctx(),
        "tok-collide".into(),
        "user-owner",
        "role-owner",
        "terminal-1",
        "default",
        "instance-1",
        "store-pos",
        1_000,
        None,
    )
    .unwrap();
    let second = insert_session_with_token(
        &app.ctx(),
        "tok-collide".into(),
        "user-other",
        "role-staff",
        "terminal-2",
        "default",
        "instance-2",
        "restaurant-pos",
        2_000,
        Some(9_999),
    )
    .unwrap();
    assert_eq!(first, "tok-collide");
    assert_eq!(second, "tok-collide");
    let sessions = app.sessions();
    let map = sessions.read().unwrap();
    assert_eq!(map.len(), 1, "a collision overwrites, never duplicates");
    let context = map.get("tok-collide").expect("the token resolves");
    assert_eq!(context.user_id, "user-other");
    assert_eq!(context.role_id, "role-staff");
    assert_eq!(context.terminal_id, "terminal-2");
    assert_eq!(context.created_at, 2_000);
    assert_eq!(context.expires_at, Some(9_999));
}

/// A verifier whose library call always fails — the arm the real
/// argon2 verifier retains for a library fault (a malformed stored
/// hash fails closed as `Ok(false)` one layer down, so this Err is
/// otherwise unreachable from a door test).
struct FailingVerifier;

impl PinVerifier for FailingVerifier {
    fn verify(&self, _pin: &str, _phc_hash: &str) -> Result<bool, BridgeError> {
        Err(BridgeError::Internal("verifier boom".into()))
    }
}

#[tokio::test]
async fn s21a_staff_login_verifier_failure_is_internal_on_every_arm() {
    // Unknown, deactivated and known accounts all propagate the
    // verifier failure as the same Internal — a library fault must
    // not become a cheaper, distinguishable channel on the arms
    // that pay the dummy verification, and no audit row is written
    // for a login that never reached a verdict.
    for (username, deactivate) in [("ghost", false), ("owner", true), ("owner", false)] {
        let app = login_app(Some("premium"));
        if deactivate {
            let db = app.ctx().lock_global().await;
            Store::new(&db)
                .update_user("user-owner", "owner", "Owner", "role-owner", false)
                .unwrap();
        }
        let err = staff_login_with(
            &app.ctx(),
            &slice12b_login_args(username, "1234"),
            &FailingVerifier,
        )
        .await
        .expect_err("a verifier failure must refuse the login");
        match err {
            BridgeError::Internal(message) => assert_eq!(message, "verifier boom"),
            other => panic!("{username} deactivate={deactivate}: got {other:?}"),
        }
        assert!(
            audit_rows(&app).await.is_empty(),
            "{username} deactivate={deactivate}: no verdict, no audit row"
        );
    }
}

/// An RFC3339 expiry `days` from now (negative: in the past).
fn s21a_expiry(days: i64) -> String {
    (chrono::Utc::now() + chrono::Duration::days(days)).to_rfc3339()
}

/// A paid-tenant app plus its loaded subscription row, for driving
/// the pre-expiry seam directly.
async fn s21a_paid_app(expires_at: Option<String>) -> (TestBridge, TenantSubscription) {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    set_tier(&conn, "premium");
    conn.execute(
        "UPDATE tenant_subscription SET expires_at = ?1 WHERE tenant_id = 'default'",
        [expires_at],
    )
    .unwrap();
    let app = test_app(conn);
    let sub = {
        let db = app.ctx().lock_global().await;
        TenantSubscription::load(&db, "default")
            .unwrap()
            .expect("the seeded subscription row exists")
    };
    (app, sub)
}

/// A boxed status-check future for the pre-expiry seam.
type S21aCheckFuture =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), BridgeError>> + Send>>;

/// A status-check future that records whether it was ever polled.
fn s21a_check(
    result: Result<(), BridgeError>,
) -> (
    std::sync::Arc<std::sync::atomic::AtomicBool>,
    S21aCheckFuture,
) {
    let ran = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let ran_in_check = std::sync::Arc::clone(&ran);
    let future = Box::pin(async move {
        ran_in_check.store(true, Ordering::SeqCst);
        result
    });
    (ran, future)
}

#[tokio::test]
async fn s21a_pre_expiry_no_check_cases_never_poll_the_check() {
    // Free, perpetual, unparseable-expiry, outside-window and
    // already-expired paid rows owe no online check: the future is
    // dropped unpolled and the stored row stands.
    let (app, base) = s21a_paid_app(Some(s21a_expiry(1))).await;
    let mut cases: Vec<TenantSubscription> = Vec::new();
    let mut free = base.clone();
    free.tier = kasirmu_core::subscription::SubscriptionTier::Free;
    cases.push(free);
    let mut perpetual = base.clone();
    perpetual.expires_at = None;
    cases.push(perpetual);
    let mut unparseable = base.clone();
    unparseable.expires_at = Some("not-a-date".into());
    cases.push(unparseable);
    let mut outside = base.clone();
    outside.expires_at = Some(s21a_expiry(30));
    cases.push(outside);
    let mut expired = base.clone();
    expired.expires_at = Some(s21a_expiry(-1));
    cases.push(expired);

    for mut sub in cases {
        let before = sub.status.clone();
        let (ran, check) = s21a_check(Ok(()));
        refresh_subscription_in_pre_expiry_window(&app.ctx(), &mut sub, check).await;
        assert!(
            !ran.load(Ordering::SeqCst),
            "tier {:?} expiry {:?} owes no check",
            sub.tier,
            sub.expires_at
        );
        assert_eq!(sub.status, before, "the stored row stands");
    }
}

#[tokio::test]
async fn s21a_pre_expiry_unreadable_ledger_skips_the_window() {
    // The MSL-32 arm: an unreadable ledger is NOT answered with the
    // wall clock. Both shapes — an unparseable ledger timestamp and
    // a failed ledger read — skip the window, so the check never
    // runs even though wall-clock now is inside it. (Substituting
    // Utc::now() here would poll the check and turn this red.)
    // Through the door this is unreachable: validate_clock_rollback
    // refuses on the same ledger first.
    for poison in ["garbage-ledger", "dropped-sales"] {
        let (app, mut sub) = s21a_paid_app(Some(s21a_expiry(1))).await;
        {
            let db = app.ctx().lock_global().await;
            if poison == "garbage-ledger" {
                db.execute(
                    "INSERT INTO audit_log (id, user_id, action, target_type, target_id, details, outcome, created_at)
                     VALUES ('aud-poison', 'user-owner', 'login', 'user', 'user-owner', '{}', 'success', 'zzzz-not-a-timestamp')",
                    [],
                )
                .unwrap();
            } else {
                db.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE sales;")
                    .unwrap();
            }
        }
        let before = sub.status.clone();
        let (ran, check) = s21a_check(Ok(()));
        refresh_subscription_in_pre_expiry_window(&app.ctx(), &mut sub, check).await;
        assert!(
            !ran.load(Ordering::SeqCst),
            "{poison}: an unreadable ledger must skip the window, not read the wall clock"
        );
        assert_eq!(sub.status, before);
    }
}

#[tokio::test]
async fn s21a_pre_expiry_stale_ledger_does_not_freeze_the_window() {
    // The ledger is the anti-rollback FLOOR for "now", never a
    // freeze — the same rule core's grace verdicts took in
    // `effective_now` (max of wall clock and ledger). An idle till
    // whose last sale predates the 3-day window, while the wall
    // clock has honestly entered it, still owes the re-auth check:
    // reading the ledger alone would skip the window entirely, so a
    // revocation/downgrade verdict would never reach the device
    // until some write happened to advance the ledger.
    let (app, mut sub) = s21a_paid_app(Some(s21a_expiry(1))).await;
    {
        let db = app.ctx().lock_global().await;
        let last_sale = (chrono::Utc::now() - chrono::Duration::days(10)).to_rfc3339();
        db.execute(
            "INSERT INTO sales (id, status, total_minor, currency, line_count, created_at, updated_at)
             VALUES ('s-stale-ledger', 'completed', 500, 'USD', 1, ?1, ?1)",
            rusqlite::params![last_sale],
        )
        .unwrap();
    }
    let (ran, check) = s21a_check(Ok(()));
    refresh_subscription_in_pre_expiry_window(&app.ctx(), &mut sub, check).await;
    assert!(
        ran.load(Ordering::SeqCst),
        "wall clock inside the window owes the check even when the ledger is stale"
    );
}

#[tokio::test]
async fn s21a_pre_expiry_check_failure_keeps_the_stored_row() {
    // Inside the window the check runs; its failure fails open into
    // grace (§2.4) — the stored row is kept exactly as loaded.
    let (app, mut sub) = s21a_paid_app(Some(s21a_expiry(1))).await;
    let before = sub.status.clone();
    let (ran, check) = s21a_check(Err(BridgeError::Internal("transport down".into())));
    refresh_subscription_in_pre_expiry_window(&app.ctx(), &mut sub, check).await;
    assert!(
        ran.load(Ordering::SeqCst),
        "inside the window the check runs"
    );
    assert_eq!(sub.status, before, "a failed check keeps the stored row");
}

#[tokio::test]
async fn s21a_pre_expiry_successful_check_adopts_a_verified_fresh_row() {
    // The refresh verdict lands through the reload: a row the check
    // rewrote as revoked is adopted, so the caller's revocation
    // refusal (outside the window) can act on it in the same mint.
    let (app, mut sub) = s21a_paid_app(Some(s21a_expiry(1))).await;
    let before = sub.status.clone();
    {
        let db = app.ctx().lock_global().await;
        set_subscription_status(&db, "revoked");
    }
    let (ran, check) = s21a_check(Ok(()));
    refresh_subscription_in_pre_expiry_window(&app.ctx(), &mut sub, check).await;
    assert!(ran.load(Ordering::SeqCst));
    if seeded_row_reaches_a_paid_tier() {
        assert_eq!(
            sub.status, "revoked",
            "a verified fresh row replaces the stored one"
        );
        assert_eq!(
            sub.lifecycle_state(),
            kasirmu_core::subscription::SubscriptionLifecycleState::Revoked
        );
    } else {
        // Release: the sentinel-signed paid row cannot verify, so
        // the reload is refused and the stored row stands — the
        // same fail-closed fork the door fixtures pin.
        assert_eq!(sub.status, before);
    }
}

#[tokio::test]
async fn s21a_pre_expiry_successful_check_rejects_unverifiable_or_missing_fresh_row() {
    // A successful transport leg does not make the reloaded row
    // trustworthy: a tampered signature, or a row that vanished
    // under the check, leaves the stored subscription in place.
    for poison in ["tampered-signature", "deleted-row"] {
        let (app, mut sub) = s21a_paid_app(Some(s21a_expiry(1))).await;
        let before = sub.status.clone();
        {
            let db = app.ctx().lock_global().await;
            if poison == "tampered-signature" {
                db.execute(
                    "UPDATE tenant_subscription SET signature = 'tampered', status = 'revoked'
                     WHERE tenant_id = 'default'",
                    [],
                )
                .unwrap();
            } else {
                db.execute("DELETE FROM tenant_subscription", []).unwrap();
            }
        }
        let (ran, check) = s21a_check(Ok(()));
        refresh_subscription_in_pre_expiry_window(&app.ctx(), &mut sub, check).await;
        assert!(ran.load(Ordering::SeqCst), "{poison}: the check ran");
        assert_eq!(
            sub.status, before,
            "{poison}: an unverifiable fresh row must not replace the stored one"
        );
    }
}

/// Break one store-DB table by renaming it away, the way a damaged
/// store file presents to the seeders: every query against it fails.
fn s21a_break_store_table(app: &TestBridge, table: &str) {
    let ctx = app.ctx();
    let store_conn = ctx
        .db_manager
        .open_store("default")
        .expect("store db opens");
    let guard = store_conn.lock().expect("store db lock");
    guard
        .execute_batch(&format!(
            "PRAGMA foreign_keys = OFF; ALTER TABLE {table} RENAME TO {table}_s21a_broken;"
        ))
        .unwrap_or_else(|e| panic!("breaking store table {table}: {e}"));
}

#[tokio::test]
async fn s21a_create_session_seed_failures_are_non_fatal() {
    // Each starter seed (catalog, tax, currency, location) is a
    // convenience copy: its failure is logged and the session still
    // mints. Breaking the store table each seed reads first drives
    // its Err arm through the real door; making any seed fatal
    // turns the corresponding case red.
    // Catalog: the store products count fails.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = test_app(conn);
    s21a_break_store_table(&app, "products");
    create_session(&app.ctx(), &slice12b_create_args())
        .await
        .expect("a failed catalog seed must not cost the session");
    assert_eq!(app.sessions().read().unwrap().len(), 1);

    // Tax: a local provisioning row makes the seed run, and the
    // store tax_rates count fails.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    Store::new(&conn)
        .provision_terminal(&kasirmu_core::db::provisioning::ProvisioningRecord {
            terminal_id: "terminal-1".into(),
            tenant_id: None,
            location_id: None,
            owner_user_id: None,
            device_id: None,
            mode: kasirmu_core::db::provisioning::ProvisioningMode::Local,
            home_region: "global".into(),
            provisioned_at: "2026-12-10T00:00:00.000Z".into(),
        })
        .unwrap();
    let app = test_app(conn);
    s21a_break_store_table(&app, "tax_rates");
    create_session(&app.ctx(), &slice12b_create_args())
        .await
        .expect("a failed tax seed must not cost the session");
    assert_eq!(app.sessions().read().unwrap().len(), 1);

    // Currency: the wizard currency exists globally, and the store
    // settings read fails.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    kasirmu_core::Settings::set_default_currency(&conn, "SGD").unwrap();
    let app = test_app(conn);
    s21a_break_store_table(&app, "settings");
    create_session(&app.ctx(), &slice12b_create_args())
        .await
        .expect("a failed currency seed must not cost the session");
    assert_eq!(app.sessions().read().unwrap().len(), 1);

    // Location: a linked provisioning row bound to the wizard
    // location makes the seed run (tax stays snapshot-owned), and
    // the store locations count fails.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    conn.execute(
        "INSERT INTO locations (id, name, currency, timezone, is_primary, tenant_id)
         VALUES ('wizard-loc', 'Toko Utama', 'IDR', 'Asia/Jakarta', 0, 'default')",
        [],
    )
    .unwrap();
    Store::new(&conn)
        .provision_terminal(&kasirmu_core::db::provisioning::ProvisioningRecord {
            terminal_id: "terminal-1".into(),
            tenant_id: Some("tenant-1".into()),
            location_id: Some("wizard-loc".into()),
            owner_user_id: None,
            mode: kasirmu_core::db::provisioning::ProvisioningMode::Linked,
            device_id: Some("dev-1".into()),
            home_region: "global".into(),
            provisioned_at: "2026-12-10T00:00:00.000Z".into(),
        })
        .unwrap();
    let app = test_app(conn);
    s21a_break_store_table(&app, "locations");
    create_session(&app.ctx(), &slice12b_create_args())
        .await
        .expect("a failed location seed must not cost the session");
    assert_eq!(app.sessions().read().unwrap().len(), 1);
}

#[tokio::test]
async fn s21a_create_session_replication_failure_and_poisoned_store_lock_refuse() {
    // Unlike the seeds, session-user replication IS the authorization
    // invariant: a store DB that cannot take the user row refuses
    // the mint as Internal, and no session is created.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = test_app(conn);
    s21a_break_store_table(&app, "users");
    let err = create_session(&app.ctx(), &slice12b_create_args())
        .await
        .expect_err("a store that cannot replicate the user must refuse");
    match err {
        BridgeError::Internal(message) => assert!(
            message.contains("replicating session user"),
            "got: {message}"
        ),
        other => panic!("expected the replication Internal, got {other:?}"),
    }
    assert_eq!(app.sessions().read().unwrap().len(), 0);

    // A poisoned store-DB lock is likewise an Internal refusal with
    // its exact text, never a panic across the IPC boundary. (The
    // panic line on stderr is the poisoner's.)
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = test_app(conn);
    let store_conn = app
        .ctx()
        .db_manager
        .open_store("default")
        .expect("store db opens");
    let poisoner_conn = std::sync::Arc::clone(&store_conn);
    let poisoner = std::thread::spawn(move || {
        let _guard = poisoner_conn.lock().expect("store db lock");
        panic!("scripted store lock poison");
    });
    assert!(poisoner.join().is_err(), "the poisoner must panic");
    let err = create_session(&app.ctx(), &slice12b_create_args())
        .await
        .expect_err("a poisoned store lock must refuse");
    match err {
        BridgeError::Internal(message) => {
            assert!(message.contains("store db lock poisoned"), "got: {message}")
        }
        other => panic!("expected the poisoned-lock Internal, got {other:?}"),
    }
    assert_eq!(app.sessions().read().unwrap().len(), 0);
}

// ── Slice 24a: auth doors — result redaction, instance-row truth,
// starter-catalog seed, unopenable store, broken-table fail-closed,
// eviction logging ─────────────────────────────────────────────────

#[test]
fn s24a_create_session_result_debug_never_prints_the_token() {
    // The session token is a bearer credential; the result's Debug
    // is hand-written to redact it, and this pins that the redaction
    // is real rather than a comment: the context still prints (it is
    // display data), the token value never does.
    let result = CreateSessionResult {
        session_token: "s24a-live-token-value".into(),
        context: SessionContextDto {
            user_id: "user-owner".into(),
            role_id: "role-owner".into(),
            store_id: "default".into(),
            instance_id: "default-restaurant-pos".into(),
            type_key: "restaurant-pos".into(),
            terminal_id: "terminal-1".into(),
            org_label: None,
        },
    };
    let debug = format!("{result:?}");
    assert!(
        !debug.contains("s24a-live-token-value"),
        "the token must never reach a log line: {debug}"
    );
    assert!(debug.contains("<redacted>"), "{debug}");
    assert!(
        debug.contains("user-owner") && debug.contains("default-restaurant-pos"),
        "the display context still prints: {debug}"
    );
}

#[tokio::test]
async fn s24a_explicit_assignment_to_a_missing_inactive_or_foreign_instance_refuses() {
    // `verify_instance_access`'s explicit-assignment step answers
    // from the assignment row alone — it does not re-check that the
    // instance exists, is active, or belongs to the claimed store.
    // The type_key derivation behind it is therefore the door's
    // guard: an assignment naming a ghost, deactivated or
    // other-store instance must refuse with the uniform denial and
    // mint nothing, never a session scoped to a workspace that is
    // not there.
    for (label, instance_id, seed) in [
        ("ghost instance", "ghost-instance", ""),
        (
            "inactive instance",
            "inactive-pos",
            "INSERT INTO workspace_instances (id, type_key, location_id, name, status)
             VALUES ('inactive-pos', 'restaurant-pos', 'default', 'Inactive POS', 'inactive');",
        ),
        (
            "other-store instance",
            "foreign-pos",
            "INSERT INTO locations (id, name, is_primary) VALUES ('other-store', 'Other', 0);
             INSERT INTO workspace_instances (id, type_key, location_id, name, status)
             VALUES ('foreign-pos', 'restaurant-pos', 'other-store', 'Foreign POS', 'active');",
        ),
    ] {
        let conn = crate::testing::temp_conn();
        Store::new(&conn).seed_default_roles().unwrap();
        conn.execute_batch(&format!(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
             VALUES ('user-cashier', 'cashier', 'hash', 'Cashier', 'role-staff', 1,
                     '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
             {seed}
             PRAGMA foreign_keys = OFF;
             INSERT INTO user_workspace_instances (user_id, instance_id, is_default)
             VALUES ('user-cashier', '{instance_id}', 0);
             PRAGMA foreign_keys = ON;"
        ))
        .unwrap();
        let app = test_app(conn);
        let err = create_session(
            &app.ctx(),
            &CreateSessionArgs {
                user_id: "user-cashier".into(),
                role_id: "role-staff".into(),
                store_id: "default".into(),
                instance_id: instance_id.into(),
                type_key: "restaurant-pos".into(),
                terminal_id: "terminal-1".into(),
                picker_ticket: test_picker_ticket("user-cashier"),
                org_id: None,
            },
        )
        .await
        .expect_err("an assignment to a non-live instance must not mint");
        assert!(
            matches!(&err, BridgeError::Invalid(msg) if msg.contains("does not have access")),
            "{label}: {err:?}"
        );
        assert_eq!(
            app.sessions().read().unwrap().len(),
            0,
            "{label}: no session is minted"
        );
    }
}

#[tokio::test]
async fn s24a_corrupt_instance_type_key_fails_closed_as_a_core_fault() {
    // A type_key stored as a blob (snapshot corruption, a hand
    // edit) passes the owner bypass's existence count and then
    // fails to decode as the session's type. That is a data fault
    // surfacing as Core — never a session minted on a guessed type,
    // and never the uniform denial that would hide the corruption.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    conn.execute_batch(
        "PRAGMA foreign_keys = OFF;
         INSERT INTO workspace_instances (id, type_key, location_id, name, status)
         VALUES ('typed-pos', x'deadbeef', 'default', 'Typed POS', 'active');
         PRAGMA foreign_keys = ON;",
    )
    .unwrap();
    let app = test_app(conn);
    let mut args = slice12b_create_args();
    args.instance_id = "typed-pos".into();
    let err = create_session(&app.ctx(), &args)
        .await
        .expect_err("a corrupt type_key must not mint");
    assert!(
        matches!(err, BridgeError::Core { .. }),
        "the decode fault surfaces as Core: {err:?}"
    );
    assert_eq!(app.sessions().read().unwrap().len(), 0);
}

#[tokio::test]
async fn s24a_create_session_seeds_the_starter_catalog_into_the_store_db() {
    // F14a's catalog half, the success arm: provisioning seeds the
    // SMPL-* samples into the GLOBAL db, the POS reads the STORE db,
    // and create_session is the seam that copies them — with their
    // stock rows, or the menu renders present-but-unavailable.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    conn.execute_batch(
        "INSERT INTO products (id, sku, name, price_minor, currency, is_active, product_type, version, created_at, updated_at, price_updated_at)
         VALUES ('sample-1', 'SMPL-REST-01', 'Americano', 2500000, 'IDR', 1, 'restaurant', 1,
                 '2026-12-10T00:00:00.000Z', '2026-12-10T00:00:00.000Z', '2026-12-10T00:00:00.000Z');
         INSERT INTO inventory (product_id, qty, updated_at)
         VALUES ('sample-1', 100, '2026-12-10T00:00:00.000Z');",
    )
    .unwrap();
    let app = test_app(conn);
    create_session(&app.ctx(), &slice12b_create_args())
        .await
        .expect("owner session must mint");

    let store_conn = app.ctx().db_manager.open_store("default").unwrap();
    let guard = store_conn.lock().unwrap();
    let (name, qty): (String, i64) = guard
        .query_row(
            "SELECT p.name, i.qty FROM products p
             JOIN inventory i ON i.product_id = p.id
             WHERE p.sku = 'SMPL-REST-01'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("the sample catalog must land in the store db with its stock");
    assert_eq!(name, "Americano");
    assert_eq!(
        qty, 100,
        "a seeded sample without stock renders unavailable"
    );
}

#[tokio::test]
async fn s24a_create_session_unopenable_store_refuses_as_internal() {
    // The store db is opened before user replication: a data
    // directory that cannot hold it (here a plain file where the
    // directory belongs) is an Internal fault naming the open, and
    // no session is minted into a store that does not exist.
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-s24a");
    let blocker = scratch.path().join("not-a-directory");
    std::fs::write(&blocker, b"s24a").unwrap();
    let manager = platform_core::StoreDatabaseManager::new(blocker, kasirmu_core::migrations::ALL);
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = TestBridge::new()
        .with_conn(conn)
        .with_picker_ticket_secret(TEST_PICKER_SECRET.to_vec())
        .with_db_manager_scratch(manager, scratch);

    let err = create_session(&app.ctx(), &slice12b_create_args())
        .await
        .expect_err("an unopenable store must refuse the mint");
    assert!(
        matches!(&err, BridgeError::Internal(msg) if msg.contains("opening store db")),
        "{err:?}"
    );
    assert_eq!(app.sessions().read().unwrap().len(), 0);
}

#[tokio::test]
async fn s24a_broken_tables_fail_closed_at_the_auth_doors() {
    // A missing table behind a gate is a fault that surfaces, never
    // an answer the gate invents: no org coverage verdict, no
    // instance-access verdict, and no PIN comparison without the
    // limiter having recorded the attempt first.
    //
    // Org coverage: the assignments read faults.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    conn.execute_batch("ALTER TABLE assignments RENAME TO assignments_away;")
        .unwrap();
    let app = test_app(conn);
    let mut args = slice12b_create_args();
    args.org_id = Some("org-a".into());
    let err = create_session(&app.ctx(), &args)
        .await
        .expect_err("a broken assignments table must refuse");
    assert!(matches!(err, BridgeError::Core { .. }), "{err:?}");
    assert_eq!(app.sessions().read().unwrap().len(), 0);

    // Instance access: the store-access read faults.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    conn.execute_batch("ALTER TABLE user_location_access RENAME TO ula_away;")
        .unwrap();
    let app = test_app(conn);
    let err = create_session(&app.ctx(), &slice12b_create_args())
        .await
        .expect_err("a broken store-access table must refuse");
    assert!(matches!(err, BridgeError::Core { .. }), "{err:?}");
    assert_eq!(app.sessions().read().unwrap().len(), 0);

    // Login limiter: the attempt cannot be recorded, so the PIN is
    // never compared and no ticket is minted — the correct PIN
    // included.
    let app = login_app(None);
    {
        let db = app.ctx().lock_global().await;
        db.execute_batch("ALTER TABLE login_attempts RENAME TO login_attempts_away;")
            .unwrap();
    }
    let err = staff_login(&app.ctx(), &slice12b_login_args("owner", "1234"))
        .await
        .expect_err("an unrecordable attempt must refuse the login");
    assert!(matches!(err, BridgeError::Core { .. }), "{err:?}");

    // Verify-PIN limiter: the same contract on the session door.
    let app = login_app(None);
    s19a_insert_session(&app, "tok-verify", "user-owner", None);
    {
        let db = app.ctx().lock_global().await;
        db.execute_batch("ALTER TABLE login_attempts RENAME TO login_attempts_away;")
            .unwrap();
    }
    let err = verify_pin(&app.ctx(), "tok-verify", "1234")
        .await
        .expect_err("an unrecordable attempt must refuse verify_pin");
    assert!(matches!(err, BridgeError::Core { .. }), "{err:?}");
}

#[test]
fn s24a_session_eviction_logs_the_eviction_without_the_raw_token() {
    // At the cap the mint evicts the oldest session and says so in
    // the log — with the evicted token MASKED. A raw token in that
    // line would hand anyone reading the log a live credential
    // (the evicted one is dead, but the shape must never print one).
    #[derive(Clone, Default)]
    struct Capture(std::sync::Arc<Mutex<Vec<String>>>);

    impl tracing::Subscriber for Capture {
        fn enabled(&self, _metadata: &tracing::Metadata<'_>) -> bool {
            true
        }

        fn new_span(&self, _span: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }

        fn record(&self, _span: &tracing::span::Id, _values: &tracing::span::Record<'_>) {}

        fn record_follows_from(&self, _span: &tracing::span::Id, _follows: &tracing::span::Id) {}

        fn event(&self, event: &tracing::Event<'_>) {
            struct Visitor(Vec<String>);
            impl tracing::field::Visit for Visitor {
                fn record_debug(
                    &mut self,
                    field: &tracing::field::Field,
                    value: &dyn std::fmt::Debug,
                ) {
                    self.0.push(format!("{}={value:?}", field.name()));
                }
            }
            let mut visitor = Visitor(Vec::new());
            event.record(&mut visitor);
            self.0.lock().unwrap().push(visitor.0.join(" "));
        }

        fn enter(&self, _span: &tracing::span::Id) {}

        fn exit(&self, _span: &tracing::span::Id) {}
    }

    let app = test_app(crate::testing::temp_conn());
    {
        let sessions = app.sessions();
        let mut map = sessions.write().unwrap();
        for n in 0..256 {
            map.insert(
                format!("live-{n}"),
                SessionContext::new(
                    "user-owner".into(),
                    "role-owner".into(),
                    "terminal-1".into(),
                    "default".into(),
                    "instance-1".into(),
                    "store-pos".into(),
                    None,
                    n,
                ),
            );
        }
    }
    let capture = Capture::default();
    let token = tracing::subscriber::with_default(capture.clone(), || {
        insert_session(
            &app.ctx(),
            "user-owner",
            "role-owner",
            "terminal-1",
            "default",
            "instance-1",
            "store-pos",
            10_000,
        )
        .unwrap()
    });
    let sessions = app.sessions();
    let map = sessions.read().unwrap();
    assert_eq!(map.len(), 256, "the cap holds after eviction");
    assert!(!map.contains_key("live-0"), "the oldest is evicted");
    assert!(map.contains_key(&token), "the new session is present");
    let logged = capture.0.lock().unwrap().join("\n");
    assert!(
        logged.contains("evicted oldest session"),
        "the eviction is logged: {logged}"
    );
    assert!(
        !logged.contains("live-0"),
        "the evicted token is masked, never raw: {logged}"
    );
}

#[tokio::test]
async fn s24a_create_session_poisoned_session_map_refuses_the_mint() {
    // Every gate passes and the mint itself faults: a poisoned
    // session map is Internal, never a session result carrying a
    // token nothing recorded.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = test_app(conn);
    s19a_poison_sessions(&app);
    let err = create_session(&app.ctx(), &slice12b_create_args())
        .await
        .expect_err("a poisoned session map must refuse the mint");
    assert!(
        matches!(&err, BridgeError::Internal(msg) if msg.contains("session store lock poisoned")),
        "{err:?}"
    );
}

// ── Slice 25b: auth/session doors behind the uncovered remainder ────
//
// The remaining uncovered auth/session.rs lines were the pre-epoch
// clock arms (now_ts, the STAFF-06 timing-mask fallback, and the
// three doors' refusal to mint/refresh on one), the single-token
// invalidation poison arm, and the DB-fault propagations inside
// switch_organization and impersonate_user_scoped. The clock arms
// are driven through supplied-reading seams; the switch now reads
// its mint timestamp BEFORE invalidating the old token, so a clock
// fault refuses with the live session intact like every other
// switch check.

#[test]
fn s25b_clock_seams_refuse_a_pre_epoch_reading() {
    use std::time::{Duration, UNIX_EPOCH};
    // A pre-epoch reading is None, never 0: 0 would stamp an expiry
    // in 1970 and a created_at that reads as already dead.
    assert_eq!(
        super::session::now_ts_at(UNIX_EPOCH - Duration::from_secs(1)),
        None,
        "a pre-epoch clock must refuse, not default"
    );
    assert_eq!(super::session::now_ts_at(UNIX_EPOCH), Some(0));
    assert_eq!(
        super::session::now_ts_at(UNIX_EPOCH + Duration::from_secs(1_700_000_000)),
        Some(1_700_000_000)
    );

    // The timing mask normally seeds from sub-second nanoseconds.
    assert_eq!(
        super::session::timing_mask_nanos_at(UNIX_EPOCH + Duration::new(10, 123_456_789)),
        123_456_789
    );
    // Pre-epoch, the seed must still differ per attempt: a constant
    // would collapse the mask to one fixed delay and reopen the
    // enumeration timing channel it exists to close.
    let first = super::session::timing_mask_nanos_at(UNIX_EPOCH - Duration::from_secs(1));
    let second = super::session::timing_mask_nanos_at(UNIX_EPOCH - Duration::from_secs(1));
    assert_ne!(
        first, second,
        "the pre-epoch mask seed must advance per attempt"
    );
    for seed in [first, second] {
        let delay_ms = 50 + (seed % 151) as u64;
        assert!(
            (50..=200).contains(&delay_ms),
            "the fallback delay stays in the mask band: {delay_ms}"
        );
    }
}

#[test]
fn s25b_switch_reads_the_clock_before_invalidating() {
    // Source-order pin, because no test can move the system clock:
    // the mint timestamp must be read before the old token is
    // invalidated, or a pre-epoch clock strands the operator with
    // no live session and no replacement. Whitespace-insensitive,
    // per this file's other sweeps.
    let source = include_str!("auth/session.rs");
    let compact: String = source.split_whitespace().collect();
    let switch = compact
        .split("pubasyncfnswitch_organization")
        .nth(1)
        .expect("switch_organization must exist");
    let clock = switch
        .find("letSome(now_ts)=now_ts()else")
        .expect("the switch must read the mint timestamp");
    let invalidate = switch
        .find("invalidate_session(ctx,session_token);")
        .expect("the switch must invalidate the old token");
    assert!(
        clock < invalidate,
        "the clock read must precede invalidation, or a clock fault kills the live session"
    );
}

#[test]
fn s25b_invalidate_session_posture() {
    // The single-token invalidation the switch relies on: it removes
    // exactly the named token, answers false for an unknown one, and
    // on a poisoned map answers false instead of failing the caller
    // (the switch's mint then refuses on the same poison).
    let app = test_app(crate::testing::temp_conn());
    s19a_insert_session(&app, "tok-a", "user-owner", None);
    s19a_insert_session(&app, "tok-b", "user-owner", None);

    assert!(super::session::invalidate_session(&app.ctx(), "tok-a"));
    assert!(
        !app.sessions().read().unwrap().contains_key("tok-a"),
        "the named token is gone"
    );
    assert!(
        app.sessions().read().unwrap().contains_key("tok-b"),
        "the peer session stays live"
    );
    assert!(
        !super::session::invalidate_session(&app.ctx(), "tok-a"),
        "a replayed invalidation answers false"
    );
    assert!(!super::session::invalidate_session(
        &app.ctx(),
        "never-issued"
    ));

    s19a_poison_sessions(&app);
    assert!(
        !super::session::invalidate_session(&app.ctx(), "tok-b"),
        "a poisoned map answers false, never panics or claims success"
    );
}

#[tokio::test]
async fn s25b_switch_db_faults_keep_the_old_token() {
    // Each read inside the switch's single DB lock faults in turn:
    // the org lookup, the assignment coverage, and the PIN check
    // over a corrupt stored hash. Every one refuses with the old
    // token live and no replacement minted — invalidation happens
    // only after all checks pass.
    for fault in ["legal_entities", "assignments", "pin_hash"] {
        let conn = crate::testing::temp_conn();
        seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
        let (app, uid) = l194_app_with(conn, None);
        s19a_insert_session(&app, "switch-tok", &uid, None);
        {
            let db = app.ctx().lock_global().await;
            match fault {
                "legal_entities" => {
                    db.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE legal_entities;")
                        .unwrap();
                }
                "assignments" => {
                    db.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE assignments;")
                        .unwrap();
                }
                _ => {
                    db.execute(
                        "UPDATE users SET pin_hash = 'not-a-hash' WHERE id = ?1",
                        [&uid],
                    )
                    .unwrap();
                }
            }
        }

        let err = switch_organization(&app.ctx(), "switch-tok", "org-a", "1234")
            .await
            .expect_err("a faulting switch check must refuse");
        if fault == "pin_hash" {
            // An unparseable stored hash is a clean PIN mismatch
            // (Invalid), never an Internal that leaks which leg
            // faulted, and never a pass.
            assert!(
                matches!(&err, BridgeError::Invalid(m) if m.contains("invalid PIN")),
                "{fault}: got {err:?}"
            );
        } else {
            // A broken table is a Core fault, never the Invalid
            // denial a healthy check would produce: the operator
            // must be able to tell corruption from refusal.
            assert!(
                matches!(
                    err,
                    BridgeError::Core {
                        sub_kind: kasirmu_core::CoreErrorKind::Db,
                        ..
                    }
                ),
                "{fault}: got {err:?}"
            );
        }
        assert!(
            app.sessions().read().unwrap().contains_key("switch-tok"),
            "{fault}: a refused switch leaves the old token live"
        );
        assert_eq!(
            app.sessions().read().unwrap().len(),
            1,
            "{fault}: no refusal minted a replacement"
        );
    }
}

#[tokio::test]
async fn s25b_impersonate_db_faults_mint_nothing() {
    // The target lookup and the tenant-scope check fault in turn.
    // Both are Core faults that mint nothing; the control proves the
    // same setup impersonates cleanly while the tables live, so the
    // refusals are the faults, not the fixture.
    let seed = |conn: &rusqlite::Connection| {
        seed_owner(conn);
        conn.execute_batch(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
             VALUES ('user-target', 'target', 'hash', 'Target', 'role-owner', 1,
                     '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
             INSERT OR IGNORE INTO workspace_instances (id, type_key, location_id, name, status)
             VALUES ('default-restaurant-pos', 'restaurant-pos', 'default', 'POS', 'active');",
        )
        .unwrap();
    };

    // Control: impersonation succeeds and mints the target session.
    let conn = crate::testing::temp_conn();
    seed(&conn);
    let app = test_app(conn);
    s19a_insert_session(&app, "op-tok", "user-owner", None);
    let result = impersonate_user_scoped(&app.ctx(), "op-tok", "user-target")
        .await
        .expect("the control impersonation must succeed");
    assert_eq!(result.context.user_id, "user-target");
    assert_eq!(app.sessions().read().unwrap().len(), 2);

    for fault in ["target_row", "instance_access"] {
        let conn = crate::testing::temp_conn();
        seed(&conn);
        let app = test_app(conn);
        s19a_insert_session(&app, "op-tok", "user-owner", None);
        {
            let db = app.ctx().lock_global().await;
            match fault {
                // The target row itself does not decode.
                "target_row" => {
                    db.execute(
                        "UPDATE users SET pin_hash = x'00ff' WHERE id = 'user-target'",
                        [],
                    )
                    .unwrap();
                }
                // The tenant-scope check's first read faults.
                _ => {
                    db.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE user_location_access;")
                        .unwrap();
                }
            }
        }
        let err = impersonate_user_scoped(&app.ctx(), "op-tok", "user-target")
            .await
            .expect_err("a faulting impersonation check must refuse");
        assert!(
            matches!(err, BridgeError::Core { .. }),
            "{fault}: got {err:?}"
        );
        assert_eq!(
            app.sessions().read().unwrap().len(),
            1,
            "{fault}: only the operator session exists; the fault minted nothing"
        );
    }
}

// ── Slice 28b: auth/session clock-refusal and mint-fault arms ─────
//
// s25b pinned the supplied-reading clock seams and the switch's
// source order, but the three doors' own pre-epoch refusal arms were
// still unreachable: each read the system clock inline. The doors
// now take the read as a closure (`*_with_clock`), so the refusal
// arms run here while the read stays at its exact point in each
// sequence — proven by closures that panic if read too early, and
// by a closure that poisons the session map mid-door to reach the
// mint-fault arms a pre-poisoned map cannot (resolve refuses first).

/// A clock read that poisons the session map and then answers a
/// readable time: the concurrent fault between a door's resolve and
/// its mint.
fn s28b_poisoning_clock(app: &TestBridge, now: i64) -> impl Fn() -> Option<i64> {
    let sessions = app.sessions();
    move || {
        let sessions = sessions.clone();
        let poisoner = std::thread::spawn(move || {
            let _guard = sessions.write().unwrap();
            panic!("s28b deliberate poison");
        });
        assert!(poisoner.join().is_err());
        Some(now)
    }
}

#[test]
fn s28b_keepalive_clock_refusal_leaves_the_session_untouched() {
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = TestBridge::new().with_conn(conn).with_session_ttl(3600);
    let expiry = now_unix_secs().unwrap() + 60;
    s19a_insert_session(&app, "live-tok", "user-owner", Some(expiry));

    // Unreadable clock: Internal with the door's exact text, and the
    // stored expiry is neither extended nor cleared.
    let err = super::session::session_keepalive_with_clock(&app.ctx(), "live-tok", &|| None)
        .expect_err("a pre-epoch clock must refuse the refresh");
    assert!(
        matches!(&err, BridgeError::Internal(m)
            if m.as_str() == "system clock is before the UNIX epoch; refusing to refresh a session expiry"),
        "got {err:?}"
    );
    assert_eq!(
        app.sessions()
            .read()
            .unwrap()
            .get("live-tok")
            .unwrap()
            .expires_at,
        Some(expiry),
        "the refused refresh left the stored expiry alone"
    );

    // Gate order: unknown and expired tokens keep their
    // InvalidSession answer (and the eviction) without the clock
    // ever being read.
    let err = super::session::session_keepalive_with_clock(&app.ctx(), "never-issued", &|| {
        panic!("the clock must not be read for an unknown token")
    })
    .expect_err("an unknown token must not keep alive");
    assert!(matches!(err, BridgeError::InvalidSession), "got {err:?}");
    s19a_insert_session(&app, "dead-tok", "user-owner", Some(1));
    let err = super::session::session_keepalive_with_clock(&app.ctx(), "dead-tok", &|| {
        panic!("the clock must not be read for an expired token")
    })
    .expect_err("an expired token must not keep alive");
    assert!(matches!(err, BridgeError::InvalidSession), "got {err:?}");
    assert!(
        !app.sessions().read().unwrap().contains_key("dead-tok"),
        "the expired session is still evicted"
    );
}

#[tokio::test]
async fn s28b_switch_clock_refusal_and_mint_poison_keep_the_old_token() {
    let conn = crate::testing::temp_conn();
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    let (app, uid) = l194_app_with(conn, None);
    s19a_insert_session(&app, "switch-tok", &uid, None);

    // A wrong PIN refuses before the clock is read.
    let err = super::session::switch_organization_with_clock(
        &app.ctx(),
        "switch-tok",
        "org-a",
        "9999",
        &|| panic!("the clock must not be read before the PIN check passes"),
    )
    .await
    .expect_err("a wrong PIN must not switch organization");
    assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");

    // Unreadable clock after every check passes: Internal, the old
    // token still live, no replacement minted. This is the invariant
    // the read-before-invalidate order exists for.
    let err = super::session::switch_organization_with_clock(
        &app.ctx(),
        "switch-tok",
        "org-a",
        "1234",
        &|| None,
    )
    .await
    .expect_err("a pre-epoch clock must refuse the switch");
    assert!(
        matches!(&err, BridgeError::Internal(m)
            if m.as_str() == "system clock is before the UNIX epoch; refusing to mint a switched session"),
        "got {err:?}"
    );
    assert!(
        app.sessions().read().unwrap().contains_key("switch-tok"),
        "a clock-refused switch leaves the old token live"
    );
    assert_eq!(app.sessions().read().unwrap().len(), 1);

    // Control: the same door with a readable clock switches, so the
    // refusal above was the clock, not the fixture.
    let switched = super::session::switch_organization_with_clock(
        &app.ctx(),
        "switch-tok",
        "org-a",
        "1234",
        &|| Some(now_unix_secs().unwrap()),
    )
    .await
    .expect("a readable clock must switch");
    assert_eq!(switched.context.org_label.as_deref(), Some("Alpha Co"));
    assert!(
        !app.sessions().read().unwrap().contains_key("switch-tok"),
        "the successful switch killed the old token"
    );

    // Mint fault: the map is poisoned after resolve, at the clock
    // read. Invalidation answers false on the poison and the mint
    // refuses Internal; the old token is still in the (poisoned)
    // map and no replacement exists.
    let conn = crate::testing::temp_conn();
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    let (app, uid) = l194_app_with(conn, None);
    s19a_insert_session(&app, "switch-tok", &uid, None);
    let now = now_unix_secs().unwrap();
    let err = super::session::switch_organization_with_clock(
        &app.ctx(),
        "switch-tok",
        "org-a",
        "1234",
        &s28b_poisoning_clock(&app, now),
    )
    .await
    .expect_err("a poisoned map must refuse the switched mint");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("session store lock poisoned")),
        "got {err:?}"
    );
    let sessions = app.sessions();
    let map = sessions
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    assert_eq!(map.len(), 1, "no replacement was minted");
    assert!(
        map.contains_key("switch-tok"),
        "the old token was not invalidated into a poisoned map"
    );
}

#[tokio::test]
async fn s28b_impersonate_clock_refusal_records_and_mints_nothing() {
    let app = login_app(Some("premium"));
    {
        let db = app.ctx().lock_global().await;
        db.execute_batch(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
             VALUES ('user-target', 'target', 'hash', 'Target', 'role-owner', 1,
                     '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
             INSERT OR IGNORE INTO workspace_instances (id, type_key, location_id, name, status)
             VALUES ('default-restaurant-pos', 'restaurant-pos', 'default', 'POS', 'active');",
        )
        .unwrap();
    }
    s19a_insert_session(&app, "op-tok", "user-owner", None);

    // A blank target refuses before the clock is read.
    let err =
        super::session::impersonate_user_scoped_with_clock(&app.ctx(), "op-tok", "  ", &|| {
            panic!("the clock must not be read before the target check passes")
        })
        .await
        .expect_err("a blank target must be refused");
    assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");

    // Unreadable clock after every check passes: Internal, no audit
    // event (the clock read precedes it), no session minted.
    let err = super::session::impersonate_user_scoped_with_clock(
        &app.ctx(),
        "op-tok",
        "user-target",
        &|| None,
    )
    .await
    .expect_err("a pre-epoch clock must refuse the impersonation");
    assert!(
        matches!(&err, BridgeError::Internal(m)
            if m.as_str() == "system clock is before the UNIX epoch; refusing to mint an impersonation session"),
        "got {err:?}"
    );
    assert_eq!(
        app.sessions().read().unwrap().len(),
        1,
        "only the operator session exists; the refusal minted nothing"
    );
    assert!(
        audit_rows(&app).await.is_empty(),
        "a clock-refused impersonation records no start event"
    );

    // Mint fault: poisoned at the clock read. The start event is
    // already recorded (it precedes the mint by design), the mint
    // refuses Internal, and no impersonation session exists.
    let now = now_unix_secs().unwrap();
    let err = super::session::impersonate_user_scoped_with_clock(
        &app.ctx(),
        "op-tok",
        "user-target",
        &s28b_poisoning_clock(&app, now),
    )
    .await
    .expect_err("a poisoned map must refuse the impersonation mint");
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("session store lock poisoned")),
        "got {err:?}"
    );
    // Scoped so the session-store read guard is dropped at the end of
    // the block, before the `audit_rows` await below
    // (`clippy::await_holding_lock` cannot see through an explicit
    // `drop(map)`).
    {
        let sessions = app.sessions();
        let map = sessions
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(map.len(), 1, "only the operator session exists");
        assert!(map.contains_key("op-tok"));
    }
    let rows = audit_rows(&app).await;
    assert_eq!(rows.len(), 1, "the start event precedes the mint: {rows:?}");
    assert!(
        rows[0].1.contains("impersonate"),
        "the recorded event is the impersonation start: {rows:?}"
    );
}

/// A correct PIN whose limiter clear faults must not authenticate:
/// the clear is part of the success path, and answering success
/// while the attempt history could not be cleared would leave the
/// account one fault away from a lockout it already paid to leave.
/// Trigger fault injection, per the s21c precedent. Both clears on
/// the login door (per-account, then per-device) and the verify_pin
/// clear are driven in turn.
#[tokio::test]
async fn s28b_limiter_clear_fault_refuses_a_correct_pin() {
    // staff_login, per-account clear faults.
    let app = login_app(Some("premium"));
    {
        let db = app.ctx().lock_global().await;
        db.execute_batch(
            "CREATE TRIGGER s28b_fail_clear BEFORE DELETE ON login_attempts
             WHEN OLD.username = 'owner'
             BEGIN SELECT RAISE(ABORT, 's28b injected'); END;",
        )
        .unwrap();
    }
    let err = staff_login(
        &app.ctx(),
        &StaffLoginArgs {
            username: "owner".into(),
            pin: "1234".into(),
            device_id: None,
        },
    )
    .await
    .expect_err("a faulting limiter clear must refuse the login");
    assert!(
        matches!(
            err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Db,
                ..
            }
        ),
        "got {err:?}"
    );
    assert!(
        audit_rows(&app)
            .await
            .iter()
            .all(|row| row.1 != "login" || row.2 != "success"),
        "no login success is recorded for a refused clear"
    );

    // staff_login, per-device clear faults: the account clear
    // succeeds, then the device clear hits another account's row on
    // this host device and faults.
    let app = login_app(Some("premium"));
    let host_device = crate::health::get_device_id().await.unwrap();
    {
        let db = app.ctx().lock_global().await;
        db.execute(
            "INSERT INTO login_attempts (id, username, device_id, attempted_at)
             VALUES ('s28b-other', 'other', ?1, ?2)",
            rusqlite::params![host_device, now_unix_secs().unwrap() - 100_000],
        )
        .unwrap();
        db.execute_batch(
            "CREATE TRIGGER s28b_fail_clear BEFORE DELETE ON login_attempts
             WHEN OLD.username <> 'owner'
             BEGIN SELECT RAISE(ABORT, 's28b injected'); END;",
        )
        .unwrap();
    }
    let err = staff_login(
        &app.ctx(),
        &StaffLoginArgs {
            username: "owner".into(),
            pin: "1234".into(),
            device_id: None,
        },
    )
    .await
    .expect_err("a faulting device clear must refuse the login");
    assert!(
        matches!(
            err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Db,
                ..
            }
        ),
        "got {err:?}"
    );

    // verify_pin: control first (the same correct PIN verifies),
    // then the clear faults and the door refuses instead of
    // answering true.
    let app = login_app(Some("premium"));
    s19a_insert_session(&app, "tok-1", "user-owner", None);
    assert!(
        verify_pin(&app.ctx(), "tok-1", "1234").await.unwrap(),
        "control: the correct PIN verifies while the clear works"
    );
    {
        let db = app.ctx().lock_global().await;
        db.execute_batch(
            "CREATE TRIGGER s28b_fail_clear BEFORE DELETE ON login_attempts
             WHEN OLD.username = 'owner'
             BEGIN SELECT RAISE(ABORT, 's28b injected'); END;",
        )
        .unwrap();
    }
    let err = verify_pin(&app.ctx(), "tok-1", "1234")
        .await
        .expect_err("a faulting limiter clear must refuse verify_pin");
    assert!(
        matches!(
            err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Db,
                ..
            }
        ),
        "got {err:?}"
    );
}

// ── Slice 29b: auth/session fault arms and the empty-terminal door ──
//
// The remaining arms are the ones a healthy fixture never reaches: a
// roster read that faults behind refresh_picker_ticket's fail-open
// check, a corrupt user row behind destroy_session's logout event,
// corrupt terminal-binding columns behind create_session's derivation,
// and the subscription / revocation-cache reads faulting instead of
// answering. Each must keep its documented posture — fail open only
// where the doc says so, fail closed everywhere a session would mint.

#[tokio::test]
async fn s29b_create_session_refuses_an_empty_terminal_claim() {
    // store/instance/user empties refuse up front, but an empty
    // terminal claim used to stand as the session's device identity
    // whenever the shell had resolved none — a session bound to no
    // terminal at all, which every later binding/audit read then
    // treats as a real device. A blank claim is malformed input, not
    // an identity.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = test_app(conn);
    for terminal_id in ["", "   "] {
        let mut args = slice12b_create_args();
        args.terminal_id = terminal_id.into();
        let err = create_session(&app.ctx(), &args)
            .await
            .expect_err("a blank terminal claim must not mint a session");
        assert!(
            matches!(&err, BridgeError::Invalid(m) if m.contains("terminal_id")),
            "{terminal_id:?}: got {err:?}"
        );
    }
    assert_eq!(
        app.sessions().read().unwrap().len(),
        0,
        "no blank-terminal refusal minted"
    );
}

#[test]
fn s29b_refresh_picker_ticket_broken_roster_fails_open() {
    // The live-roster re-check fails OPEN on a read error by design:
    // the grant is a downgrade of an existing session and
    // create_session re-derives authority next. A missing users
    // table is that read error — it must mint the ticket, not turn
    // a transient fault into a logout. (The ghost/deactivated arms
    // beside it refuse; this is the fault arm, not those.)
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = test_app(conn);
    s19a_insert_session(&app, "s29b-refresh-tok", "user-owner", None);
    {
        let db = app.ctx().db.try_lock().unwrap();
        db.execute_batch("ALTER TABLE users RENAME TO users_away;")
            .unwrap();
    }
    let refreshed = refresh_picker_ticket(&app.ctx(), "s29b-refresh-tok")
        .expect("a faulting roster read fails open, per the door's contract");
    let now = now_unix_secs().unwrap();
    assert_eq!(
        picker::verify_picker_ticket(TEST_PICKER_SECRET, &refreshed.picker_ticket, now).as_deref(),
        Some("user-owner"),
        "the fail-open ticket stays bound to the session user"
    );
}

#[tokio::test]
async fn s29b_destroy_session_corrupt_user_row_still_logs_out() {
    // The vanished-row arm is pinned (s19a); this is its fault twin:
    // the row exists but does not decode. Logout must still evict
    // and record, with the username defaulted — a corrupt account
    // row must not strand a live token.
    let app = login_app(Some("premium"));
    s19a_insert_session(&app, "s29b-destroy-tok", "user-owner", None);
    {
        let db = app.ctx().lock_global().await;
        db.execute(
            "UPDATE users SET pin_hash = x'00ff' WHERE id = 'user-owner'",
            [],
        )
        .unwrap();
    }
    destroy_session(&app.ctx(), "s29b-destroy-tok")
        .await
        .expect("logout succeeds over a corrupt user row");
    assert!(
        !app.sessions()
            .read()
            .unwrap()
            .contains_key("s29b-destroy-tok"),
        "the token is evicted"
    );
    let rows = audit_rows(&app).await;
    assert_eq!(rows.len(), 1, "the logout is still recorded: {rows:?}");
    assert_eq!(rows[0].1, "logout");
    assert_eq!(rows[0].0, "user-owner");
}

#[tokio::test]
async fn s29b_corrupt_user_row_refuses_login_and_verify_pin_as_core() {
    // A user row that does not decode is a data fault (Core), never
    // the uniform credential refusal and never Ok(false): hiding
    // corruption behind "invalid username or PIN" would send the
    // operator chasing a PIN that was never compared. The login
    // lookup precedes the limiter, so no attempt is recorded either.
    let app = login_app(None);
    {
        let db = app.ctx().lock_global().await;
        db.execute(
            "UPDATE users SET pin_hash = x'00ff' WHERE id = 'user-owner'",
            [],
        )
        .unwrap();
    }
    let err = staff_login(&app.ctx(), &slice12b_login_args("owner", "1234"))
        .await
        .expect_err("a corrupt user row must not log in");
    assert!(matches!(err, BridgeError::Core { .. }), "got {err:?}");
    {
        let db = app.ctx().lock_global().await;
        let attempts: i64 = db
            .query_row("SELECT COUNT(*) FROM login_attempts", [], |r| r.get(0))
            .unwrap();
        assert_eq!(attempts, 0, "the fault precedes the limiter");
    }

    s19a_insert_session(&app, "s29b-verify-tok", "user-owner", None);
    let err = verify_pin(&app.ctx(), "s29b-verify-tok", "1234")
        .await
        .expect_err("a corrupt user row must not verify");
    assert!(matches!(err, BridgeError::Core { .. }), "got {err:?}");
}

#[tokio::test]
async fn s29b_create_session_corrupt_terminal_binding_fails_closed() {
    // The terminal derivation reads the binding columns after the
    // row resolves. A blob in either column is corruption the door
    // must surface as Core — never treat as "unbound" and mint a
    // session on a terminal whose binding could not be read.
    for column in ["bound_location_id", "bound_instance_id"] {
        let conn = crate::testing::temp_conn();
        seed_owner(&conn);
        conn.execute_batch(&format!(
            "INSERT INTO terminals (id, name, device_id, bound_location_id, bound_instance_id, binding_signature)
             VALUES ('term-s29b', 'Till', 'terminal-1', 'default', 'default-restaurant-pos', 'sig');
             PRAGMA foreign_keys = OFF;
             UPDATE terminals SET {column} = x'deadbeef' WHERE id = 'term-s29b';"
        ))
        .unwrap();
        let app = test_app(conn);
        let err = create_session(&app.ctx(), &slice12b_create_args())
            .await
            .expect_err("a corrupt binding column must refuse");
        assert!(
            matches!(err, BridgeError::Core { .. }),
            "{column}: got {err:?}"
        );
        assert_eq!(
            app.sessions().read().unwrap().len(),
            0,
            "{column}: nothing minted"
        );
    }
}

#[tokio::test]
async fn s29b_create_session_subscription_and_revocation_faults_fail_closed() {
    // Absent subscription row defaults to Free and an absent
    // revocation verdict fails open — both pinned. The fault twins
    // must do the opposite: a subscription table that cannot be
    // read, and a revocation cache that cannot be read, refuse the
    // mint instead of guessing an entitlement or a verdict.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    conn.execute_batch("ALTER TABLE tenant_subscription RENAME TO tenant_subscription_away;")
        .unwrap();
    let app = test_app(conn);
    let err = create_session(&app.ctx(), &slice12b_create_args())
        .await
        .expect_err("an unreadable subscription must refuse");
    assert!(matches!(err, BridgeError::Core { .. }), "got {err:?}");
    assert_eq!(app.sessions().read().unwrap().len(), 0);

    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    conn.execute_batch("ALTER TABLE settings RENAME TO settings_away;")
        .unwrap();
    let app = test_app(conn);
    let err = create_session(&app.ctx(), &slice12b_create_args())
        .await
        .expect_err("an unreadable revocation cache must refuse");
    assert!(matches!(err, BridgeError::Core { .. }), "got {err:?}");
    assert_eq!(app.sessions().read().unwrap().len(), 0);
}

#[tokio::test]
async fn s29b_impersonate_without_the_capability_is_denied() {
    // The capability gate reads the operator's REAL role: a lite
    // account holding a live session (whose context claims the
    // owner role, as s19a_insert_session stamps) still cannot
    // impersonate, and the denial mints nothing.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-lite', 'Lite', 'Limited', '[\"sales:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-lite', 'lite', 'hash', 'Lite', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let app = test_app(conn);
    s19a_insert_session(&app, "s29b-lite-tok", "user-lite", None);
    let err = impersonate_user_scoped(&app.ctx(), "s29b-lite-tok", "user-owner")
        .await
        .expect_err("a session without operator:impersonate must not impersonate");
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "got {err:?}"
    );
    assert_eq!(
        app.sessions().read().unwrap().len(),
        1,
        "only the lite session exists; the denial minted nothing"
    );
}

// ── Slice 30a: auth/session fault doors ────────────────────────
//
// The session file's remaining arms: the switch's user-row read
// faulting, its PIN verifier faulting (the production verifier
// never errors, so the verifier is injected like staff_login's),
// and the impersonation audit's operator lookup faulting or
// finding the operator gone — driven by mutating the operator
// row at the clock read, the concurrent fault between the
// checks and the audit, per the s28b precedent.

#[test]
fn s30a_pin_verification_maps_library_faults_to_internal() {
    // A library fault is Internal with the door's exact text —
    // never a mismatch a caller could read as a wrong PIN, and
    // never a pass. Both clean answers pass through untouched.
    assert!(pin_verification(Ok(true)).expect("match"));
    assert!(!pin_verification(Ok(false)).expect("mismatch"));
    let err = pin_verification(Err(platform_core::PlatformError::Internal(
        "argon2 exploded".into(),
    )))
    .expect_err("a verifier library fault must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(m)
            if m.as_str() == "PIN verification failed: internal error: argon2 exploded"),
        "got {err:?}"
    );
}

#[tokio::test]
async fn s30a_switch_corrupt_user_row_and_faulting_verifier_keep_old_token() {
    // The user row itself does not decode: the switch's read
    // faults as Core, the old token stays live, and nothing is
    // minted — invalidation happens only after every check.
    let conn = crate::testing::temp_conn();
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    let (app, uid) = l194_app_with(conn, None);
    s19a_insert_session(&app, "switch-tok", &uid, None);
    {
        let db = app.ctx().lock_global().await;
        db.execute("UPDATE users SET pin_hash = x'00ff' WHERE id = ?1", [&uid])
            .unwrap();
    }
    let err = switch_organization(&app.ctx(), "switch-tok", "org-a", "1234")
        .await
        .expect_err("a corrupt user row must refuse the switch");
    assert!(
        matches!(
            err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Db,
                ..
            }
        ),
        "got {err:?}"
    );
    assert!(
        app.sessions().read().unwrap().contains_key("switch-tok"),
        "a refused switch leaves the old token live"
    );
    assert_eq!(app.sessions().read().unwrap().len(), 1);

    // A faulting verifier refuses as Internal — not the Invalid
    // a wrong PIN earns, and never a pass — with the old token
    // live.
    struct FaultingVerifier;
    impl PinVerifier for FaultingVerifier {
        fn verify(&self, _pin: &str, _phc_hash: &str) -> Result<bool, BridgeError> {
            Err(BridgeError::Internal(
                "PIN verification failed: argon2 exploded".into(),
            ))
        }
    }
    let conn = crate::testing::temp_conn();
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    let (app, uid) = l194_app_with(conn, None);
    s19a_insert_session(&app, "switch-tok", &uid, None);
    let now = now_unix_secs().unwrap();
    let err = super::session::switch_organization_with_clock_and_verifier(
        &app.ctx(),
        "switch-tok",
        "org-a",
        "1234",
        &|| Some(now),
        &FaultingVerifier,
    )
    .await
    .expect_err("a faulting verifier must refuse the switch");
    assert!(
        matches!(&err, BridgeError::Internal(m)
            if m.as_str() == "PIN verification failed: argon2 exploded"),
        "got {err:?}"
    );
    assert!(
        app.sessions().read().unwrap().contains_key("switch-tok"),
        "a verifier fault leaves the old token live"
    );
    assert_eq!(app.sessions().read().unwrap().len(), 1);
}

/// Seed the s28b impersonation fixture: a premium operator and a
/// reachable target, with the operator session live.
async fn s30a_impersonate_app() -> TestBridge {
    let app = login_app(Some("premium"));
    {
        let db = app.ctx().lock_global().await;
        db.execute_batch(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
             VALUES ('user-target', 'target', 'hash', 'Target', 'role-owner', 1,
                     '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
             INSERT OR IGNORE INTO workspace_instances (id, type_key, location_id, name, status)
             VALUES ('default-restaurant-pos', 'restaurant-pos', 'default', 'POS', 'active');",
        )
        .unwrap();
    }
    s19a_insert_session(&app, "op-tok", "user-owner", None);
    app
}

#[tokio::test]
async fn s30a_impersonate_operator_vanishing_at_the_audit_falls_back_to_the_id() {
    // The operator row vanishes between the checks and the
    // audit write (deleted at the clock read): the impersonation
    // still lands, and the start event names the operator by id
    // rather than failing the whole flow over an audit detail
    // or recording a blank actor.
    let app = s30a_impersonate_app().await;
    let db = app.ctx().db.clone();
    let now = now_unix_secs().unwrap();
    let result = super::session::impersonate_user_scoped_with_clock(
        &app.ctx(),
        "op-tok",
        "user-target",
        &move || {
            let conn = db.try_lock().expect("the clock read holds no DB lock");
            conn.execute_batch(
                "PRAGMA foreign_keys = OFF; DELETE FROM users WHERE id = 'user-owner';",
            )
            .unwrap();
            Some(now)
        },
    )
    .await
    .expect("a vanished operator row must not fail the impersonation");
    assert_eq!(result.context.user_id, "user-target");
    assert_eq!(app.sessions().read().unwrap().len(), 2);
    let rows = audit_rows(&app).await;
    assert_eq!(rows.len(), 1, "the start event is recorded: {rows:?}");
    assert!(
        rows[0].4.contains("user-owner"),
        "the audit actor falls back to the operator id: {rows:?}"
    );
}

#[tokio::test]
async fn s30a_impersonate_operator_row_corrupting_at_the_audit_mints_nothing() {
    // The operator row stops decoding between the checks and
    // the audit write: the lookup faults as Core, no start
    // event is recorded, and no impersonation session is minted
    // — an unauditable impersonation must not happen.
    let app = s30a_impersonate_app().await;
    let db = app.ctx().db.clone();
    let now = now_unix_secs().unwrap();
    let err = super::session::impersonate_user_scoped_with_clock(
        &app.ctx(),
        "op-tok",
        "user-target",
        &move || {
            let conn = db.try_lock().expect("the clock read holds no DB lock");
            conn.execute(
                "UPDATE users SET pin_hash = x'00ff' WHERE id = 'user-owner'",
                [],
            )
            .unwrap();
            Some(now)
        },
    )
    .await
    .expect_err("a corrupt operator row must refuse the impersonation");
    assert!(
        matches!(
            err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Db,
                ..
            }
        ),
        "got {err:?}"
    );
    assert_eq!(
        app.sessions().read().unwrap().len(),
        1,
        "only the operator session exists; the fault minted nothing"
    );
    assert!(
        audit_rows(&app).await.is_empty(),
        "a faulted audit lookup records no start event"
    );
}

// ── Slice 31b: one shared body behind each clock seam ─────────────
//
// The three `*_with_clock` doors took the read as a generic
// `impl FnOnce`, so every test closure monomorphised its own copy
// of the door and the production copy (the `now_ts` instantiation)
// kept its refusal arms — unreadable clock in all three doors, the
// switch's faulting-verifier `?`, both mint `?`s and the
// impersonation audit lookup `?` — as uncovered lines no test
// could reach: 13 lines, 7 regions, all in arms the seam tests
// already drove in their own copies. The seams are now
// `&(dyn Fn() -> Option<i64> + Send + Sync)`, one body for
// production and tests. The `Send + Sync` half is required, not
// cosmetic: switch_organization and impersonate_user_scoped are
// awaited inside Tauri commands whose futures must be `Send`, and
// a bare `&dyn Fn()` held across an `await` makes them non-Send
// (measured 2026-12-27: both shells failed to compile).
//
// `Fn` (not `FnOnce`) makes a second read expressible, so the
// single-snapshot property each door documents — keepalive stamps
// one expiry, the switch mints at one timestamp, impersonation
// derives expiry and creation from one reading — is pinned here
// with a counting clock: exactly one read per door, on the
// success path and on the clock-refusal path alike.

#[tokio::test]
async fn s31b_each_session_door_reads_the_clock_exactly_once() {
    let now = now_unix_secs().unwrap();

    // Keepalive: one read stamps the refreshed expiry.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = TestBridge::new().with_conn(conn).with_session_ttl(3600);
    s19a_insert_session(&app, "live-tok", "user-owner", Some(now + 60));
    let reads = AtomicUsize::new(0);
    let result = super::session::session_keepalive_with_clock(&app.ctx(), "live-tok", &|| {
        reads.fetch_add(1, Ordering::SeqCst);
        Some(now)
    })
    .unwrap();
    assert_eq!(result.expires_at, Some(now + 3600));
    assert_eq!(
        reads.load(Ordering::SeqCst),
        1,
        "keepalive must snapshot the clock once"
    );

    // Switch: one read mints the replacement; a refusing read is
    // still exactly one, and the live token survives it.
    let conn = crate::testing::temp_conn();
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    let (app, uid) = l194_app_with(conn, None);
    s19a_insert_session(&app, "switch-tok", &uid, None);
    let reads = AtomicUsize::new(0);
    let switched = super::session::switch_organization_with_clock(
        &app.ctx(),
        "switch-tok",
        "org-a",
        "1234",
        &|| {
            reads.fetch_add(1, Ordering::SeqCst);
            Some(now)
        },
    )
    .await
    .expect("a readable clock must switch");
    assert_eq!(switched.context.org_label.as_deref(), Some("Alpha Co"));
    assert_eq!(
        reads.load(Ordering::SeqCst),
        1,
        "the switch must snapshot the mint timestamp once"
    );
    let reads = AtomicUsize::new(0);
    let err = super::session::switch_organization_with_clock(
        &app.ctx(),
        &switched.session_token,
        "org-a",
        "1234",
        &|| {
            reads.fetch_add(1, Ordering::SeqCst);
            None
        },
    )
    .await
    .expect_err("a pre-epoch clock must refuse the switch");
    assert!(
        matches!(&err, BridgeError::Internal(m)
            if m.as_str() == "system clock is before the UNIX epoch; refusing to mint a switched session"),
        "got {err:?}"
    );
    assert_eq!(
        reads.load(Ordering::SeqCst),
        1,
        "a refused switch reads the clock once, not once per check"
    );
    assert!(
        app.sessions()
            .read()
            .unwrap()
            .contains_key(&switched.session_token),
        "the clock-refused switch leaves the live token in place"
    );

    // Impersonation: one read derives both the creation time and
    // the short expiry (1800s literal, not the constant, so a TTL
    // change cannot pass unnoticed).
    let app = s30a_impersonate_app().await;
    let reads = AtomicUsize::new(0);
    let result = super::session::impersonate_user_scoped_with_clock(
        &app.ctx(),
        "op-tok",
        "user-target",
        &|| {
            reads.fetch_add(1, Ordering::SeqCst);
            Some(now)
        },
    )
    .await
    .expect("a readable clock must impersonate");
    assert_eq!(
        reads.load(Ordering::SeqCst),
        1,
        "impersonation must snapshot the clock once"
    );
    let sessions = app.sessions();
    let minted = sessions
        .read()
        .unwrap()
        .get(&result.session_token)
        .expect("the impersonation session is minted")
        .clone();
    assert_eq!(minted.created_at, now);
    assert_eq!(minted.expires_at, Some(now + 1800));
}

// ── Slice 32a: auth fault doors ─────────────────────────────────
//
// The slice-31 measurement left eight uncovered lines in auth.rs:
// the eviction helper's empty-map arm, the host-device fallback, the
// device-registry encode fault, the vanished-user replication
// refusal, and the PIN-verification fault closure in its production
// (PlatformError) instantiation. Each arm is unreachable through its
// door today — the map is full when eviction runs, get_device_id
// never errors, a Vec<String> cannot fail to serialize, the user row
// was verified moments before replication, and the argon2 verifier
// answers Ok(false) for every malformed hash — so each sits behind a
// small private seam pinned directly below. The verify_pin door now
// shares pin_verification with staff_login instead of spelling the
// same fault mapping a second time.

#[test]
fn s32a_pin_verification_production_error_type_is_internal() {
    // The s30a pin drove the generic helper with a &str error; the
    // instantiation both doors actually run carries PlatformError,
    // and its fault arm must answer the same Internal text.
    let err = pin_verification(Err(platform_core::PlatformError::Internal(
        "argon2 exploded".into(),
    )))
    .expect_err("a verifier library fault must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(m)
            if m.as_str() == "PIN verification failed: internal error: argon2 exploded"),
        "got {err:?}"
    );
    assert!(pin_verification(Ok(true)).expect("match"));
}

#[test]
fn s32a_host_device_fallback_is_unknown_device() {
    // A readable host identity passes through untouched; a failed
    // read degrades to the server-chosen constant, never to an
    // empty limiter key.
    assert_eq!(
        host_device_or_unknown(Ok("host-1".into())),
        "host-1",
        "a readable host id is used as-is"
    );
    assert_eq!(
        host_device_or_unknown(Err(BridgeError::Internal("env unreadable".into()))),
        "unknown-device",
        "a failed host read falls back to the literal"
    );
}

#[test]
fn s32a_evict_oldest_session_empty_map_and_oldest_first() {
    // Empty map: a no-op, not a panic and not an invented victim.
    let mut empty: std::collections::HashMap<String, SessionContext> =
        std::collections::HashMap::new();
    evict_oldest_session(&mut empty);
    assert!(empty.is_empty());

    // Oldest by created_at goes first, one per call; the rest stay.
    let mut store: std::collections::HashMap<String, SessionContext> =
        std::collections::HashMap::new();
    for (token, created_at) in [("tok-new", 30), ("tok-old", 10), ("tok-mid", 20)] {
        store.insert(
            token.into(),
            SessionContext::new(
                "user-owner".into(),
                "role-owner".into(),
                "terminal-1".into(),
                "s1".into(),
                "pos-main".into(),
                "pos".into(),
                None,
                created_at,
            ),
        );
    }
    evict_oldest_session(&mut store);
    assert!(
        !store.contains_key("tok-old"),
        "the oldest session is evicted"
    );
    assert_eq!(store.len(), 2, "exactly one session is evicted");
    evict_oldest_session(&mut store);
    assert!(
        !store.contains_key("tok-mid") && store.contains_key("tok-new"),
        "the next-oldest goes next; the newest survives"
    );
}

#[test]
fn s32a_persist_device_registry_encode_fault_writes_nothing() {
    // A payload that cannot serialize warns and drops: the registry
    // stored before survives byte-for-byte, so a later login still
    // recognises its registered device.
    struct Boom;
    impl Serialize for Boom {
        fn serialize<S: serde::Serializer>(&self, _serializer: S) -> Result<S::Ok, S::Error> {
            Err(serde::ser::Error::custom("encode exploded"))
        }
    }

    let conn = crate::testing::temp_conn();
    Settings::set(&conn, &device_registry_key("user-owner"), "[\"dev-keep\"]").unwrap();

    persist_device_registry(&conn, "user-owner", serde_json::to_string(&Boom));
    assert_eq!(
        read_registered_device_ids(&conn, "user-owner"),
        vec!["dev-keep".to_string()],
        "an encode fault leaves the stored registry untouched"
    );

    // The clean payload still persists through the same seam.
    persist_device_registry(
        &conn,
        "user-owner",
        serde_json::to_string(&vec!["dev-a".to_string()]),
    );
    assert_eq!(
        read_registered_device_ids(&conn, "user-owner"),
        vec!["dev-a".to_string()],
        "a serializable registry is written"
    );
}

#[test]
fn s32a_replication_refusal_for_a_vanished_user() {
    // Replicated: creation proceeds. Not replicated (the global row
    // was deleted between instance-access verification and the store
    // copy): the uniform Invalid denial, never a minted session.
    refuse_if_user_not_replicated(true, "user-owner", "s1").expect("a replicated user proceeds");
    let err = refuse_if_user_not_replicated(false, "user-owner", "s1")
        .expect_err("a vanished user must not mint a session");
    assert!(
        matches!(&err, BridgeError::Invalid(m)
            if m.as_str() == "Authenticated user no longer exists"),
        "got {err:?}"
    );
}

/// The DB-fault arms behind `create_session`'s org and terminal
/// derivations and `staff_login`'s role lookup: a broken table is
/// a Core Db fault that mints nothing, never the Invalid denial a
/// healthy check produces (unknown organization / unbound terminal
/// / dangling role) — corruption must not read as refusal.
#[tokio::test]
async fn s35c_auth_db_faults_are_core_and_mint_nothing() {
    // Org lookup faults: not "Unknown organization".
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    seed_legal_entity(&conn, "default", "org-a", "Alpha Co");
    let app = test_app(conn);
    {
        let db = app.ctx().lock_global().await;
        db.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE legal_entities;")
            .unwrap();
    }
    let mut args = slice12b_create_args();
    args.org_id = Some("org-a".into());
    let err = create_session(&app.ctx(), &args)
        .await
        .expect_err("a faulting org lookup must refuse");
    assert!(
        matches!(
            err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Db,
                ..
            }
        ),
        "org fault: got {err:?}"
    );
    assert_eq!(app.sessions().read().unwrap().len(), 0);

    // Terminal resolution faults: not an unbound-terminal claim
    // standing as the device identity.
    let conn = crate::testing::temp_conn();
    seed_owner(&conn);
    let app = test_app(conn);
    {
        let db = app.ctx().lock_global().await;
        db.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE terminals;")
            .unwrap();
    }
    let err = create_session(&app.ctx(), &slice12b_create_args())
        .await
        .expect_err("a faulting terminal lookup must refuse");
    assert!(
        matches!(
            err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Db,
                ..
            }
        ),
        "terminal fault: got {err:?}"
    );
    assert_eq!(app.sessions().read().unwrap().len(), 0);

    // Role lookup faults after a correct PIN: not a login with
    // invented permissions, and not the dangling-role Internal.
    let app = login_app(None);
    {
        let db = app.ctx().lock_global().await;
        db.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE roles;")
            .unwrap();
    }
    let err = staff_login(&app.ctx(), &slice12b_login_args("owner", "1234"))
        .await
        .expect_err("a faulting role lookup must refuse the login");
    assert!(
        matches!(
            err,
            BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Db,
                ..
            }
        ),
        "role fault: got {err:?}"
    );
    assert_eq!(app.sessions().read().unwrap().len(), 0);
}
