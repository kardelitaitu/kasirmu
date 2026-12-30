//! ADR-89 Phase 3 final verification: outbound webhooks end to end
//! over real global + store SQLite files, the IPC door service
//! layer (`webhook_doors`, the layer the desktop commands call; no
//! Tauri runtime), a real API-origin sale capture seat, the daemon
//! tick (`drain_webhook_tick`), the production `ReqwestSender`, and
//! a real loopback HTTP receiver answering scripted status codes.
//!
//! Signature verification replicates the EXTENDING.md §7.7 Python
//! receiver's `verify()` exactly, step for step: split the header
//! on commas into `t`/`v1`, reject `t` more than 300 s from the
//! receiver's clock, HMAC-SHA256 over `t.encode() + b"." + raw_body`
//! keyed by the shown-once secret, constant-time compare against
//! `v1`. It is a replication, not the Python process itself, so the
//! test stays hermetic on every platform; the byte layout it checks
//! is the documented one.
//!
//! Time seams: drains take an injected `now` (the daemon tick's own
//! seam), so backoff due-times are proven without sleeping; the
//! dead-letter test additionally backdates `window_started_at`,
//! which is the column the 7-day age cap reads. Signature
//! timestamps stay within the receiver's ±300 s window throughout,
//! as they would for a real receiver.

use super::*;
use crate::webhook_doors::{
    cancel_webhook_deliveries, create_webhook, delete_webhook, drain_webhook_tick, get_webhook,
    list_webhook_deliveries, ping_webhook, requeue_webhook_delivery, rotate_webhook_secret,
    set_webhook_active,
};
use crate::webhooks::delivery::{DrainConfig, DrainReport};
use crate::webhooks::sender::{ReqwestSender, SystemResolver};
use chrono::{DateTime, Utc};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

const STORE_ID: &str = "store-1";
const OWN_PORTS: [u16; 2] = [3099, 3100];

// ── Receiver ────────────────────────────────────────────────────────

#[derive(Clone)]
struct Received {
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

impl Received {
    fn header(&self, name: &str) -> &str {
        self.headers
            .get(name)
            .unwrap_or_else(|| panic!("missing header {name}: {:?}", self.headers))
    }
    fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).expect("webhook body is JSON")
    }
}

struct Receiver {
    port: u16,
    requests: Arc<Mutex<Vec<Received>>>,
}

impl Receiver {
    /// A loopback HTTP receiver answering `statuses` in order, then
    /// 200 forever. One request per connection (`connection: close`).
    async fn start(statuses: Vec<u16>) -> Self {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&requests);
        let queue = Arc::new(Mutex::new(VecDeque::from(statuses)));
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    return;
                };
                let sink = Arc::clone(&sink);
                let queue = Arc::clone(&queue);
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    let header_end = loop {
                        let n = sock.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            break pos + 4;
                        }
                    };
                    let head = String::from_utf8_lossy(&buf[..header_end]).into_owned();
                    let mut headers = HashMap::new();
                    let mut content_length = 0usize;
                    for line in head.lines().skip(1) {
                        if let Some((name, value)) = line.split_once(':') {
                            let name = name.trim().to_ascii_lowercase();
                            let value = value.trim().to_string();
                            if name == "content-length" {
                                content_length = value.parse().unwrap_or(0);
                            }
                            headers.insert(name, value);
                        }
                    }
                    while buf.len() < header_end + content_length {
                        let n = sock.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                    }
                    let body = buf[header_end..header_end + content_length].to_vec();
                    sink.lock().unwrap().push(Received { headers, body });
                    let status = queue.lock().unwrap().pop_front().unwrap_or(200);
                    let response = format!(
                        "HTTP/1.1 {status} X\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                    );
                    let _ = sock.write_all(response.as_bytes()).await;
                });
            }
        });
        Self { port, requests }
    }

    fn received(&self) -> Vec<Received> {
        self.requests.lock().unwrap().clone()
    }
}

/// The EXTENDING §7.7 Python receiver's `verify()`, replicated
/// exactly (see module docs): `t` within ±300 s of the receiver
/// clock, HMAC-SHA256(secret, `t` + "." + raw body), constant-time
/// compare with `v1`.
fn verify_like_python_receiver(secret: &str, raw_body: &[u8], header: &str) -> bool {
    let parts: HashMap<&str, &str> = header
        .split(',')
        .filter_map(|p| p.split_once('='))
        .collect();
    let (Some(t), Some(v1)) = (parts.get("t"), parts.get("v1")) else {
        return false;
    };
    let Ok(t_secs) = t.parse::<i64>() else {
        return false;
    };
    if (Utc::now().timestamp() - t_secs).abs() > 300 {
        return false;
    }
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(t.as_bytes());
    mac.update(b".");
    mac.update(raw_body);
    let expected = hex::encode(mac.finalize().into_bytes());
    // hmac.compare_digest equivalent for equal-length hex strings.
    expected.len() == v1.len()
        && expected
            .bytes()
            .zip(v1.bytes())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0
}

fn assert_signed(req: &Received, secret: &str) {
    assert!(
        verify_like_python_receiver(secret, &req.body, req.header("x-oz-signature")),
        "signature must verify like the §7.7 Python receiver"
    );
    assert!(
        !String::from_utf8_lossy(&req.body).contains(secret),
        "secret must never ride in the body"
    );
}

// ── Fixture ─────────────────────────────────────────────────────────

struct Fixture {
    _scratch: kasirmu_test_support::ScratchDir,
    global: Connection,
    store: Connection,
    store_path: PathBuf,
    receiver: Receiver,
    endpoint_id: String,
    secret: String,
    cfg: DrainConfig,
    sender: Arc<ReqwestSender<SystemResolver>>,
}

fn open_db(path: &std::path::Path) -> Connection {
    let mut conn = Connection::open(path).unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
    conn.pragma_update(None, "journal_mode", "WAL").unwrap();
    conn.busy_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    conn
}

async fn fixture(statuses: Vec<u16>) -> Fixture {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-local-api-e2e-adr89");
    let dir = scratch.path().to_path_buf();
    let global = open_db(&dir.join("global.sqlite"));
    let store_path = dir.join("store.sqlite");
    let store = open_db(&store_path);
    // The store DB's primary location is the bound store, so the
    // capture seat's store derivation names it (ADR-89 D3/D4).
    for conn in [&global, &store] {
        conn.execute("UPDATE locations SET is_primary = 0", [])
            .unwrap();
        conn.execute(
            "INSERT INTO locations (id, name, timezone, is_primary)
             VALUES (?1, 'Main Store', '+07:00', 1)
             ON CONFLICT(id) DO UPDATE SET is_primary = 1",
            [STORE_ID],
        )
        .unwrap();
    }
    // The sale's customer, whose identity must not reach the body.
    store
        .execute(
            "INSERT INTO customers (id, name) VALUES ('customer-pii-must-not-leak', 'PII Name')",
            [],
        )
        .unwrap();
    let receiver = Receiver::start(statuses).await;
    let created = create_webhook(
        &global,
        STORE_ID,
        "e2e hook",
        &format!(
            "http://127.0.0.1:{}/hook?token=e2e-query-secret",
            receiver.port
        ),
        "private",
        vec!["sale.completed".into()],
        "user-owner",
        &OWN_PORTS,
        Some(5),
        Utc::now(),
    )
    .unwrap();
    Fixture {
        _scratch: scratch,
        global,
        store,
        store_path,
        receiver,
        endpoint_id: created.endpoint.id,
        secret: created.secret,
        cfg: DrainConfig {
            own_ports: OWN_PORTS.to_vec(),
            ..DrainConfig::default()
        },
        sender: Arc::new(ReqwestSender::new(SystemResolver)),
    }
}

impl Fixture {
    /// One daemon tick over a fresh connection to the store file,
    /// as the shell's daemon opens its own (D7).
    async fn tick(&self, now: DateTime<Utc>) -> DrainReport {
        let store_conn = Connection::open(&self.store_path).unwrap();
        store_conn
            .busy_timeout(std::time::Duration::from_secs(5))
            .unwrap();
        let mut reports = drain_webhook_tick(
            &self.global,
            vec![(STORE_ID.to_string(), store_conn)],
            &self.sender,
            &self.cfg,
            now,
        )
        .await
        .unwrap()
        .expect("registry holds an endpoint, tick must not cheap-skip");
        reports.pop().unwrap().1.unwrap()
    }

    /// An API-origin sale through the real capture seat
    /// (`create_sale_for_tenant` with `SaleOrigin::Api`, D3), with
    /// customer identity on the sale that must not reach the body.
    fn capture_sale(&self, sku: &str) -> kasirmu_core::Sale {
        let idr: kasirmu_core::Currency = "IDR".parse().unwrap();
        let mut cart = kasirmu_core::Cart::new(idr);
        cart.add_line(kasirmu_core::CartLine::new(
            kasirmu_core::Sku::new(sku),
            2,
            kasirmu_core::Money {
                minor_units: 75_000,
                currency: idr,
            },
        ))
        .unwrap();
        let mut sale = kasirmu_core::Sale::from_cart(&cart).unwrap();
        sale.customer_id = Some("customer-pii-must-not-leak".to_string());
        kasirmu_core::Store::new(&self.store)
            .create_sale_for_tenant(&sale, "default", kasirmu_core::db::sales::SaleOrigin::Api)
            .unwrap();
        sale
    }

    /// (delivery_id, status, attempts, last_error, next_attempt_at)
    /// for the delivery of the event about `entity_id`.
    fn delivery(&self, entity_id: &str) -> (String, String, i64, Option<String>, String) {
        self.store
            .query_row(
                "SELECT d.id, d.status, d.attempts, d.last_error, d.next_attempt_at
                 FROM webhook_deliveries d JOIN webhook_events e ON e.id = d.event_id
                 WHERE e.entity_id = ?1 AND d.endpoint_id = ?2",
                rusqlite::params![entity_id, self.endpoint_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .unwrap()
    }
}

fn parse_ts(raw: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(raw)
        .unwrap()
        .with_timezone(&Utc)
}

// ── Proofs ──────────────────────────────────────────────────────────

/// 1+2: door-created private endpoint, ping delivered and signed;
/// API-origin sale captured transactionally, tick delivers it
/// minimised with both dedupe keys; a second tick redelivers
/// nothing.
#[tokio::test]
async fn ping_and_sale_capture_deliver_signed_and_minimised() {
    let f = fixture(vec![]).await;

    let ping = ping_webhook(
        &f.global,
        &f.store,
        STORE_ID,
        &f.endpoint_id,
        &f.sender,
        &f.cfg,
        Utc::now(),
    )
    .await
    .unwrap();
    assert!(ping.validated && ping.delivered, "ping: {ping:?}");
    let got = f.receiver.received();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].header("x-oz-event"), "ping");
    assert_signed(&got[0], &f.secret);
    let ping_body = got[0].json();
    assert_eq!(ping_body["type"], "ping");
    assert_eq!(ping_body["entity_id"], f.endpoint_id.as_str());
    assert_eq!(ping_body["data"]["endpoint_id"], f.endpoint_id.as_str());
    assert_eq!(
        got[0].header("x-oz-event-id"),
        ping_body["id"].as_str().unwrap()
    );
    assert!(!got[0].header("x-oz-delivery-id").is_empty());

    let sale = f.capture_sale("E2E-WH-1");
    let report = f.tick(Utc::now()).await;
    assert_eq!(
        (report.materialised, report.delivered),
        (1, 1),
        "{report:?}"
    );

    let got = f.receiver.received();
    assert_eq!(got.len(), 2);
    let req = &got[1];
    assert_eq!(req.header("x-oz-event"), "sale.completed");
    assert_signed(req, &f.secret);
    let body = req.json();
    // Dedupe keys: (type, entity_id) in the body, event id header.
    assert_eq!(body["type"], "sale.completed");
    assert_eq!(body["entity_id"], sale.id.as_str());
    assert_eq!(body["store_id"], STORE_ID);
    assert_eq!(req.header("x-oz-event-id"), body["id"].as_str().unwrap());
    // Minimised data: exactly the D2 summary keys, no PII/lines.
    let data = body["data"].as_object().unwrap();
    let mut keys: Vec<&str> = data.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(
        keys,
        [
            "created_at",
            "currency",
            "id",
            "line_count",
            "status",
            "total_minor"
        ]
    );
    assert_eq!(data["id"], sale.id.as_str());
    assert_eq!(data["total_minor"], 150_000);
    assert_eq!(data["currency"], "IDR");
    assert_eq!(data["line_count"], 1);
    let raw = String::from_utf8_lossy(&req.body);
    for leak in [
        "customer-pii-must-not-leak",
        "E2E-WH-1",
        "customer_id",
        "sku",
    ] {
        assert!(!raw.contains(leak), "body leaked {leak}: {raw}");
    }
    // The delivery log agrees: delivered, one attempt, terminal.
    let log = list_webhook_deliveries(&f.store, Some(&f.endpoint_id), None).unwrap();
    let sale_row = log.iter().find(|d| d.entity_id == sale.id).unwrap();
    assert_eq!(
        (
            sale_row.status.as_str(),
            sale_row.attempts,
            sale_row.next_attempt_at.as_deref()
        ),
        ("delivered", 1, None)
    );
    assert_eq!(req.header("x-oz-delivery-id"), sale_row.id.as_str());

    // Idempotent fan-out: another tick sends nothing again.
    let report = f.tick(Utc::now()).await;
    assert_eq!(
        (report.materialised, report.claimed, report.delivered),
        (0, 0, 0)
    );
    assert_eq!(f.receiver.received().len(), 2);
}

/// 3: receiver 500 schedules the ADR retry (1 m + jitter), an early
/// tick claims nothing, the due retry is re-signed with a fresh
/// timestamp over byte-identical body and delivers; attempts count.
#[tokio::test]
async fn failure_retries_on_schedule_resigned_then_delivers() {
    let f = fixture(vec![500, 200]).await;
    let sale = f.capture_sale("E2E-WH-RETRY");
    let t0 = Utc::now();

    let report = f.tick(t0).await;
    assert_eq!((report.claimed, report.failed, report.delivered), (1, 1, 0));
    let (_, status, attempts, last_error, next) = f.delivery(&sale.id);
    assert_eq!(
        (status.as_str(), attempts, last_error.as_deref()),
        ("pending", 1, Some("http_500"))
    );
    // Stored timestamps carry millisecond precision, so the parsed
    // next_attempt_at can sit up to 1ms below t0 + backoff; grading
    // whole seconds floored that to 59s whenever t0 landed late in
    // its millisecond. Grade milliseconds with that truncation
    // accounted for, not a widened backoff window.
    let delay_ms = (parse_ts(&next) - t0).num_milliseconds();
    assert!(
        (59_999..=66_000).contains(&delay_ms),
        "first backoff 1m+jitter, got {delay_ms}ms"
    );

    // Not due yet: nothing claimed, nothing sent.
    let report = f.tick(t0).await;
    assert_eq!(report.claimed, 0);
    assert_eq!(f.receiver.received().len(), 1);

    let report = f.tick(t0 + chrono::Duration::seconds(70)).await;
    assert_eq!((report.claimed, report.delivered), (1, 1));
    let (_, status, attempts, _, _) = f.delivery(&sale.id);
    assert_eq!((status.as_str(), attempts), ("delivered", 2));

    let got = f.receiver.received();
    assert_eq!(got.len(), 2);
    assert_eq!(
        got[0].body, got[1].body,
        "body byte-identical across attempts"
    );
    assert_eq!(
        got[0].header("x-oz-event-id"),
        got[1].header("x-oz-event-id")
    );
    assert_eq!(
        got[0].header("x-oz-delivery-id"),
        got[1].header("x-oz-delivery-id")
    );
    assert_ne!(
        got[0].header("x-oz-signature"),
        got[1].header("x-oz-signature"),
        "each attempt is re-signed with a fresh t"
    );
    assert_signed(&got[0], &f.secret);
    assert_signed(&got[1], &f.secret);
}

/// 4: disable parks a pending retry (no send while disabled, events
/// captured while disabled are not backfilled on re-enable, the
/// parked retry resumes); delete cancels pending outright.
#[tokio::test]
async fn disable_parks_and_delete_cancels_pending() {
    let f = fixture(vec![500, 200, 500]).await;
    let t0 = Utc::now();
    let sale1 = f.capture_sale("E2E-WH-PARK");
    assert_eq!(f.tick(t0).await.failed, 1);

    set_webhook_active(
        &f.global,
        STORE_ID,
        &f.endpoint_id,
        false,
        None,
        Some(5),
        t0,
    )
    .unwrap();
    let sale2 = f.capture_sale("E2E-WH-DISABLED");
    let report = f.tick(t0 + chrono::Duration::seconds(70)).await;
    assert_eq!(
        (report.claimed, report.delivered),
        (0, 0),
        "disabled sends nothing"
    );
    assert_eq!(f.receiver.received().len(), 1);
    // Parked, not cancelled; the disabled-period event materialised
    // cancelled so re-enable cannot backfill it (D4).
    assert_eq!(f.delivery(&sale1.id).1, "pending");
    assert_eq!(f.delivery(&sale2.id).1, "cancelled");

    set_webhook_active(&f.global, STORE_ID, &f.endpoint_id, true, None, Some(5), t0).unwrap();
    let report = f.tick(t0 + chrono::Duration::seconds(70)).await;
    assert_eq!(report.delivered, 1, "parked retry resumes on re-enable");
    let got = f.receiver.received();
    assert_eq!(got.len(), 2);
    assert_eq!(got[1].json()["entity_id"], sale1.id.as_str());
    assert_eq!(f.delivery(&sale2.id).1, "cancelled");

    // Delete: registry row gone, pending cancelled by the door
    // sequence the shell runs, and no later tick can send it.
    let sale3 = f.capture_sale("E2E-WH-DELETE");
    assert_eq!(f.tick(t0 + chrono::Duration::seconds(70)).await.failed, 1);
    assert_eq!(f.delivery(&sale3.id).1, "pending");
    assert!(delete_webhook(&f.global, STORE_ID, &f.endpoint_id).unwrap());
    assert!(get_webhook(&f.global, &f.endpoint_id).unwrap().is_none());
    let cancelled =
        cancel_webhook_deliveries(&f.store, &f.endpoint_id, t0 + chrono::Duration::seconds(70))
            .unwrap();
    assert_eq!(cancelled, 1);
    assert_eq!(f.delivery(&sale3.id).1, "cancelled");
    assert_eq!(f.receiver.received().len(), 3, "nothing sent after delete");
}

/// 5: rotate replaces the secret immediately — the next attempt
/// verifies with the new secret and fails with the old, and the
/// pre-rotation attempt does the reverse.
#[tokio::test]
async fn rotate_secret_next_delivery_verifies_new_not_old() {
    let f = fixture(vec![500, 200]).await;
    let sale = f.capture_sale("E2E-WH-ROTATE");
    let t0 = Utc::now();
    assert_eq!(f.tick(t0).await.failed, 1);

    let rotated = rotate_webhook_secret(&f.global, STORE_ID, &f.endpoint_id, t0).unwrap();
    assert_ne!(rotated.secret, f.secret);
    assert_eq!(
        f.tick(t0 + chrono::Duration::seconds(70)).await.delivered,
        1
    );
    assert_eq!(f.delivery(&sale.id).2, 2);

    let got = f.receiver.received();
    assert_eq!(got.len(), 2);
    assert!(verify_like_python_receiver(
        &f.secret,
        &got[0].body,
        got[0].header("x-oz-signature")
    ));
    assert!(!verify_like_python_receiver(
        &rotated.secret,
        &got[0].body,
        got[0].header("x-oz-signature")
    ));
    assert!(verify_like_python_receiver(
        &rotated.secret,
        &got[1].body,
        got[1].header("x-oz-signature")
    ));
    assert!(
        !verify_like_python_receiver(&f.secret, &got[1].body, got[1].header("x-oz-signature")),
        "old secret verifies nothing after rotation"
    );
}

/// 6: receiver 410 dead-letters the delivery, disables the endpoint
/// with `pause_reason=http_410`, writes the disable audit row
/// (host only, never secret or query), and later events do not send.
#[tokio::test]
async fn gone_410_disables_endpoint_and_audits() {
    let f = fixture(vec![410]).await;
    let sale = f.capture_sale("E2E-WH-GONE");
    let t0 = Utc::now();
    let report = f.tick(t0).await;
    assert_eq!((report.dead_lettered, report.delivered), (1, 0));

    let endpoint = get_webhook(&f.global, &f.endpoint_id).unwrap().unwrap();
    assert!(!endpoint.active);
    assert_eq!(endpoint.pause_reason.as_deref(), Some("http_410"));
    let (_, status, attempts, last_error, _) = f.delivery(&sale.id);
    assert_eq!(
        (status.as_str(), attempts, last_error.as_deref()),
        ("dead_letter", 1, Some("http_410"))
    );

    let (audits, details): (i64, String) = f
        .store
        .query_row(
            "SELECT COUNT(*), COALESCE(MAX(details), '') FROM audit_log
             WHERE action = 'local_api.webhook.disable'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(audits, 1);
    assert!(
        details.contains(&f.endpoint_id),
        "audit names endpoint: {details}"
    );
    assert!(!details.contains(&f.secret), "audit leaked secret");
    assert!(
        !details.contains("e2e-query-secret"),
        "audit leaked URL query"
    );

    // Disabled by 410: a later sale is captured but never sent.
    let _sale2 = f.capture_sale("E2E-WH-GONE-2");
    let report = f.tick(t0 + chrono::Duration::seconds(70)).await;
    assert_eq!((report.claimed, report.delivered), (0, 0));
    assert_eq!(f.receiver.received().len(), 1);
}

/// 7: a delivery older than the 7-day window dead-letters without
/// another send; manual requeue resets attempts, opens a fresh
/// window, and the redelivery carries the same event/delivery ids
/// and byte-identical body.
#[tokio::test]
async fn dead_letter_by_age_then_manual_requeue_delivers() {
    let f = fixture(vec![500, 200]).await;
    let sale = f.capture_sale("E2E-WH-DEAD");
    let t0 = Utc::now();
    assert_eq!(f.tick(t0).await.failed, 1);
    let (delivery_id, status, attempts, _, _) = f.delivery(&sale.id);
    assert_eq!((status.as_str(), attempts), ("pending", 1));

    // Time seam: age the delivery window past the 7-day cap, the
    // column the sweep reads (the clock runs while the app is
    // closed, D7).
    let aged = (t0 - chrono::Duration::days(8))
        .format("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string();
    f.store
        .execute(
            "UPDATE webhook_deliveries SET window_started_at = ?1 WHERE id = ?2",
            rusqlite::params![aged, delivery_id],
        )
        .unwrap();
    let report = f.tick(t0 + chrono::Duration::seconds(70)).await;
    assert_eq!(
        (report.dead_lettered, report.claimed),
        (1, 0),
        "age cap sends nothing"
    );
    assert_eq!(f.receiver.received().len(), 1);
    let (_, status, attempts, last_error, _) = f.delivery(&sale.id);
    assert_eq!(
        (status.as_str(), attempts, last_error.as_deref()),
        ("dead_letter", 1, Some("age_cap"))
    );

    let requeued = requeue_webhook_delivery(&f.store, &delivery_id, Utc::now()).unwrap();
    assert_eq!(
        (requeued.status.as_str(), requeued.attempts),
        ("pending", 0)
    );
    let report = f.tick(Utc::now()).await;
    assert_eq!(report.delivered, 1);
    let (_, status, attempts, _, _) = f.delivery(&sale.id);
    assert_eq!((status.as_str(), attempts), ("delivered", 1));

    let got = f.receiver.received();
    assert_eq!(got.len(), 2);
    assert_eq!(got[0].body, got[1].body);
    assert_eq!(
        got[0].header("x-oz-event-id"),
        got[1].header("x-oz-event-id")
    );
    assert_eq!(
        got[0].header("x-oz-delivery-id"),
        got[1].header("x-oz-delivery-id")
    );
    assert_signed(&got[1], &f.secret);
}

/// Real store-DB topology: the endpoint binds the global location
/// id, but a store database's own primary location row is the
/// baseline `'default'` (name/timezone copied onto it, id kept),
/// and sale rows carry no `store_id` — so capture stamps the event
/// `'default'`. Fan-out for the bound store must still deliver it:
/// the store file is per-store by construction, so its events are
/// that store's events whatever the store-local stamp says.
#[tokio::test]
async fn sale_captured_with_store_local_default_stamp_still_delivers() {
    let f = fixture(vec![]).await;
    // Rewind the store DB to the baseline topology: primary is
    // 'default', not the bound store id.
    f.store
        .execute("UPDATE locations SET is_primary = 0", [])
        .unwrap();
    f.store
        .execute(
            "INSERT INTO locations (id, name, timezone, is_primary)
             VALUES ('default', 'Main Store', '+07:00', 1)
             ON CONFLICT(id) DO UPDATE SET is_primary = 1",
            [],
        )
        .unwrap();

    let sale = f.capture_sale("E2E-WH-TOPOLOGY");
    let stamped: String = f
        .store
        .query_row(
            "SELECT store_id FROM webhook_events WHERE entity_id = ?1",
            [&sale.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(stamped, "default", "capture stamps the store-local primary");

    let report = f.tick(Utc::now()).await;
    assert_eq!(
        (report.materialised, report.delivered),
        (1, 1),
        "bound-store fan-out must not miss store-local-stamped events: {report:?}"
    );
    let got = f.receiver.received();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].json()["entity_id"], sale.id.as_str());
    assert_signed(&got[0], &f.secret);
}
