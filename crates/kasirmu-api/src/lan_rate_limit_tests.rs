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
    assert_eq!(config.stale_peer_idle, Duration::from_secs(600));
    assert_eq!(LAN_PRE_AUTH_BURST, 60);
    assert_eq!(LAN_PRE_AUTH_REFILL_TOKENS, 300);
    assert_eq!(LAN_PRE_AUTH_REFILL_PERIOD, Duration::from_secs(60));
    assert_eq!(LAN_FAILURE_BURST, 20);
    assert_eq!(LAN_FAILURE_REFILL_TOKENS, 20);
    assert_eq!(LAN_FAILURE_REFILL_PERIOD, Duration::from_secs(300));
    assert_eq!(LAN_RATE_LIMIT_MAX_PEERS, 1024);
    assert_eq!(LAN_FAILURE_AGGREGATION_WINDOW, Duration::from_secs(60));
    assert_eq!(LAN_PEER_STALE_IDLE, Duration::from_secs(600));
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

#[test]
fn aggregation_and_stale_boundaries_are_exact() {
    let limiter = LanRateLimiter::new();
    let now = Instant::now();
    assert!(limiter.record_failure(ip(1), now, 1_000).is_some());
    assert!(limiter.record_failure(ip(1), now, 1_001).is_none());
    // The 60s aggregation window is exclusive: at exactly +60s it has
    // expired, so the summary is owed and a new failure reports at once.
    let summaries = limiter.poll_summaries(now + Duration::from_secs(60));
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].count, 1);
    assert!(
        limiter
            .record_failure(ip(1), now + Duration::from_secs(60), 2_000)
            .is_some()
    );
    // Same boundary reached via record_failure alone (no poll first):
    // at exactly +60s the old window rolls over into the queue and
    // the new failure reports immediately instead of folding in.
    let limiter = LanRateLimiter::new();
    assert!(limiter.record_failure(ip(1), now, 1_000).is_some());
    assert!(limiter.record_failure(ip(1), now, 1_001).is_none());
    assert!(
        limiter
            .record_failure(ip(1), now + Duration::from_secs(60), 2_000)
            .is_some()
    );
    let summaries = limiter.poll_summaries(now + Duration::from_secs(60));
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].count, 1);

    // The 600s stale threshold is inclusive: idle exactly 600s is
    // still tracked, one second past it is swept.
    let limiter = LanRateLimiter::new();
    limiter.check(ip(1), now).unwrap();
    assert!(
        limiter
            .poll_summaries(now + Duration::from_secs(600))
            .is_empty()
    );
    assert_eq!(limiter.peer_count(), 1, "exactly 600s idle is not stale");
    assert!(
        limiter
            .poll_summaries(now + Duration::from_secs(601))
            .is_empty()
    );
    assert_eq!(limiter.peer_count(), 0);
}

#[test]
fn nine_hundred_ninety_nine_milli_tokens_still_shed_and_retry_after_ceilings() {
    let limiter = LanRateLimiter::with_config(LanRateLimitConfig {
        pre_auth_burst: 1,
        pre_auth_refill_tokens: 1,
        pre_auth_refill_period: Duration::from_secs(100),
        ..small_config()
    });
    let now = Instant::now();
    limiter.check(ip(1), now).unwrap();
    // 99.9s of refill is 999 milli-tokens: not yet a whole token.
    assert_eq!(
        limiter.check(ip(1), now + Duration::from_millis(99_900)),
        Err(1)
    );
    assert_eq!(limiter.check(ip(1), now + Duration::from_secs(100)), Ok(()));

    // A 90.5s refill wait ceilings to 91, never floors to 90 (a
    // client honouring a floored Retry-After would retry too early).
    let limiter = LanRateLimiter::with_config(LanRateLimitConfig {
        pre_auth_burst: 1,
        pre_auth_refill_tokens: 1,
        pre_auth_refill_period: Duration::from_millis(90_500),
        ..small_config()
    });
    limiter.check(ip(1), now).unwrap();
    assert_eq!(limiter.check(ip(1), now), Err(91));
}

#[test]
fn retry_after_is_the_longer_wait_when_both_buckets_are_exhausted() {
    for (pre_auth_period, failure_period) in [(90, 15), (15, 90)] {
        let limiter = LanRateLimiter::with_config(LanRateLimitConfig {
            pre_auth_burst: 1,
            pre_auth_refill_tokens: 1,
            pre_auth_refill_period: Duration::from_secs(pre_auth_period),
            failure_burst: 1,
            failure_refill_tokens: 1,
            failure_refill_period: Duration::from_secs(failure_period),
            ..small_config()
        });
        let now = Instant::now();
        limiter.check(ip(1), now).unwrap();
        limiter.record_failure(ip(1), now, 1_000);
        assert_eq!(
            limiter.check(ip(1), now),
            Err(90),
            "pre-auth {pre_auth_period}s / failure {failure_period}s"
        );
    }
}

#[test]
fn failures_past_exhaustion_floor_at_zero_but_still_count() {
    let limiter = LanRateLimiter::with_config(LanRateLimitConfig {
        pre_auth_burst: 100,
        failure_burst: 2,
        failure_refill_tokens: 1,
        failure_refill_period: Duration::from_secs(60),
        ..small_config()
    });
    let now = Instant::now();
    for i in 0..6 {
        limiter.record_failure(ip(1), now, 1_000 + i);
    }
    // Past-exhaustion failures neither wrap the bucket back to a
    // pass nor extend the wait: one token refills in 60s.
    assert_eq!(limiter.check(ip(1), now), Err(60));
    let summaries = limiter.poll_summaries(now + Duration::from_secs(61));
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].count, 5, "immediate 1 + summary 5 = 6");
}

#[test]
fn record_failure_consumes_the_token_that_refilled_since_the_last_one() {
    let limiter = LanRateLimiter::with_config(LanRateLimitConfig {
        pre_auth_burst: 100,
        failure_burst: 1,
        failure_refill_tokens: 1,
        failure_refill_period: Duration::from_secs(60),
        ..small_config()
    });
    let now = Instant::now();
    limiter.record_failure(ip(1), now, 1_000);
    // At +60s one failure token has refilled; this failure consumes
    // it, so the peer is shed again immediately afterwards.
    let later = now + Duration::from_secs(60);
    limiter.record_failure(ip(1), later, 2_000);
    assert_eq!(limiter.check(ip(1), later), Err(60));
}

#[test]
fn refill_never_exceeds_the_burst_cap() {
    let limiter = LanRateLimiter::with_config(LanRateLimitConfig {
        pre_auth_burst: 2,
        pre_auth_refill_tokens: 10,
        pre_auth_refill_period: Duration::from_secs(60),
        ..small_config()
    });
    let now = Instant::now();
    limiter.check(ip(1), now).unwrap();
    limiter.check(ip(1), now).unwrap();
    // A full period would refill 10 tokens into a 2-token bucket:
    // exactly the burst is available afterwards, no stockpile.
    let later = now + Duration::from_secs(60);
    assert_eq!(limiter.check(ip(1), later), Ok(()));
    assert_eq!(limiter.check(ip(1), later), Ok(()));
    assert!(limiter.check(ip(1), later).is_err());

    // Partial bucket plus a refill that overshoots the cap: one of
    // three tokens spent, 2.5 refilled, still only the burst of
    // three is available (no stockpiled fourth token).
    let limiter = LanRateLimiter::with_config(LanRateLimitConfig {
        pre_auth_burst: 3,
        pre_auth_refill_tokens: 10,
        pre_auth_refill_period: Duration::from_secs(60),
        ..small_config()
    });
    limiter.check(ip(1), now).unwrap();
    let later = now + Duration::from_secs(15);
    for _ in 0..3 {
        assert_eq!(limiter.check(ip(1), later), Ok(()));
    }
    assert!(limiter.check(ip(1), later).is_err());
}

#[test]
fn eviction_is_least_recently_seen_and_a_shed_refreshes_recency() {
    let limiter = LanRateLimiter::with_config(LanRateLimitConfig {
        max_peers: 2,
        ..small_config()
    });
    let now = Instant::now();
    limiter.check(ip(1), now).unwrap();
    limiter.check(ip(1), now).unwrap(); // ip(1) pre-auth exhausted
    limiter.check(ip(2), now + Duration::from_secs(1)).unwrap();
    // ip(1) is shed at +2s; that visit still makes it the most
    // recently seen peer, so inserting ip(3) evicts ip(2), not ip(1).
    assert!(limiter.check(ip(1), now + Duration::from_secs(2)).is_err());
    limiter.check(ip(3), now + Duration::from_secs(3)).unwrap();
    assert_eq!(limiter.peer_count(), 2);
    assert!(
        limiter.check(ip(1), now + Duration::from_secs(3)).is_err(),
        "ip(1) retained with its exhausted bucket, not evicted/reset"
    );
}

#[test]
fn eviction_prefers_a_peer_with_no_pending_summary() {
    let limiter = LanRateLimiter::with_config(LanRateLimitConfig {
        max_peers: 2,
        ..small_config()
    });
    let now = Instant::now();
    // ip(1) is the oldest peer but owes a summary; ip(2) is newer
    // and owes nothing, so ip(2) is the eviction victim.
    assert!(limiter.record_failure(ip(1), now, 1_000).is_some());
    assert!(limiter.record_failure(ip(1), now, 1_001).is_none());
    limiter.check(ip(2), now + Duration::from_secs(1)).unwrap();
    limiter.check(ip(3), now + Duration::from_secs(2)).unwrap();
    assert_eq!(limiter.peer_count(), 2);
    let summaries = limiter.poll_summaries(now + Duration::from_secs(61));
    assert_eq!(summaries.len(), 1, "the owed summary survives eviction");
    assert_eq!(summaries[0].peer_ip.as_deref(), Some("192.0.2.1"));
    assert_eq!(summaries[0].count, 1);
}

#[test]
fn degenerate_zero_config_is_clamped_not_wedging() {
    let limiter = LanRateLimiter::with_config(LanRateLimitConfig {
        pre_auth_burst: 0,
        pre_auth_refill_tokens: 0,
        pre_auth_refill_period: Duration::ZERO,
        failure_burst: 0,
        failure_refill_tokens: 0,
        failure_refill_period: Duration::ZERO,
        max_peers: 0,
        aggregation_window: Duration::ZERO,
        stale_peer_idle: Duration::ZERO,
    });
    let now = Instant::now();
    // Bursts clamp to 1: the first request passes, the second sheds.
    assert_eq!(limiter.check(ip(1), now), Ok(()));
    assert_eq!(limiter.check(ip(1), now), Err(1));
    // The aggregation window clamps to 1ms: a second failure at the
    // same instant aggregates instead of reporting immediately.
    assert!(limiter.record_failure(ip(1), now, 1_000).is_some());
    assert!(limiter.record_failure(ip(1), now, 1_001).is_none());
    // Periods clamp to 1ms, so after 1ms both buckets have refilled
    // their single clamped token and the peer passes again.
    assert_eq!(limiter.check(ip(1), now + Duration::from_millis(1)), Ok(()));
}

#[test]
fn summaries_sort_by_first_failure_and_single_failures_emit_no_summary() {
    let limiter = LanRateLimiter::new();
    let now = Instant::now();
    for (peer, epoch) in [(ip(3), 3_000), (ip(1), 1_000), (ip(2), 2_000)] {
        assert!(limiter.record_failure(peer, now, epoch).is_some());
        assert!(limiter.record_failure(peer, now, epoch + 1).is_none());
    }
    // A peer with only the immediately-reported failure owes no
    // summary at all, let alone a zero-count one.
    assert!(limiter.record_failure(ip(4), now, 4_000).is_some());
    let summaries = limiter.poll_summaries(now + Duration::from_secs(61));
    let order: Vec<(&str, i64, u64)> = summaries
        .iter()
        .map(|event| {
            (
                event.peer_ip.as_deref().unwrap(),
                event.first_at,
                event.count,
            )
        })
        .collect();
    assert_eq!(
        order,
        vec![
            ("192.0.2.1", 1_000, 1),
            ("192.0.2.2", 2_000, 1),
            ("192.0.2.3", 3_000, 1),
        ]
    );
}

#[test]
fn sweep_keeps_a_peer_whose_bucket_has_not_refilled_full() {
    let now = Instant::now();
    // Failure bucket still short of full past the stale threshold:
    // sweeping would hand the returning peer a fresh allowance.
    let limiter = LanRateLimiter::with_config(LanRateLimitConfig {
        pre_auth_burst: 1,
        pre_auth_refill_tokens: 1,
        pre_auth_refill_period: Duration::from_secs(60),
        failure_burst: 2,
        failure_refill_tokens: 1,
        failure_refill_period: Duration::from_secs(3600),
        aggregation_window: Duration::from_secs(10),
        stale_peer_idle: Duration::from_secs(60),
        ..small_config()
    });
    limiter.record_failure(ip(1), now, 1_000);
    assert!(
        limiter
            .poll_summaries(now + Duration::from_secs(61))
            .is_empty()
    );
    assert_eq!(limiter.peer_count(), 1, "failure bucket not full: kept");

    // Same for the pre-auth bucket.
    let limiter = LanRateLimiter::with_config(LanRateLimitConfig {
        pre_auth_burst: 2,
        pre_auth_refill_tokens: 1,
        pre_auth_refill_period: Duration::from_secs(3600),
        failure_burst: 1,
        failure_refill_tokens: 1,
        failure_refill_period: Duration::from_secs(60),
        aggregation_window: Duration::from_secs(10),
        stale_peer_idle: Duration::from_secs(60),
        ..small_config()
    });
    limiter.check(ip(1), now).unwrap();
    assert!(
        limiter
            .poll_summaries(now + Duration::from_secs(61))
            .is_empty()
    );
    assert_eq!(limiter.peer_count(), 1, "pre-auth bucket not full: kept");

    // An open aggregation window (even with nothing pending) keeps
    // the peer: sweeping it would make the next failure report
    // immediately instead of folding into the window.
    let limiter = LanRateLimiter::with_config(LanRateLimitConfig {
        pre_auth_burst: 1,
        pre_auth_refill_tokens: 1,
        pre_auth_refill_period: Duration::from_secs(60),
        failure_burst: 2,
        failure_refill_tokens: 2,
        failure_refill_period: Duration::from_secs(60),
        aggregation_window: Duration::from_secs(3600),
        stale_peer_idle: Duration::from_secs(60),
        ..small_config()
    });
    assert!(limiter.record_failure(ip(1), now, 1_000).is_some());
    assert!(
        limiter
            .poll_summaries(now + Duration::from_secs(61))
            .is_empty()
    );
    assert_eq!(limiter.peer_count(), 1, "open window: kept");
    assert!(
        limiter
            .record_failure(ip(1), now + Duration::from_secs(62), 2_000)
            .is_none(),
        "still inside the original window"
    );
}

#[test]
fn queued_summary_survives_cap_pressure_from_a_new_peer() {
    let limiter = LanRateLimiter::with_config(LanRateLimitConfig {
        pre_auth_burst: 10,
        pre_auth_refill_tokens: 10,
        pre_auth_refill_period: Duration::from_secs(60),
        failure_burst: 10,
        failure_refill_tokens: 10,
        failure_refill_period: Duration::from_secs(60),
        max_peers: 2,
        aggregation_window: Duration::from_secs(10),
        stale_peer_idle: Duration::from_secs(60),
        ..small_config()
    });
    let now = Instant::now();
    // ip(1) queues a summary via window rollover, then goes idle
    // past the stale threshold with both buckets refilled full.
    assert!(limiter.record_failure(ip(1), now, 1_000).is_some());
    assert!(limiter.record_failure(ip(1), now, 1_001).is_none());
    assert!(
        limiter
            .record_failure(ip(1), now + Duration::from_secs(11), 2_000)
            .is_some()
    );
    limiter.check(ip(2), now + Duration::from_secs(70)).unwrap();
    // Inserting ip(3) at cap must not sweep ip(1) and lose the
    // queued count; ip(2), owing nothing, is evicted instead.
    limiter.check(ip(3), now + Duration::from_secs(72)).unwrap();
    assert_eq!(limiter.peer_count(), 2);
    let summaries = limiter.poll_summaries(now + Duration::from_secs(72));
    assert_eq!(summaries.len(), 1);
    assert_eq!(summaries[0].peer_ip.as_deref(), Some("192.0.2.1"));
    assert_eq!(summaries[0].count, 1);
    assert_eq!(summaries[0].first_at, 1_000);
    assert_eq!(summaries[0].last_at, 1_001);
}

#[tokio::test]
async fn middleware_non_401_errors_do_not_consume_the_failure_bucket() {
    let sink = Arc::new(RecordingSink::default());
    let status = Arc::new(AtomicU16::new(403));
    let inner_runs = Arc::new(AtomicUsize::new(0));
    let app = middleware_app(
        LanRateLimitConfig {
            pre_auth_burst: 100,
            failure_burst: 1,
            failure_refill_tokens: 1,
            failure_refill_period: Duration::from_secs(3600),
            ..small_config()
        },
        Some(Arc::clone(&sink)),
        Arc::clone(&status),
        Arc::clone(&inner_runs),
    );
    let peer: SocketAddr = "192.0.2.1:41000".parse().unwrap();
    // Only 401 is an authentication failure: 403/500 responses must
    // neither emit security events nor burn the single failure
    // token, so no later request sheds on their account.
    for code in [403, 500, 403] {
        status.store(code, Ordering::SeqCst);
        let resp = app
            .clone()
            .oneshot(probe(Some(peer), "", ""))
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), code);
    }
    assert_eq!(inner_runs.load(Ordering::SeqCst), 3);
    assert!(sink.events.lock().unwrap().is_empty());
}

/// Extreme configured durations must not panic the limiter:
/// `window.started + aggregation_window` (and the stale-sweep
/// twin `last_seen + stale_peer_idle`) overflow `Instant` for a
/// `Duration::MAX` window, and the panic would land in the
/// middleware on every subsequent LAN request — poll runs before
/// the gate — turning a degenerate config into a dead mount.
/// `sanitised()` already clamps degenerate zero values; the
/// deadline arithmetic itself must treat an unrepresentable
/// deadline as "never", not crash. A never-expiring aggregation
/// window keeps folding failures into the pending summary, and a
/// never-stale peer is simply never swept.
#[test]
fn extreme_configured_durations_never_panic_the_limiter() {
    let limiter = LanRateLimiter::with_config(LanRateLimitConfig {
        aggregation_window: Duration::MAX,
        stale_peer_idle: Duration::MAX,
        pre_auth_refill_period: Duration::MAX,
        failure_refill_period: Duration::MAX,
        ..LanRateLimitConfig::default()
    });
    let now = Instant::now();
    let peer = ip(7);
    assert!(limiter.check(peer, now).is_ok());
    let first = limiter.record_failure(peer, now, 1_700_000_000);
    assert_eq!(first.map(|event| event.count), Some(1));
    // Second failure inside the never-expiring window folds into
    // the pending summary instead of panicking on the deadline.
    assert!(limiter.record_failure(peer, now, 1_700_000_001).is_none());
    // Polling neither expires the window nor sweeps the peer.
    assert!(limiter.poll_summaries(now).is_empty());
    assert_eq!(limiter.peer_count(), 1);
    // The gate still answers after all of that.
    assert!(limiter.check(peer, now).is_ok());
}
