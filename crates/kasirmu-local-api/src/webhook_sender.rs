//! Per-send webhook destination vetting and signed delivery
//! (ADR-89 D5/D6).
//!
//! Registration shape validation
//! ([`crate::webhook_destination::validate_destination_shape`]) is
//! re-run on every attempt, then the host is resolved fresh and
//! EVERY answer is classified against the endpoint's destination
//! class — a mixed answer set is exactly how a DNS rebind hides a
//! private target behind a first-address-only check, so any answer
//! outside the class refuses the send. Vetted addresses are pinned
//! into a per-request client (`resolve_to_addrs`), redirects are
//! never followed (a 3xx is a delivery failure, not a hop to an
//! unvetted target), no proxy is consulted (a proxy would resolve
//! outside the pin), the total timeout is 10 s, and the response
//! body is read up to 64 KiB and discarded — never logged, never
//! stored. Refusals carry stable codes only: no URL, no host, no
//! resolved address, no query.
//!
//! Signing is the Stripe template the tree already verifies as a
//! receiver: `X-OZ-Signature: t=<unix>,v1=<hex HMAC-SHA256(secret,
//! "<t>.<raw body>")>`, recomputed per attempt so a retry days
//! later is not a stale replay. The body is the capture-time
//! canonical bytes, byte-identical on every attempt; the event id
//! is stable, the delivery id is per endpoint. `X-OZ-Store-Id`
//! carries the endpoint's bound store on every attempt: capture
//! can stamp the body's `store_id` as `"default"` (no sale-row
//! store, primary location is the baseline row) and the body
//! never changes, so the header is the authoritative,
//! receiver-distinguishable store binding (ADR-89 residual (2)
//! amendment).

use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::time::Duration;

use chrono::{DateTime, Utc};
use foundation::webhook_destination::{IpClass, classify_ip};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;

use crate::webhook_destination::{
    DestinationClass, ValidatedDestination, is_loopback_ip, validate_destination_shape,
};

/// Total per-attempt timeout (ADR-89 D5).
pub const SEND_TIMEOUT: Duration = Duration::from_secs(10);

/// Bound on one DNS lookup during destination vetting.
///
/// Resolution runs BEFORE the reqwest client exists, so
/// [`SEND_TIMEOUT`] never covers it: an authoritative server that
/// simply never answers would otherwise stall the drain (which
/// awaits every claimed send) indefinitely, well past the 60 s
/// claim lease. Five seconds is generous for a healthy resolver
/// and keeps the whole attempt (DNS + POST) well inside the
/// lease. A lookup that exceeds it fails as `unresolvable` — the
/// same classification as any other resolution failure, so the
/// retry/backoff path is unchanged. Dropping the lookup future
/// does not cancel the underlying getaddrinfo; it only stops
/// delivery waiting on it.
const DNS_RESOLVE_TIMEOUT: Duration = Duration::from_secs(5);

/// Response body cap: read at most this much, then discard.
pub const MAX_RESPONSE_BYTES: usize = 64 * 1024;

/// Receiver clock-skew window for signature verification (D6).
pub const SIGNATURE_WINDOW_SECS: i64 = 300;

/// One delivery attempt, addressed but not yet vetted. `secret` is
/// the plaintext opened at send time from the registry — it exists
/// only for this attempt and is never stored on a delivery row.
#[derive(Clone)]
pub struct SendRequest {
    /// Stored (normalised) destination URL.
    pub url: String,
    /// Destination class the endpoint was created in.
    pub class: DestinationClass,
    /// The desktop's own listener ports (loopback refusal).
    pub own_ports: Vec<u16>,
    /// Event type for `X-OZ-Event`.
    pub event_type: String,
    /// Stable event id for `X-OZ-Event-Id`.
    pub event_id: String,
    /// Per-endpoint delivery id for `X-OZ-Delivery-Id`.
    pub delivery_id: String,
    /// The endpoint's bound store id for `X-OZ-Store-Id`: the
    /// authoritative store binding on every attempt, even when
    /// the canonical body's capture-time `store_id` reads
    /// `"default"` (ADR-89 residual (2) amendment).
    pub store_id: String,
    /// Canonical body bytes, byte-identical across attempts.
    pub body: Vec<u8>,
    /// Plaintext signing secret, opened at send time.
    pub secret: String,
    /// Attempt clock; the signature timestamp derives from it.
    pub now: DateTime<Utc>,
}

impl std::fmt::Debug for SendRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never the URL (tokenised query), never the secret.
        f.debug_struct("SendRequest")
            .field("class", &self.class)
            .field("event_type", &self.event_type)
            .field("event_id", &self.event_id)
            .field("delivery_id", &self.delivery_id)
            .field("store_id", &self.store_id)
            .field("body_len", &self.body.len())
            .finish_non_exhaustive()
    }
}

/// What one attempt did. Codes are stable and address-free; the
/// delivery ledger stores them verbatim as `last_error`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendOutcome {
    /// Receiver answered 2xx.
    Delivered {
        /// HTTP status.
        status: u16,
    },
    /// Receiver answered non-2xx (redirects included — never
    /// followed). `retry_after` is the parsed `Retry-After`, if
    /// present and parseable; capping is the scheduler's job.
    HttpFailure {
        /// HTTP status.
        status: u16,
        /// Parsed `Retry-After` hint.
        retry_after: Option<Duration>,
    },
    /// Destination vetting refused before any connection: shape,
    /// class, mixed/blocked answers, own-listener port.
    Refused {
        /// Stable refusal code.
        code: &'static str,
    },
    /// DNS or transport failure; retryable on the schedule.
    Transport {
        /// Stable failure code (`unresolvable`, `timeout`,
        /// `connect_failed`, `client_build_failed`).
        code: &'static str,
    },
}

impl SendOutcome {
    /// Stable ledger code for a non-delivered outcome.
    #[must_use]
    pub fn error_code(&self) -> Option<String> {
        match self {
            Self::Delivered { .. } => None,
            Self::HttpFailure { status, .. } => Some(format!("http_{status}")),
            Self::Refused { code } | Self::Transport { code } => Some((*code).to_string()),
        }
    }
}

/// DNS resolution seam: production resolves through the system,
/// tests answer from a table and never touch real DNS.
pub trait Resolver: Send + Sync {
    /// Resolve `host` to every address answer. `Err(())` is any
    /// resolution failure; detail is deliberately not carried —
    /// it can embed the host and answers.
    fn resolve<'a>(
        &'a self,
        host: &'a str,
        port: u16,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<IpAddr>, ()>> + Send + 'a>>;
}

/// System resolver via tokio (the cloud sender's precedent).
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemResolver;

impl Resolver for SystemResolver {
    fn resolve<'a>(
        &'a self,
        host: &'a str,
        port: u16,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<IpAddr>, ()>> + Send + 'a>> {
        Box::pin(async move {
            let addrs = tokio::net::lookup_host((host, port))
                .await
                .map_err(|_| ())?;
            Ok(addrs.map(|a| a.ip()).collect())
        })
    }
}

/// The send seam the delivery engine drives; tests substitute a
/// recording sender, production is [`ReqwestSender`].
pub trait Sender: Send + Sync {
    /// Vet and attempt one delivery.
    fn send<'a>(
        &'a self,
        req: SendRequest,
    ) -> Pin<Box<dyn Future<Output = SendOutcome> + Send + 'a>>;
}

/// Classify every resolved answer against the destination class
/// (ADR-89 D5). Any answer outside the class refuses — the
/// any-answer rule. Plain `http` additionally requires every
/// answer to be private/loopback: a local name resolving public
/// is a rebind, not a LAN receiver.
pub fn classify_answers(
    class: DestinationClass,
    scheme: &str,
    answers: &[IpAddr],
) -> Result<(), &'static str> {
    if answers.is_empty() {
        return Err("unresolvable");
    }
    for ip in answers {
        let allowed = match (class, classify_ip(*ip)) {
            (_, IpClass::AlwaysBlocked) => false,
            (DestinationClass::PublicHttps, IpClass::Public) => true,
            (DestinationClass::PublicHttps, IpClass::PrivateOrLoopback) => false,
            (DestinationClass::Private, IpClass::PrivateOrLoopback) => true,
            (DestinationClass::Private, IpClass::Public) => scheme == "https",
        };
        if !allowed {
            return Err("address_not_allowed");
        }
    }
    Ok(())
}

/// The `X-OZ-Signature` header value for one attempt:
/// `t=<unix>,v1=<hex HMAC-SHA256(secret, "<t>.<body>")>`.
#[must_use]
pub fn signature_header(secret: &str, body: &[u8], now: DateTime<Utc>) -> String {
    let t = now.timestamp();
    let mut mac =
        Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC accepts any key length"); // INVARIANT: HMAC keys are any-length
    mac.update(t.to_string().as_bytes());
    mac.update(b".");
    mac.update(body);
    format!("t={t},v1={}", hex::encode(mac.finalize().into_bytes()))
}

/// Receiver-side verification reference (docs/tests): constant-time
/// compare over the raw body, `t` inside ±[`SIGNATURE_WINDOW_SECS`].
#[must_use]
pub fn verify_signature(secret: &str, body: &[u8], header: &str, now: DateTime<Utc>) -> bool {
    let mut t: Option<i64> = None;
    let mut v1: Option<&str> = None;
    // Exactly one `t` and one `v1`: the sender emits one of each and
    // this scheme has no rotation duplication, so a second copy of
    // either key is an ambiguous header. Last-wins would silently
    // pick which timestamp freshness and the HMAC preimage are judged
    // against (and which signature is compared) -- a parser
    // differential against any other reader of the header. Refuse it
    // outright, even when the first copy is unparseable.
    let mut seen_t = false;
    let mut seen_v1 = false;
    for part in header.split(',') {
        if let Some(v) = part.strip_prefix("t=") {
            if seen_t {
                return false;
            }
            seen_t = true;
            t = v.parse().ok();
        } else if let Some(v) = part.strip_prefix("v1=") {
            if seen_v1 {
                return false;
            }
            seen_v1 = true;
            v1 = Some(v);
        }
    }
    let (Some(t), Some(v1)) = (t, v1) else {
        return false;
    };
    // abs_diff, never subtraction: t is attacker-controlled and
    // t=i64::MIN overflows `now - t` under the release profile's
    // overflow-checks — a malformed header must refuse, not panic.
    if now.timestamp().abs_diff(t) > SIGNATURE_WINDOW_SECS as u64 {
        return false;
    }
    let expected = signature_header(secret, body, DateTime::from_timestamp(t, 0).unwrap_or(now));
    let expected_v1 = expected.split("v1=").nth(1).unwrap_or("");
    constant_time_eq(expected_v1.as_bytes(), v1.as_bytes())
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut acc = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        acc |= x ^ y;
    }
    acc == 0
}

/// Production sender: per-request pinned reqwest client.
pub struct ReqwestSender<R: Resolver> {
    resolver: R,
}

impl<R: Resolver> ReqwestSender<R> {
    /// Build over a resolver (system in production, fake in tests).
    pub fn new(resolver: R) -> Self {
        Self { resolver }
    }
}

impl<R: Resolver> Sender for ReqwestSender<R> {
    fn send<'a>(
        &'a self,
        req: SendRequest,
    ) -> Pin<Box<dyn Future<Output = SendOutcome> + Send + 'a>> {
        Box::pin(async move { self.send_inner(req).await })
    }
}

impl<R: Resolver> ReqwestSender<R> {
    async fn send_inner(&self, req: SendRequest) -> SendOutcome {
        // Shape revalidation first (cheap, no I/O): the stored row
        // could have been tampered with, and own-port policy may
        // have moved since registration.
        let destination = match validate_destination_shape(&req.url, req.class, &req.own_ports) {
            Ok(d) => d,
            Err(e) => return SendOutcome::Refused { code: e.code() },
        };
        // The bound store travels as a header, so it must be a
        // usable header value: a tampered registry row refuses
        // here instead of panicking the builder or smuggling a
        // second header. Creation already identity-validates it.
        let store_header = match reqwest::header::HeaderValue::from_str(&req.store_id) {
            Ok(value) if !req.store_id.trim().is_empty() => value,
            _ => {
                return SendOutcome::Refused {
                    code: "invalid_store_id",
                };
            }
        };
        let (addrs, literal) = match self.vetted_addrs(&req, &destination).await {
            Ok(vetted) => vetted,
            Err(outcome) => return outcome,
        };
        let client = match pinned_client(&destination, &addrs, literal) {
            Ok(client) => client,
            Err(outcome) => return outcome,
        };
        let signature = signature_header(&req.secret, &req.body, req.now);
        let sent = client
            .post(&destination.url)
            .header("Content-Type", "application/json")
            .header("X-OZ-Event", &req.event_type)
            .header("X-OZ-Event-Id", &req.event_id)
            .header("X-OZ-Delivery-Id", &req.delivery_id)
            .header("X-OZ-Store-Id", store_header)
            .header("X-OZ-Signature", signature)
            .body(req.body)
            .send()
            .await;
        let resp = match sent {
            Ok(resp) => resp,
            Err(e) => {
                return SendOutcome::Transport {
                    code: if e.is_timeout() {
                        "timeout"
                    } else {
                        "connect_failed"
                    },
                };
            }
        };
        outcome_from_response(resp, req.now).await
    }

    async fn vetted_addrs(
        &self,
        req: &SendRequest,
        destination: &ValidatedDestination,
    ) -> Result<(Vec<SocketAddr>, bool), SendOutcome> {
        let scheme = if destination.url.starts_with("https://") {
            "https"
        } else {
            "http"
        };
        let literal: Option<IpAddr> = destination.host.parse().ok();
        let answers: Vec<IpAddr> = match literal {
            Some(ip) => vec![ip],
            None => match tokio::time::timeout(
                DNS_RESOLVE_TIMEOUT,
                self.resolver.resolve(&destination.host, destination.port),
            )
            .await
            {
                Ok(Ok(answers)) => answers,
                Ok(Err(())) | Err(_) => {
                    return Err(SendOutcome::Transport {
                        code: "unresolvable",
                    });
                }
            },
        };
        if let Err(code) = classify_answers(req.class, scheme, &answers) {
            // An empty answer set is a resolution failure, not a
            // policy refusal; keep the ledger code honest.
            return Err(if code == "unresolvable" {
                SendOutcome::Transport { code }
            } else {
                SendOutcome::Refused { code }
            });
        }
        // Own-listener refusal must judge the resolved answers, not
        // only the host spelling shape validation saw: a hostname
        // (e.g. the register's own .local name) resolving to
        // loopback on an own port is the register calling itself,
        // exactly what the literal/localhost shape check refuses.
        if req.own_ports.contains(&destination.port) && answers.iter().any(|ip| is_loopback_ip(*ip))
        {
            return Err(SendOutcome::Refused {
                code: "own_listener_port",
            });
        }
        let mut addrs: Vec<SocketAddr> = answers
            .iter()
            .map(|ip| SocketAddr::new(*ip, destination.port))
            .collect();
        addrs.sort();
        addrs.dedup();
        Ok((addrs, literal.is_some()))
    }
}

fn pinned_client(
    destination: &ValidatedDestination,
    addrs: &[SocketAddr],
    literal: bool,
) -> Result<reqwest::Client, SendOutcome> {
    let mut builder = reqwest::Client::builder()
        .timeout(SEND_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy();
    if !literal {
        // Pin every vetted address; the client must not resolve
        // again (that second resolution is the rebind window).
        builder = builder.resolve_to_addrs(&destination.host, addrs);
    }
    let client = match builder.build() {
        Ok(c) => c,
        Err(_) => {
            return Err(SendOutcome::Transport {
                code: "client_build_failed",
            });
        }
    };
    Ok(client)
}

async fn outcome_from_response(mut resp: reqwest::Response, now: DateTime<Utc>) -> SendOutcome {
    let status = resp.status().as_u16();
    let retry_after = resp
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| parse_retry_after(v, now));
    // Read at most the cap and discard; success is decided by
    // status, and a body-read error after a 2xx must not retry
    // an already-delivered event.
    let mut total = 0usize;
    while let Ok(Some(chunk)) = resp.chunk().await {
        total += chunk.len();
        if total >= MAX_RESPONSE_BYTES {
            break;
        }
    }
    if (200..300).contains(&status) {
        SendOutcome::Delivered { status }
    } else {
        SendOutcome::HttpFailure {
            status,
            retry_after,
        }
    }
}

/// Parse `Retry-After` as delta-seconds or an HTTP date. Anything
/// else is ignored (the backoff schedule still applies).
fn parse_retry_after(raw: &str, now: DateTime<Utc>) -> Option<Duration> {
    let raw = raw.trim();
    if let Ok(secs) = raw.parse::<u64>() {
        return Some(Duration::from_secs(secs));
    }
    let when = DateTime::parse_from_rfc2822(raw).ok()?;
    let delta = when.with_timezone(&Utc) - now;
    delta.to_std().ok()
}

#[cfg(test)]
#[path = "webhook_sender_tests.rs"]
mod tests;
