//! Per-peer rate limiting for the LAN mount (ADR-88 D6) with
//! aggregated authentication-failure audit events (ADR-88 D7).
//!
//! Two token buckets per socket peer:
//!
//! - a **pre-auth** bucket checked on every request before routing
//!   reaches the credential verifier (burst 60, refill 300/minute):
//!   generous for an accounting poller, fatal to a scanner;
//! - a stricter **failure** bucket counting authentication failures
//!   only (20 per 5 minutes): credential probing throttles hard,
//!   while successes never consume it, so a legitimate integration
//!   is not punished for working.
//!
//! Buckets key on the TCP peer address from `ConnectInfo` and
//! nothing else. Forwarding headers are never read on this mount:
//! every LAN peer is private, so proxy-style header trust would
//! hand bucket rotation to the caller. A request with no
//! `ConnectInfo` (a wiring fault — the door always inserts it)
//! shares one sentinel bucket, so the failure mode is bounded
//! shedding, never an unlimited pass.
//!
//! Shedding consumes nothing: when either bucket is exhausted the
//! request is refused with `429` + `Retry-After` and neither
//! bucket is debited, so a peer shed by the failure bucket keeps
//! its pre-auth tokens for when the failure bucket refills.
//!
//! Failure audit events aggregate instead of flooding: the first
//! failure in a 60-second window is reported immediately and the
//! window's remainder folds into one summary carrying the count
//! and the window's first/last timestamps. The count is preserved
//! exactly (immediate 1 + summary remainder = total failures) —
//! events are throttled, never dropped — unless the peer map cap
//! forces eviction of a peer with a pending summary, where bounded
//! memory wins over a summary nobody polled for.
//!
//! Bucket state is bounded: stale peers (idle past 10 minutes with
//! both buckets refilled full and no pending summary) are swept,
//! and the map is capped, evicting least-recently-seen peers
//! (preferring peers with no pending summary). The limiter itself
//! must not become a memory-exhaustion door.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::extract::{ConnectInfo, Request, State};
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::api_audit::{AuditSink, LanSecurityEvent};
use foundation::time_verdict::{Boundary, deadline_verdict};

/// Pre-auth burst: requests a peer may make back-to-back before the
/// refill rate binds (ADR-88 D6).
pub const LAN_PRE_AUTH_BURST: u32 = 60;
/// Pre-auth refill tokens per [`LAN_PRE_AUTH_REFILL_PERIOD`]
/// (ADR-88 D6: 300/minute).
pub const LAN_PRE_AUTH_REFILL_TOKENS: u32 = 300;
/// Pre-auth refill period (ADR-88 D6).
pub const LAN_PRE_AUTH_REFILL_PERIOD: Duration = Duration::from_secs(60);
/// Authentication-failure burst per peer (ADR-88 D6).
pub const LAN_FAILURE_BURST: u32 = 20;
/// Failure refill tokens per [`LAN_FAILURE_REFILL_PERIOD`]
/// (ADR-88 D6: 20 per 5 minutes, i.e. one token per 15 seconds).
pub const LAN_FAILURE_REFILL_TOKENS: u32 = 20;
/// Failure refill period (ADR-88 D6).
pub const LAN_FAILURE_REFILL_PERIOD: Duration = Duration::from_secs(300);
/// Hard cap on tracked peers; past it the least-recently-seen peer
/// is evicted so bucket state stays bounded under a spoofed-source
/// flood.
pub const LAN_RATE_LIMIT_MAX_PEERS: usize = 1024;
/// Authentication-failure aggregation window (ADR-88 D7): first
/// failure reported immediately, the remainder summarised.
pub const LAN_FAILURE_AGGREGATION_WINDOW: Duration = Duration::from_secs(60);
/// Idle time after which a peer with full buckets and no pending
/// summary is swept from the map.
pub const LAN_PEER_STALE_IDLE: Duration = Duration::from_secs(600);

/// Bucket key for a request that arrives without `ConnectInfo`.
/// The door always inserts the extension, so this is a wiring-fault
/// fallback: one shared, bounded bucket rather than no limiting.
pub const MISSING_PEER_SENTINEL: IpAddr = IpAddr::V4(Ipv4Addr::new(0, 0, 0, 0));

/// Mount surface stamped on every security event this module emits.
const LAN_SURFACE: &str = "lan";

/// Tunable shape of [`LanRateLimiter`]. [`Default`] is exactly the
/// ADR-88 D6/D7 shape; tests shrink the buckets so shedding is
/// reachable in a handful of requests.
#[derive(Debug, Clone, Copy)]
pub struct LanRateLimitConfig {
    /// Pre-auth burst capacity, in requests.
    pub pre_auth_burst: u32,
    /// Pre-auth tokens refilled per `pre_auth_refill_period`.
    pub pre_auth_refill_tokens: u32,
    /// Pre-auth refill period.
    pub pre_auth_refill_period: Duration,
    /// Authentication-failure burst capacity, in failures.
    pub failure_burst: u32,
    /// Failure tokens refilled per `failure_refill_period`.
    pub failure_refill_tokens: u32,
    /// Failure refill period.
    pub failure_refill_period: Duration,
    /// Hard cap on tracked peers.
    pub max_peers: usize,
    /// Failure aggregation window.
    pub aggregation_window: Duration,
    /// Idle time before a full-bucket peer is swept.
    pub stale_peer_idle: Duration,
}

impl Default for LanRateLimitConfig {
    fn default() -> Self {
        Self {
            pre_auth_burst: LAN_PRE_AUTH_BURST,
            pre_auth_refill_tokens: LAN_PRE_AUTH_REFILL_TOKENS,
            pre_auth_refill_period: LAN_PRE_AUTH_REFILL_PERIOD,
            failure_burst: LAN_FAILURE_BURST,
            failure_refill_tokens: LAN_FAILURE_REFILL_TOKENS,
            failure_refill_period: LAN_FAILURE_REFILL_PERIOD,
            max_peers: LAN_RATE_LIMIT_MAX_PEERS,
            aggregation_window: LAN_FAILURE_AGGREGATION_WINDOW,
            stale_peer_idle: LAN_PEER_STALE_IDLE,
        }
    }
}

impl LanRateLimitConfig {
    /// Clamp degenerate values so the token math never divides by
    /// zero and a zero burst cannot wedge a peer forever.
    fn sanitised(mut self) -> Self {
        self.pre_auth_burst = self.pre_auth_burst.max(1);
        self.pre_auth_refill_tokens = self.pre_auth_refill_tokens.max(1);
        self.failure_burst = self.failure_burst.max(1);
        self.failure_refill_tokens = self.failure_refill_tokens.max(1);
        self.max_peers = self.max_peers.max(1);
        for period in [
            &mut self.pre_auth_refill_period,
            &mut self.failure_refill_period,
            &mut self.aggregation_window,
        ] {
            if period.is_zero() {
                *period = Duration::from_millis(1);
            }
        }
        self
    }
}

/// One token bucket in integer milli-tokens, so refill arithmetic
/// is exact and deterministic under an injected clock: 5 tokens per
/// second is 5 milli-tokens per millisecond, with the division
/// remainder carried instead of rounded away.
struct Bucket {
    tokens_milli: u64,
    remainder: u128,
    last_refill: Instant,
}

impl Bucket {
    fn full(burst: u32, now: Instant) -> Self {
        Self {
            tokens_milli: u64::from(burst) * 1000,
            remainder: 0,
            last_refill: now,
        }
    }

    fn refill(&mut self, now: Instant, burst: u32, refill_tokens: u32, period: Duration) {
        let cap_milli = u64::from(burst) * 1000;
        if self.tokens_milli >= cap_milli {
            self.tokens_milli = cap_milli;
            self.remainder = 0;
            self.last_refill = now;
            return;
        }
        let elapsed_millis = now.saturating_duration_since(self.last_refill).as_millis();
        if elapsed_millis == 0 {
            return;
        }
        self.last_refill = now;
        let numerator = elapsed_millis * u128::from(refill_tokens) * 1000 + self.remainder;
        let denominator = period.as_millis().max(1);
        let added_milli = numerator / denominator;
        self.remainder = numerator % denominator;
        if added_milli >= u128::from(cap_milli) {
            self.tokens_milli = cap_milli;
        } else {
            self.tokens_milli = (self.tokens_milli + added_milli as u64).min(cap_milli);
        }
        if self.tokens_milli >= cap_milli {
            self.remainder = 0;
        }
    }

    /// True when at least one whole token is available.
    fn has_token(&self) -> bool {
        self.tokens_milli >= 1000
    }

    /// Seconds until one whole token refills, ceiling, minimum 1 —
    /// the `Retry-After` value for a shed request.
    fn retry_after_secs(&self, refill_tokens: u32, period: Duration) -> u64 {
        let deficit_milli = 1000u128.saturating_sub(u128::from(self.tokens_milli));
        let period_millis = period.as_millis().max(1);
        let rate = u128::from(refill_tokens.max(1)) * 1000;
        let wait_millis = (deficit_milli * period_millis).div_ceil(rate);
        u64::try_from(wait_millis.div_ceil(1000))
            .unwrap_or(u64::MAX)
            .max(1)
    }
}

/// One open aggregation window: the first failure was already
/// reported; `pending` counts the remainder owed a summary.
struct AggregationWindow {
    started: Instant,
    first_at: i64,
    last_at: i64,
    pending: u64,
}

struct PeerState {
    pre_auth: Bucket,
    failure: Bucket,
    last_seen: Instant,
    window: Option<AggregationWindow>,
    /// Summaries finalised by a window rollover before anyone
    /// polled; drained by the next [`LanRateLimiter::poll_summaries`]
    /// so a rollover never loses the count.
    queued_summaries: Vec<LanSecurityEvent>,
}

impl PeerState {
    fn new(config: &LanRateLimitConfig, now: Instant) -> Self {
        Self {
            pre_auth: Bucket::full(config.pre_auth_burst, now),
            failure: Bucket::full(config.failure_burst, now),
            last_seen: now,
            window: None,
            queued_summaries: Vec::new(),
        }
    }

    fn refill(&mut self, config: &LanRateLimitConfig, now: Instant) {
        self.pre_auth.refill(
            now,
            config.pre_auth_burst,
            config.pre_auth_refill_tokens,
            config.pre_auth_refill_period,
        );
        self.failure.refill(
            now,
            config.failure_burst,
            config.failure_refill_tokens,
            config.failure_refill_period,
        );
    }

    fn has_pending_summary(&self) -> bool {
        !self.queued_summaries.is_empty()
            || self
                .window
                .as_ref()
                .is_some_and(|window| window.pending > 0)
    }
}

fn security_event(
    kind: &str,
    peer: IpAddr,
    count: u64,
    first_at: i64,
    last_at: i64,
) -> LanSecurityEvent {
    LanSecurityEvent {
        kind: kind.to_string(),
        peer_ip: Some(peer.to_string()),
        surface: LAN_SURFACE.to_string(),
        count,
        first_at,
        last_at,
        detail: None,
    }
}

/// The LAN per-peer rate limiter. Share behind an `Arc`; every
/// method takes the injected `now` so unit tests drive the clock
/// deterministically and the middleware passes the real one.
pub struct LanRateLimiter {
    config: LanRateLimitConfig,
    peers: Mutex<HashMap<IpAddr, PeerState>>,
}

impl LanRateLimiter {
    /// A limiter with the ADR-88 D6/D7 defaults.
    pub fn new() -> Self {
        Self::with_config(LanRateLimitConfig::default())
    }

    /// A limiter with an explicit shape (tests shrink the buckets).
    pub fn with_config(config: LanRateLimitConfig) -> Self {
        Self {
            config: config.sanitised(),
            peers: Mutex::new(HashMap::new()),
        }
    }

    /// Number of peers currently tracked. Bounded by
    /// [`LanRateLimitConfig::max_peers`]; exposed so the bound is
    /// observable rather than asserted on faith.
    pub fn peer_count(&self) -> usize {
        self.lock_peers().len()
    }

    /// Pre-auth gate for one request from `peer`.
    ///
    /// On success one pre-auth token is consumed. The request is
    /// shed — consuming nothing from either bucket — when the
    /// pre-auth bucket is empty **or** the failure bucket is
    /// exhausted: a peer that has burned its failure allowance is
    /// refused before the verifier runs, even with pre-auth tokens
    /// to spare. The error is the `Retry-After` seconds until the
    /// binding bucket refills one token (the longer wait when both
    /// are exhausted), ceiling, minimum 1.
    pub fn check(&self, peer: IpAddr, now: Instant) -> Result<(), u64> {
        let mut peers = self.lock_peers();
        let config = self.config;
        let state = ensure_peer(&mut peers, &config, peer, now);
        state.refill(&config, now);
        state.last_seen = now;

        let mut retry_after = 0u64;
        if !state.failure.has_token() {
            retry_after = retry_after.max(
                state
                    .failure
                    .retry_after_secs(config.failure_refill_tokens, config.failure_refill_period),
            );
        }
        if !state.pre_auth.has_token() {
            retry_after = retry_after.max(
                state
                    .pre_auth
                    .retry_after_secs(config.pre_auth_refill_tokens, config.pre_auth_refill_period),
            );
        }
        if retry_after > 0 {
            return Err(retry_after);
        }
        state.pre_auth.tokens_milli -= 1000;
        Ok(())
    }

    /// Record one authentication failure from `peer`: consume one
    /// failure token (floored at zero — failures past exhaustion
    /// still count toward the audit total) and aggregate the audit
    /// event per ADR-88 D7.
    ///
    /// The first failure in a window returns `Some` immediate event
    /// (`auth_failure`, count 1); later failures inside the window
    /// fold into the pending summary and return `None`. A failure
    /// arriving after the window expired finalises the old window
    /// into the poll queue and opens a fresh one, so the count is
    /// preserved even when nobody polled in between.
    pub fn record_failure(
        &self,
        peer: IpAddr,
        now: Instant,
        now_epoch: i64,
    ) -> Option<LanSecurityEvent> {
        let mut peers = self.lock_peers();
        let config = self.config;
        let state = ensure_peer(&mut peers, &config, peer, now);
        state.refill(&config, now);
        state.last_seen = now;
        state.failure.tokens_milli = state.failure.tokens_milli.saturating_sub(1000);

        if let Some(window) = &mut state.window
            && !deadline_expired(
                now,
                window.started,
                config.aggregation_window,
                Boundary::Exclusive,
            )
        {
            window.pending += 1;
            window.last_at = now_epoch;
            return None;
        }
        // No window, or the open window expired: finalise any owed
        // summary into the poll queue, then open a fresh window and
        // report this failure immediately.
        if let Some(window) = state.window.take()
            && window.pending > 0
        {
            state.queued_summaries.push(security_event(
                "auth_failure_summary",
                peer,
                window.pending,
                window.first_at,
                window.last_at,
            ));
        }
        state.window = Some(AggregationWindow {
            started: now,
            first_at: now_epoch,
            last_at: now_epoch,
            pending: 0,
        });
        Some(security_event(
            "auth_failure",
            peer,
            1,
            now_epoch,
            now_epoch,
        ))
    }

    /// Drain every summary whose aggregation window has expired
    /// (plus any queued by a rollover), and sweep stale peers.
    ///
    /// Each returned `auth_failure_summary` carries the window's
    /// remainder count and first/last timestamps, so immediate 1 +
    /// summary remainder = total failures in the window. Peers idle
    /// past the stale threshold with both buckets refilled full and
    /// no pending summary are removed, bounding the map.
    pub fn poll_summaries(&self, now: Instant) -> Vec<LanSecurityEvent> {
        let mut peers = self.lock_peers();
        let config = self.config;
        let mut events = Vec::new();
        for (peer, state) in peers.iter_mut() {
            state.refill(&config, now);
            events.append(&mut state.queued_summaries);
            let expired = state.window.as_ref().is_some_and(|window| {
                deadline_expired(
                    now,
                    window.started,
                    config.aggregation_window,
                    Boundary::Exclusive,
                )
            });
            if expired
                && let Some(window) = state.window.take()
                && window.pending > 0
            {
                events.push(security_event(
                    "auth_failure_summary",
                    *peer,
                    window.pending,
                    window.first_at,
                    window.last_at,
                ));
            }
        }
        peers.retain(|_, state| !peer_sweepable(state, &config, now));
        // HashMap order is arbitrary; sort so emission order is
        // deterministic for sinks and tests alike.
        events.sort_by(|a, b| {
            (a.first_at, a.peer_ip.as_deref(), a.last_at).cmp(&(
                b.first_at,
                b.peer_ip.as_deref(),
                b.last_at,
            ))
        });
        events
    }

    fn lock_peers(&self) -> std::sync::MutexGuard<'_, HashMap<IpAddr, PeerState>> {
        // A poisoned lock means another thread panicked mid-update;
        // the map is still structurally sound, and refusing every
        // LAN request over it would be the worse failure.
        self.peers
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

impl Default for LanRateLimiter {
    fn default() -> Self {
        Self::new()
    }
}

/// True when `start + duration` has been reached at `now` under
/// `boundary`. An unrepresentable deadline (an extreme configured
/// duration overflowing `Instant`) is never reached: plain
/// `start + duration` panics there, and the panic would land in
/// the middleware on every LAN request, turning a degenerate
/// config into a dead mount. "Never" is the honest reading of a
/// window that outlasts the clock's own range.
fn deadline_expired(now: Instant, start: Instant, duration: Duration, boundary: Boundary) -> bool {
    match start.checked_add(duration) {
        Some(deadline) => deadline_verdict(now, deadline, boundary).is_expired(),
        None => false,
    }
}

/// True when `state` may be swept: idle past the threshold, both
/// buckets refilled full (so sweeping grants no fresh allowance a
/// returning peer would not have anyway), and no summary owed.
fn peer_sweepable(state: &PeerState, config: &LanRateLimitConfig, now: Instant) -> bool {
    deadline_expired(
        now,
        state.last_seen,
        config.stale_peer_idle,
        Boundary::Inclusive,
    ) && state.pre_auth.tokens_milli >= u64::from(config.pre_auth_burst) * 1000
        && state.failure.tokens_milli >= u64::from(config.failure_burst) * 1000
        && !state.has_pending_summary()
        && state.window.is_none()
}

/// Fetch `peer`'s state, inserting a fresh full-bucket entry when
/// absent. Insertion enforces the map cap: stale peers sweep
/// first, then the least-recently-seen peer is evicted, preferring
/// peers with no pending summary so an owed count survives.
fn ensure_peer<'a>(
    peers: &'a mut HashMap<IpAddr, PeerState>,
    config: &LanRateLimitConfig,
    peer: IpAddr,
    now: Instant,
) -> &'a mut PeerState {
    if !peers.contains_key(&peer) {
        if peers.len() >= config.max_peers {
            for state in peers.values_mut() {
                state.refill(config, now);
            }
            peers.retain(|_, state| !peer_sweepable(state, config, now));
        }
        while peers.len() >= config.max_peers {
            let victim = peers
                .iter()
                .min_by(|(ip_a, a), (ip_b, b)| {
                    (a.has_pending_summary(), a.last_seen, ip_a.to_string()).cmp(&(
                        b.has_pending_summary(),
                        b.last_seen,
                        ip_b.to_string(),
                    ))
                })
                .map(|(ip, _)| *ip);
            match victim {
                Some(victim) => {
                    peers.remove(&victim);
                }
                None => break,
            }
        }
        peers.insert(peer, PeerState::new(config, now));
    }
    // INVARIANT: peer was either already present or inserted just
    // above; nothing removes it between the insert and this lookup.
    peers.get_mut(&peer).expect("peer just ensured")
}

/// Middleware state: the shared limiter plus the optional security
/// audit sink. `None` sink still rate-limits; events are computed
/// and discarded, which is the embedder's explicit choice.
#[derive(Clone)]
pub struct LanRateLimitState {
    /// The per-peer buckets, shared across every LAN request.
    pub limiter: Arc<LanRateLimiter>,
    /// Destination for `auth_failure` / `auth_failure_summary`
    /// security events, when the embedder wired one.
    pub security: Option<Arc<dyn AuditSink>>,
}

fn emit(state: &LanRateLimitState, events: Vec<LanSecurityEvent>) {
    if let Some(sink) = &state.security {
        for event in &events {
            sink.record_security(event);
        }
    }
}

fn now_epoch() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// LAN rate-limit middleware (ADR-88 D6/D7). Layer it outermost on
/// the LAN mount, before authentication: a shed request answers
/// `429` with `Retry-After` and the inner handler — credential
/// verifier included — never runs.
///
/// The bucket key is the socket peer from `ConnectInfo` only;
/// forwarding headers are never read. Expired failure summaries
/// are polled and emitted on every request, shed or served, so a
/// summary is never stranded waiting for the offending peer to
/// return. A `401` from the inner handler records a failure and
/// emits the immediate event when one is owed; successes consume
/// no failure allowance.
pub async fn lan_rate_limit_middleware(
    State(state): State<LanRateLimitState>,
    request: Request,
    next: Next,
) -> Response {
    let peer = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map_or(MISSING_PEER_SENTINEL, |connect_info| connect_info.0.ip());
    let now = Instant::now();

    emit(&state, state.limiter.poll_summaries(now));

    if let Err(retry_after) = state.limiter.check(peer, now) {
        return (
            StatusCode::TOO_MANY_REQUESTS,
            [("Retry-After", retry_after.to_string())],
            axum::Json(serde_json::json!({
                "error": "rate_limited",
                "message": "too many requests from this peer; retry after the Retry-After interval",
            })),
        )
            .into_response();
    }

    let response = next.run(request).await;
    if response.status() == StatusCode::UNAUTHORIZED {
        let now = Instant::now();
        if let Some(event) = state.limiter.record_failure(peer, now, now_epoch()) {
            emit(&state, vec![event]);
        }
        emit(&state, state.limiter.poll_summaries(now));
    }
    response
}

#[cfg(test)]
#[path = "lan_rate_limit_tests.rs"]
mod tests;
