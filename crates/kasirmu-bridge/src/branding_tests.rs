//! Unit tests for the branding DTOs and logo-path validation (test
//! relocation: moved out of `apps/desktop-client/src/commands/branding_tests.rs`, since renamed to desktop-tauri).
//!
//! Mounted at the foot of `branding.rs` with `#[cfg(test)] #[path]`, so
//! `use super::*` resolves `BrandSettingsDto` and `ALLOWED_LOGO_EXTENSIONS`
//! from the bridge module directly. The dialog-backed `pick_logo_file`
//! commands stay desktop-side (parked tauri-plugin-dialog seam) and carry
//! no unit tests of their own.

use super::*;

use crate::testing::{TestBridge, temp_conn};
use kasirmu_core::session::SessionContext;

#[test]
fn brand_settings_debug() {
    let s = BrandSettingsDto {
        primary_colour: "#10b981".into(),
        logo_path: Some("/assets/logo.png".into()),
        store_name: "My Shop".into(),
    };
    let debug = format!("{s:?}");
    assert!(debug.contains("#10b981"));
    assert!(debug.contains("logo.png"));
    assert!(debug.contains("My Shop"));
}

#[test]
fn brand_settings_serialize() {
    let s = BrandSettingsDto {
        primary_colour: "#ff0000".into(),
        logo_path: Some("/logo.svg".into()),
        store_name: "OZ MART".into(),
    };
    let json = serde_json::to_value(&s).unwrap();
    assert_eq!(json["primary_colour"], "#ff0000");
    assert_eq!(json["logo_path"], "/logo.svg");
    assert_eq!(json["store_name"], "OZ MART");
}

#[test]
fn brand_settings_no_logo_path() {
    let s = BrandSettingsDto {
        primary_colour: "#000000".into(),
        logo_path: None,
        store_name: "Store".into(),
    };
    let json = serde_json::to_value(&s).unwrap();
    assert!(json["logo_path"].is_null());
}

#[test]
fn brand_settings_deserialize_no_logo() {
    let json = r##"{"primary_colour":"#abcdef","logo_path":null,"store_name":"Test"}"##;
    let s: BrandSettingsDto = serde_json::from_str(json).unwrap();
    assert_eq!(s.primary_colour, "#abcdef");
    assert!(s.logo_path.is_none());
    assert_eq!(s.store_name, "Test");
}

#[test]
fn validate_logo_empty_path_is_allowed() {
    // Empty path means "clear the logo" — always allowed.
    assert!(validate_logo_path_inner("").unwrap().is_empty());
}

/// Inline helper that bypasses the AppHandle requirement for unit tests.
fn validate_logo_path_inner(path: &str) -> Result<String, BridgeError> {
    if path.is_empty() {
        return Ok(String::default());
    }
    // Check extension even without app_data_dir validation.
    let p = Path::new(path);
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
        .unwrap_or_default();
    if !ALLOWED_LOGO_EXTENSIONS.contains(&ext.as_str()) {
        return Err(BridgeError::Invalid(format!(
            "logo file type '.{ext}' is not allowed"
        )));
    }
    // Skip canonicalization in unit tests — it requires a real filesystem.
    Ok(path.to_string())
}

// ── Scoped write/read targeting ─────────────────────────────────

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

/// Headless scoped bridge: the caller's connection becomes the GLOBAL identity
/// db, the harness supplies the per-store manager, and the session is seeded.
fn scoped_bridge(
    conn: rusqlite::Connection,
    token: &str,
    user_id: &str,
    role_id: &str,
    store_id: &str,
) -> TestBridge {
    let tb = TestBridge::new().with_conn(conn);
    tb.sessions().write().unwrap().insert(
        token.into(),
        SessionContext::new(
            user_id.into(),
            role_id.into(),
            "terminal-1".into(),
            store_id.into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    tb
}

/// A logo the operator picks through Settings must be readable back through the
/// same scoped door that renders it.
///
/// `set_brand_logo_path_scoped` used to open the session's store database (via
/// `resolve_scope`) and then **discard** it, writing the GLOBAL identity db
/// instead — while its reader `get_brand_settings_scoped`, its two sibling
/// setters (`set_brand_primary_colour_scoped` / `set_brand_store_name_scoped`)
/// and the tablet's own copy all use the session store. The picked logo was
/// therefore write-only on desktop: it vanished the moment the renderer read it
/// back, and nothing said so.
#[tokio::test]
async fn scoped_brand_logo_round_trips_through_the_store_db() {
    let conn = temp_conn();
    seed_owner(&conn);
    let tb = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");
    let ctx = tb.ctx();

    // The app_data dir is simulated so the REAL validator runs (BR-S2: the None
    // branch now refuses a non-empty path instead of persisting it unvalidated).
    let app_data = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-branding-roundtrip");
    let logo = file_in(app_data.path(), "logo.png");
    set_brand_logo_path_scoped(&ctx, &logo, "tok", Some(Ok(app_data.path().to_path_buf())))
        .await
        .unwrap();

    // The write must land where the scoped reader reads. The stored value is the
    // CANONICAL path (validate_logo_path canonicalises before returning), so the
    // assertion names the canonicalised fixture rather than the string passed in.
    let expected = std::fs::canonicalize(&logo).expect("canonicalise the fixture logo");
    let settings = get_brand_settings_scoped(&ctx, "tok").await.unwrap();
    assert_eq!(
        settings.logo_path.as_deref(),
        Some(expected.to_str().expect("utf-8 path")),
        "a logo written through the scoped setter must be read back by the scoped reader"
    );

    // And it must NOT have gone into the global identity db, where no branding
    // reader looks for it.
    {
        let global = ctx.lock_global().await;
        assert!(
            Settings::get_brand_logo_path(&global).unwrap().is_none(),
            "the scoped logo write must not be stranded in the global identity db"
        );
    }
}

#[test]
fn validate_logo_rejects_disallowed_extension() {
    let err = validate_logo_path_inner("/etc/passwd").unwrap_err();
    let msg = format!("{err}");
    assert!(
        msg.contains("not allowed"),
        "expected 'not allowed', got: {msg}"
    );
}

#[test]
fn validate_logo_allows_png() {
    let result = validate_logo_path_inner("/fixtures/logo.png");
    assert!(result.is_ok(), "png extension should be allowed");
}

#[test]
fn validate_logo_allows_svg() {
    let result = validate_logo_path_inner("/fixtures/logo.svg");
    assert!(result.is_ok(), "svg extension should be allowed");
}

// ── validate_logo_path: the REAL function, on a real filesystem ─────────
//
// WHY THESE EXIST. Everything above exercises `validate_logo_path_inner`, a
// hand-written LINE-BY-LINE REPLICA that deliberately skips canonicalisation
// ("Skip canonicalization in unit tests — it requires a real filesystem"). The
// replica is not the production rule: `validate_logo_path` also asserts the
// resolved path is INSIDE the app data directory, and that containment check —
// the one that stops a traversal out of the data dir — is not reachable through
// the replica at all. MEASURED: deleting the whole containment block from
// `branding.rs` left this file's 10 tests GREEN, so a security check could be
// removed with nothing objecting.
//
// These need a real filesystem to satisfy the canonicalisation the real function
// does, and they call the REAL `validate_logo_path` -- the replica stays for the
// cheap extension cases, but nothing here depends on it. The fixtures are
// `ScratchDir` guards under `target/test-scratch` (each test creates,
// canonicalises and asserts on its directory inside one body, so Drop cleans it
// up). They used to be `tempfile::tempdir()`, which resolves to the
// MACHINE-level `C:\WINDOWS\TEMP` on this project's Windows machines, where an
// ordinary user can create but not delete -- so a leftover fixture both never
// cleaned up and, once stale, failed its own create with `os error 5`.

/// Write a file inside `dir` and return its path as a string.
fn file_in(dir: &std::path::Path, name: &str) -> String {
    let p = dir.join(name);
    std::fs::write(&p, b"x").expect("write fixture file");
    p.to_str().expect("utf-8 path").to_string()
}

/// A path INSIDE the app data dir with an allowed extension is accepted.
#[test]
fn validate_logo_path_accepts_a_file_inside_app_data() {
    let app_data = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-branding-inside");
    let logo = file_in(app_data.path(), "logo.png");
    let ok = validate_logo_path(&Ok(app_data.path().to_path_buf()), &logo)
        .expect("a png inside app data must be accepted");
    assert!(ok.ends_with("logo.png"), "returns the canonical path: {ok}");
}

/// THE CONTAINMENT CHECK: a path OUTSIDE app data is refused even when the
/// extension is allowed.
///
/// This is the case the replica cannot express, and the reason the deletion
/// above went unnoticed. An allowed `.png` outside the data directory must still
/// be rejected — otherwise the extension list becomes the only control, and any
/// readable image on the host is a valid "logo".
#[test]
fn validate_logo_path_refuses_a_path_outside_app_data() {
    let app_data = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-branding-appdata");
    let elsewhere = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-branding-elsewhere");
    let logo = file_in(elsewhere.path(), "logo.png");
    let err = validate_logo_path(&Ok(app_data.path().to_path_buf()), &logo)
        .expect_err("a png OUTSIDE app data must be refused");
    let msg = format!("{err}");
    assert!(
        msg.contains("inside the application data directory"),
        "the refusal must name containment, not the extension: {msg}"
    );
}

/// A traversal that RESOLVES out of app data is refused after canonicalisation.
///
/// `..` is the shape the canonicalisation step exists for: a naive string prefix
/// check would see the app-data prefix and pass. The sibling directory is reached
/// through the traversal, so only the post-canonicalisation comparison catches it.
#[test]
fn validate_logo_path_refuses_a_traversal_out_of_app_data() {
    let root = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-branding-traversal");
    let app_data = root.path().join("appdata");
    let evil = root.path().join("evil");
    std::fs::create_dir_all(&app_data).expect("mkdir appdata");
    std::fs::create_dir_all(&evil).expect("mkdir evil");
    std::fs::write(evil.join("logo.png"), b"x").expect("write evil file");

    let traversal = app_data.join("..").join("evil").join("logo.png");
    let err = validate_logo_path(&Ok(app_data.clone()), traversal.to_str().expect("utf-8"))
        .expect_err("a traversal resolving outside app data must be refused");
    assert!(
        format!("{err}").contains("inside the application data directory"),
        "expected a containment refusal, got: {err}"
    );
}

/// An allowed extension inside app data still passes, and a disallowed one inside
/// app data is refused — both through the REAL function.
#[test]
fn validate_logo_path_extension_rules_hold_through_the_real_function() {
    let app_data = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-branding-ext");
    let good = file_in(app_data.path(), "logo.svg");
    assert!(validate_logo_path(&Ok(app_data.path().to_path_buf()), &good).is_ok());

    let bad = file_in(app_data.path(), "payload.exe");
    let err = validate_logo_path(&Ok(app_data.path().to_path_buf()), &bad)
        .expect_err("an .exe must be refused");
    assert!(
        format!("{err}").contains("not allowed"),
        "expected an extension refusal, got: {err}"
    );
}

/// An empty path clears the logo and needs no filesystem.
#[test]
fn validate_logo_path_allows_the_empty_clear_path() {
    let app_data = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-branding-empty");
    let ok = validate_logo_path(&Ok(app_data.path().to_path_buf()), "").expect("empty clears");
    assert!(ok.is_empty());
}

// ── BR-S2: no AppHandle, no unvalidated write ───────────────────────────────
//
// MEASURED before the fix: both logo setters skipped validation entirely when the
// caller passed `app_data: None` — the headless/test shape — and persisted the string
// verbatim. That made the H-3 containment rule conditional on the SHELL (which one
// supplies an AppHandle) rather than on the CALLER, so any readable image on the host
// became a valid "logo" for that door. These tests pin the fail-closed behaviour on
// BOTH twins: the ungated setter and the scoped one every real caller takes.

/// The ungated twin refuses a non-empty path with no AppHandle.
#[tokio::test]
async fn set_brand_logo_path_refuses_an_unvalidated_path_without_an_app_handle() {
    let conn = temp_conn();
    let tb = crate::testing::TestBridge::new().with_conn(conn);
    let ctx = tb.ctx();

    let err = set_brand_logo_path(&ctx, "/etc/logo.png", None)
        .await
        .expect_err("a non-empty path with no app data dir must be refused, not persisted raw");
    let msg = format!("{err}");
    assert!(
        msg.contains("cannot be validated"),
        "the refusal must name the missing validation context: {msg}"
    );

    // Nothing was written: the refusal happens BEFORE the connection is opened, so the
    // stored logo path must still be unset.
    let global = ctx.lock_global().await;
    assert!(
        Settings::get_brand_logo_path(&global).unwrap().is_none(),
        "a refused write must leave the stored logo path unset"
    );
}

/// The scoped twin refuses the same shape — this is the branch production takes.
#[tokio::test]
async fn set_brand_logo_path_scoped_refuses_an_unvalidated_path_without_an_app_handle() {
    let conn = temp_conn();
    seed_owner(&conn);
    let tb = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");
    let ctx = tb.ctx();

    let err = set_brand_logo_path_scoped(&ctx, "/etc/logo.png", "tok", None)
        .await
        .expect_err("the scoped setter must refuse an unvalidatable path too");
    assert!(
        format!("{err}").contains("cannot be validated"),
        "got: {err}"
    );

    // And the store connection was left untouched.
    let settings = get_brand_settings_scoped(&ctx, "tok").await.unwrap();
    assert!(
        settings.logo_path.is_none(),
        "a refused write must leave the store logo path unset"
    );
}

/// The clear operation (empty string) is the one write that needs no filesystem, so it
/// stays allowed with no AppHandle.
#[tokio::test]
async fn set_brand_logo_path_still_allows_the_empty_clear_without_an_app_handle() {
    let conn = temp_conn();
    let tb = crate::testing::TestBridge::new().with_conn(conn);
    let ctx = tb.ctx();

    set_brand_logo_path(&ctx, "", None)
        .await
        .expect("clearing the logo needs no app data dir");
}

// ── Slice 14 doors ──────────────────────────────────────────────────

#[tokio::test]
async fn slice14_branding_scoped_colour_and_name_round_trip() {
    let conn = temp_conn();
    seed_owner(&conn);
    let tb = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");
    let ctx = tb.ctx();
    set_brand_primary_colour_scoped(&ctx, "#123456", "tok")
        .await
        .unwrap();
    set_brand_store_name_scoped(&ctx, "Slice14 Store", "tok")
        .await
        .unwrap();
    let settings = get_brand_settings_scoped(&ctx, "tok").await.unwrap();
    assert_eq!(settings.primary_colour, "#123456");
    assert_eq!(settings.store_name, "Slice14 Store");
    assert!(matches!(
        get_brand_settings_scoped(&ctx, "bad").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        set_brand_primary_colour_scoped(&ctx, "#000000", "bad").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        set_brand_store_name_scoped(&ctx, "X", "bad").await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        set_brand_logo_path_scoped(&ctx, "", "bad", None).await,
        Err(BridgeError::InvalidSession)
    ));
}

#[tokio::test]
async fn slice14_branding_unscoped_setters_write_global() {
    let conn = temp_conn();
    let tb = TestBridge::new().with_conn(conn);
    let ctx = tb.ctx();
    set_brand_primary_colour(&ctx, "#abcdef").await.unwrap();
    set_brand_store_name(&ctx, "Global Store").await.unwrap();
    set_brand_logo_path(&ctx, "", None).await.unwrap();
    let global = ctx.lock_global().await;
    assert_eq!(
        Settings::get_brand_primary_colour(&global).unwrap(),
        "#abcdef"
    );
    assert_eq!(
        Settings::get_brand_store_name(&global).unwrap(),
        "Global Store"
    );
    assert!(
        Settings::get_brand_logo_path(&global)
            .unwrap()
            .is_none_or(|v| v.is_empty())
    );
}

#[test]
fn slice14_validate_logo_path_error_branches() {
    let err = validate_logo_path(&Err("no dir".into()), "/x/logo.png").unwrap_err();
    assert!(format!("{err}").contains("resolving app data dir"));
    let missing = validate_logo_path(
        &Ok(std::path::PathBuf::from("/nonexistent-kasirmu-dir")),
        "/nonexistent-kasirmu-dir/logo.png",
    )
    .unwrap_err();
    assert!(format!("{missing}").contains("not accessible"));
}

// ── term15: pre-auth read, logo setter doors, permission refusals ───

#[tokio::test]
async fn term15_get_brand_settings_refuses_without_any_location() {
    let tb = TestBridge::new();
    {
        let ctx = tb.ctx();
        let global = ctx.lock_global().await;
        global
            .execute_batch(
                "PRAGMA foreign_keys = OFF; DELETE FROM locations; PRAGMA foreign_keys = ON;",
            )
            .unwrap();
    }
    let err = get_brand_settings(&tb.ctx()).await.unwrap_err();
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("no location profile")),
        "{err:?}"
    );
}

#[tokio::test]
async fn term15_get_brand_settings_falls_back_then_prefers_primary() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    {
        let global = ctx.lock_global().await;
        global
            .execute_batch(
                "PRAGMA foreign_keys = OFF; DELETE FROM locations; PRAGMA foreign_keys = ON;",
            )
            .unwrap();
        global
            .execute(
                "INSERT INTO locations (id, name, is_primary) VALUES ('loc-fallback-15', 'Fallback', 0)",
                [],
            )
            .unwrap();
    }
    // Brand the fallback store; with no primary the lock screen reads it.
    {
        let conn = tb.db_manager().open_store("loc-fallback-15").unwrap();
        let db = conn.lock().unwrap();
        Settings::set_brand_store_name(&db, "Fallback Store").unwrap();
        Settings::set_brand_primary_colour(&db, "#111111").unwrap();
    }
    let settings = get_brand_settings(&ctx).await.unwrap();
    assert_eq!(settings.store_name, "Fallback Store");
    assert_eq!(settings.primary_colour, "#111111");
    assert!(settings.logo_path.is_none());

    // Once a primary exists it wins, even though the fallback came first.
    {
        let global = ctx.lock_global().await;
        global
            .execute(
                "INSERT INTO locations (id, name, is_primary) VALUES ('loc-primary-15', 'Primary', 1)",
                [],
            )
            .unwrap();
    }
    {
        let conn = tb.db_manager().open_store("loc-primary-15").unwrap();
        let db = conn.lock().unwrap();
        Settings::set_brand_store_name(&db, "Primary Store").unwrap();
        Settings::set_brand_primary_colour(&db, "#222222").unwrap();
    }
    let settings = get_brand_settings(&ctx).await.unwrap();
    assert_eq!(settings.store_name, "Primary Store");
    assert_eq!(settings.primary_colour, "#222222");
}

#[tokio::test]
async fn term15_set_brand_logo_path_with_app_data_validates_then_writes() {
    let tb = TestBridge::new();
    let ctx = tb.ctx();
    let app_data = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-branding-term15");
    let logo = file_in(app_data.path(), "logo.PNG");

    // An app-data resolution failure refuses and writes nothing.
    let err = set_brand_logo_path(&ctx, &logo, Some(Err("no dir".into())))
        .await
        .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("resolving app data dir")),
        "{err:?}"
    );
    {
        let global = ctx.lock_global().await;
        assert!(Settings::get_brand_logo_path(&global).unwrap().is_none());
    }

    // Uppercase extension is accepted (case-folded) and the canonical
    // path is what lands in the global settings.
    set_brand_logo_path(&ctx, &logo, Some(Ok(app_data.path().to_path_buf())))
        .await
        .unwrap();
    let expected = std::fs::canonicalize(&logo).unwrap();
    {
        let global = ctx.lock_global().await;
        assert_eq!(
            Settings::get_brand_logo_path(&global).unwrap().as_deref(),
            expected.to_str()
        );
    }

    // A disallowed type inside app data refuses and keeps the old logo.
    let bad = file_in(app_data.path(), "payload.exe");
    let err = set_brand_logo_path(&ctx, &bad, Some(Ok(app_data.path().to_path_buf())))
        .await
        .unwrap_err();
    assert!(matches!(err, BridgeError::Invalid(_)), "{err:?}");
    let global = ctx.lock_global().await;
    assert_eq!(
        Settings::get_brand_logo_path(&global).unwrap().as_deref(),
        expected.to_str(),
        "a refused logo must not replace the stored one"
    );
}

#[test]
fn term15_validate_logo_path_remaining_branches() {
    let app_data = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-branding-term15-ext");
    // No extension at all is refused by name.
    let no_ext = file_in(app_data.path(), "logo");
    let err = validate_logo_path(&Ok(app_data.path().to_path_buf()), &no_ext).unwrap_err();
    assert!(
        matches!(&err, BridgeError::Invalid(m) if m.contains("not allowed")),
        "{err:?}"
    );
    // The file exists but the app-data dir does not: Internal, because
    // the fault is the install's, not the caller's path.
    let logo = file_in(app_data.path(), "logo.png");
    let err = validate_logo_path(
        &Ok(std::path::PathBuf::from("/nonexistent-kasirmu-appdata-15")),
        &logo,
    )
    .unwrap_err();
    assert!(
        matches!(&err, BridgeError::Internal(m) if m.contains("app data dir not accessible")),
        "{err:?}"
    );
    // Every advertised extension is accepted inside app data.
    for ext in ALLOWED_LOGO_EXTENSIONS {
        let path = file_in(app_data.path(), &format!("logo.{ext}"));
        assert!(
            validate_logo_path(&Ok(app_data.path().to_path_buf()), &path).is_ok(),
            ".{ext} must be accepted"
        );
    }
}

#[tokio::test]
async fn term15_scoped_brand_writes_refuse_read_only_token_without_writing() {
    let tb = TestBridge::new();
    let read = tb.token_granting(permissions::SETTINGS_READ).await;
    let ctx = tb.ctx();

    // Control: the read token reads the (empty) scoped branding.
    let before = get_brand_settings_scoped(&ctx, &read).await.unwrap();
    assert_eq!(before.store_name, "");

    for denied in [
        set_brand_primary_colour_scoped(&ctx, "#999999", &read).await,
        set_brand_store_name_scoped(&ctx, "Nope", &read).await,
        set_brand_logo_path_scoped(&ctx, "", &read, None).await,
    ] {
        assert!(
            matches!(denied, Err(BridgeError::PermissionDenied(_))),
            "settings:read must not write branding: {denied:?}"
        );
    }
    let after = get_brand_settings_scoped(&ctx, &read).await.unwrap();
    assert_eq!(after.primary_colour, before.primary_colour);
    assert_eq!(after.store_name, before.store_name);
    assert_eq!(after.logo_path, before.logo_path);
}

#[tokio::test]
async fn term15_scoped_logo_clear_with_and_without_app_data() {
    let conn = temp_conn();
    seed_owner(&conn);
    let tb = scoped_bridge(conn, "tok", "user-owner", "role-owner", "s1");
    let ctx = tb.ctx();
    let app_data = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-branding-term15-clear");
    let logo = file_in(app_data.path(), "logo.png");

    set_brand_logo_path_scoped(&ctx, &logo, "tok", Some(Ok(app_data.path().to_path_buf())))
        .await
        .unwrap();
    assert!(
        get_brand_settings_scoped(&ctx, "tok")
            .await
            .unwrap()
            .logo_path
            .is_some()
    );
    // Clear through the validated door.
    set_brand_logo_path_scoped(&ctx, "", "tok", Some(Ok(app_data.path().to_path_buf())))
        .await
        .unwrap();
    let cleared = get_brand_settings_scoped(&ctx, "tok").await.unwrap();
    assert!(cleared.logo_path.is_none_or(|v| v.is_empty()));

    // Re-set, then clear through the no-AppHandle door (empty needs none).
    set_brand_logo_path_scoped(&ctx, &logo, "tok", Some(Ok(app_data.path().to_path_buf())))
        .await
        .unwrap();
    set_brand_logo_path_scoped(&ctx, "", "tok", None)
        .await
        .unwrap();
    let cleared = get_brand_settings_scoped(&ctx, "tok").await.unwrap();
    assert!(cleared.logo_path.is_none_or(|v| v.is_empty()));
}

// ── Slice 30e: branding fault doors ─────────────────────────────────
//
// Earlier sweeps pinned gates, containment and round-trips, but no fault
// ever reached a branding door: the `store db lock` arm of every scoped
// door (and the pre-auth read), the broken-settings closing lines and the
// traversal-store open arm were unexercised. A fault swallowed as empty
// branding would present a broken store as an unbranded one on the lock
// screen; a fault misreported as a denial would send an operator to fix
// permissions when the database is broken.

fn s30e_poison_store_lock(bridge: &TestBridge, store_id: &str) {
    let conn = bridge.db_manager().open_store(store_id).unwrap();
    let clone = std::sync::Arc::clone(&conn);
    let _ = std::thread::spawn(move || {
        let _guard = clone.lock().unwrap();
        panic!("poison the store lock for the test");
    })
    .join();
    assert!(conn.lock().is_err(), "the store lock must be poisoned");
}

/// Every scoped branding door with valid arguments, normalised to
/// `Result<(), BridgeError>` so one assertion shape covers all five
/// lock/query sites (the logo setter has two: validated and clear).
async fn s30e_all_scoped_branding_doors(
    bridge: &TestBridge,
    read: &str,
    edit: &str,
    logo: &str,
    app_data: &std::path::Path,
) -> Vec<(&'static str, Result<(), BridgeError>)> {
    let ctx = bridge.ctx();
    vec![
        (
            "get_scoped",
            get_brand_settings_scoped(&ctx, read).await.map(|_| ()),
        ),
        (
            "set_colour_scoped",
            set_brand_primary_colour_scoped(&ctx, "#123456", edit).await,
        ),
        (
            "set_name_scoped",
            set_brand_store_name_scoped(&ctx, "Slice30e Store", edit).await,
        ),
        (
            "set_logo_scoped_validated",
            set_brand_logo_path_scoped(&ctx, logo, edit, Some(Ok(app_data.to_path_buf()))).await,
        ),
        (
            "set_logo_scoped_clear",
            set_brand_logo_path_scoped(&ctx, "", edit, None).await,
        ),
    ]
}

#[tokio::test]
async fn s30e_poisoned_store_lock_is_internal_for_every_branding_door() {
    let bridge = TestBridge::new();
    let read = bridge.token_granting(permissions::SETTINGS_READ).await;
    let edit = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let app_data = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-branding-s30e-poison");
    let logo = file_in(app_data.path(), "logo.png");
    // Control: the same setup answers before the poison.
    assert!(
        get_brand_settings_scoped(&bridge.ctx(), &read)
            .await
            .is_ok()
    );
    s30e_poison_store_lock(&bridge, "store-pin");

    let doors = s30e_all_scoped_branding_doors(&bridge, &read, &edit, &logo, app_data.path()).await;
    assert_eq!(doors.len(), 5, "every scoped branding door is swept");
    for (door, result) in doors {
        assert!(
            matches!(&result, Err(BridgeError::Internal(msg))
                if msg.contains("store db lock")),
            "{door} with a poisoned store lock must refuse Internal: {result:?}"
        );
    }

    // The pre-auth lock-screen read has its own lock site over the
    // primary store: poisoned, it refuses Internal instead of
    // fabricating empty branding.
    let bridge = TestBridge::new();
    assert!(get_brand_settings(&bridge.ctx()).await.is_ok());
    s30e_poison_store_lock(&bridge, "default");
    let denied = get_brand_settings(&bridge.ctx()).await;
    assert!(
        matches!(&denied, Err(BridgeError::Internal(msg))
            if msg.contains("store db lock")),
        "pre-auth read over a poisoned primary lock: {denied:?}"
    );
}

#[tokio::test]
async fn s30e_broken_store_settings_refuse_not_empty_for_every_branding_door() {
    let bridge = TestBridge::new();
    let read = bridge.token_granting(permissions::SETTINGS_READ).await;
    let edit = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let app_data = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-branding-s30e-broken");
    let logo = file_in(app_data.path(), "logo.png");
    assert!(
        get_brand_settings_scoped(&bridge.ctx(), &read)
            .await
            .is_ok()
    );
    {
        let conn = bridge.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("DROP TABLE settings").unwrap();
    }
    let doors = s30e_all_scoped_branding_doors(&bridge, &read, &edit, &logo, app_data.path()).await;
    assert_eq!(doors.len(), 5, "every scoped branding door is swept");
    for (door, result) in doors {
        assert!(
            matches!(&result, Err(BridgeError::Core { .. })),
            "{door} over broken store settings must fault as Core: {result:?}"
        );
    }
}

#[tokio::test]
async fn s30e_broken_global_tables_refuse_unscoped_branding_doors() {
    // The ungated setters write the GLOBAL settings table: gone, each
    // faults as Core instead of reporting a write that never landed.
    let bridge = TestBridge::new();
    let app_data = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-branding-s30e-global");
    let logo = file_in(app_data.path(), "logo.png");
    {
        let ctx = bridge.ctx();
        let global = ctx.lock_global().await;
        global.execute_batch("DROP TABLE settings").unwrap();
    }
    let ctx = bridge.ctx();
    for (door, result) in [
        (
            "set_colour",
            set_brand_primary_colour(&ctx, "#123456").await,
        ),
        ("set_name", set_brand_store_name(&ctx, "Nope").await),
        (
            "set_logo_validated",
            set_brand_logo_path(&ctx, &logo, Some(Ok(app_data.path().to_path_buf()))).await,
        ),
        ("set_logo_clear", set_brand_logo_path(&ctx, "", None).await),
    ] {
        assert!(
            matches!(&result, Err(BridgeError::Core { .. })),
            "{door} over broken global settings must fault as Core: {result:?}"
        );
    }

    // The pre-auth read resolves the primary location first: a broken
    // locations table is a Core fault, not "no location profile".
    let bridge = TestBridge::new();
    {
        let ctx = bridge.ctx();
        let global = ctx.lock_global().await;
        global
            .execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE locations;")
            .unwrap();
    }
    let denied = get_brand_settings(&bridge.ctx()).await;
    assert!(
        matches!(&denied, Err(BridgeError::Core { .. })),
        "pre-auth read over broken locations must fault as Core: {denied:?}"
    );

    // And a primary store whose settings table is gone faults the
    // pre-auth read as Core rather than rendering unbranded.
    let bridge = TestBridge::new();
    assert!(get_brand_settings(&bridge.ctx()).await.is_ok());
    {
        let conn = bridge.db_manager().open_store("default").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("DROP TABLE settings").unwrap();
    }
    let denied = get_brand_settings(&bridge.ctx()).await;
    assert!(
        matches!(&denied, Err(BridgeError::Core { .. })),
        "pre-auth read over broken primary settings: {denied:?}"
    );
}

#[tokio::test]
async fn s30e_traversal_session_store_and_write_only_token_refuse() {
    // A session bound to a store id that cannot name a file inside the
    // data directory refuses at open_store on every scoped door.
    let conn = temp_conn();
    seed_owner(&conn);
    let tb = scoped_bridge(conn, "tok", "user-owner", "role-owner", "../evil");
    let ctx = tb.ctx();
    for (door, result) in [
        (
            "get_scoped",
            get_brand_settings_scoped(&ctx, "tok").await.map(|_| ()),
        ),
        (
            "set_colour_scoped",
            set_brand_primary_colour_scoped(&ctx, "#123456", "tok").await,
        ),
        (
            "set_name_scoped",
            set_brand_store_name_scoped(&ctx, "Nope", "tok").await,
        ),
        (
            "set_logo_scoped",
            set_brand_logo_path_scoped(&ctx, "", "tok", None).await,
        ),
    ] {
        assert!(
            matches!(&result, Err(BridgeError::Internal(msg))
                if msg.contains("opening store db")),
            "{door} with a traversal session store: {result:?}"
        );
    }

    // The write grant alone does not read: settings:edit without
    // settings:read is denied at the scoped reader (the mirror of the
    // read-only write refusal term15 pinned).
    let bridge = TestBridge::new();
    let edit = bridge.token_granting(permissions::SETTINGS_EDIT).await;
    let denied = get_brand_settings_scoped(&bridge.ctx(), &edit).await;
    assert!(
        matches!(denied, Err(BridgeError::PermissionDenied(_))),
        "settings:edit must not read branding: {denied:?}"
    );
}

/// A directory named like an image is not a logo file: the validator's
/// contract is "points to an accessible file", and persisting a
/// directory leaves the renderer with a path it can never render.
#[test]
fn s30e_validate_logo_path_refuses_a_directory_named_like_an_image() {
    let app_data = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-branding-s30e-dir");
    let dir = app_data.path().join("logo.png");
    std::fs::create_dir_all(&dir).unwrap();
    let err = validate_logo_path(
        &Ok(app_data.path().to_path_buf()),
        dir.to_str().expect("utf-8 path"),
    )
    .expect_err("a directory must not validate as a logo file");
    assert!(
        matches!(&err, BridgeError::Invalid(_)),
        "directory logo must refuse as Invalid: {err:?}"
    );
    // Control: a real file beside it still validates.
    let logo = file_in(app_data.path(), "real.png");
    assert!(
        validate_logo_path(&Ok(app_data.path().to_path_buf()), &logo).is_ok(),
        "a real image file inside app data must still validate"
    );
}

#[cfg(unix)]
#[test]
fn s30e_validate_logo_path_symlink_escape_and_non_utf8_target_refuse() {
    #[cfg(target_os = "linux")]
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::symlink;

    let app_data = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-branding-s30e-link");
    let elsewhere = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-branding-s30e-out");
    let outside = file_in(elsewhere.path(), "logo.png");

    // A symlink inside app data pointing OUT resolves outside after
    // canonicalisation: containment refuses it even though the link
    // itself sits inside.
    let escape = app_data.path().join("escape.png");
    symlink(&outside, &escape).unwrap();
    let err = validate_logo_path(
        &Ok(app_data.path().to_path_buf()),
        escape.to_str().expect("utf-8 path"),
    )
    .expect_err("a symlink escaping app data must be refused");
    assert!(
        format!("{err}").contains("inside the application data directory"),
        "expected a containment refusal, got: {err}"
    );

    // A symlink inside app data pointing at a real file inside app
    // data validates, and the stored value is the canonical target.
    let target = file_in(app_data.path(), "target.png");
    let inside = app_data.path().join("inside.png");
    symlink(&target, &inside).unwrap();
    let ok = validate_logo_path(
        &Ok(app_data.path().to_path_buf()),
        inside.to_str().expect("utf-8 path"),
    )
    .expect("a symlink to a file inside app data must validate");
    assert_eq!(
        ok,
        std::fs::canonicalize(&target)
            .unwrap()
            .to_str()
            .expect("utf-8 path"),
        "the canonical target is what gets stored"
    );

    // A canonical target whose name is not UTF-8 cannot be stored as
    // the TEXT settings value: refused by name, not lossy-converted.
    // Linux-only fixture: APFS rejects creating a non-UTF-8 name at
    // all (EILSEQ), so the arm is unreachable on macOS by construction.
    #[cfg(target_os = "linux")]
    {
        let non_utf8_name = std::ffi::OsStr::from_bytes(b"logo-\xff.png");
        let non_utf8_path = app_data.path().join(non_utf8_name);
        std::fs::write(&non_utf8_path, b"x").unwrap();
        let link = app_data.path().join("link.png");
        symlink(non_utf8_name, &link).unwrap();
        let err = validate_logo_path(
            &Ok(app_data.path().to_path_buf()),
            link.to_str().expect("utf-8 path"),
        )
        .expect_err("a non-UTF-8 canonical logo path must be refused");
        assert!(
            matches!(&err, BridgeError::Invalid(msg) if msg.contains("non-UTF-8")),
            "expected the non-UTF-8 refusal, got: {err:?}"
        );
    }
}

// ── Slice 34c: branding fault doors ─────────────────────────────────
//
// The slice33 ranking left branding.rs at two uncovered lines: the
// non-UTF-8 logo refusal (unreachable through a macOS filesystem
// fixture, since APFS rejects creating such a name) and the
// pre-auth read's `opening store db` arm (the scoped twin's was
// pinned in slice 30e, the lock-screen reader's was not). A lossy
// logo spelling would store a path naming no file; an open fault
// swallowed as empty branding would present a broken primary store
// as an unbranded lock screen.

#[cfg(unix)]
#[test]
fn s34c_canonical_logo_string_refuses_non_utf8_and_keeps_utf8() {
    use std::os::unix::ffi::OsStrExt;

    let non_utf8 = PathBuf::from(std::ffi::OsStr::from_bytes(b"/app-data/logo-\xff.png"));
    let err = canonical_logo_string(&non_utf8)
        .expect_err("a non-UTF-8 canonical logo path must be refused, not lossy-stored");
    assert!(
        matches!(&err, BridgeError::Invalid(msg) if msg.contains("non-UTF-8")),
        "expected the non-UTF-8 refusal, got: {err:?}"
    );

    // Control: an ordinary UTF-8 path round-trips verbatim.
    assert_eq!(
        canonical_logo_string(Path::new("/app-data/logo.png")).unwrap(),
        "/app-data/logo.png"
    );
}

#[tokio::test]
async fn s34c_pre_auth_read_refuses_a_primary_store_that_cannot_open() {
    // Control: the seeded primary answers before the fault.
    let tb = TestBridge::new();
    assert!(get_brand_settings(&tb.ctx()).await.is_ok());

    // A primary location id that cannot name a file inside the data
    // directory (a corrupt or hand-edited locations row) refuses at
    // open_store as Internal naming the open — never as empty
    // branding and never as a permission denial.
    {
        let ctx = tb.ctx();
        let global = ctx.lock_global().await;
        global
            .execute_batch(
                "PRAGMA foreign_keys = OFF; DELETE FROM locations; \
                 INSERT INTO locations (id, name, is_primary) \
                 VALUES ('../evil', 'Evil', 1); PRAGMA foreign_keys = ON;",
            )
            .unwrap();
    }
    let err = get_brand_settings(&tb.ctx())
        .await
        .expect_err("a primary store that cannot open must refuse");
    assert!(
        matches!(&err, BridgeError::Internal(msg) if msg.contains("opening store db")),
        "pre-auth read over an unopenable primary store: {err:?}"
    );
}
