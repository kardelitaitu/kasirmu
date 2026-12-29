use super::*;
use crate::api_audit::{ApiWriteEvent, LanSecurityEvent};
use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::StatusCode;
use axum::routing::get;
use std::sync::atomic::{AtomicU16, AtomicUsize, Ordering};
use tower::ServiceExt;

fn ip(last: u8) -> IpAddr {
    IpAddr::from([192, 0, 2, last])
}

/// Small, slow-refilling buckets so middleware tests shed in a handful
/// of requests and refills never rescue a shed mid-test.
fn small_config() -> LanRateLimitConfig {
    LanRateLimitConfig {
        pre_auth_burst: 2,
        pre_auth_refill_tokens: 1,
        pre_auth_refill_period: Duration::from_secs(3600),
        failure_burst: 100,
        failure_refill_tokens: 100,
        failure_refill_period: Duration::from_secs(3600),
        ..LanRateLimitConfig::default()
    }
}

#[test]
fn defaults_are_exactly_the_adr88_d6_shape() {
    let config = LanRateLimitConfig::default();
    assert_eq!(config.pre_auth_burst, 60);
    assert_eq!(config.pre_auth_refill_tokens, 300);
    assert_eq!(config.pre_auth_refill_period, Duration::from_secs(60));
    assert_eq!(config.failure_burst, 20);
    assert_eq!(config.failure_refill_tokens, 20);
    assert_eq!(config.failure_refill_period, Duration::from_secs(300));
    assert_eq!(config.max_peers, 1024);
    assert_eq!(config.aggregation_window, Duration::from_secs(60));
    assert_eq!(LAN_PRE_AUTH_BURST, 60);
    assert_eq!(LAN_FAILURE_BURST, 20);
}

#[test]
fn pre_auth_burst_of_sixty_then_sheds_with_retry_after() {
    let limiter = LanRateLimiter::new();
    let now = Instant::now();
    for attempt in 0..60 {
        assert_eq!(limiter.check(ip(1), now), Ok(()), "attempt {attempt}");
    }
    let retry_after = limiter.check(ip(1), now).unwrap_err();
    assert!(retry_after >= 1, "Retry-After must be at least 1s");
}

#[test]
fn pre_auth_refill_after_twelve_seconds_allows_sixty_more() {
    // 300/minute is 5/second, so 12s refills the whole 60 burst.
    let limiter = LanRateLimiter::new();
    let now = Instant::now();
    for _ in 0..60 {
        limiter.check(ip(1), now).unwrap();
    }
    assert!(limiter.check(ip(1), now).is_err());
    let later = now + Duration::from_secs(12);
    for attempt in 0..60 {
        assert_eq!(limiter.check(ip(1), later), Ok(()), "attempt {attempt}");
    }
    assert!(limiter.check(ip(1), later).is_err());
}

#[test]
fn retry_after_is_the_ceiling_of_the_refill_wait() {
    let limiter = LanRateLimiter::with_config(LanRateLimitConfig {
        pre_auth_burst: 1,
        pre_auth_refill_tokens: 1,
        pre_auth_refill_period: Duration::from_secs(90),
        ..small_config()
    });
    let now = Instant::now();
    limiter.check(ip(1), now).unwrap();
    assert_eq!(limiter.check(ip(1), now), Err(90));
    // Half a second of refill short of a whole token: still shed,
    // and the ceiling keeps Retry-After at 1 rather than 0.
    assert_eq!(
        limiter.check(ip(1), now + Duration::from_millis(89_500)),
        Err(1)
    );
}

#[test]
fn twenty_failures_shed_even_though_pre_auth_tokens_remain() {
    let limiter = LanRateLimiter::new();
    let now = Instant::now();
    for i in 0..20 {
        limiter.record_failure(ip(1), now, 1_000 + i);
    }
    // No pre-auth token was ever consumed, yet the peer is shed:
    // 20 failures per 5 minutes is one token per 15 seconds.
    assert_eq!(limiter.check(ip(1), now), Err(15));
}

#[test]
fn shed_by_the_failure_bucket_does_not_consume_pre_auth() {
    let limiter = LanRateLimiter::with_config(LanRateLimitConfig {
        pre_auth_burst: 2,
        failure_burst: 1,
        failure_refill_tokens: 1,
        failure_refill_period: Duration::from_secs(60),
        ..small_config()
    });
    let now = Instant::now();
    limiter.check(ip(1), now).unwrap(); // one pre-auth token left
    limiter.record_failure(ip(1), now, 1_000);
    assert!(limiter.check(ip(1), now).is_err(), "failure bucket shed");
    // After the failure token refills, the surviving pre-auth token
    // must still be there: the shed above consumed nothing.
    let later = now + Duration::from_secs(60);
    assert_eq!(limiter.check(ip(1), later), Ok(()));
    assert!(limiter.check(ip(1), later).is_err(), "pre-auth now empty");
}

#[test]
fn successes_do_not_consume_the_failure_bucket() {
    let limiter = LanRateLimiter::with_config(LanRateLimitConfig {
        pre_auth_burst: 100,
        failure_burst: 2,
        failure_refill_tokens: 2,
        failure_refill_period: Duration::from_secs(3600),
        ..small_config()
    });
    let now = Instant::now();
    for _ in 0..50 {
        limiter.check(ip(1), now).unwrap();
    }
    limiter.record_failure(ip(1), now, 1_000);
    // One failure token remains, so the peer still passes; had the
    // 50 successes consumed the failure bucket it would shed here.
    assert_eq!(limiter.check(ip(1), now), Ok(()));
    limiter.record_failure(ip(1), now, 1_001);
    assert!(limiter.check(ip(1), now).is_err());
}

#[test]
fn failure_bucket_refills_one_token_per_fifteen_seconds() {
    let limiter = LanRateLimiter::new();
    let now = Instant::now();
    for i in 0..20 {
        limiter.record_failure(ip(1), now, 1_000 + i);
    }
    assert!(limiter.check(ip(1), now + Duration::from_secs(14)).is_err());
    let later = now + Duration::from_secs(15);
    assert_eq!(limiter.check(ip(1), later), Ok(()));
    // Exactly one token came back: one more failure re-sheds.
    limiter.record_failure(ip(1), later, 2_000);
    assert!(limiter.check(ip(1), later).is_err());
}

#[test]
fn a_different_peer_is_unaffected() {
    let limiter = LanRateLimiter::with_config(small_config());
    let now = Instant::now();
    limiter.check(ip(1), now).unwrap();
    limiter.check(ip(1), now).unwrap();
    assert!(limiter.check(ip(1), now).is_err());
    assert_eq!(limiter.check(ip(2), now), Ok(()));
}

#[test]
fn peer_map_is_capped_and_evicts_least_recently_seen() {
    let limiter = LanRateLimiter::with_config(LanRateLimitConfig {
        max_peers: 4,
        ..small_config()
    });
    let now = Instant::now();
    for i in 0..20u8 {
        limiter
            .check(ip(i), now + Duration::from_secs(u64::from(i)))
            .unwrap();
        assert!(limiter.peer_count() <= 4, "map must stay capped");
    }
    assert_eq!(limiter.peer_count(), 4);
}

#[test]
fn stale_peers_are_swept_but_active_peers_are_kept() {
    let limiter = LanRateLimiter::new();
    let now = Instant::now();
    limiter.check(ip(1), now).unwrap();
    // Idle 60s: not stale yet, and no summary is owed.
    assert!(
        limiter
            .poll_summaries(now + Duration::from_secs(60))
            .is_empty()
    );
    assert_eq!(limiter.peer_count(), 1);
    // Idle past 10 minutes with both buckets refilled full: swept,
    // so the map cannot accumulate one entry per scanner forever.
    assert!(
        limiter
            .poll_summaries(now + Duration::from_secs(601))
            .is_empty()
    );
    assert_eq!(limiter.peer_count(), 0);
}

#[test]
fn failure_aggregation_preserves_the_total_count() {
    let limiter = LanRateLimiter::new();
    let now = Instant::now();
    let first = limiter
        .record_failure(ip(1), now, 1_000)
        .expect("first failure in a window is reported immediately");
    assert_eq!(first.kind, "auth_failure");
    assert_eq!(first.count, 1);
    assert_eq!(first.peer_ip.as_deref(), Some("192.0.2.1"));
    assert_eq!(first.surface, "lan");
    assert_eq!(first.first_at, 1_000);
    assert_eq!(first.last_at, 1_000);

    for i in 1..5 {
        assert!(
            limiter
                .record_failure(ip(1), now + Duration::from_secs(i), 1_000 + i as i64)
                .is_none(),
            "failures inside the window fold into the summary"
        );
    }
    // Window still open: nothing to summarise yet.
    assert!(
        limiter
            .poll_summaries(now + Duration::from_secs(59))
            .is_empty()
    );

    let summaries = limiter.poll_summaries(now + Duration::from_secs(61));
    assert_eq!(summaries.len(), 1);
    let summary = &summaries[0];
    assert_eq!(summary.kind, "auth_failure_summary");
    assert_eq!(summary.count, 4, "immediate 1 + summary 4 = 5 failures");
    assert_eq!(summary.peer_ip.as_deref(), Some("192.0.2.1"));
    assert_eq!(summary.surface, "lan");
    assert_eq!(summary.first_at, 1_000, "window first timestamp preserved");
    assert_eq!(summary.last_at, 1_004, "window last timestamp preserved");

    // The next failure opens a fresh window and reports immediately.
    let again = limiter
        .record_failure(ip(1), now + Duration::from_secs(62), 2_000)
        .expect("new window reports immediately");
    assert_eq!(again.count, 1);
    assert_eq!(again.first_at, 2_000);
}

#[test]
fn aggregation_window_rollover_without_a_poll_loses_nothing() {
    let limiter = LanRateLimiter::new();
    let now = Instant::now();
    assert!(limiter.record_failure(ip(1), now, 1_000).is_some());
    assert!(limiter.record_failure(ip(1), now, 1_001).is_none());
    assert!(limiter.record_failure(ip(1), now, 1_002).is_none());
    // Nobody polled before the window expired; the next failure opens
    // a new window and the old remainder must still be summarised.
    let next = limiter
        .record_failure(ip(1), now + Duration::from_secs(61), 2_000)
        .expect("rollover failure reports immediately");
    assert_eq!(next.count, 1);
    let summaries = limiter.poll_summaries(now + Duration::from_secs(62));
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].count, 2, "1 + 2 + 1 = 4 failures total");
    assert_eq!(summaries[0].first_at, 1_000);
    assert_eq!(summaries[0].last_at, 1_002);
}

/// Records security events as `(kind, count)`; write events are not
/// this sink's concern.
#[derive(Default)]
struct RecordingSink {
    events: std::sync::Mutex<Vec<(String, u64)>>,
}

impl AuditSink for RecordingSink {
    fn record(&self, _event: &ApiWriteEvent) {}

    fn record_security(&self, event: &LanSecurityEvent) {
        self.events
            .lock()
            .unwrap()
            .push((event.kind.clone(), event.count));
    }
}

fn middleware_app(
    config: LanRateLimitConfig,
    sink: Option<Arc<RecordingSink>>,
    status: Arc<AtomicU16>,
    inner_runs: Arc<AtomicUsize>,
) -> Router {
    let state = LanRateLimitState {
        limiter: Arc::new(LanRateLimiter::with_config(config)),
        security: sink.map(|sink| sink as Arc<dyn AuditSink>),
    };
    Router::new()
        .route(
            "/probe",
            get(move || {
                let status = Arc::clone(&status);
                let inner_runs = Arc::clone(&inner_runs);
                async move {
                    inner_runs.fetch_add(1, Ordering::SeqCst);
                    StatusCode::from_u16(status.load(Ordering::SeqCst)).unwrap()
                }
            }),
        )
        .layer(axum::middleware::from_fn_with_state(
            state,
            lan_rate_limit_middleware,
        ))
}

fn probe(peer: Option<SocketAddr>, forwarded_for: &str, real_ip: &str) -> Request {
    let mut builder = Request::builder()
        .uri("/probe")
        .header("x-forwarded-for", forwarded_for)
        .header("x-real-ip", real_ip);
    if let Some(peer) = peer {
        builder = builder.extension(ConnectInfo(peer));
    }
    builder.body(Body::empty()).unwrap()
}

#[tokio::test]
async fn middleware_keys_on_the_socket_peer_and_ignores_forwarding_headers() {
    let status = Arc::new(AtomicU16::new(200));
    let inner_runs = Arc::new(AtomicUsize::new(0));
    let app = middleware_app(
        small_config(),
        None,
        Arc::clone(&status),
        Arc::clone(&inner_runs),
    );
    let peer: SocketAddr = "192.0.2.1:41000".parse().unwrap();

    // Rotating the forwarding headers must not rotate the bucket:
    // every LAN peer is private, so those headers are caller input.
    for (xff, real) in [
        ("198.51.100.1", "198.51.100.1"),
        ("198.51.100.2", "203.0.113.9"),
    ] {
        let resp = app
            .clone()
            .oneshot(probe(Some(peer), xff, real))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK);
    }
    let shed = app
        .clone()
        .oneshot(probe(Some(peer), "198.51.100.3", "198.51.100.3"))
        .await
        .unwrap();
    assert_eq!(shed.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(shed.headers().contains_key("retry-after"));
    let body = axum::body::to_bytes(shed.into_body(), 4096).await.unwrap();
    assert!(
        String::from_utf8_lossy(&body).contains("rate_limited"),
        "shed body must name the error: {}",
        String::from_utf8_lossy(&body)
    );
    assert_eq!(
        inner_runs.load(Ordering::SeqCst),
        2,
        "pre-auth shed: the inner handler (and its verifier) never runs"
    );

    // A genuinely different socket peer has its own bucket.
    let other: SocketAddr = "192.0.2.2:41000".parse().unwrap();
    let resp = app
        .oneshot(probe(Some(other), "198.51.100.1", "198.51.100.1"))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn middleware_without_connect_info_shares_one_bounded_sentinel_bucket() {
    let status = Arc::new(AtomicU16::new(200));
    let inner_runs = Arc::new(AtomicUsize::new(0));
    let app = middleware_app(
        LanRateLimitConfig {
            pre_auth_burst: 1,
            ..small_config()
        },
        None,
        status,
        Arc::clone(&inner_runs),
    );
    let first = app
        .clone()
        .oneshot(probe(None, "198.51.100.1", ""))
        .await
        .unwrap();
    assert_eq!(first.status(), StatusCode::OK);
    // No ConnectInfo is a wiring fault, not a free pass: the second
    // request shares the sentinel bucket and sheds.
    let second = app.oneshot(probe(None, "198.51.100.2", "")).await.unwrap();
    assert_eq!(second.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(inner_runs.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn middleware_records_401_failures_and_emits_security_events() {
    let sink = Arc::new(RecordingSink::default());
    let status = Arc::new(AtomicU16::new(401));
    let inner_runs = Arc::new(AtomicUsize::new(0));
    let app = middleware_app(
        LanRateLimitConfig {
            pre_auth_burst: 100,
            failure_burst: 2,
            failure_refill_tokens: 2,
            failure_refill_period: Duration::from_secs(3600),
            ..small_config()
        },
        Some(Arc::clone(&sink)),
        Arc::clone(&status),
        Arc::clone(&inner_runs),
    );
    let peer: SocketAddr = "192.0.2.1:41000".parse().unwrap();

    let resp = app
        .clone()
        .oneshot(probe(Some(peer), "", ""))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        *sink.events.lock().unwrap(),
        vec![("auth_failure".to_string(), 1)],
        "first failure is reported immediately"
    );

    let resp = app
        .clone()
        .oneshot(probe(Some(peer), "", ""))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(
        sink.events.lock().unwrap().len(),
        1,
        "second failure aggregates instead of flooding the audit"
    );

    // The failure bucket is now empty: even a would-be success is
    // shed pre-auth, so credential probing throttles hard.
    status.store(200, Ordering::SeqCst);
    let resp = app.oneshot(probe(Some(peer), "", "")).await.unwrap();
    assert_eq!(resp.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(inner_runs.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn middleware_successes_emit_no_security_event() {
    let sink = Arc::new(RecordingSink::default());
    let status = Arc::new(AtomicU16::new(200));
    let inner_runs = Arc::new(AtomicUsize::new(0));
    let app = middleware_app(small_config(), Some(Arc::clone(&sink)), status, inner_runs);
    let peer: SocketAddr = "192.0.2.1:41000".parse().unwrap();
    let resp = app.oneshot(probe(Some(peer), "", "")).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(sink.events.lock().unwrap().is_empty());
}

#[tokio::test]
async fn middleware_polls_and_emits_expired_summaries_on_later_requests() {
    let sink = Arc::new(RecordingSink::default());
    let status = Arc::new(AtomicU16::new(401));
    let inner_runs = Arc::new(AtomicUsize::new(0));
    let app = middleware_app(
        LanRateLimitConfig {
            pre_auth_burst: 100,
            aggregation_window: Duration::from_millis(50),
            ..small_config()
        },
        Some(Arc::clone(&sink)),
        Arc::clone(&status),
        inner_runs,
    );
    let peer: SocketAddr = "192.0.2.1:41000".parse().unwrap();
    for _ in 0..2 {
        let resp = app
            .clone()
            .oneshot(probe(Some(peer), "", ""))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }
    assert_eq!(sink.events.lock().unwrap().len(), 1);

    tokio::time::sleep(Duration::from_millis(80)).await;
    status.store(200, Ordering::SeqCst);
    let resp = app.oneshot(probe(Some(peer), "", "")).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        *sink.events.lock().unwrap(),
        vec![
            ("auth_failure".to_string(), 1),
            ("auth_failure_summary".to_string(), 1),
        ],
        "the expired window's remainder is emitted, never dropped"
    );
}
