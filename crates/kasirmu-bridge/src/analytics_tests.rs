//! Unit tests for the analytics command bodies (relocated from
//! `apps/desktop-client/src/commands/analytics_tests.rs`, since renamed to desktop-tauri).
//!
//! Mounted at the foot of `analytics.rs` with `#[cfg(test)] #[path]`, so
//! `use super::*` resolves the analytics fns and DTOs exactly as the
//! desktop sibling module did. Harness mapping: the desktop file booted a
//! Tauri mock app over `AppState::for_test_with_conn` plus a
//! `tempfile::tempdir()` store manager; here `TestBridge::new().with_conn(conn)`
//! supplies the same shape headlessly and the harness's own unique store
//! directory stands in for the temp dir. Global-DB mutations are hoisted
//! onto the connection BEFORE `.with_conn()` (the bridge has no global-db
//! accessor); `AppError::` maps 1:1 onto `BridgeError::`.

use super::*;
use crate::testing::TestBridge;
use kasirmu_core::db::assignments::{AssignmentSpec, ScopeMode, ScopeType};

/// Flatten DTO currency totals for readable assertions: (currency, count, total).
fn totals(rows: &[SaleCurrencyTotalDto]) -> Vec<(String, i64, i64)> {
    rows.iter()
        .map(|t| (t.currency.clone(), t.sale_count, t.sale_total_minor))
        .collect()
}

/// Global identity DB (owner / manager / staff presets) + a store manager
/// with store-a seeded with one staff's shifts + sales. `pre_seed` runs on
/// the global connection before it is handed to the bridge (the hoisted
/// stand-in for the desktop's post-construction `state.db` mutations).
fn analytics_state(pre_seed: impl FnOnce(&rusqlite::Connection)) -> TestBridge {
    let conn = crate::testing::temp_conn();
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-owner',   'owner',   'hash', 'Owner',   'role-owner',   1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
                ('user-manager', 'manager', 'hash', 'Manager', 'role-manager', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
                ('user-staff',   'staff',   'hash', 'Staff',   'role-staff',   1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
        )
        .unwrap();
    }
    pre_seed(&conn);
    let bridge = TestBridge::new().with_conn(conn);

    // Store-a: the store DB has no identity rows, but shifts.user_id FKs
    // to users(id) — seed the store-side user rows (as the shift open
    // path does) plus one shift + completed sales for the analytics.
    let conn = bridge.db_manager().open_store("store-a").unwrap();
    let db = conn.lock().unwrap();
    db.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-staff', 'Staff', 'Staff', '[]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, created_at, updated_at) VALUES
            ('user-staff', 'staff', 'hash', 'Staff', 'role-staff', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
         INSERT INTO sales (id, total_minor, currency, line_count, status, user_id, created_at) VALUES
            ('s1', 12000, 'USD', 1, 'completed', 'user-staff', '2026-07-10T09:00:00Z'),
            ('s2', 8000,  'USD', 1, 'completed', 'user-staff', '2026-07-10T14:00:00Z'),
            -- A second currency for the same staff member: the two amounts
            -- must stay separate entries, never one 95000 figure.
            ('s3', 75000, 'IDR', 1, 'completed', 'user-staff', '2026-07-10T16:00:00Z');
         INSERT INTO shifts (id, user_id, opened_at, closed_at, status, total_sales_minor, created_at, updated_at) VALUES
            ('sh1', 'user-staff', '2026-07-10T08:00:00Z', '2026-07-10T16:00:00Z', 'closed', 20000, '2026-07-10T08:00:00Z', '2026-07-10T16:00:00Z');",
    )
    .unwrap();
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    bridge
}

fn mint_session(bridge: &TestBridge, token: &str, user: &str, role: &str, store: &str) {
    bridge.sessions().write().unwrap().insert(
        token.into(),
        kasirmu_core::session::SessionContext::new(
            user.into(),
            role.into(),
            "terminal-1".into(),
            store.into(),
            "ws-a-1".into(),
            "store-pos".into(),
            None,
            0,
        ),
    );
}

#[tokio::test]
async fn staff_role_cannot_view_analytics() {
    let bridge = analytics_state(|_| ());
    mint_session(
        &bridge,
        "staff-token",
        "user-staff",
        "role-staff",
        "store-a",
    );
    let ctx = bridge.ctx();

    let result = get_staff_analytics_scoped(
        &ctx,
        "staff-token",
        "2026-07-01".into(),
        "2026-07-31".into(),
    )
    .await;
    assert!(
        matches!(result, Err(BridgeError::PermissionDenied(_))),
        "role-staff lacks analytics:view, got {result:?}"
    );
}

#[tokio::test]
async fn owner_views_staff_analytics_with_display_names() {
    let bridge = analytics_state(|_| ());
    mint_session(
        &bridge,
        "owner-token",
        "user-owner",
        "role-owner",
        "store-a",
    );
    let ctx = bridge.ctx();

    let rows = get_staff_analytics_scoped(
        &ctx,
        "owner-token",
        "2026-07-01".into(),
        "2026-07-31".into(),
    )
    .await
    .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].user_id, "user-staff");
    // Enriched from the GLOBAL identity DB, not the store-side row.
    assert_eq!(rows[0].display_name, "Staff");
    assert_eq!(rows[0].shift_count, 1);
    assert_eq!(rows[0].closed_shift_count, 1);
    assert_eq!(rows[0].shift_sales_minor, 20000);
    assert_eq!(rows[0].sale_count, 3);
    assert_eq!(
        totals(&rows[0].sale_totals_by_currency),
        vec![("IDR".to_string(), 1, 75000), ("USD".to_string(), 2, 20000),]
    );
}

#[tokio::test]
async fn manager_views_daily_series_for_a_staff_member() {
    let bridge = analytics_state(|_| ());
    mint_session(
        &bridge,
        "manager-token",
        "user-manager",
        "role-manager",
        "store-a",
    );
    let ctx = bridge.ctx();

    let rows = get_staff_analytics_daily_scoped(
        &ctx,
        "manager-token",
        "user-staff".into(),
        "2026-07-01".into(),
        "2026-07-31".into(),
    )
    .await
    .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].day, "2026-07-10");
    assert_eq!(rows[0].sale_count, 3);
    assert_eq!(
        totals(&rows[0].sale_totals_by_currency),
        vec![("IDR".to_string(), 1, 75000), ("USD".to_string(), 2, 20000),]
    );
    assert_eq!(rows[0].shift_count, 1);
    assert_eq!(rows[0].shift_sales_minor, 20000);
}

#[tokio::test]
async fn scoped_manager_session_out_of_scope_store_is_denied() {
    // Manager scoped to branch store-a only — a session minted for
    // store-b is out of scope and must be denied fail-closed before any
    // store DB is touched (ADR #35 D5 / spec 0048). The assignment lands
    // on the global connection BEFORE .with_conn() (no global-db
    // accessor on the bridge — BW1b/CW1 hoist rule).
    let bridge = analytics_state(|conn| {
        Store::new(conn)
            .set_assignment(
                "user-manager",
                "role-manager",
                &AssignmentSpec {
                    scope_mode: ScopeMode::Scoped,
                    branches_all: false,
                    branches: vec!["store-a".into()],
                    workspaces_all: true,
                    workspaces: vec![],
                    scope_type: ScopeType::Organization,
                    scope_id: None,
                },
            )
            .unwrap();
    });
    mint_session(
        &bridge,
        "manager-token",
        "user-manager",
        "role-manager",
        "store-b",
    );
    let ctx = bridge.ctx();

    let result = get_staff_analytics_scoped(
        &ctx,
        "manager-token",
        "2026-07-01".into(),
        "2026-07-31".into(),
    )
    .await;
    assert!(
        matches!(result, Err(BridgeError::PermissionDenied(_))),
        "out-of-scope session must be denied, got {result:?}"
    );
}

#[tokio::test]
async fn analytics_rejects_invalid_session() {
    let bridge = TestBridge::new();
    let ctx = bridge.ctx();

    let result = get_staff_analytics_scoped(
        &ctx,
        "missing-token",
        "2026-07-01".into(),
        "2026-07-31".into(),
    )
    .await;
    assert!(matches!(result, Err(BridgeError::InvalidSession)));
}

// ── Slice 6: DTO validation sweep ───────────────────────────────────

#[tokio::test]
async fn slice6_analytics_blank_dates_refuse_and_inverted_range_is_empty() {
    let bridge = analytics_state(|_| ());
    mint_session(
        &bridge,
        "owner-token",
        "user-owner",
        "role-owner",
        "store-a",
    );
    let ctx = bridge.ctx();

    // Control: the seeded window returns the staff row.
    let rows = get_staff_analytics_scoped(
        &ctx,
        "owner-token",
        "2026-07-01".into(),
        "2026-07-31".into(),
    )
    .await
    .expect("valid window must read");
    assert!(!rows.is_empty(), "seeded window must return rows");

    // Blank/malformed dates refuse as validation; an inverted range
    // matches nothing — empty, never the unfiltered table.
    for (label, from, to) in [
        ("blank from", "", "2026-07-31"),
        ("blank to", "2026-07-01", ""),
        ("both blank", "", ""),
        ("malformed", "31-07-2026", "2026-07-31"),
    ] {
        let err = get_staff_analytics_scoped(&ctx, "owner-token", from.into(), to.into())
            .await
            .expect_err("blank/malformed date must be refused");
        assert!(
            matches!(&err, BridgeError::Core { .. }),
            "{label} must refuse as a core validation error, got {err:?}"
        );
    }
    let rows = get_staff_analytics_scoped(
        &ctx,
        "owner-token",
        "2026-07-31".into(),
        "2026-07-01".into(),
    )
    .await
    .expect("inverted range must not error");
    assert!(rows.is_empty(), "inverted range must return no rows");

    // Daily series: blank user and inverted range are likewise empty.
    for (label, user, from, to) in [
        ("blank user", "", "2026-07-01", "2026-07-31"),
        ("inverted", "user-staff", "2026-07-31", "2026-07-01"),
    ] {
        let rows = get_staff_analytics_daily_scoped(
            &ctx,
            "owner-token",
            user.into(),
            from.into(),
            to.into(),
        )
        .await
        .unwrap_or_else(|e| panic!("daily {label} must not error, got {e:?}"));
        assert!(rows.is_empty(), "daily {label} must return no rows");
    }
}

// ── Slice 32d: analytics fault doors ────────────────────────────────
//
// The slice-31 ranking left seven uncovered lines here: both doors'
// open-store and store-lock error closures, and the display-name
// fallback for a staff row whose global user is gone. Each is a
// refusal/fallback an operator relies on — a fault must never read
// as an empty analytics table, and a deleted user must never gain a
// fabricated name.

#[tokio::test]
async fn s32d_analytics_traversal_session_store_refuses_at_both_doors() {
    // A session bound to a store id that cannot name a file inside
    // the data directory refuses at open_store on both doors.
    let bridge = analytics_state(|_| ());
    mint_session(&bridge, "evil-token", "user-owner", "role-owner", "../evil");
    let ctx = bridge.ctx();

    let summary =
        get_staff_analytics_scoped(&ctx, "evil-token", "2026-07-01".into(), "2026-07-31".into())
            .await;
    assert!(
        matches!(&summary, Err(BridgeError::Internal(m)) if m.contains("opening store db")),
        "summary must refuse a traversal session store: {summary:?}"
    );
    let daily = get_staff_analytics_daily_scoped(
        &ctx,
        "evil-token",
        "user-staff".into(),
        "2026-07-01".into(),
        "2026-07-31".into(),
    )
    .await;
    assert!(
        matches!(&daily, Err(BridgeError::Internal(m)) if m.contains("opening store db")),
        "daily must refuse a traversal session store: {daily:?}"
    );
}

#[tokio::test]
async fn s32d_analytics_poisoned_store_lock_refuses_at_both_doors() {
    // A poisoned store mutex is an Internal refusal on both doors,
    // never a panic and never a fabricated empty series.
    let bridge = analytics_state(|_| ());
    mint_session(
        &bridge,
        "owner-token",
        "user-owner",
        "role-owner",
        "store-a",
    );
    {
        let conn = bridge.db_manager().open_store("store-a").unwrap();
        let clone = std::sync::Arc::clone(&conn);
        let _ = std::thread::spawn(move || {
            let _guard = clone.lock().unwrap();
            panic!("poison the store lock");
        })
        .join();
        assert!(conn.lock().is_err(), "the store lock must be poisoned");
    }
    let ctx = bridge.ctx();

    let summary = get_staff_analytics_scoped(
        &ctx,
        "owner-token",
        "2026-07-01".into(),
        "2026-07-31".into(),
    )
    .await;
    assert!(
        matches!(&summary, Err(BridgeError::Internal(m)) if m.contains("store db lock")),
        "summary must refuse a poisoned store lock: {summary:?}"
    );
    let daily = get_staff_analytics_daily_scoped(
        &ctx,
        "owner-token",
        "user-staff".into(),
        "2026-07-01".into(),
        "2026-07-31".into(),
    )
    .await;
    assert!(
        matches!(&daily, Err(BridgeError::Internal(m)) if m.contains("store db lock")),
        "daily must refuse a poisoned store lock: {daily:?}"
    );
}

#[tokio::test]
async fn s32d_analytics_deleted_global_user_falls_back_to_the_id() {
    // The staff member's global identity row is deleted while their
    // shifts/sales survive in the store DB: the summary still shows
    // the row, named by its id — never a fabricated display name and
    // never a dropped row that hides the sales.
    let bridge = analytics_state(|conn| {
        conn.execute("DELETE FROM users WHERE id = 'user-staff'", [])
            .unwrap();
    });
    mint_session(
        &bridge,
        "owner-token",
        "user-owner",
        "role-owner",
        "store-a",
    );
    let ctx = bridge.ctx();

    let rows = get_staff_analytics_scoped(
        &ctx,
        "owner-token",
        "2026-07-01".into(),
        "2026-07-31".into(),
    )
    .await
    .unwrap();
    assert_eq!(rows.len(), 1, "the deleted user's row must survive");
    assert_eq!(rows[0].user_id, "user-staff");
    assert_eq!(
        rows[0].display_name, "user-staff",
        "a missing global user falls back to the id, not a fabricated name"
    );
    assert_eq!(rows[0].sale_count, 3);
    assert_eq!(
        totals(&rows[0].sale_totals_by_currency),
        vec![("IDR".to_string(), 1, 75000), ("USD".to_string(), 2, 20000)]
    );
}

#[tokio::test]
async fn s32d_daily_door_refuses_bad_session_staff_role_and_blank_dates() {
    // The daily door gates exactly like its summary sibling: session
    // first, then analytics:view, then date validation.
    let bridge = analytics_state(|_| ());
    mint_session(
        &bridge,
        "owner-token",
        "user-owner",
        "role-owner",
        "store-a",
    );
    mint_session(
        &bridge,
        "staff-token",
        "user-staff",
        "role-staff",
        "store-a",
    );
    let ctx = bridge.ctx();

    let invalid = get_staff_analytics_daily_scoped(
        &ctx,
        "missing-token",
        "user-staff".into(),
        "2026-07-01".into(),
        "2026-07-31".into(),
    )
    .await;
    assert!(
        matches!(invalid, Err(BridgeError::InvalidSession)),
        "daily must refuse a bad session: {invalid:?}"
    );

    let denied = get_staff_analytics_daily_scoped(
        &ctx,
        "staff-token",
        "user-staff".into(),
        "2026-07-01".into(),
        "2026-07-31".into(),
    )
    .await;
    assert!(
        matches!(denied, Err(BridgeError::PermissionDenied(_))),
        "role-staff lacks analytics:view on the daily door too: {denied:?}"
    );

    for (label, from, to) in [
        ("blank from", "", "2026-07-31"),
        ("blank to", "2026-07-01", ""),
        ("malformed", "31-07-2026", "2026-07-31"),
    ] {
        let err = get_staff_analytics_daily_scoped(
            &ctx,
            "owner-token",
            "user-staff".into(),
            from.into(),
            to.into(),
        )
        .await
        .expect_err("blank/malformed daily date must be refused");
        assert!(
            matches!(&err, BridgeError::Core { .. }),
            "daily {label} must refuse as a core validation error, got {err:?}"
        );
    }
}
