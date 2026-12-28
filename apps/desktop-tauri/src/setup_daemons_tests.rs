use super::*;
use std::path::PathBuf;

#[test]
fn image_push_cache_dir_resolution_failure_skips_scheduler() {
    // A failed app_cache_dir() must disable image push, never fall back
    // to "." — that reads queued images relative to the launch CWD
    // (possibly the install dir), silently never finding them.
    assert_eq!(
        resolve_image_push_cache_dir::<&str>(Err("no cache dir")),
        None
    );
}

#[test]
fn image_push_cache_dir_relative_path_skips_scheduler() {
    for dir in [".", "", "images"] {
        assert_eq!(
            resolve_image_push_cache_dir::<&str>(Ok(PathBuf::from(dir))),
            None,
            "relative cache dir {dir:?} must not start image push"
        );
    }
}

#[test]
fn image_push_cache_dir_absolute_path_starts_scheduler() {
    let dir = std::env::temp_dir().join("kasirmu-image-push-cache");
    assert!(dir.is_absolute());
    assert_eq!(
        resolve_image_push_cache_dir::<&str>(Ok(dir.clone())),
        Some(dir)
    );
}

/// A provisioned install: migrations plus the seeded baseline,
/// whose signed active Free row is what a real first boot carries.
/// Plain `migrations::fresh_db()` has no subscription row at all.
fn provisioned_db() -> rusqlite::Connection {
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    conn
}

#[test]
fn audit_retention_tier_valid_free_row_purges_as_free() {
    // A validly-signed Free row is NOT the fail-closed case: the
    // schedule says Free purges everything, so the gate must hand
    // back Free — and exactly Free. `debug_upgrade` is false in the
    // gate, so even in a debug build (where the seeded
    // Free row loads and the dev upgrade would promote it to
    // Premium) the retention decision must see the real tier, never
    // the promoted one.
    let conn = provisioned_db();
    let store = kasirmu_core::db::Store::new(&conn);

    assert_eq!(
        audit_retention_tier(&store),
        Some(kasirmu_core::SubscriptionTier::Free)
    );
}

#[test]
fn audit_retention_tier_tampered_row_skips_the_sweep() {
    // The fail-closed projection of an unverifiable row is Free,
    // and Free's retention window is purge-everything — so handing
    // that projection to the sweep would irreversibly delete the
    // whole audit log because a row was corrupted or hand-edited.
    // The gate must refuse: no tier, no sweep this tick.
    let conn = provisioned_db();
    conn.execute(
        "UPDATE tenant_subscription
             SET signed_payload = ?1, signature = ?2
             WHERE tenant_id = 'default'",
        rusqlite::params![
            r#"{"tier":"premium","status":"active"}"#,
            "bm90LWEtcmVhbC1zaWduYXR1cmU="
        ],
    )
    .unwrap();
    let store = kasirmu_core::db::Store::new(&conn);

    assert_eq!(audit_retention_tier(&store), None);
}

#[test]
fn audit_retention_tier_missing_row_skips_the_sweep() {
    // Same refusal when there is no subscription row at all: an
    // absent row projects to fail-closed Free, and that projection
    // must never authorise the purge-all sweep.
    let conn = provisioned_db();
    conn.execute("DELETE FROM tenant_subscription", []).unwrap();
    let store = kasirmu_core::db::Store::new(&conn);

    assert_eq!(audit_retention_tier(&store), None);
}
