//! Desktop QRIS Auto shim tests — the two dynamic-charge doors.
//!
//! `qris_auto.rs` delegates to `kasirmu_bridge::qris_auto`, which
//! carries its own suite for the wire shape, the sale-total binding
//! and the scoped auth chain. Nothing on this shell called either
//! command, so the wiring each shim exists for was assumed rather
//! than exercised: the session token and the charge arguments must
//! reach the bridge in the order the bridge declares, both doors
//! gate on `sales:process` (a money door — `sales:view` must not
//! issue or poll a charge), and the `BridgeError` -> `AppError`
//! mapping must keep InvalidSession, PermissionDenied and Invalid
//! distinct at the IPC boundary. These cases drive the REAL
//! commands through a mock Tauri app, following the email shim
//! suite.
//!
//! Refusal paths only, by design: no cloud sync config is ever
//! seeded, so even the authorized cashier refuses as
//! not-configured before any transport is built. Nothing here
//! touches the network, and no charge is ever issued; the bridge
//! suite owns the loopback wire proof.

use super::qris_auto::{
    QrisAutoChargeArgs, QrisAutoStatusArgs, qris_auto_charge_scoped, qris_auto_status_scoped,
};
use crate::error::AppError;
use crate::state::AppState;
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use tauri::Manager as _;

const CASHIER: &str = "tok-qris-cashier";
const VIEWER: &str = "tok-qris-viewer";
const TRASHED: &str = "tok-qris-trashed";
const INACTIVE: &str = "tok-qris-inactive";

fn qris_app() -> tauri::App<tauri::test::MockRuntime> {
    let conn = migrations::fresh_db();
    {
        let store = kasirmu_core::Store::new(&conn);
        store.seed_default_roles().unwrap();
        conn.execute_batch(
            "INSERT INTO roles (id, name, permissions, created_at, updated_at) VALUES
                ('role-qris-cashier', 'QRIS Cashier', '[\"sales:process\"]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('role-qris-viewer', 'QRIS Viewer', '[\"sales:view\"]', '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
                ('user-qris-cashier', 'qris-cashier', 'hash', 'Cashier', 'role-qris-cashier', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-qris-viewer', 'qris-viewer', 'hash', 'Viewer', 'role-qris-viewer', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-qris-trashed', 'qris-trashed', 'hash', 'Trashed', 'role-qris-cashier', 1, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                ('user-qris-inactive', 'qris-inactive', 'hash', 'Inactive', 'role-qris-cashier', 0, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');",
        )
        .unwrap();
        // Trashed after login: deleted_at set, is_active still 1. The
        // session below stays in the map exactly as a live login's
        // would until eviction; the permission gate must still refuse
        // on holder liveness, not act on the stale session.
        conn.execute(
            "UPDATE users SET deleted_at = '2026-01-02T00:00:00.000Z' \
             WHERE id = 'user-qris-trashed'",
            [],
        )
        .unwrap();
    }
    let state = AppState::for_test_with_conn(conn);
    {
        let mut sessions = state.session_store.write().unwrap();
        for (token, user, role) in [
            (CASHIER, "user-qris-cashier", "role-qris-cashier"),
            (VIEWER, "user-qris-viewer", "role-qris-viewer"),
            (TRASHED, "user-qris-trashed", "role-qris-cashier"),
            (INACTIVE, "user-qris-inactive", "role-qris-cashier"),
        ] {
            sessions.insert(
                token.to_string(),
                SessionContext::new(
                    user.to_string(),
                    role.to_string(),
                    "term-qris".to_string(),
                    "store-a".to_string(),
                    "inst-qris".to_string(),
                    "store-pos".to_string(),
                    None,
                    0,
                ),
            );
        }
    }
    tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .unwrap()
}

fn charge_args() -> QrisAutoChargeArgs {
    QrisAutoChargeArgs {
        sale_id: "sale-qris-1".into(),
        amount_minor: 15_000,
        idempotency_key: Some("idem-qris-1".into()),
    }
}

fn status_args() -> QrisAutoStatusArgs {
    QrisAutoStatusArgs {
        order_id: "QRIS-ORDER-1".into(),
    }
}

#[tokio::test]
async fn bogus_and_blank_tokens_refuse_as_invalid_session_on_both_doors() {
    let app = qris_app();

    // Unknown, empty and whitespace-only tokens refuse as
    // InvalidSession on both doors — the UI must read these as
    // "log in again", not as a permission denial, and a blank token
    // must never be forwarded as some default identity.
    for token in ["bogus-token", "", "   "] {
        assert!(
            matches!(
                qris_auto_charge_scoped(token.into(), charge_args(), app.state()).await,
                Err(AppError::InvalidSession)
            ),
            "{token:?} must not issue a charge"
        );
        assert!(
            matches!(
                qris_auto_status_scoped(token.into(), status_args(), app.state()).await,
                Err(AppError::InvalidSession)
            ),
            "{token:?} must not poll a charge"
        );
    }
}

#[tokio::test]
async fn view_only_trashed_and_inactive_holders_are_permission_denied_on_both_doors() {
    let app = qris_app();

    // sales:view is not sales:process: a viewer may look at sales
    // but must neither mint a dynamic QR nor poll its settlement.
    // A trashed-but-active holder and a deactivated holder whose
    // role grants sales:process are refused on holder liveness —
    // the stale session in the map grants nothing by itself.
    for token in [VIEWER, TRASHED, INACTIVE] {
        assert!(
            matches!(
                qris_auto_charge_scoped(token.into(), charge_args(), app.state()).await,
                Err(AppError::PermissionDenied(_))
            ),
            "{token} must not issue a charge"
        );
        assert!(
            matches!(
                qris_auto_status_scoped(token.into(), status_args(), app.state()).await,
                Err(AppError::PermissionDenied(_))
            ),
            "{token} must not poll a charge"
        );
    }
}

#[tokio::test]
async fn sales_process_holder_passes_the_gate_and_refuses_unconfigured_before_network() {
    let app = qris_app();

    // The cashier holds exactly sales:process, so both doors pass
    // the gate and then refuse as Invalid naming the missing cloud
    // sync setup — this fixture seeds no sync config, so no
    // transport is built and nothing reaches the network. The
    // distinct Invalid kind is what proves the gate opened: a
    // swapped or stricter permission would surface here as
    // PermissionDenied instead.
    match qris_auto_charge_scoped(CASHIER.into(), charge_args(), app.state()).await {
        Err(AppError::Invalid(message)) => {
            assert!(message.contains("not configured"), "{message}");
        }
        other => panic!("expected not-configured refusal, got: {other:?}"),
    }
    match qris_auto_status_scoped(CASHIER.into(), status_args(), app.state()).await {
        Err(AppError::Invalid(message)) => {
            assert!(message.contains("not configured"), "{message}");
        }
        other => panic!("expected not-configured refusal, got: {other:?}"),
    }
}
