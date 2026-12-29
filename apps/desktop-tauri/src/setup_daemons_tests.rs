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

#[tokio::test]
async fn daemon_interval_missed_ticks_are_skipped_not_burst() {
    // A desktop asleep with the lid closed stops polling for hours.
    // Tokio's default Burst behaviour would fire every missed tick
    // back-to-back on wake — hundreds of redundant sweeps taking
    // database locks. Exactly one due tick may fire promptly; the
    // next must wait for its scheduled boundary.
    let mut interval = daemon_interval(
        std::time::Duration::from_millis(200),
        FirstTick::AfterPeriod,
    )
    .await;
    // Sleep past three periods (200/400/600ms) without polling.
    tokio::time::sleep(std::time::Duration::from_millis(650)).await;
    // The one due tick fires promptly on wake.
    tokio::time::timeout(std::time::Duration::from_millis(100), interval.tick())
        .await
        .expect("the due tick must fire promptly on wake");
    // No burst: the next tick is the 800ms boundary, still well
    // over 30ms away even with scheduler jitter on the wake.
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(30), interval.tick())
            .await
            .is_err(),
        "missed ticks must be skipped, not burst back-to-back"
    );
}

#[tokio::test]
async fn daemon_interval_immediate_first_tick_fires_at_once() {
    // Trash purge / audit-chain verification sweep at startup: a
    // desktop that was off past a deadline must not wait an hour.
    let mut interval =
        daemon_interval(std::time::Duration::from_secs(3600), FirstTick::Immediate).await;
    tokio::time::timeout(std::time::Duration::from_millis(100), interval.tick())
        .await
        .expect("immediate first tick must fire at startup");
}

#[tokio::test]
async fn daemon_interval_after_period_delays_first_sweep() {
    // Session cleanup / KDS health / memo expiry / topology and
    // audit retention wait one full period so boot does not compete
    // with sweeps.
    let mut interval = daemon_interval(
        std::time::Duration::from_millis(200),
        FirstTick::AfterPeriod,
    )
    .await;
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(30), interval.tick())
            .await
            .is_err(),
        "first sweep must wait one full period"
    );
    tokio::time::timeout(std::time::Duration::from_millis(400), interval.tick())
        .await
        .expect("first sweep must land after one period");
}
