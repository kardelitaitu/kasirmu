//! Pins for the tablet daemon schedule/prune logic extracted from
//! `setup_daemons::configure`. The daemon bodies themselves are
//! wiring (spawn + sweep call); what is pinned here is the
//! decision logic that used to be compiled out of every test
//! build with the module.

use super::*;
use kasirmu_core::session::SessionContext;
use std::collections::HashMap;
use std::time::Duration;

#[tokio::test]
async fn daemon_interval_skips_missed_ticks_instead_of_bursting() {
    // A tablet asleep or in Android doze stops polling for hours.
    // On wake exactly one sweep is due: tokio's default Burst
    // behaviour would fire every missed tick back-to-back, each
    // sweep taking the single database lock to redo work the
    // first one already did.
    let mut interval = daemon_interval(Duration::from_millis(200), FirstTick::Immediate).await;
    interval.tick().await;
    // Polling stops for more than three periods (200/400/600ms).
    tokio::time::sleep(Duration::from_millis(650)).await;
    // The one due tick fires promptly on wake.
    tokio::time::timeout(Duration::from_millis(100), interval.tick())
        .await
        .expect("the due tick must fire promptly on wake");
    // No burst: the next tick is the 800ms boundary, still well
    // over 30ms away even with scheduler jitter on the wake.
    assert!(
        tokio::time::timeout(Duration::from_millis(30), interval.tick())
            .await
            .is_err(),
        "missed ticks must be skipped, not burst back-to-back"
    );
}

#[tokio::test]
async fn daemon_interval_immediate_first_tick_fires_at_once() {
    // Trash purge / audit-chain verification sweep at startup: a
    // tablet that was off past a deadline must not wait an hour.
    let mut interval = daemon_interval(Duration::from_secs(3600), FirstTick::Immediate).await;
    tokio::time::timeout(Duration::from_millis(100), interval.tick())
        .await
        .expect("immediate first tick must fire at startup");
}

#[tokio::test]
async fn daemon_interval_after_period_delays_first_sweep() {
    // Session cleanup / memo expiry / audit retention wait one
    // full period so boot does not compete with sweeps.
    let mut interval = daemon_interval(Duration::from_millis(200), FirstTick::AfterPeriod).await;
    assert!(
        tokio::time::timeout(Duration::from_millis(30), interval.tick())
            .await
            .is_err(),
        "first sweep must wait one full period"
    );
    tokio::time::timeout(Duration::from_millis(400), interval.tick())
        .await
        .expect("first sweep must land after one period");
}

fn session(expires_at: Option<i64>) -> SessionContext {
    SessionContext::new(
        "user".to_string(),
        "role".to_string(),
        "terminal".to_string(),
        "store".to_string(),
        "instance".to_string(),
        "store-pos".to_string(),
        expires_at,
        0,
    )
}

#[test]
fn prune_expired_sessions_removes_only_expired_and_counts_them() {
    let mut store: HashMap<String, SessionContext> = HashMap::new();
    store.insert("expired".to_string(), session(Some(1)));
    store.insert("live".to_string(), session(Some(i64::MAX)));
    // No expiry is the documented dev-mode switch: never pruned.
    store.insert("never".to_string(), session(None));

    assert_eq!(prune_expired_sessions(&mut store), 1);
    assert!(!store.contains_key("expired"));
    assert!(store.contains_key("live"));
    assert!(store.contains_key("never"));
}

#[test]
fn prune_expired_sessions_with_nothing_expired_removes_nothing() {
    let mut store: HashMap<String, SessionContext> = HashMap::new();
    assert_eq!(prune_expired_sessions(&mut store), 0);

    store.insert("live".to_string(), session(Some(i64::MAX)));
    assert_eq!(prune_expired_sessions(&mut store), 0);
    assert_eq!(store.len(), 1);
}

/// The tablet must run the ledger prune loop like the desktop
/// shell: `start_prune_task` archives stock movements past the
/// 90-day retention window (ADR #6 Q4 / P-1), and nothing else on
/// the tablet calls `archive_stock_movements`, so a tablet-only
/// deployment without it grows its stock-movement ledger without
/// bound on the most storage-constrained device in the fleet.
/// The launcher is a one-shot (`start_prune_task` spawns its own
/// loop and returns), so it must register as `Completed`, never
/// as a dead daemon. The registry is process-global; nextest
/// process isolation keeps this test the only `configure` caller
/// in its process.
#[test]
fn configure_starts_the_ledger_prune_loop_as_a_completed_one_shot() {
    let state = AppState::for_test();
    let mut app = tauri::test::mock_builder()
        .manage(state)
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("build a mock runtime app");

    configure(&mut app).expect("configure spawns every daemon");

    let registry = platform_startup::daemon_registry();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while registry.state("tablet prune daemon") == platform_startup::DaemonState::Running
        && std::time::Instant::now() < deadline
    {
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(
        registry.state("tablet prune daemon"),
        platform_startup::DaemonState::Completed,
        "the prune launcher must be registered and finish as a one-shot,          not be absent (Unknown) or read as a dead daemon"
    );
    assert!(
        !registry
            .dead()
            .iter()
            .any(|name| name == "tablet prune daemon"),
        "a healthy prune loop must not sit in the dead set"
    );
}
