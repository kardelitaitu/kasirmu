use super::*;
use std::time::Duration;

#[tokio::test]
async fn token_bucket_allows_initial_burst() {
    let mut bucket = TokenBucket::new(100, 100.0 / 60.0);
    for i in 0..100 {
        assert!(bucket.try_consume(), "request {i} should be allowed");
    }
    // 101st request should be denied immediately
    assert!(!bucket.try_consume(), "101st request should be denied");
}

#[tokio::test]
async fn token_bucket_refills_over_time() {
    let mut bucket = TokenBucket::new(10, 10.0); // 10 tokens, refill 10/sec

    // Consume all 10
    for _ in 0..10 {
        assert!(bucket.try_consume());
    }
    assert!(!bucket.try_consume(), "11th should be denied");

    // Advance time by 500ms (should have 5 tokens)
    bucket.last_refill = Instant::now()
        .checked_sub(Duration::from_millis(500))
        .unwrap();
    assert!(bucket.try_consume(), "should have refilled after 500ms");
    assert!(bucket.try_consume());
    assert!(bucket.try_consume());
    assert!(bucket.try_consume());
    assert!(bucket.try_consume());
    assert!(!bucket.try_consume(), "6th after refill should be denied");
}

#[tokio::test]
async fn token_bucket_respects_capacity() {
    let mut bucket = TokenBucket::new(5, 100.0); // cap 5, refill 100/sec

    // Advance time by 1 hour (should have capacity'd tokens)
    bucket.last_refill = Instant::now()
        .checked_sub(Duration::from_secs(3600))
        .unwrap();
    bucket.refill();
    assert!(
        (bucket.tokens - 5.0).abs() < f64::EPSILON,
        "should be capped at 5, got {}",
        bucket.tokens
    );
}

#[tokio::test]
async fn token_bucket_time_until_token() {
    let mut bucket = TokenBucket::new(1, 1.0); // 1 token, refill 1/sec

    // Consume the only token
    assert!(bucket.try_consume());
    assert!(!bucket.try_consume());

    // Time until next token should be ~1 second
    let wait = bucket.time_until_token();
    assert!(wait > 0.9 && wait < 1.1, "wait should be ~1s, got {wait}s");
}

#[tokio::test]
async fn rate_limiter_allows_within_limit() {
    let limiter = RateLimiterState::new();

    for i in 0..100 {
        let result = limiter.check_rate_limit("tenant-a", "/api/sync/push").await;
        assert!(
            result.is_ok(),
            "request {i} should be allowed, got: {result:?}"
        );
    }

    // 101st should be rate-limited
    let result = limiter.check_rate_limit("tenant-a", "/api/sync/push").await;
    assert!(result.is_err(), "101st request should be rate-limited");
}

#[tokio::test]
async fn rate_limiter_isolates_tenants() {
    let limiter = RateLimiterState::new();

    // Exhaust tenant-a's push limit
    for _ in 0..100 {
        assert!(
            limiter
                .check_rate_limit("tenant-a", "/api/sync/push")
                .await
                .is_ok()
        );
    }
    assert!(
        limiter
            .check_rate_limit("tenant-a", "/api/sync/push")
            .await
            .is_err()
    );

    // Tenant-b should still have its own bucket (unaffected)
    for _ in 0..100 {
        assert!(
            limiter
                .check_rate_limit("tenant-b", "/api/sync/push")
                .await
                .is_ok(),
            "tenant-b should have its own limit"
        );
    }
    assert!(
        limiter
            .check_rate_limit("tenant-b", "/api/sync/push")
            .await
            .is_err()
    );
}

#[tokio::test]
async fn rate_limiter_isolates_endpoints() {
    let limiter = RateLimiterState::new();

    // Exhaust push limit
    for _ in 0..100 {
        assert!(
            limiter
                .check_rate_limit("t", "/api/sync/push")
                .await
                .is_ok()
        );
    }
    assert!(
        limiter
            .check_rate_limit("t", "/api/sync/push")
            .await
            .is_err()
    );

    // Pull should still be allowed (different limit)
    for _ in 0..300 {
        assert!(
            limiter
                .check_rate_limit("t", "/api/sync/pull")
                .await
                .is_ok(),
            "pull should have its own limit"
        );
    }
    assert!(
        limiter
            .check_rate_limit("t", "/api/sync/pull")
            .await
            .is_err()
    );
}

#[tokio::test]
async fn rate_limiter_unknown_path_allowed() {
    let limiter = RateLimiterState::new();
    let result = limiter.check_rate_limit("t", "/api/unknown").await;
    assert!(result.is_ok(), "unknown paths should be allowed");
}

#[tokio::test]
async fn rate_limiter_snapshot_limit() {
    let limiter = RateLimiterState::new();

    for i in 0..50 {
        assert!(
            limiter
                .check_rate_limit("t", "/api/sync/snapshot")
                .await
                .is_ok(),
            "snapshot request {i} should be allowed"
        );
    }
    assert!(
        limiter
            .check_rate_limit("t", "/api/sync/snapshot")
            .await
            .is_err(),
        "51st snapshot should be rate-limited"
    );
}

#[tokio::test]
async fn rate_limiter_cleanup_removes_stale() {
    let limiter = RateLimiterState::new();

    // Create some buckets by making requests
    assert!(
        limiter
            .check_rate_limit("t1", "/api/sync/push")
            .await
            .is_ok()
    );
    assert!(
        limiter
            .check_rate_limit("t2", "/api/sync/pull")
            .await
            .is_ok()
    );

    assert_eq!(limiter.bucket_count().await, 2);

    // Cleanup with zero max_age (forces removal)
    limiter.cleanup_stale_buckets(Duration::from_secs(0)).await;
    assert_eq!(limiter.bucket_count().await, 0);
}

#[tokio::test]
async fn rate_limiter_cleanup_preserves_recent() {
    let limiter = RateLimiterState::new();

    assert!(
        limiter
            .check_rate_limit("t1", "/api/sync/push")
            .await
            .is_ok()
    );
    assert_eq!(limiter.bucket_count().await, 1);

    // Cleanup with 1 hour max_age (should NOT remove recent buckets)
    limiter
        .cleanup_stale_buckets(Duration::from_secs(3600))
        .await;
    assert_eq!(limiter.bucket_count().await, 1);
}

/// Sharding (SOTA finding E): concurrent requests across many tenants
/// must not corrupt buckets or deadlock, and each tenant keeps its own
/// limit even under parallel load. This exercises the per-shard locks —
/// a single shared `RwLock` would serialize but still pass; the point is
/// the sharded structure stays correct under contention.
#[tokio::test]
async fn rate_limiter_sharded_concurrent_tenants_stay_isolated() {
    let limiter = RateLimiterState::new();

    // 64 tenants × 100 concurrent pushes each (limit 100/min) — all must
    // be allowed; the 101st from any tenant must be rejected.
    let mut handles = Vec::new();
    for t in 0..64 {
        let limiter = limiter.clone();
        handles.push(tokio::spawn(async move {
            let tenant = format!("shard-tenant-{t}");
            for i in 0..100 {
                let result = limiter.check_rate_limit(&tenant, "/api/sync/push").await;
                assert!(
                    result.is_ok(),
                    "tenant {tenant} request {i} should be allowed"
                );
            }
            let result = limiter.check_rate_limit(&tenant, "/api/sync/push").await;
            assert!(
                result.is_err(),
                "tenant {tenant} 101st request should be rate-limited"
            );
        }));
    }
    for handle in handles {
        handle.await.unwrap();
    }

    // 64 tenants × 1 endpoint bucket each.
    assert_eq!(limiter.bucket_count().await, 64);
}

/// Two concurrent requests for the SAME bucket must not double-consume:
/// exactly 100 of 101 parallel attempts succeed for a 100-token bucket.
#[tokio::test]
async fn rate_limiter_sharded_same_bucket_parallel_consumption() {
    let limiter = RateLimiterState::new();

    let mut handles = Vec::new();
    for _ in 0..101 {
        let limiter = limiter.clone();
        handles.push(tokio::spawn(async move {
            limiter
                .check_rate_limit("single-tenant", "/api/sync/push")
                .await
                .is_ok()
        }));
    }
    let results: Vec<bool> = {
        let mut acc = Vec::with_capacity(handles.len());
        for handle in handles {
            acc.push(handle.await.unwrap());
        }
        acc
    };
    let allowed = results.iter().filter(|ok| **ok).count();
    assert_eq!(allowed, 100, "exactly 100 of 101 parallel attempts allowed");
}

/// Cleanup must sweep EVERY shard, not just shard 0. Create enough
/// buckets to span all 16 shards, then force-remove them all with
/// `max_age = 0` — a cleanup that only touches one shard would leave
/// buckets behind and `bucket_count` would be non-zero.
#[tokio::test]
async fn rate_limiter_cleanup_sweeps_all_shards() {
    let limiter = RateLimiterState::new();

    // 512 tenants × push endpoint — with 16 shards and a 512/16 spread
    // this comfortably hits every shard (DefaultHasher distributes well).
    for i in 0..512 {
        assert!(
            limiter
                .check_rate_limit(&format!("sweep-tenant-{i}"), "/api/sync/push")
                .await
                .is_ok()
        );
    }
    assert_eq!(limiter.bucket_count().await, 512);

    // Force-remove everything: every shard must be swept.
    limiter.cleanup_stale_buckets(Duration::from_secs(0)).await;
    assert_eq!(
        limiter.bucket_count().await,
        0,
        "cleanup must sweep all shards, not just one"
    );
}

/// The shard index must be a deterministic function of the bucket key:
/// different tenant/endpoint keys land in different shards (the whole
/// point of sharding), and the same key always lands in the same shard.
#[tokio::test]
async fn rate_limiter_shards_distribute_keys() {
    let limiter = RateLimiterState::new();

    // Collect the shard index for a spread of keys via the internal
    // shard_for helper (test module is a child of rate_limit).
    let mut shard_indexes = std::collections::HashSet::new();
    for i in 0..256 {
        let key = format!("tenant-{i}|/api/sync/push");
        let shard = limiter.shard_for(&key);
        // Fingerprint the shard by its Arc address.
        shard_indexes.insert(Arc::as_ptr(&shard) as usize);
    }

    assert!(
        shard_indexes.len() > 1,
        "256 keys must spread across more than one shard, got {}",
        shard_indexes.len()
    );

    // Determinism: the same key always maps to the same shard.
    let key = "deterministic-tenant|/api/sync/pull";
    let a = Arc::as_ptr(&limiter.shard_for(key)) as usize;
    let b = Arc::as_ptr(&limiter.shard_for(key)) as usize;
    assert_eq!(a, b, "shard_for must be deterministic per key");
}

/// Token-mint rate limiting (per-IP) must stay correct under concurrency:
/// 8 IPs × parallel mints, each capped at 30/min independently — no
/// cross-IP leakage even when the sharded buckets are contended.
#[tokio::test]
async fn token_mint_concurrent_ips_stay_isolated() {
    let limiter = RateLimiterState::new();

    let mut handles = Vec::new();
    for ip in 0..8 {
        let limiter = limiter.clone();
        handles.push(tokio::spawn(async move {
            let ip = format!("203.0.113.{ip}");
            for _ in 0..30 {
                if limiter.check_token_rate_limit(&ip).await.is_err() {
                    return false;
                }
            }
            // 31st must be blocked.
            limiter.check_token_rate_limit(&ip).await.is_err()
        }));
    }
    for handle in handles {
        assert!(handle.await.unwrap(), "each IP must allow 30 then block");
    }
    assert_eq!(limiter.bucket_count().await, 8);
}

#[tokio::test]
async fn rate_limiter_retry_after_header_value() {
    let limiter = RateLimiterState::new();

    // Exhaust tenant's push limit
    for _ in 0..100 {
        let _ = limiter
            .check_rate_limit("retry-tenant", "/api/sync/push")
            .await;
    }

    let result = limiter
        .check_rate_limit("retry-tenant", "/api/sync/push")
        .await;
    match result {
        Err(retry_after) => {
            // Should be a positive number (at least some fraction of a second)
            assert!(
                retry_after > 0.0,
                "retry-after should be positive, got {retry_after}"
            );
        }
        Ok(_) => panic!("should be rate-limited"),
    }
}

// ── Token-mint rate limiting (P8-3) ────────────────────────────

#[tokio::test]
async fn token_rate_limit_allows_then_blocks() {
    let limiter = RateLimiterState::new();
    for i in 0..30 {
        assert!(
            limiter.check_token_rate_limit("203.0.113.4").await.is_ok(),
            "mint {i} should be allowed"
        );
    }
    assert!(
        limiter.check_token_rate_limit("203.0.113.4").await.is_err(),
        "31st mint should be rate-limited"
    );
}

#[tokio::test]
async fn token_rate_limit_isolates_ips() {
    let limiter = RateLimiterState::new();
    for _ in 0..30 {
        assert!(limiter.check_token_rate_limit("203.0.113.4").await.is_ok());
    }
    assert!(limiter.check_token_rate_limit("203.0.113.4").await.is_err());
    assert!(
        limiter.check_token_rate_limit("203.0.113.5").await.is_ok(),
        "a different IP has its own bucket"
    );
}

#[test]
fn client_ip_prefers_x_forwarded_for() {
    let req = Request::builder()
        .uri("/api/v1/tokens")
        .header("x-forwarded-for", "203.0.113.9, 10.0.0.1")
        .header("x-real-ip", "198.51.100.7")
        .body(axum::body::Body::empty())
        .unwrap();
    assert_eq!(client_ip(&req), "203.0.113.9");
}

#[test]
fn client_ip_prefers_an_unforgeable_peer_address() {
    // CLOUD-RATELIMIT-XFF-KEYED-01. The mint bucket keyed on the first
    // X-Forwarded-For hop, which the CLIENT controls unless the edge strips it — so
    // rotating the header dodged the 30/min limit on the endpoint that guards the
    // admin key. A PUBLIC peer address cannot be forged; only when the peer is
    // loopback/private (i.e. we are behind a proxy) is the header the better key.
    use axum::extract::ConnectInfo;
    use std::net::SocketAddr;

    let mut req = Request::builder()
        .uri("/api/v1/tokens")
        .header("x-forwarded-for", "1.2.3.4")
        .body(axum::body::Body::empty())
        .unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([203, 0, 113, 9], 5555))));
    assert_eq!(
        client_ip(&req),
        "203.0.113.9",
        "a public peer address must win over a client-supplied header"
    );
}

#[test]
fn client_ip_uses_the_forwarded_header_behind_a_private_peer() {
    use axum::extract::ConnectInfo;
    use std::net::SocketAddr;

    let mut req = Request::builder()
        .uri("/api/v1/tokens")
        .header("x-forwarded-for", "1.2.3.4, 10.0.0.1")
        .body(axum::body::Body::empty())
        .unwrap();
    req.extensions_mut()
        .insert(ConnectInfo(SocketAddr::from(([10, 0, 0, 1], 5555))));
    assert_eq!(
        client_ip(&req),
        "1.2.3.4",
        "behind a proxy the forwarded hop is the only per-client signal"
    );
}

#[test]
fn client_ip_falls_back_to_x_real_ip_then_unknown() {
    let req = Request::builder()
        .uri("/api/v1/tokens")
        .header("x-real-ip", "198.51.100.7")
        .body(axum::body::Body::empty())
        .unwrap();
    assert_eq!(client_ip(&req), "198.51.100.7");

    let bare = Request::builder()
        .uri("/api/v1/tokens")
        .body(axum::body::Body::empty())
        .unwrap();
    assert_eq!(client_ip(&bare), "unknown");
}

#[test]
fn client_ip_rejects_garbage_forwarded_values() {
    // Behind a private peer the forwarded header is the bucket key, so a
    // value that does not parse as an IP must not mint a fresh bucket per
    // request: rotating garbage strings would dodge the mint limit and
    // grow the bucket map. Non-IP values collapse to the shared bucket.
    for header in ["not-an-ip", "1.2.3.4.5", "x".repeat(64).as_str()] {
        let req = Request::builder()
            .uri("/api/v1/tokens")
            .header("x-forwarded-for", header)
            .body(axum::body::Body::empty())
            .unwrap();
        assert_eq!(client_ip(&req), "unknown", "garbage XFF {header:?}");
    }
    let req = Request::builder()
        .uri("/api/v1/tokens")
        .header("x-real-ip", "also-not-an-ip")
        .body(axum::body::Body::empty())
        .unwrap();
    assert_eq!(client_ip(&req), "unknown", "garbage X-Real-IP");
    // A parseable IPv6 forwarded hop still keys per client.
    let req = Request::builder()
        .uri("/api/v1/tokens")
        .header("x-forwarded-for", "2001:db8::1, 10.0.0.1")
        .body(axum::body::Body::empty())
        .unwrap();
    assert_eq!(client_ip(&req), "2001:db8::1");
}

#[tokio::test]
async fn payment_routes_are_rate_limited_per_tenant() {
    // payment_router layers rate_limit_middleware, but RATE_LIMITS had
    // no payment prefix, so check_rate_limit answered Ok forever: a
    // tenant token could mint QRIS charges (an upstream Midtrans call
    // each) without bound.
    let limiter = RateLimiterState::new();
    for i in 0..60 {
        let result = limiter
            .check_rate_limit("tenant-a", "/api/payment/midtrans/qris")
            .await;
        assert!(result.is_ok(), "request {i} should be allowed");
    }
    let result = limiter
        .check_rate_limit("tenant-a", "/api/payment/midtrans/qris")
        .await;
    assert!(result.is_err(), "61st payment request should be limited");
    // Another tenant keeps its own bucket.
    assert!(
        limiter
            .check_rate_limit("tenant-b", "/api/payment/midtrans/qris")
            .await
            .is_ok()
    );
}

// ── IPv6 / IPv4-mapped proxy peers ────────────────────────────────

fn request_with_peer(peer: &str) -> Request<axum::body::Body> {
    use axum::extract::ConnectInfo;
    use std::net::SocketAddr;

    let mut req = Request::builder()
        .uri("/api/v1/tokens")
        .header("x-forwarded-for", "198.51.100.23, 10.0.0.1")
        .body(axum::body::Body::empty())
        .unwrap();
    let addr: SocketAddr = format!("[{peer}]:5555")
        .parse()
        .unwrap_or_else(|_| format!("{peer}:5555").parse().expect("peer addr"));
    req.extensions_mut().insert(ConnectInfo(addr));
    req
}

/// A proxy on a dual-stack socket presents IPv4 clients as IPv4-mapped
/// IPv6 peers (`::ffff:10.0.0.1`). `Ipv6Addr::is_loopback` and friends do
/// not see through the mapping, so a mapped private/loopback proxy peer
/// was classified as a public client: the forwarded hop was ignored and
/// every client behind that proxy shared ONE mint bucket keyed on the
/// proxy itself — 30 attempts a minute for the whole deployment, and a
/// trivial lockout of legitimate token minting by any one caller.
#[test]
fn client_ip_sees_through_ipv4_mapped_proxy_peers() {
    for peer in ["::ffff:10.0.0.1", "::ffff:127.0.0.1", "::ffff:192.168.1.1"] {
        assert_eq!(
            client_ip(&request_with_peer(peer)),
            "198.51.100.23",
            "mapped proxy peer {peer} must defer to the forwarded hop"
        );
    }
    // A mapped PUBLIC peer is still unforgeable and still wins.
    assert_eq!(
        client_ip(&request_with_peer("::ffff:203.0.113.9")),
        "::ffff:203.0.113.9",
        "a mapped public peer must win over a client-supplied header"
    );
}

/// Native IPv6 proxy peers: loopback, unique-local and link-local defer
/// to the forwarded hop; a public IPv6 peer wins over the header.
#[test]
fn client_ip_classifies_native_ipv6_peers() {
    for peer in ["::1", "fd00::1", "fe80::1"] {
        assert_eq!(
            client_ip(&request_with_peer(peer)),
            "198.51.100.23",
            "IPv6 proxy peer {peer} must defer to the forwarded hop"
        );
    }
    assert_eq!(
        client_ip(&request_with_peer("2001:db8::9")),
        "2001:db8::9",
        "a public IPv6 peer must win over a client-supplied header"
    );
}

// ── Background cleanup task ───────────────────────────────────────

/// Backdate every bucket so the next sweep sees them as stale.
async fn backdate_all_buckets(limiter: &RateLimiterState, age: Duration) {
    for shard in limiter.shards.iter() {
        for bucket in shard.write().await.values_mut() {
            bucket.last_refill = Instant::now().checked_sub(age).unwrap();
        }
    }
}

/// The cleanup task is the only thing bounding bucket-map growth from
/// rotating tenant/IP keys. Past the lazy threshold it must actually
/// sweep stale buckets on its interval; a task that never sweeps (or
/// dies on spawn) leaks one bucket per key forever.
#[tokio::test(start_paused = true)]
async fn cleanup_task_sweeps_stale_buckets_past_the_threshold() {
    let limiter = RateLimiterState::new();
    for i in 0..501 {
        limiter
            .check_token_rate_limit(&format!("198.51.100.{i}"))
            .await
            .expect("first mint per IP allowed");
    }
    assert_eq!(limiter.bucket_count().await, 501);
    backdate_all_buckets(&limiter, Duration::from_secs(301)).await;

    let stop = start_rate_limit_cleanup(limiter.clone());
    // Let the spawned task register its interval timer before advancing
    // paused time, or the sleep starts after the advance and never fires.
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    tokio::time::advance(Duration::from_secs(121)).await;
    for _ in 0..100 {
        if limiter.bucket_count().await == 0 {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert_eq!(
        limiter.bucket_count().await,
        0,
        "stale buckets past the threshold must be swept on the interval"
    );
    drop(stop); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
}

/// Below the lazy threshold the sweep is deliberately skipped (the map
/// is small; taking every shard lock each interval buys nothing) — pin
/// the threshold so it cannot silently become an unconditional sweep
/// that also evicts buckets a slow-but-live tenant is still using.
#[tokio::test(start_paused = true)]
async fn cleanup_task_leaves_a_small_bucket_map_alone() {
    let limiter = RateLimiterState::new();
    for i in 0..10 {
        limiter
            .check_token_rate_limit(&format!("203.0.113.{i}"))
            .await
            .expect("first mint per IP allowed");
    }
    backdate_all_buckets(&limiter, Duration::from_secs(301)).await;

    let stop = start_rate_limit_cleanup(limiter.clone());
    // Let the spawned task register its interval timer before advancing
    // paused time, or the sleep starts after the advance and never fires.
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    tokio::time::advance(Duration::from_secs(121)).await;
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    assert_eq!(
        limiter.bucket_count().await,
        10,
        "a small bucket map is left for the direct cleanup path"
    );
    // Dropping the sender is the documented stop signal; the task must
    // observe it rather than sweeping forever after shutdown begins.
    drop(stop); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    assert_eq!(limiter.bucket_count().await, 10);
}

#[tokio::test]
async fn time_until_token_scales_inversely_with_refill_rate() {
    // The existing pin uses refill 1.0/sec, where deficit/refill and
    // deficit*refill agree. A slower refill must wait LONGER, a faster
    // one sooner: Retry-After is what a throttled terminal obeys.
    let mut slow = TokenBucket::new(1, 0.5);
    assert!(slow.try_consume());
    let wait = slow.time_until_token();
    assert!(
        wait > 1.9 && wait < 2.1,
        "0.5/sec refill waits ~2s, got {wait}"
    );

    let mut fast = TokenBucket::new(1, 4.0);
    assert!(fast.try_consume());
    let wait = fast.time_until_token();
    assert!(
        wait > 0.2 && wait < 0.3,
        "4/sec refill waits ~0.25s, got {wait}"
    );

    // A bucket holding a token owes no wait at all.
    assert_eq!(TokenBucket::new(1, 0.5).time_until_token(), 0.0);
}
