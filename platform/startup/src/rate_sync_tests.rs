//! Unit tests for the untrusted-API rate → fixed-point conversion.

use super::*;

#[test]
fn converts_ordinary_rates_exactly() {
    assert_eq!(rate_to_millionths(1.0), Some(1_000_000));
    assert_eq!(rate_to_millionths(1.08), Some(1_080_000));
    assert_eq!(rate_to_millionths(16_000.0), Some(16_000_000_000));
    assert_eq!(rate_to_millionths(0.92), Some(920_000));
}

#[test]
fn neutralises_fp_offbyone_at_the_sixth_decimal() {
    // 1.495 * 1e6 = 1494999.9999999998 in binary — .round() must recover 1495000.
    assert_eq!(rate_to_millionths(1.495), Some(1_495_000));
    assert_eq!(rate_to_millionths(149.5), Some(149_500_000));
}

#[test]
fn rejects_non_positive_and_non_finite() {
    assert_eq!(rate_to_millionths(0.0), None);
    assert_eq!(rate_to_millionths(-1.0), None);
    assert_eq!(rate_to_millionths(f64::NAN), None);
    assert_eq!(rate_to_millionths(f64::INFINITY), None);
    assert_eq!(rate_to_millionths(f64::NEG_INFINITY), None);
}

#[test]
fn rejects_absurd_magnitudes_that_would_saturate_the_cast() {
    // The pre-fix `(rate * RATE_SCALE).round() as i64` saturates these to
    // i64::MAX, which then PASSES the repo's >0 validation and persists a
    // garbage rate from an untrusted network response.
    assert_eq!(rate_to_millionths(1e300), None);
    assert_eq!(rate_to_millionths(1e10), None);
    assert_eq!(rate_to_millionths(f64::MAX), None);
}

#[test]
fn rejects_rates_below_the_fixed_point_resolution() {
    // 5e-7 rounds to 1 (half-up); 1e-7 rounds to 0 — a zero millionths
    // rate would be rejected by the repo anyway, so the helper says None
    // and the sync logs it instead of swallowing an error.
    assert_eq!(rate_to_millionths(5e-7), Some(1));
    assert_eq!(rate_to_millionths(1e-7), None);
}

#[test]
fn accepts_the_top_of_the_bounded_range() {
    // Just under the 1e10 bound; the product stays inside f64 exactness.
    assert_eq!(rate_to_millionths(999_999_999.0), Some(999_999_999_000_000));
}

// ── Daemon behaviour tests ───────────────────────────────────────────
//
// Moved here from the inline `mod tests` block in `rate_sync.rs` (C28).

#[tokio::test]
async fn daemon_starts_stopped() {
    let daemon = RateSyncDaemon::new();
    assert!(!daemon.is_running().await);
}

/// Poll until the daemon reports stopped — not a fixed 200ms sleep and a hope.
///
/// A fixed sleep makes the SLOWEST host decide whether the assertion below it ever sees
/// the loop exit, and every fast host pays the full 200ms for nothing. Polling is cheaper
/// AND strictly stronger: the assertion becomes exact. 10ms cadence, 2s ceiling (10x the
/// old allowance), and the panic names what never happened.
async fn wait_stopped(daemon: &RateSyncDaemon) {
    for _ in 0..200 {
        if !daemon.is_running().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("rate-sync daemon never reported stopped within 2s");
}

#[tokio::test]
async fn daemon_start_and_stop() {
    let conn = kasirmu_core::migrations::fresh_db();
    let db = Arc::new(std::sync::Mutex::new(conn));
    let daemon = RateSyncDaemon::new();
    daemon.start(db).await;
    assert!(daemon.is_running().await);
    daemon.stop().await;
    wait_stopped(&daemon).await;
    assert!(!daemon.is_running().await);
}

#[tokio::test]
async fn daemon_status_defaults() {
    let daemon = RateSyncDaemon::new();
    let status = daemon.status().await;
    assert!(!status.running);
    assert!(status.last_sync_at.is_none());
    assert_eq!(status.rates_updated, 0);
    assert!(status.last_error.is_none());
}

#[tokio::test]
async fn daemon_custom_interval() {
    let daemon = RateSyncDaemon::with_interval(Duration::from_millis(50));
    assert_eq!(daemon.interval(), Duration::from_millis(50));
}

#[tokio::test]
async fn daemon_set_interval() {
    let mut daemon = RateSyncDaemon::new();
    daemon.set_interval(Duration::from_secs(10));
    assert_eq!(daemon.interval(), Duration::from_secs(10));
}

#[tokio::test]
async fn daemon_stop_when_not_running_is_noop() {
    let daemon = RateSyncDaemon::new();
    daemon.stop().await;
    assert!(!daemon.is_running().await);
}

#[tokio::test]
async fn daemon_double_start_is_noop() {
    let conn = kasirmu_core::migrations::fresh_db();
    let db = Arc::new(std::sync::Mutex::new(conn));
    let daemon = RateSyncDaemon::new();
    daemon.start(db.clone()).await;
    assert!(daemon.is_running().await);
    daemon.start(db).await;
    assert!(daemon.is_running().await);
    daemon.stop().await;
    wait_stopped(&daemon).await;
    assert!(!daemon.is_running().await);
}

#[tokio::test]
async fn frankfurter_response_deserialization() {
    let json = r#"{
            "amount": 1.0,
            "base": "USD",
            "date": "2026-06-30",
            "rates": {
                "EUR": 0.9234,
                "GBP": 0.7932,
                "JPY": 149.85
            }
        }"#;
    let resp: FrankfurterResponse = serde_json::from_str(json).unwrap();
    assert_eq!(resp.base, "USD");
    assert_eq!(resp.date, "2026-06-30");
    assert!((resp.rates["EUR"] - 0.9234).abs() < 0.0001);
    assert!((resp.rates["GBP"] - 0.7932).abs() < 0.0001);
    assert!((resp.rates["JPY"] - 149.85).abs() < 0.01);
    assert_eq!(resp.rates.len(), 3);
}

// ── Cycle delay: how the daemon retunes itself each round ─────────────
//
// `next_cycle_delay` is where `rate_sync.enabled` and `rate_sync.interval`
// are honoured on EVERY round, and none of its arms was exercised before
// this block. Every arm has a failure mode that is silent in production:
// a disabled daemon that picked the enabled branch would fetch a
// third-party API every few minutes; an interval of "0" would hot-loop the
// same API; an unparsable interval that fell through to a tiny Duration
// would do the same; and a poisoned settings mutex that propagated instead
// of recovering would stop the daemon while it still reported `running`.

use kasirmu_core::settings::Settings;
use rusqlite::Connection;

fn db_with(configure: impl FnOnce(&Connection)) -> DbConnection {
    let conn = kasirmu_core::migrations::fresh_db();
    configure(&conn);
    Arc::new(std::sync::Mutex::new(conn))
}

fn enabled_db(interval: Option<&str>) -> DbConnection {
    db_with(|conn| {
        Settings::set_rate_sync_enabled(conn, true).unwrap();
        if let Some(value) = interval {
            Settings::set_rate_sync_interval(conn, value).unwrap();
        }
    })
}

/// Poison the settings mutex the way a panic inside a `spawn_blocking` DB
/// phase would, then hand back the connection.
fn poisoned(db: DbConnection) -> DbConnection {
    let poison = Arc::clone(&db);
    std::thread::spawn(move || {
        let _guard = poison.lock().unwrap();
        panic!("poison the settings mutex on purpose");
    })
    .join()
    .expect_err("the poisoning thread must have panicked");
    assert!(
        db.lock().is_err(),
        "the mutex must actually be poisoned for this test to mean anything"
    );
    db
}

#[tokio::test]
async fn disabled_cycle_delay_is_the_short_poll() {
    let db = db_with(|_| {});
    assert_eq!(
        RateSyncDaemon::next_cycle_delay(&db, Duration::from_secs(9)).await,
        DISABLED_POLL_INTERVAL
    );
}

#[tokio::test]
async fn enabled_cycle_delay_uses_the_configured_interval() {
    let db = enabled_db(Some("7"));
    assert_eq!(
        RateSyncDaemon::next_cycle_delay(&db, Duration::from_secs(9)).await,
        Duration::from_secs(7 * 60)
    );
}

#[tokio::test]
async fn enabled_cycle_delay_defaults_to_six_hours() {
    // The accessor returns "360" when the row is absent; the daemon follows it.
    let db = enabled_db(None);
    assert_eq!(
        RateSyncDaemon::next_cycle_delay(&db, Duration::from_secs(9)).await,
        Duration::from_secs(360 * 60)
    );
}

#[tokio::test]
async fn zero_interval_is_clamped_to_the_five_minute_floor() {
    // A settings row is operator input; "0" must not become a hot fetch loop.
    let db = enabled_db(Some("0"));
    assert_eq!(
        RateSyncDaemon::next_cycle_delay(&db, Duration::from_secs(9)).await,
        Duration::from_secs(MIN_SYNC_INTERVAL_MINUTES * 60)
    );
}

#[tokio::test]
async fn absurd_interval_is_clamped_to_one_day() {
    let db = enabled_db(Some("100000"));
    assert_eq!(
        RateSyncDaemon::next_cycle_delay(&db, Duration::from_secs(9)).await,
        Duration::from_secs(MAX_SYNC_INTERVAL_MINUTES * 60)
    );
}

#[tokio::test]
async fn unparsable_interval_keeps_the_constructors_interval() {
    // "soon" parses to nothing; the daemon must keep the cadence it was built
    // with rather than fall back to zero (which would spin).
    let db = enabled_db(Some("soon"));
    assert_eq!(
        RateSyncDaemon::next_cycle_delay(&db, Duration::from_secs(42)).await,
        Duration::from_secs(42)
    );
}

#[tokio::test]
async fn poisoned_settings_lock_still_yields_a_delay() {
    // RUST-07: the settings read recovers from a poisoned mutex instead of
    // propagating the panic, so one bad DB phase cannot stop the daemon.
    let db = poisoned(db_with(|_| {}));
    assert_eq!(
        RateSyncDaemon::next_cycle_delay(&db, Duration::from_secs(9)).await,
        DISABLED_POLL_INTERVAL
    );
}

// ── Tick behaviour that needs no network ─────────────────────────────

fn no_network_client() -> reqwest::Client {
    reqwest::Client::new()
}

#[tokio::test]
async fn disabled_tick_reports_the_default_base_currency_and_never_syncs() {
    let db = db_with(|_| {});
    let status = Arc::new(RwLock::new(RateSyncStatus::default()));
    RateSyncDaemon::run_tick(&db, &status, &no_network_client()).await;

    let s = status.read().await;
    assert_eq!(s.base_currency, "USD");
    assert!(
        s.last_sync_at.is_none(),
        "a disabled tick must not claim it synced"
    );
    assert_eq!(s.rates_updated, 0);
    assert!(s.last_error.is_none());
}

#[tokio::test]
async fn disabled_tick_reports_the_configured_base_currency() {
    let db = db_with(|conn| {
        Settings::set_rate_sync_base_currency(conn, "IDR").unwrap();
    });
    let status = Arc::new(RwLock::new(RateSyncStatus::default()));
    RateSyncDaemon::run_tick(&db, &status, &no_network_client()).await;

    assert_eq!(status.read().await.base_currency, "IDR");
}

#[tokio::test]
async fn disabled_tick_survives_a_poisoned_settings_lock() {
    let db = poisoned(db_with(|_| {}));
    let status = Arc::new(RwLock::new(RateSyncStatus::default()));
    RateSyncDaemon::run_tick(&db, &status, &no_network_client()).await;

    let s = status.read().await;
    assert_eq!(s.base_currency, "USD");
    assert!(s.last_sync_at.is_none());
}
