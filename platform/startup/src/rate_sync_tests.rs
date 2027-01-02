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

#[test]
fn accepts_rates_between_9e9_and_the_1e10_bound() {
    // Survivor: lowering the magnitude bound from 1e10 to 9e9 passed
    // every test, because the largest accepted fixture was ~1e9. The
    // documented bound is 1e10, so a rate in (9e9, 1e10) must still
    // convert exactly instead of being dropped as absurd.
    assert_eq!(
        rate_to_millionths(9_500_000_000.0),
        Some(9_500_000_000_000_000)
    );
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
    // Literal, not DEFAULT_SYNC_INTERVAL_MINUTES: asserting the constant
    // against itself let a 360 -> 60 mutation survive (mutation slice B).
    assert_eq!(daemon.interval(), Duration::from_secs(360 * 60));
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
async fn daemon_stop_when_not_running_allows_a_later_restart() {
    let daemon = RateSyncDaemon::new();
    daemon.stop().await;
    assert!(!daemon.is_running().await);

    let conn = kasirmu_core::migrations::fresh_db();
    let db = Arc::new(std::sync::Mutex::new(conn));
    tokio::time::timeout(Duration::from_secs(1), daemon.start(db))
        .await
        .expect("stop on an idle daemon must not block a later start");
    assert!(daemon.is_running().await);
    daemon.stop().await;
    wait_stopped(&daemon).await;
}

#[tokio::test]
async fn concurrent_daemon_starts_leave_one_stoppable_worker() {
    let conn = kasirmu_core::migrations::fresh_db();
    let db = Arc::new(std::sync::Mutex::new(conn));
    let daemon = Arc::new(RateSyncDaemon::new());
    let mut starts = Vec::new();
    for _ in 0..16 {
        let daemon = Arc::clone(&daemon);
        let db = Arc::clone(&db);
        starts.push(tokio::spawn(async move { daemon.start(db).await }));
    }
    for start in starts {
        start.await.expect("concurrent start task");
    }
    assert!(daemon.is_running().await);
    daemon.stop().await;
    wait_stopped(&daemon).await;
    assert!(
        !daemon.is_running().await,
        "stopping after concurrent starts must stop the sole worker"
    );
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

/// The shells start this daemon through `init_rate_sync_at`, which
/// discards the returned handle: nothing in production keeps it alive.
/// Dropping the handle must therefore not stop the worker — when the
/// only watch sender lived in the handle, the drop read as shutdown
/// (`changed()` Err) and the daemon exited after its first tick, so
/// rates never refreshed again and enabling the toggle after boot did
/// nothing until restart. The sync daemons survive this because their
/// worker holds its own sender clone; this pins the same contract.
/// `stop()` through a kept handle is pinned by `daemon_start_and_stop`.
#[tokio::test]
async fn dropping_the_daemon_handle_does_not_stop_the_worker() {
    let conn = kasirmu_core::migrations::fresh_db();
    let db = Arc::new(std::sync::Mutex::new(conn));
    let daemon = RateSyncDaemon::new();
    daemon.start(db).await;
    assert!(daemon.is_running().await);
    let status = Arc::clone(&daemon.status);
    drop(daemon); // skipcq: RS-E1011 -- the drop under test

    // Wait for the first (disabled) tick to land, then hold a bounded
    // window open: a worker that reads the handle drop as shutdown
    // flips `running` false inside it, a surviving worker never does.
    for _ in 0..200 {
        if !status.read().await.base_currency.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(
        !status.read().await.base_currency.is_empty(),
        "the first tick never landed"
    );
    for _ in 0..50 {
        assert!(
            status.read().await.running,
            "dropping the handle stopped the rate-sync worker"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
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
            // Seed malformed persisted values through the raw API so these tests
            // exercise the daemon's defensive read-side clamping.
            Settings::set(
                conn,
                kasirmu_core::settings::keys::RATE_SYNC_INTERVAL,
                value,
            )
            .unwrap();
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
        // Literal 5 minutes: DISABLED_POLL_INTERVAL asserted against
        // itself let a 5 -> 60 minute mutation survive.
        Duration::from_secs(5 * 60)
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
        // Literal floor, not the constant: MIN 5 -> 1 survived before.
        Duration::from_secs(5 * 60)
    );
}

#[tokio::test]
async fn absurd_interval_is_clamped_to_one_day() {
    let db = enabled_db(Some("100000"));
    assert_eq!(
        RateSyncDaemon::next_cycle_delay(&db, Duration::from_secs(9)).await,
        // Literal ceiling, not the constant: MAX 24h -> 12h survived.
        Duration::from_secs(24 * 60 * 60)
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
        Duration::from_secs(5 * 60)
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
    RateSyncDaemon::run_tick(&db, &status, &no_network_client(), FRANKFURTER_API_BASE_URL).await;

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
    RateSyncDaemon::run_tick(&db, &status, &no_network_client(), FRANKFURTER_API_BASE_URL).await;

    assert_eq!(status.read().await.base_currency, "IDR");
}

#[tokio::test]
async fn disabled_tick_survives_a_poisoned_settings_lock() {
    let db = poisoned(db_with(|_| {}));
    let status = Arc::new(RwLock::new(RateSyncStatus::default()));
    RateSyncDaemon::run_tick(&db, &status, &no_network_client(), FRANKFURTER_API_BASE_URL).await;

    let s = status.read().await;
    assert_eq!(s.base_currency, "USD");
    assert!(s.last_sync_at.is_none());
}

// ── Enabled tick against a loopback stub ──────────────────────────────
//
// Before the `api_base_url` seam, the enabled branch of `run_tick` could
// only be exercised by fetching the real Frankfurter API, so it never
// ran in tests at all: fetch, parse, per-rate rejection, upsert and the
// status bookkeeping were all unverified. These tests point the tick at
// a one-shot `127.0.0.1` stub (or a closed port) — no external network.

/// Enabled DB with the currencies the stub rates reference seeded:
/// `fresh_db` seeds none, and the repository rejects rates for codes
/// absent from `currencies` (which is exactly how the ZZZ test below
/// forces a per-rate upsert failure).
fn enabled_tick_db() -> DbConnection {
    db_with(|conn| {
        Settings::set_rate_sync_enabled(conn, true).unwrap();
        for (code, numeric, name, exponent, symbol) in [
            ("USD", "840", "US Dollar", 2, "$"),
            ("EUR", "978", "Euro", 2, "\u{20ac}"),
            ("GBP", "826", "Pound Sterling", 2, "\u{a3}"),
            ("JPY", "392", "Japanese Yen", 0, "\u{a5}"),
            ("IDR", "360", "Rupiah", 0, "Rp"),
        ] {
            conn.execute(
                "INSERT OR IGNORE INTO currencies (code, numeric_code, name, minor_exponent, symbol) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![code, numeric, name, exponent, symbol],
            )
            .unwrap();
        }
    })
}

/// Serve one HTTP response on loopback; returns the base URL to pass to
/// `run_tick` and a handle yielding the raw request that arrived.
fn stub_api(
    status_line: &'static str,
    body: &'static str,
) -> (String, std::thread::JoinHandle<String>) {
    use std::io::{Read, Write};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        // Bounded accept: a tick that never fetches (the enabled-gate
        // mutation) used to hang server.join() forever instead of
        // failing the test. 10s is far above a loopback fetch.
        listener.set_nonblocking(true).unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let mut stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(
                        std::time::Instant::now() < deadline,
                        "stub api never received a request within 10s"
                    );
                    std::thread::sleep(Duration::from_millis(10));
                }
                Err(e) => panic!("stub api accept failed: {e}"),
            }
        };
        stream.set_nonblocking(false).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut request = Vec::new();
        let mut buf = [0_u8; 1024];
        while !request.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = stream.read(&mut buf).unwrap();
            if n == 0 {
                break;
            }
            request.extend_from_slice(&buf[..n]);
        }
        let response = format!(
            "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(response.as_bytes()).unwrap();
        String::from_utf8_lossy(&request).into_owned()
    });
    (base_url, server)
}

/// Run one enabled tick against `api_base_url` with a status pre-seeded
/// with a stale error and count, so tests prove the tick overwrites
/// both rather than merely leaving defaults in place.
async fn run_enabled_tick(db: &DbConnection, api_base_url: &str) -> Arc<RwLock<RateSyncStatus>> {
    let status = Arc::new(RwLock::new(RateSyncStatus {
        running: true,
        last_sync_at: None,
        rates_updated: 99,
        base_currency: String::default(),
        last_error: Some("previous cycle failed".into()),
    }));
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    RateSyncDaemon::run_tick(db, &status, &client, api_base_url).await;
    status
}

/// `(from, to, rate_millionths, source, effective_date)` rows, by target.
fn stored_rates(db: &DbConnection) -> Vec<(String, String, i64, String, String)> {
    let conn = db.lock().unwrap_or_else(|e| e.into_inner());
    let mut stmt = conn
        .prepare(
            "SELECT from_currency, to_currency, rate_millionths, source, effective_date \
             FROM exchange_rates ORDER BY to_currency",
        )
        .unwrap();
    stmt.query_map([], |row| {
        Ok((
            row.get(0)?,
            row.get(1)?,
            row.get(2)?,
            row.get(3)?,
            row.get(4)?,
        ))
    })
    .unwrap()
    .collect::<Result<_, _>>()
    .unwrap()
}

#[tokio::test]
async fn enabled_tick_upserts_stub_rates_and_clears_the_stale_error() {
    let db = enabled_tick_db();
    let (base_url, server) = stub_api(
        "200 OK",
        r#"{"amount":1.0,"base":"USD","date":"2026-06-30","rates":{"EUR":0.9234,"GBP":0.7932,"JPY":149.85}}"#,
    );
    let status = run_enabled_tick(&db, &base_url).await;

    let request = server.join().unwrap();
    assert!(
        request.starts_with("GET /latest?from=USD HTTP/1.1"),
        "tick must fetch the configured base currency, got: {request}"
    );
    let s = status.read().await;
    assert_eq!(s.base_currency, "USD");
    assert_eq!(s.rates_updated, 3);
    assert!(s.last_error.is_none(), "success must clear the stale error");
    assert!(s.last_sync_at.is_some());
    drop(s);
    assert_eq!(
        stored_rates(&db),
        vec![
            (
                "USD".into(),
                "EUR".into(),
                923_400,
                "auto-sync".into(),
                "2026-06-30".into()
            ),
            (
                "USD".into(),
                "GBP".into(),
                793_200,
                "auto-sync".into(),
                "2026-06-30".into()
            ),
            (
                "USD".into(),
                "JPY".into(),
                149_850_000,
                "auto-sync".into(),
                "2026-06-30".into()
            ),
        ]
    );
}

#[tokio::test]
async fn enabled_tick_rejects_an_out_of_range_rate_and_continues() {
    // 1e10 is at the conversion bound: a bare `as i64` cast would
    // saturate it into a persisted garbage rate. The valid rates around
    // it must still land, whichever order the map yields them in.
    let db = enabled_tick_db();
    let (base_url, server) = stub_api(
        "200 OK",
        r#"{"amount":1.0,"base":"USD","date":"2026-06-30","rates":{"EUR":0.92,"GBP":0.79,"IDR":10000000000.0}}"#,
    );
    let status = run_enabled_tick(&db, &base_url).await;
    server.join().unwrap();

    let s = status.read().await;
    assert_eq!(s.rates_updated, 2);
    assert!(s.last_error.is_none());
    drop(s);
    let rows = stored_rates(&db);
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter().all(|(_, to, ..)| to != "IDR"),
        "out-of-range IDR rate must not be stored: {rows:?}"
    );
}

#[tokio::test]
async fn enabled_tick_upsert_failure_warns_and_continues() {
    // ZZZ is not a seeded ISO-4217 currency, so the repository rejects
    // that one upsert. It must not abort the cycle or fail the status:
    // the other rates land and the cycle still reports success.
    let db = enabled_tick_db();
    let (base_url, server) = stub_api(
        "200 OK",
        r#"{"amount":1.0,"base":"USD","date":"2026-06-30","rates":{"EUR":0.92,"GBP":0.79,"ZZZ":1.23}}"#,
    );
    let status = run_enabled_tick(&db, &base_url).await;
    server.join().unwrap();

    let s = status.read().await;
    assert_eq!(s.rates_updated, 2);
    assert!(
        s.last_error.is_none(),
        "a per-rate upsert failure is not a cycle error"
    );
    assert!(s.last_sync_at.is_some());
    drop(s);
    let rows = stored_rates(&db);
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|(_, to, ..)| to != "ZZZ"));
}

#[tokio::test]
async fn enabled_tick_http_failure_sets_the_error_and_stores_nothing() {
    // A just-closed loopback port: connection refused, deterministically
    // and without touching the external network.
    let db = enabled_tick_db();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);

    let status = run_enabled_tick(&db, &base_url).await;

    let s = status.read().await;
    assert_eq!(s.rates_updated, 0, "stale count must be overwritten");
    assert!(s.last_sync_at.is_some());
    let error = s.last_error.as_deref().unwrap_or_default();
    assert!(
        error.starts_with("HTTP request failed"),
        "expected an HTTP failure status, got: {error}"
    );
    drop(s);
    assert_eq!(
        stored_rates(&db),
        [] as [(
            std::string::String,
            std::string::String,
            i64,
            std::string::String,
            std::string::String
        ); 0]
    );
}

#[tokio::test]
async fn enabled_tick_invalid_json_sets_a_parse_error_and_stores_nothing() {
    let db = enabled_tick_db();
    let (base_url, server) = stub_api("200 OK", "this is not json");
    let status = run_enabled_tick(&db, &base_url).await;
    server.join().unwrap();

    let s = status.read().await;
    assert_eq!(s.rates_updated, 0, "stale count must be overwritten");
    assert!(s.last_sync_at.is_some());
    let error = s.last_error.as_deref().unwrap_or_default();
    assert!(
        error.starts_with("JSON parse failed"),
        "expected a parse failure status, got: {error}"
    );
    drop(s);
    assert_eq!(
        stored_rates(&db),
        [] as [(
            std::string::String,
            std::string::String,
            i64,
            std::string::String,
            std::string::String
        ); 0]
    );
}

#[tokio::test]
async fn enabled_tick_refuses_a_response_for_a_different_amount() {
    // The request never sends `amount`, so rates are per 1 unit of base.
    // A response for amount=100 carries rates scaled x100; storing them
    // as per-unit rates would persist exchange rates 100x too large and
    // every later conversion would move the wrong money.
    let db = enabled_tick_db();
    let (base_url, server) = stub_api(
        "200 OK",
        r#"{"amount":100.0,"base":"USD","date":"2026-06-30","rates":{"EUR":92.34}}"#,
    );
    let status = run_enabled_tick(&db, &base_url).await;
    server.join().unwrap();

    let s = status.read().await;
    assert_eq!(s.rates_updated, 0, "stale count must be overwritten");
    assert!(s.last_sync_at.is_some());
    let error = s.last_error.as_deref().unwrap_or_default();
    assert!(
        error.contains("amount"),
        "expected an amount-mismatch error, got: {error}"
    );
    drop(s);
    assert!(
        stored_rates(&db).is_empty(),
        "amount-scaled rates must not be stored as per-unit rates"
    );
}

#[tokio::test]
async fn enabled_tick_refuses_a_response_for_a_different_base() {
    // Asked for USD, answered for EUR: the rows would be labelled EUR,
    // so no wrong rate lands -- but the cycle would report success for
    // USD while USD rates silently stay stale. Refuse the response.
    let db = enabled_tick_db();
    let (base_url, server) = stub_api(
        "200 OK",
        r#"{"amount":1.0,"base":"EUR","date":"2026-06-30","rates":{"GBP":0.85}}"#,
    );
    let status = run_enabled_tick(&db, &base_url).await;
    server.join().unwrap();

    let s = status.read().await;
    assert_eq!(s.rates_updated, 0, "stale count must be overwritten");
    assert!(s.last_sync_at.is_some());
    let error = s.last_error.as_deref().unwrap_or_default();
    assert!(
        error.contains("base"),
        "expected a base-mismatch error, got: {error}"
    );
    drop(s);
    assert!(stored_rates(&db).is_empty());
}

#[tokio::test]
async fn stop_and_start_concurrently_leave_a_running_worker() {
    let conn = kasirmu_core::migrations::fresh_db();
    let db = Arc::new(std::sync::Mutex::new(conn));
    let daemon = Arc::new(RateSyncDaemon::new());
    daemon.start(Arc::clone(&db)).await;
    assert!(daemon.is_running().await);

    // `stop` signals the worker and then waits for it without holding the
    // start gate. A restart arriving in that window must not be swallowed by
    // the old worker still reporting `running`.
    let stopping = {
        let daemon = Arc::clone(&daemon);
        tokio::spawn(async move { daemon.stop().await })
    };
    let restarting = {
        let daemon = Arc::clone(&daemon);
        let db = Arc::clone(&db);
        tokio::spawn(async move { daemon.start(db).await })
    };
    stopping.await.expect("stop task");
    restarting.await.expect("restart task");

    assert!(
        daemon.is_running().await,
        "a concurrent restart must not be lost while the old worker shuts down"
    );
    daemon.stop().await;
    wait_stopped(&daemon).await;
}

#[tokio::test]
async fn stop_timeout_keeps_stopping_until_blocked_worker_exits() {
    let conn = kasirmu_core::migrations::fresh_db();
    let db = Arc::new(std::sync::Mutex::new(conn));
    // Hold the DB lock from a plain thread, not this async fn: the
    // worker must stay blocked on the lock across the start/stop
    // awaits below, and a std MutexGuard held across an await point
    // is what clippy::await_holding_lock refuses. The thread signals
    // once it owns the lock and releases it on request (or when the
    // release sender drops on unwind), so the blocking window is
    // exactly the one the guard used to span.
    let (locked_tx, locked_rx) = tokio::sync::oneshot::channel::<()>();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let lock_holder = {
        let db = Arc::clone(&db);
        std::thread::spawn(move || {
            let _guard = db.lock().unwrap();
            let _ = locked_tx.send(());
            let _ = release_rx.recv();
        })
    };
    locked_rx.await.expect("lock holder acquired the DB lock");
    let daemon = RateSyncDaemon::new();
    daemon.start(Arc::clone(&db)).await;

    // The first tick cannot acquire the DB lock, so stop reaches its bounded
    // timeout while the worker is still alive. A restart must remain gated
    // until that worker has actually cleared its running state.
    daemon.stop().await;
    assert!(daemon.stopping.load(Ordering::Acquire));
    release_tx.send(()).expect("lock holder still waiting");
    lock_holder.join().expect("lock holder thread");

    wait_stopped(&daemon).await;
    assert!(!daemon.stopping.load(Ordering::Acquire));
}

#[tokio::test]
async fn daemon_restarts_after_stopping_during_the_disabled_sleep() {
    // The disabled cycle sleeps for DISABLED_POLL_INTERVAL (5 min); stop
    // must wake it via the watch channel, and a later start must spawn a
    // fresh loop rather than being swallowed as "already running".
    let db = db_with(|_| {});
    let daemon = RateSyncDaemon::new();
    daemon.start(db.clone()).await;
    assert!(daemon.is_running().await);
    daemon.stop().await;
    wait_stopped(&daemon).await;

    daemon.start(db).await;
    assert!(daemon.is_running().await);
    daemon.stop().await;
    wait_stopped(&daemon).await;
    assert!(!daemon.is_running().await);
}

#[test]
fn rate_client_builder_is_hardened_and_fails_closed() {
    // Fixed https endpoint, but Policy::none() costs nothing (the
    // API answers directly) and no_proxy keeps the fetch off any
    // env/system proxy. Pinned on source: reqwest exposes neither
    // config at runtime.
    let src = include_str!("rate_sync.rs");
    assert!(
        src.contains(".no_proxy()"),
        "the rate client must not honour env/system proxies"
    );
    assert!(
        src.contains(".redirect(reqwest::redirect::Policy::none())"),
        "the rate client must not follow redirects"
    );
    assert!(
        !src.contains("reqwest::Client::new()"),
        "no plain Client::new() fallback may return to the rate daemon"
    );
    assert!(
        super::finish_rate_http_client::<&str>(Err("tls backend unavailable")).is_none(),
        "a builder failure must fail closed, never fall back to a plain client"
    );
}

// ── Non-2xx responses must never store rates or report success ────────
//
// `run_tick` fed `resp.json()` straight into storage without ever
// looking at the HTTP status. Any non-2xx answer whose body happens to
// parse as a Frankfurter payload — a 500 from a caching layer serving
// a stale body, a 301 the no-redirect client surfaces with a body —
// overwrote good stored rates and cleared `last_error`, so the cycle
// reported a healthy sync that never happened.

/// Seed one known-good stored rate the bad fetch must not overwrite.
fn seed_good_eur_rate(db: &DbConnection) {
    let conn = db.lock().unwrap();
    conn.execute(
        "INSERT INTO exchange_rates \
         (id, from_currency, to_currency, rate_millionths, source, effective_date) \
         VALUES ('seed-good-eur', 'USD', 'EUR', 900000, 'manual', '2026-06-29')",
        [],
    )
    .unwrap();
}

#[tokio::test]
async fn enabled_tick_refuses_a_500_response_with_a_valid_shaped_body() {
    let db = enabled_tick_db();
    seed_good_eur_rate(&db);
    let (base_url, server) = stub_api(
        "500 Internal Server Error",
        r#"{"amount":1.0,"base":"USD","date":"2026-06-30","rates":{"EUR":0.5}}"#,
    );
    let status = run_enabled_tick(&db, &base_url).await;
    server.join().unwrap();

    let s = status.read().await;
    assert_eq!(s.rates_updated, 0, "stale count must be overwritten");
    assert!(s.last_sync_at.is_some());
    let error = s.last_error.as_deref().unwrap_or_default();
    assert!(
        error.contains("500"),
        "expected the HTTP status in the error, got: {error}"
    );
    drop(s);
    assert_eq!(
        stored_rates(&db),
        vec![(
            "USD".into(),
            "EUR".into(),
            900_000,
            "manual".into(),
            "2026-06-29".into()
        )],
        "a 500 body must not overwrite the good stored rate"
    );
}

#[tokio::test]
async fn enabled_tick_refuses_a_301_response_with_a_valid_shaped_body() {
    // The production client is Policy::none(), so a redirect answer
    // reaches run_tick as a 3xx response; its body is not a rates
    // payload from the fixed endpoint and must not be stored.
    let db = enabled_tick_db();
    seed_good_eur_rate(&db);
    let (base_url, server) = stub_api(
        "301 Moved Permanently",
        r#"{"amount":1.0,"base":"USD","date":"2026-06-30","rates":{"EUR":0.5}}"#,
    );
    let status = run_enabled_tick(&db, &base_url).await;
    server.join().unwrap();

    let s = status.read().await;
    assert_eq!(s.rates_updated, 0, "stale count must be overwritten");
    let error = s.last_error.as_deref().unwrap_or_default();
    assert!(
        error.contains("301"),
        "expected the HTTP status in the error, got: {error}"
    );
    drop(s);
    assert_eq!(stored_rates(&db).len(), 1, "only the seeded rate may exist");
    assert_eq!(stored_rates(&db)[0].2, 900_000);
}

// ── A cycle that stores nothing, or stores future-dated rates, is not
//    a success ─────────────────────────────────────────────────────────
//
// The status bookkeeping set `last_error = None` unconditionally after
// the storage phase. An empty `rates` map, a map whose every rate was
// rejected as out-of-range, and a garbage `date` (every upsert refused
// by the repository) all reported a healthy sync while stored rates
// stayed stale forever. Separately, a future-dated response was
// stored verbatim: latest-rate selection orders by effective_date
// descending, so one future row becomes the effective rate
// indefinitely and every later legitimate sync inserts earlier dates
// that never win again.

#[tokio::test]
async fn enabled_tick_refuses_a_future_dated_response() {
    let db = enabled_tick_db();
    seed_good_eur_rate(&db);
    let (base_url, server) = stub_api(
        "200 OK",
        r#"{"amount":1.0,"base":"USD","date":"2999-01-01","rates":{"EUR":0.5}}"#,
    );
    let status = run_enabled_tick(&db, &base_url).await;
    server.join().unwrap();

    let s = status.read().await;
    assert_eq!(s.rates_updated, 0, "stale count must be overwritten");
    let error = s.last_error.as_deref().unwrap_or_default();
    assert!(
        error.contains("2999-01-01"),
        "expected the refused date in the error, got: {error}"
    );
    drop(s);
    assert_eq!(
        stored_rates(&db),
        vec![(
            "USD".into(),
            "EUR".into(),
            900_000,
            "manual".into(),
            "2026-06-29".into()
        )],
        "a future-dated rate must not be stored where it would win latest-rate selection"
    );
}

#[tokio::test]
async fn enabled_tick_empty_rates_is_an_error_not_a_success() {
    let db = enabled_tick_db();
    seed_good_eur_rate(&db);
    let (base_url, server) = stub_api(
        "200 OK",
        r#"{"amount":1.0,"base":"USD","date":"2026-06-30","rates":{}}"#,
    );
    let status = run_enabled_tick(&db, &base_url).await;
    server.join().unwrap();

    let s = status.read().await;
    assert_eq!(s.rates_updated, 0);
    assert!(
        s.last_error.is_some(),
        "an empty rates map stored nothing; it must not clear the error"
    );
    drop(s);
    assert_eq!(stored_rates(&db).len(), 1, "only the seeded rate may exist");
}

#[tokio::test]
async fn enabled_tick_all_rates_rejected_is_an_error_not_a_success() {
    // Partial rejection stays a success (pinned above); total rejection
    // means the stored rates are exactly as stale as before the cycle.
    let db = enabled_tick_db();
    let (base_url, server) = stub_api(
        "200 OK",
        r#"{"amount":1.0,"base":"USD","date":"2026-06-30","rates":{"IDR":10000000000.0}}"#,
    );
    let status = run_enabled_tick(&db, &base_url).await;
    server.join().unwrap();

    let s = status.read().await;
    assert_eq!(s.rates_updated, 0);
    assert!(
        s.last_error.is_some(),
        "every rate rejected must surface as a cycle error"
    );
    drop(s);
    assert!(stored_rates(&db).is_empty());
}

#[tokio::test]
async fn enabled_tick_garbage_date_is_an_error_not_a_success() {
    // The repository refuses a non-date effective_date per rate; with
    // every upsert refused the cycle stored nothing and must say so.
    let db = enabled_tick_db();
    let (base_url, server) = stub_api(
        "200 OK",
        r#"{"amount":1.0,"base":"USD","date":"not-a-date","rates":{"EUR":0.92}}"#,
    );
    let status = run_enabled_tick(&db, &base_url).await;
    server.join().unwrap();

    let s = status.read().await;
    assert_eq!(s.rates_updated, 0);
    assert!(
        s.last_error.is_some(),
        "a garbage date stored nothing; it must not clear the error"
    );
    drop(s);
    assert!(stored_rates(&db).is_empty());
}

#[tokio::test]
async fn enabled_tick_refuses_an_oversized_response_body() {
    // A real Frankfurter answer is a few kilobytes. An unbounded
    // body read lets a broken or hostile endpoint stream arbitrary
    // bytes into memory inside the 30s client timeout; the tick
    // must refuse past a fixed cap instead of parsing whatever
    // arrived. Trailing whitespace keeps the body valid JSON, so
    // only the size can refuse it.
    let db = enabled_tick_db();
    seed_good_eur_rate(&db);
    let mut body =
        String::from(r#"{"amount":1.0,"base":"USD","date":"2026-06-30","rates":{"EUR":0.5}}"#);
    body.push_str(&" ".repeat(1024 * 1024));
    let body: &'static str = Box::leak(body.into_boxed_str());
    let (base_url, server) = stub_api("200 OK", body);
    let status = run_enabled_tick(&db, &base_url).await;
    server.join().unwrap();

    let s = status.read().await;
    assert_eq!(s.rates_updated, 0, "stale count must be overwritten");
    let error = s.last_error.as_deref().unwrap_or_default();
    assert!(
        error.contains("too large"),
        "expected a size refusal, got: {error}"
    );
    drop(s);
    assert_eq!(stored_rates(&db).len(), 1, "only the seeded rate may exist");
    assert_eq!(stored_rates(&db)[0].2, 900_000);
}

#[tokio::test]
async fn enabled_tick_refuses_a_non_padded_future_dated_response() {
    // The repository canonicalises "2999-1-1" to a real future date,
    // so the future check must recognise the same shapes the
    // repository accepts, not only zero-padded YYYY-MM-DD.
    let db = enabled_tick_db();
    seed_good_eur_rate(&db);
    let (base_url, server) = stub_api(
        "200 OK",
        r#"{"amount":1.0,"base":"USD","date":"2999-1-1","rates":{"EUR":0.5}}"#,
    );
    let status = run_enabled_tick(&db, &base_url).await;
    server.join().unwrap();

    let s = status.read().await;
    assert_eq!(s.rates_updated, 0, "stale count must be overwritten");
    assert!(s.last_error.is_some(), "future date must be refused");
    drop(s);
    assert_eq!(stored_rates(&db).len(), 1, "only the seeded rate may exist");
    assert_eq!(stored_rates(&db)[0].2, 900_000);
}

#[tokio::test]
async fn enabled_tick_refuses_duplicate_normalized_rate_keys() {
    // The repository normalizes target codes (trim + uppercase), so
    // "EUR" and "eur" in one response are two different values for
    // the same stored pair. HashMap iteration order would pick the
    // winner nondeterministically and rates_updated would count
    // both. An ambiguous response must be refused whole, like an
    // amount/base mismatch, leaving the seeded good rate untouched.
    let db = enabled_tick_db();
    seed_good_eur_rate(&db);
    let (base_url, server) = stub_api(
        "200 OK",
        r#"{"amount":1.0,"base":"USD","date":"2026-06-30","rates":{"EUR":0.5,"eur":0.9,"GBP":0.79}}"#,
    );
    let status = run_enabled_tick(&db, &base_url).await;
    server.join().unwrap();

    let s = status.read().await;
    assert_eq!(s.rates_updated, 0, "stale count must be overwritten");
    let error = s.last_error.as_deref().unwrap_or_default();
    assert!(
        error.contains("EUR"),
        "expected the duplicated code in the error, got: {error}"
    );
    drop(s);
    assert_eq!(
        stored_rates(&db),
        vec![(
            "USD".into(),
            "EUR".into(),
            900_000,
            "manual".into(),
            "2026-06-29".into()
        )],
        "no rate from an ambiguous response may be stored"
    );
}

#[tokio::test]
async fn enabled_tick_refuses_padded_duplicate_rate_keys() {
    // Twin of the case-variant refusal: the repository trims codes
    // before storing, so " EUR " collides with "EUR" exactly like
    // "eur" does.
    let db = enabled_tick_db();
    seed_good_eur_rate(&db);
    let (base_url, server) = stub_api(
        "200 OK",
        r#"{"amount":1.0,"base":"USD","date":"2026-06-30","rates":{"EUR":0.5," EUR ":0.9}}"#,
    );
    let status = run_enabled_tick(&db, &base_url).await;
    server.join().unwrap();

    let s = status.read().await;
    assert_eq!(s.rates_updated, 0, "stale count must be overwritten");
    assert!(s.last_error.is_some(), "duplicate code must be refused");
    drop(s);
    assert_eq!(stored_rates(&db).len(), 1, "only the seeded rate may exist");
    assert_eq!(stored_rates(&db)[0].2, 900_000);
}
