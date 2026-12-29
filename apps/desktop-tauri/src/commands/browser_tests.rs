//! Tests for the desktop external-browser shim.
//!
//! `browser.rs` is the one desktop command whose success path leaves
//! the process: after the bridge builds the Google Images URL it hands
//! it to `tauri-plugin-opener`, which launches the OS default browser.
//! The bridge suite pins URL construction and the `products:read`
//! gate headlessly, but nothing on this shell called the command, so
//! the sequencing the shim exists for was assumed rather than
//! exercised: session resolution and the permission gate must refuse
//! BEFORE the opener is reached, and a refusal must cross the IPC
//! boundary as its own `AppError` kind — never as the opener's
//! `Internal("opening browser: ...")`, which is what a caller would
//! see if the gate were skipped or the delegation swapped.
//!
//! Every case below is therefore driven from the refusing side: no
//! product row is ever seeded into the session store, so even the
//! exact-permission holder stops at the bridge's NotFound refusal and
//! no browser is launched, no network touched, nothing persisted.

use super::*;

use kasirmu_core::db::Store;
use kasirmu_core::migrations;
use kasirmu_core::session::SessionContext;
use tauri::Manager as _;

const STORE: &str = "store-a";

fn browser_app() -> tauri::App<tauri::test::MockRuntime> {
    let conn = migrations::fresh_db();
    Store::new(&conn).seed_default_roles().unwrap();
    conn.execute_batch(
        r#"INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
           VALUES ('role-browser-reader', 'Browser Reader', 'Catalog read only',
                   '["products:read"]',
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                  ('role-browser-writer', 'Browser Writer', 'Catalog write, no read',
                   '["products:update"]',
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                  ('role-browser-lite', 'Browser Lite', 'No catalog grant',
                   '["reports:view"]',
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
           INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
           VALUES ('user-browser-reader', 'browser-reader', 'hash', 'Reader',
                   'role-browser-reader', 1,
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                  ('user-browser-writer', 'browser-writer', 'hash', 'Writer',
                   'role-browser-writer', 1,
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                  ('user-browser-lite', 'browser-lite', 'hash', 'Lite',
                   'role-browser-lite', 1,
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                  ('user-browser-trashed', 'browser-trashed', 'hash', 'Trashed',
                   'role-browser-reader', 1,
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z'),
                  ('user-browser-inactive', 'browser-inactive', 'hash', 'Inactive',
                   'role-browser-reader', 0,
                   '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');"#,
    )
    .unwrap();
    // Trashed after login: deleted_at set, is_active still 1. The
    // session below stays in the map exactly as a live login's would
    // until eviction; the gate must refuse on holder liveness, not
    // act on the stale session.
    conn.execute(
        "UPDATE users SET deleted_at = '2026-01-02T00:00:00.000Z' \
         WHERE id = 'user-browser-trashed'",
        [],
    )
    .unwrap();
    let state = AppState::for_test_with_conn(conn);
    {
        let mut sessions = state.session_store.write().unwrap();
        for (token, user, role) in [
            ("reader-token", "user-browser-reader", "role-browser-reader"),
            ("writer-token", "user-browser-writer", "role-browser-writer"),
            ("lite-token", "user-browser-lite", "role-browser-lite"),
            (
                "trashed-token",
                "user-browser-trashed",
                "role-browser-reader",
            ),
            (
                "inactive-token",
                "user-browser-inactive",
                "role-browser-reader",
            ),
        ] {
            sessions.insert(
                token.into(),
                SessionContext::new(
                    user.into(),
                    role.into(),
                    "terminal-1".into(),
                    STORE.into(),
                    "inst-1".into(),
                    "store-pos".into(),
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

#[tokio::test]
async fn bogus_and_blank_tokens_refuse_as_invalid_session() {
    let app = browser_app();
    let state = app.state::<AppState>();

    // Unknown, empty and whitespace-only tokens refuse as
    // InvalidSession — the UI must read these as "log in again", not
    // as a permission denial, and a blank token must never be
    // forwarded as some default identity that reaches the opener.
    for token in ["bogus-token", "", "   "] {
        let opened = open_product_images_scoped(token.into(), "SKU-1".into(), state.clone()).await;
        assert!(
            matches!(opened, Err(AppError::InvalidSession)),
            "{token:?} must not open a browser: {opened:?}"
        );
    }
}

#[tokio::test]
async fn holders_without_products_read_are_permission_denied() {
    let app = browser_app();
    let state = app.state::<AppState>();

    // A neighbouring catalog write grant is not a read grant: a
    // products:update-only holder must not turn the door into a
    // catalog probe (the NotFound/success split would leak which
    // SKUs exist), and an unrelated reports grant opens nothing.
    for token in ["writer-token", "lite-token"] {
        let opened = open_product_images_scoped(token.into(), "SKU-1".into(), state.clone()).await;
        assert!(
            matches!(opened, Err(AppError::PermissionDenied(_))),
            "{token} must not open a browser: {opened:?}"
        );
    }
}

#[tokio::test]
async fn trashed_and_inactive_holders_are_permission_denied() {
    let app = browser_app();
    let state = app.state::<AppState>();

    // Both holders' role grants products:read, which opens the door
    // for a live holder. Refusal here is therefore holder liveness
    // alone: the stale session in the map grants nothing.
    for token in ["trashed-token", "inactive-token"] {
        let opened = open_product_images_scoped(token.into(), "SKU-1".into(), state.clone()).await;
        assert!(
            matches!(opened, Err(AppError::PermissionDenied(_))),
            "{token} must not open a browser: {opened:?}"
        );
    }
}

#[tokio::test]
async fn exact_permission_holder_passes_the_gate_then_hits_not_found() {
    let app = browser_app();
    let state = app.state::<AppState>();

    // products:read alone passes the gate; with no product seeded
    // into the session store the bridge refuses NotFound naming the
    // SKU, so the opener is never reached. An Internal here would
    // mean the shim handed a URL (or an error) to the opener path.
    // The injection-shaped SKU is a bound-parameter miss, not a
    // match-all, and a blank SKU names nothing.
    for sku in ["SKU-MISSING", "' OR 1=1 --", ""] {
        let opened =
            open_product_images_scoped("reader-token".into(), sku.into(), state.clone()).await;
        match opened {
            Err(AppError::Core { sub_kind, message }) => {
                assert!(
                    matches!(sub_kind, kasirmu_core::CoreErrorKind::NotFound),
                    "{sku:?}: {sub_kind:?}"
                );
                assert_eq!(message, format!("product {sku} not found"));
            }
            other => panic!("{sku:?}: expected NotFound past the gate, got {other:?}"),
        }
    }
}

// --- open_in_browser's own body (round 374) ---------------------------
//
// The cases above all stop BEFORE the opener: that is the shim's gate.
// Its first half — the https-only validation — was never entered either,
// because reaching it means asking the OS to open a browser. Validation
// is safe to drive; the hand-off is NOT, and deliberately stays untested:
// measured this round, handing it a valid https URL does not fail in a
// test process, it really launches the default browser (the call came
// back Ok while an https URL was passed). A test that opens a tab on
// every run is not worth the line it would cover.

#[tokio::test]
async fn the_browser_gate_refuses_every_non_https_scheme_before_the_opener() {
    for bad in [
        "http://example.com/search?q=ok",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "not a url at all",
        "",
    ] {
        let err = open_in_browser(bad).await.expect_err("must be refused");
        assert!(
            matches!(err, AppError::Internal(ref why) if why.contains("not plain https")),
            "{bad:?} must be refused by the https gate, got {err:?}"
        );
    }
}
