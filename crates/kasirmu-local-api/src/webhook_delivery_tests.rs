//! ADR-89 D4/D7 delivery-engine tests over real migrated global +
//! store databases with a recording sender.

use super::*;
use crate::webhook_destination::DestinationClass;
use crate::webhooks::{NewWebhook, create_on, rotate_on, set_active_on};
use chrono::TimeZone;
use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 30, 12, 0, 0).unwrap()
}

fn ts(t: DateTime<Utc>) -> String {
    t.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

#[derive(Clone, Default)]
struct RecordingSender {
    outcomes: Arc<Mutex<VecDeque<SendOutcome>>>,
    requests: Arc<Mutex<Vec<SendRequest>>>,
    delay: Duration,
}

impl RecordingSender {
    fn with(outcomes: Vec<SendOutcome>) -> Self {
        Self {
            outcomes: Arc::new(Mutex::new(outcomes.into())),
            requests: Arc::new(Mutex::new(Vec::new())),
            delay: Duration::ZERO,
        }
    }
    fn sent(&self) -> Vec<SendRequest> {
        self.requests.lock().unwrap().clone()
    }
}

impl Sender for RecordingSender {
    fn send<'a>(
        &'a self,
        req: SendRequest,
    ) -> Pin<Box<dyn Future<Output = SendOutcome> + Send + 'a>> {
        self.requests.lock().unwrap().push(req);
        let outcome = self
            .outcomes
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or(SendOutcome::Delivered { status: 200 });
        let delay = self.delay;
        Box::pin(async move {
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            outcome
        })
    }
}

struct Fixture {
    global: Connection,
    store: Connection,
    endpoint_id: String,
    secret: String,
}

fn fixture() -> Fixture {
    let global = kasirmu_core::migrations::fresh_db();
    let store = kasirmu_core::migrations::fresh_db();
    let created = create_on(
        &global,
        NewWebhook {
            store_id: "store-1".to_string(),
            name: "hook".to_string(),
            url: "https://example.com/hook".to_string(),
            class: DestinationClass::PublicHttps,
            event_types: vec!["sale.completed".to_string(), "refund.created".to_string()],
            created_by: "user-owner".to_string(),
            own_ports: vec![3099],
        },
        now(),
    )
    .unwrap();
    Fixture {
        global,
        store,
        endpoint_id: created.endpoint.id,
        secret: created.secret,
    }
}

fn insert_event(store: &Connection, id: &str, ty: &str, entity: &str, at: DateTime<Utc>) {
    let body = serde_json::json!({
        "id": id, "type": ty, "occurred_at": ts(at),
        "store_id": "store-1", "entity_id": entity, "data": {"id": entity}
    })
    .to_string();
    store
        .execute(
            "INSERT INTO webhook_events (id, type, entity_id, endpoint_id, store_id, occurred_at, body) \
             VALUES (?1, ?2, ?3, NULL, 'store-1', ?4, ?5)",
            rusqlite::params![id, ty, entity, ts(at), body],
        )
        .unwrap();
}

fn cfg() -> DrainConfig {
    DrainConfig {
        own_ports: vec![3099],
        ..DrainConfig::default()
    }
}

fn delivery_status(store: &Connection) -> (String, i64, Option<String>) {
    store
        .query_row(
            "SELECT status, attempts, last_error FROM webhook_deliveries ORDER BY created_at, id LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap()
}

#[tokio::test]
async fn fanout_delivers_once_no_backfill_type_filter() {
    let f = fixture();
    // Before endpoint creation: never backfilled.
    insert_event(
        &f.store,
        "evt_old",
        "sale.completed",
        "s0",
        now() - chrono::Duration::hours(1),
    );
    insert_event(&f.store, "evt_1", "sale.completed", "s1", now());
    // Not subscribed.
    insert_event(&f.store, "evt_2", "sale.voided", "s1", now());
    let sender = Arc::new(RecordingSender::default());
    let report = drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), now())
        .await
        .unwrap();
    assert_eq!(report.materialised, 1);
    assert_eq!(report.delivered, 1);
    assert_eq!(sender.sent().len(), 1);
    assert_eq!(sender.sent()[0].secret, f.secret);
    assert_eq!(sender.sent()[0].event_id, "evt_1");
    // Idempotent: second drain materialises and sends nothing.
    let report = drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), now())
        .await
        .unwrap();
    assert_eq!(report.materialised, 0);
    assert_eq!(sender.sent().len(), 1);
    assert_eq!(delivery_status(&f.store).0, "delivered");
}

#[tokio::test]
async fn disabled_events_not_backfilled_parked_resume() {
    let f = fixture();
    insert_event(&f.store, "evt_1", "sale.completed", "s1", now());
    // Materialise parked via paused drain, then disable.
    let mut paused = cfg();
    paused.paused = true;
    let sender = Arc::new(RecordingSender::default());
    let report = drain_store(&f.global, &f.store, "store-1", &sender, &paused, now())
        .await
        .unwrap();
    assert_eq!(report.materialised, 1);
    assert_eq!(report.delivered, 0);
    set_active_on(
        &f.global,
        "store-1",
        &f.endpoint_id,
        false,
        Some("off"),
        now(),
    )
    .unwrap();
    insert_event(&f.store, "evt_2", "sale.completed", "s2", now());
    let report = drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), now())
        .await
        .unwrap();
    assert_eq!(report.delivered, 0);
    assert!(sender.sent().is_empty());
    // Re-enable: parked evt_1 resumes, evt_2 (captured while
    // disabled) is not backfilled.
    set_active_on(&f.global, "store-1", &f.endpoint_id, true, None, now()).unwrap();
    let report = drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), now())
        .await
        .unwrap();
    assert_eq!(report.delivered, 1);
    assert_eq!(sender.sent()[0].event_id, "evt_1");
}

#[tokio::test]
async fn deleted_endpoint_cancels_pending() {
    let f = fixture();
    insert_event(&f.store, "evt_1", "sale.completed", "s1", now());
    let mut paused = cfg();
    paused.paused = true;
    let sender = Arc::new(RecordingSender::default());
    drain_store(&f.global, &f.store, "store-1", &sender, &paused, now())
        .await
        .unwrap();
    crate::webhooks::delete_on(&f.global, "store-1", &f.endpoint_id).unwrap();
    let report = drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), now())
        .await
        .unwrap();
    assert_eq!(report.cancelled, 1);
    assert!(sender.sent().is_empty());
    assert_eq!(delivery_status(&f.store).0, "cancelled");
}

#[tokio::test]
async fn failure_retries_with_backoff_then_dead_letters_by_age_and_requeues() {
    let f = fixture();
    insert_event(&f.store, "evt_1", "sale.completed", "s1", now());
    let sender = Arc::new(RecordingSender::with(vec![
        SendOutcome::HttpFailure {
            status: 500,
            retry_after: None,
        },
        SendOutcome::HttpFailure {
            status: 500,
            retry_after: None,
        },
    ]));
    let report = drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), now())
        .await
        .unwrap();
    assert_eq!(report.failed, 1);
    let (status, attempts, err) = delivery_status(&f.store);
    assert_eq!(
        (status.as_str(), attempts, err.as_deref()),
        ("pending", 1, Some("http_500"))
    );
    // Not due immediately; due after the 1m backoff (+ jitter < 10%).
    let report = drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), now())
        .await
        .unwrap();
    assert_eq!(report.claimed, 0);
    let later = now() + chrono::Duration::seconds(70);
    drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), later)
        .await
        .unwrap();
    assert_eq!(delivery_status(&f.store).1, 2);
    // Past the 7-day age cap: dead-letters without another send.
    let old = now() + chrono::Duration::days(8);
    let report = drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), old)
        .await
        .unwrap();
    assert_eq!(report.dead_lettered, 1);
    assert_eq!(sender.sent().len(), 2);
    assert_eq!(delivery_status(&f.store).0, "dead_letter");
    // Manual requeue opens a fresh window and delivers.
    let delivery_id: String = f
        .store
        .query_row("SELECT id FROM webhook_deliveries", [], |r| r.get(0))
        .unwrap();
    assert!(requeue_delivery(&f.store, &delivery_id, old).unwrap());
    let report = drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), old)
        .await
        .unwrap();
    assert_eq!(report.delivered, 1);
}

#[test]
fn backoff_schedule_matches_adr() {
    // 1m, 5m, 15m, 1h, then 6h; jitter is deterministic and <10%.
    for (attempts, base) in [
        (1, 60),
        (2, 300),
        (3, 900),
        (4, 3600),
        (5, 21600),
        (9, 21600),
    ] {
        let d = backoff_after(attempts, "del_x").as_secs();
        assert!((base..=base + base / 10).contains(&d), "{attempts}: {d}");
        assert_eq!(d, backoff_after(attempts, "del_x").as_secs());
    }
}

#[test]
fn failure_next_attempt_never_before_backoff_at_sub_ms_now() {
    // Stored timestamps carry millisecond precision, so formatting
    // `now + backoff` directly truncates a sub-millisecond `now`
    // and schedules the retry up to 1 ms before the 1 m floor
    // (the e2e flake: measured 59 s when jitter was 0). The stored
    // deadline must round up to the stored precision, never down,
    // and an already-exact millisecond must not gain a whole one.
    assert_eq!(
        backoff_after(1, "del_jitter6"),
        Duration::from_secs(60),
        "fixture id must pin zero jitter"
    );
    let f = fixture();
    insert_event(&f.store, "evt_1", "sale.completed", "s1", now());
    insert_delivery(
        &f,
        "del_jitter6",
        "evt_1",
        "delivering",
        now(),
        now(),
        now(),
    );
    let mut claimed = fabricated_claim(&f, now());
    claimed.delivery_id = "del_jitter6".to_string();
    let outcome = SendOutcome::HttpFailure {
        status: 500,
        retry_after: None,
    };
    let next_attempt = |f: &Fixture| -> String {
        f.store
            .query_row("SELECT next_attempt_at FROM webhook_deliveries", [], |r| {
                r.get(0)
            })
            .unwrap()
    };
    // Sub-millisecond now: 12:00:00.123456789 + 60 s ceils to .124.
    let t = now() + chrono::Duration::nanoseconds(123_456_789);
    record_outcome(&f.global, &f.store, "store-1", &claimed, &outcome, t).unwrap();
    assert_eq!(
        next_attempt(&f),
        ts(now() + chrono::Duration::milliseconds(60_124))
    );
    // Exact millisecond now: no rounding up beyond the deadline.
    // A fresh claim first: record_outcome only transitions a
    // row still in `delivering`.
    f.store
        .execute(
            "UPDATE webhook_deliveries SET status='delivering', attempts=1",
            [],
        )
        .unwrap();
    let t = now() + chrono::Duration::milliseconds(123);
    record_outcome(&f.global, &f.store, "store-1", &claimed, &outcome, t).unwrap();
    assert_eq!(
        next_attempt(&f),
        ts(now() + chrono::Duration::milliseconds(60_123))
    );
}

#[tokio::test]
async fn stale_lease_reclaimed_and_counted() {
    let f = fixture();
    insert_event(&f.store, "evt_1", "sale.completed", "s1", now());
    let mut paused = cfg();
    paused.paused = true;
    let sender = Arc::new(RecordingSender::default());
    drain_store(&f.global, &f.store, "store-1", &sender, &paused, now())
        .await
        .unwrap();
    // Simulate a killed-mid-send claim: delivering, lease expired,
    // one attempt already counted.
    f.store
        .execute(
            "UPDATE webhook_deliveries SET status='delivering', attempts=1, lease_until=?1",
            [ts(now() - chrono::Duration::minutes(1))],
        )
        .unwrap();
    let report = drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), now())
        .await
        .unwrap();
    assert_eq!(report.delivered, 1);
    assert_eq!(delivery_status(&f.store).1, 2);
    assert_eq!(sender.sent()[0].event_id, "evt_1");
}

#[tokio::test]
async fn gone_410_disables_endpoint() {
    let f = fixture();
    insert_event(&f.store, "evt_1", "sale.completed", "s1", now());
    let sender = Arc::new(RecordingSender::with(vec![SendOutcome::HttpFailure {
        status: 410,
        retry_after: None,
    }]));
    drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), now())
        .await
        .unwrap();
    let ep = crate::webhooks::get_on(&f.global, "store-1", &f.endpoint_id)
        .unwrap()
        .unwrap();
    assert!(!ep.active);
    assert_eq!(ep.pause_reason.as_deref(), Some("http_410"));
    assert_eq!(delivery_status(&f.store).0, "dead_letter");
    let audits: i64 = f
        .store
        .query_row(
            "SELECT COUNT(*) FROM audit_log WHERE action='local_api.webhook.disable'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(audits, 1);
}

#[tokio::test]
async fn retry_after_capped_at_one_hour() {
    let f = fixture();
    insert_event(&f.store, "evt_1", "sale.completed", "s1", now());
    let sender = Arc::new(RecordingSender::with(vec![SendOutcome::HttpFailure {
        status: 429,
        retry_after: Some(Duration::from_secs(86_400)),
    }]));
    drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), now())
        .await
        .unwrap();
    let next: String = f
        .store
        .query_row("SELECT next_attempt_at FROM webhook_deliveries", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(next, ts(now() + chrono::Duration::hours(1)));
}

#[tokio::test]
async fn rotate_changes_secret_disable_mid_retry_stops() {
    let f = fixture();
    insert_event(&f.store, "evt_1", "sale.completed", "s1", now());
    let sender = Arc::new(RecordingSender::with(vec![SendOutcome::Transport {
        code: "timeout",
    }]));
    drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), now())
        .await
        .unwrap();
    assert_eq!(sender.sent()[0].secret, f.secret);
    let rotated = rotate_on(&f.global, "store-1", &f.endpoint_id, now()).unwrap();
    let later = now() + chrono::Duration::seconds(70);
    drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), later)
        .await
        .unwrap();
    assert_eq!(sender.sent()[1].secret, rotated.secret);
    // Fail again, disable, and the retry must not send.
    insert_event(&f.store, "evt_2", "sale.completed", "s2", later);
    let sender2 = Arc::new(RecordingSender::with(vec![SendOutcome::Transport {
        code: "timeout",
    }]));
    drain_store(&f.global, &f.store, "store-1", &sender2, &cfg(), later)
        .await
        .unwrap();
    set_active_on(
        &f.global,
        "store-1",
        &f.endpoint_id,
        false,
        Some("off"),
        later,
    )
    .unwrap();
    let report = drain_store(
        &f.global,
        &f.store,
        "store-1",
        &sender2,
        &cfg(),
        later + chrono::Duration::hours(1),
    )
    .await
    .unwrap();
    assert_eq!(report.claimed, 0);
    assert_eq!(sender2.sent().len(), 1);
}

#[tokio::test]
async fn ping_delivers_through_engine() {
    let f = fixture();
    let sender = Arc::new(RecordingSender::default());
    let out = ping_endpoint(
        &f.global,
        &f.store,
        "store-1",
        &f.endpoint_id,
        &sender,
        &cfg(),
        now(),
    )
    .await
    .unwrap();
    assert!(out.delivered, "{out:?}");
    assert_eq!(sender.sent()[0].event_type, "ping");
    let ty: String = f
        .store
        .query_row("SELECT type FROM webhook_events", [], |r| r.get(0))
        .unwrap();
    assert_eq!(ty, "ping");
}

#[tokio::test]
async fn serial_per_endpoint_and_concurrency_cap() {
    let f = fixture();
    insert_event(&f.store, "evt_1", "sale.completed", "s1", now());
    insert_event(&f.store, "evt_2", "sale.completed", "s2", now());
    let sender = Arc::new(RecordingSender::default());
    let report = drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), now())
        .await
        .unwrap();
    // One in flight per endpoint per drain.
    assert_eq!(report.claimed, 1);
    let report = drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), now())
        .await
        .unwrap();
    assert_eq!(report.claimed, 1);
}

#[tokio::test]
async fn prune_delivered_after_30_days() {
    let f = fixture();
    insert_event(&f.store, "evt_1", "sale.completed", "s1", now());
    let sender = Arc::new(RecordingSender::default());
    drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), now())
        .await
        .unwrap();
    let later = now() + chrono::Duration::days(31);
    drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), later)
        .await
        .unwrap();
    let deliveries: i64 = f
        .store
        .query_row("SELECT COUNT(*) FROM webhook_deliveries", [], |r| r.get(0))
        .unwrap();
    let events: i64 = f
        .store
        .query_row("SELECT COUNT(*) FROM webhook_events", [], |r| r.get(0))
        .unwrap();
    assert_eq!((deliveries, events), (0, 0));
}

#[tokio::test]
async fn drain_stores_skips_poisoned_store() {
    let f = fixture();
    insert_event(&f.store, "evt_1", "sale.completed", "s1", now());
    let sender = Arc::new(RecordingSender::default());
    let poisoned = Connection::open_in_memory().unwrap(); // no schema
    let results = drain_stores(
        &f.global,
        vec![
            ("store-bad".to_string(), poisoned),
            ("store-1".to_string(), f.store),
        ],
        &sender,
        &cfg(),
        now(),
    )
    .await;
    assert!(results[0].1.is_err());
    assert_eq!(results[1].1.as_ref().unwrap().delivered, 1);
}

#[tokio::test]
async fn default_stamped_event_carries_bound_store_on_every_attempt() {
    // ADR-89 residual (2): capture stamps "default" when neither
    // the sale row nor the primary location names the global
    // store. Fan-out already accepts that stamp for the drained
    // store; each attempt must carry the endpoint's bound store
    // so the receiver can distinguish stores, body untouched.
    let f = fixture();
    let body = serde_json::json!({
        "id": "evt_1", "type": "sale.completed", "occurred_at": ts(now()),
        "store_id": "default", "entity_id": "s1", "data": {"id": "s1"}
    })
    .to_string();
    f.store
        .execute(
            "INSERT INTO webhook_events (id, type, entity_id, endpoint_id, store_id, occurred_at, body) \
             VALUES ('evt_1', 'sale.completed', 's1', NULL, 'default', ?1, ?2)",
            rusqlite::params![ts(now()), body],
        )
        .unwrap();
    let sender = Arc::new(RecordingSender::with(vec![SendOutcome::HttpFailure {
        status: 500,
        retry_after: None,
    }]));
    let report = drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), now())
        .await
        .unwrap();
    assert_eq!(report.failed, 1);
    let later = now() + chrono::Duration::seconds(70);
    let report = drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), later)
        .await
        .unwrap();
    assert_eq!(report.delivered, 1);
    let sent = sender.sent();
    assert_eq!(sent.len(), 2);
    for request in &sent {
        assert_eq!(request.store_id, "store-1");
        assert_eq!(request.body, body.as_bytes());
    }
    assert_eq!(sent[0].delivery_id, sent[1].delivery_id);
    assert_eq!(sent[0].event_id, sent[1].event_id);
}

// ── ADR-89 residual (1): disable-window backfill ──────────────────

fn status_of(store: &Connection, event_id: &str) -> Option<String> {
    store
        .query_row(
            "SELECT status FROM webhook_deliveries WHERE event_id = ?1",
            [event_id],
            |r| r.get(0),
        )
        .optional()
        .unwrap()
}

async fn drain_repeatedly(
    f: &Fixture,
    sender: &Arc<RecordingSender>,
    at: DateTime<Utc>,
    ticks: usize,
) {
    for _ in 0..ticks {
        drain_store(&f.global, &f.store, "store-1", sender, &cfg(), at)
            .await
            .unwrap();
    }
}

fn sent_ids(sender: &RecordingSender) -> Vec<String> {
    sender.sent().iter().map(|r| r.event_id.clone()).collect()
}

#[tokio::test]
async fn disable_capture_reenable_before_tick_never_backfills() {
    // ADR-89 D4: events captured while disabled are not backfilled
    // on re-enable, even when disable, capture and re-enable all
    // land inside one 15 s poll window with no drain tick between.
    // A delivery parked before the disable and an event captured
    // while active but not yet fanned out must both survive it.
    let f = fixture();
    let t0 = now();
    let sender = Arc::new(RecordingSender::default());
    insert_event(&f.store, "evt_parked", "sale.completed", "s1", t0);
    let mut paused = cfg();
    paused.paused = true;
    drain_store(&f.global, &f.store, "store-1", &sender, &paused, t0)
        .await
        .unwrap();
    assert_eq!(
        status_of(&f.store, "evt_parked").as_deref(),
        Some("pending")
    );
    // Captured while active, never fanned out before the disable.
    insert_event(
        &f.store,
        "evt_pre",
        "sale.completed",
        "s2",
        t0 + chrono::Duration::seconds(10),
    );
    set_active_on(
        &f.global,
        "store-1",
        &f.endpoint_id,
        false,
        Some("off"),
        t0 + chrono::Duration::seconds(20),
    )
    .unwrap();
    insert_event(
        &f.store,
        "evt_during",
        "sale.completed",
        "s3",
        t0 + chrono::Duration::seconds(30),
    );
    set_active_on(
        &f.global,
        "store-1",
        &f.endpoint_id,
        true,
        None,
        t0 + chrono::Duration::seconds(40),
    )
    .unwrap();
    insert_event(
        &f.store,
        "evt_after",
        "sale.completed",
        "s4",
        t0 + chrono::Duration::seconds(50),
    );
    // First tick only now: serial per endpoint, so drain repeatedly.
    drain_repeatedly(&f, &sender, t0 + chrono::Duration::seconds(60), 6).await;
    assert_eq!(sent_ids(&sender), ["evt_parked", "evt_pre", "evt_after"]);
    assert_eq!(
        status_of(&f.store, "evt_during").as_deref(),
        Some("cancelled")
    );
}

#[tokio::test]
async fn two_disable_cycles_before_tick_each_exclude_their_window() {
    let f = fixture();
    let t0 = now();
    let sender = Arc::new(RecordingSender::default());
    let at = |s: i64| t0 + chrono::Duration::seconds(s);
    set_active_on(&f.global, "store-1", &f.endpoint_id, false, None, at(10)).unwrap();
    insert_event(&f.store, "evt_a", "sale.completed", "s1", at(20));
    set_active_on(&f.global, "store-1", &f.endpoint_id, true, None, at(30)).unwrap();
    insert_event(&f.store, "evt_b", "sale.completed", "s2", at(40));
    set_active_on(&f.global, "store-1", &f.endpoint_id, false, None, at(50)).unwrap();
    insert_event(&f.store, "evt_c", "sale.completed", "s3", at(60));
    set_active_on(&f.global, "store-1", &f.endpoint_id, true, None, at(70)).unwrap();
    insert_event(&f.store, "evt_d", "sale.completed", "s4", at(80));
    drain_repeatedly(&f, &sender, at(90), 6).await;
    assert_eq!(sent_ids(&sender), ["evt_b", "evt_d"]);
    assert_eq!(status_of(&f.store, "evt_a").as_deref(), Some("cancelled"));
    assert_eq!(status_of(&f.store, "evt_c").as_deref(), Some("cancelled"));
}

#[tokio::test]
async fn gone_410_disable_window_never_backfills() {
    // The 410 auto-disable is a disable (D7): its window excludes
    // exactly like an operator disable.
    let f = fixture();
    let t0 = now();
    let at = |s: i64| t0 + chrono::Duration::seconds(s);
    insert_event(&f.store, "evt_1", "sale.completed", "s1", t0);
    let sender = Arc::new(RecordingSender::with(vec![SendOutcome::HttpFailure {
        status: 410,
        retry_after: None,
    }]));
    drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), at(10))
        .await
        .unwrap();
    // Captured while active (concurrent with the 410 send, so not
    // yet fanned out when the endpoint disabled at at(10)).
    insert_event(&f.store, "evt_pre", "sale.completed", "s2", at(5));
    insert_event(&f.store, "evt_during", "sale.completed", "s3", at(20));
    set_active_on(&f.global, "store-1", &f.endpoint_id, true, None, at(30)).unwrap();
    insert_event(&f.store, "evt_after", "sale.completed", "s4", at(40));
    drain_repeatedly(&f, &sender, at(50), 6).await;
    assert_eq!(sent_ids(&sender), ["evt_1", "evt_pre", "evt_after"]);
    assert_eq!(
        status_of(&f.store, "evt_during").as_deref(),
        Some("cancelled")
    );
}

#[tokio::test]
async fn licence_pause_is_not_a_disable_window() {
    // D9 pause materialises and parks; events captured during the
    // pause deliver on resume inside their age window.
    let f = fixture();
    let t0 = now();
    let sender = Arc::new(RecordingSender::default());
    let mut paused = cfg();
    paused.paused = true;
    insert_event(&f.store, "evt_1", "sale.completed", "s1", t0);
    drain_store(&f.global, &f.store, "store-1", &sender, &paused, t0)
        .await
        .unwrap();
    insert_event(
        &f.store,
        "evt_2",
        "sale.completed",
        "s2",
        t0 + chrono::Duration::seconds(10),
    );
    drain_store(
        &f.global,
        &f.store,
        "store-1",
        &sender,
        &paused,
        t0 + chrono::Duration::seconds(20),
    )
    .await
    .unwrap();
    assert!(sender.sent().is_empty());
    drain_repeatedly(&f, &sender, t0 + chrono::Duration::seconds(30), 4).await;
    assert_eq!(sent_ids(&sender), ["evt_1", "evt_2"]);
}

// ── ADR-89 residual (3): terminal-row prune ───────────────────────

#[allow(clippy::too_many_arguments)]
fn insert_delivery(
    f: &Fixture,
    id: &str,
    event_id: &str,
    status: &str,
    updated_at: DateTime<Utc>,
    window_started_at: DateTime<Utc>,
    next_attempt_at: DateTime<Utc>,
) {
    f.store
        .execute(
            "INSERT INTO webhook_deliveries \
             (id, endpoint_id, event_id, status, attempts, next_attempt_at, \
              lease_until, last_error, window_started_at, delivered_at, \
              created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, 1, ?5, NULL, NULL, ?6, NULL, ?7, ?7)",
            rusqlite::params![
                id,
                f.endpoint_id,
                event_id,
                status,
                ts(next_attempt_at),
                ts(window_started_at),
                ts(updated_at),
            ],
        )
        .unwrap();
}

fn event_exists(store: &Connection, event_id: &str) -> bool {
    store
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM webhook_events WHERE id = ?1)",
            [event_id],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
        == 1
}

#[tokio::test]
async fn prune_terminal_rows_after_30_days_keeps_live_and_recent() {
    // D3/D7: dead_letter/cancelled prune after the same 30-day
    // retention as delivered; pending/delivering never prune, and
    // an event referenced by a recent dead letter (inside its
    // requeue window) is kept however old the event is.
    let f = fixture();
    let t0 = now();
    let days = |d: i64| t0 - chrono::Duration::days(d);
    for (event, entity) in [
        ("evt_dead_old", "s1"),
        ("evt_dead_recent", "s2"),
        ("evt_dead_edge", "s3"),
        ("evt_cancel_old", "s4"),
        ("evt_cancel_recent", "s5"),
        ("evt_pending", "s6"),
        ("evt_delivering", "s7"),
    ] {
        // Occurred before endpoint creation: fan-out skips these,
        // so only the rows inserted below exist.
        insert_event(&f.store, event, "sale.completed", entity, days(40));
    }
    insert_delivery(
        &f,
        "d1",
        "evt_dead_old",
        "dead_letter",
        days(31),
        days(38),
        days(31),
    );
    insert_delivery(
        &f,
        "d2",
        "evt_dead_recent",
        "dead_letter",
        days(1),
        days(8),
        days(1),
    );
    insert_delivery(
        &f,
        "d3",
        "evt_dead_edge",
        "dead_letter",
        days(30),
        days(37),
        days(30),
    );
    insert_delivery(
        &f,
        "d4",
        "evt_cancel_old",
        "cancelled",
        days(31),
        days(38),
        days(31),
    );
    insert_delivery(
        &f,
        "d5",
        "evt_cancel_recent",
        "cancelled",
        days(1),
        days(8),
        days(1),
    );
    insert_delivery(
        &f,
        "d6",
        "evt_pending",
        "pending",
        days(40),
        days(1),
        t0 + chrono::Duration::hours(1),
    );
    insert_delivery(
        &f,
        "d7",
        "evt_delivering",
        "delivering",
        days(40),
        days(1),
        days(1),
    );
    f.store
        .execute(
            "UPDATE webhook_deliveries SET lease_until = ?1 WHERE id = 'd7'",
            [ts(t0 + chrono::Duration::hours(1))],
        )
        .unwrap();
    let sender = Arc::new(RecordingSender::default());
    drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), t0)
        .await
        .unwrap();
    assert!(sender.sent().is_empty());
    assert_eq!(
        status_of(&f.store, "evt_dead_old"),
        None,
        "old dead letter pruned"
    );
    assert_eq!(
        status_of(&f.store, "evt_cancel_old"),
        None,
        "old cancelled pruned"
    );
    assert_eq!(
        status_of(&f.store, "evt_dead_recent").as_deref(),
        Some("dead_letter"),
        "recent dead letter kept for requeue"
    );
    assert_eq!(
        status_of(&f.store, "evt_dead_edge").as_deref(),
        Some("dead_letter"),
        "exactly at retention is not past it"
    );
    assert_eq!(
        status_of(&f.store, "evt_cancel_recent").as_deref(),
        Some("cancelled")
    );
    assert_eq!(
        status_of(&f.store, "evt_pending").as_deref(),
        Some("pending"),
        "pending never prunes"
    );
    assert_eq!(
        status_of(&f.store, "evt_delivering").as_deref(),
        Some("delivering"),
        "delivering never prunes"
    );
    assert!(
        !event_exists(&f.store, "evt_dead_old"),
        "unreferenced old event pruned"
    );
    assert!(!event_exists(&f.store, "evt_cancel_old"));
    assert!(
        event_exists(&f.store, "evt_dead_recent"),
        "event with a recent dead letter kept"
    );
    assert!(event_exists(&f.store, "evt_pending"));
}

// ── Coverage slice B: refusal/error arms ─────────────────────────

#[test]
fn delivery_error_display_and_conversions() {
    let database = Connection::open_in_memory()
        .unwrap()
        .query_row("SELECT * FROM no_such_table", [], |r| r.get::<_, i64>(0))
        .unwrap_err();
    assert!(
        DeliveryError::Database(database)
            .to_string()
            .starts_with("webhook delivery database error:")
    );
    assert_eq!(
        DeliveryError::Registry(WebhookError::EmptyEventTypes).to_string(),
        "webhook endpoint must subscribe to at least one event type"
    );
    assert_eq!(
        DeliveryError::NotFound.to_string(),
        "webhook endpoint not found"
    );
    assert_eq!(
        DeliveryError::Invalid("endpoint is disabled").to_string(),
        "endpoint is disabled"
    );
    // Registry NotFound maps to the delivery NotFound (no oracle);
    // every other registry error stays wrapped.
    assert!(matches!(
        DeliveryError::from(WebhookError::NotFound),
        DeliveryError::NotFound
    ));
    assert!(matches!(
        DeliveryError::from(WebhookError::CorruptRow("active")),
        DeliveryError::Registry(WebhookError::CorruptRow("active"))
    ));
    let database = Connection::open_in_memory()
        .unwrap()
        .query_row("SELECT * FROM no_such_table", [], |r| r.get::<_, i64>(0))
        .unwrap_err();
    assert!(matches!(
        DeliveryError::from(database),
        DeliveryError::Database(_)
    ));
    // Backoff floor: zero/negative attempts take the 1 m base.
    for attempts in [0, -3] {
        let d = backoff_after(attempts, "del_x").as_secs();
        assert!((60..=66).contains(&d), "{attempts}: {d}");
    }
}

#[tokio::test]
async fn drain_unknown_store_and_foreign_events_materialise_nothing() {
    let f = fixture();
    insert_event(&f.store, "evt_1", "sale.completed", "s1", now());
    // An event stamped with a different real store stays foreign.
    f.store
        .execute(
            "INSERT INTO webhook_events (id, type, entity_id, endpoint_id, store_id, occurred_at, body) \
             VALUES ('evt_foreign', 'sale.completed', 's9', NULL, 'store-2', ?1, '{}')",
            [ts(now())],
        )
        .unwrap();
    let sender = Arc::new(RecordingSender::default());
    // No endpoints bound to store-unknown: fan-out is a no-op and
    // the pending sweep sees nothing of store-1's.
    let report = drain_store(&f.global, &f.store, "store-unknown", &sender, &cfg(), now())
        .await
        .unwrap();
    assert_eq!(report, DrainReport::default());
    let report = drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), now())
        .await
        .unwrap();
    assert_eq!(report.materialised, 1, "foreign event must not fan out");
    assert_eq!(sender.sent()[0].event_id, "evt_1");
}

#[tokio::test]
async fn targeted_ping_event_bypasses_subscription_other_endpoint_skipped() {
    let f = fixture();
    // Ping targeted at this endpoint materialises even though
    // `ping` is not in its subscription; a ping targeted at a
    // different endpoint never materialises here.
    for (event, target) in [
        ("evt_ping_me", f.endpoint_id.as_str()),
        ("evt_ping_other", "wh-other"),
    ] {
        f.store
            .execute(
                "INSERT INTO webhook_events (id, type, entity_id, endpoint_id, store_id, occurred_at, body) \
                 VALUES (?1, 'ping', ?2, ?2, 'store-1', ?3, '{}')",
                rusqlite::params![event, target, ts(now())],
            )
            .unwrap();
    }
    let sender = Arc::new(RecordingSender::default());
    let report = drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), now())
        .await
        .unwrap();
    assert_eq!(report.materialised, 1);
    assert_eq!(sender.sent()[0].event_id, "evt_ping_me");
    assert_eq!(status_of(&f.store, "evt_ping_other"), None);
}

#[tokio::test]
async fn legacy_disabled_without_interval_cancels_at_fanout() {
    // Parked before the interval ledger existed (flag flipped
    // directly, no open window): fan-out keeps the fail-closed
    // shape and cancels instead of parking.
    let f = fixture();
    f.global
        .execute(
            "UPDATE webhook_endpoints_local SET active = 0 WHERE id = ?1",
            [&f.endpoint_id],
        )
        .unwrap();
    insert_event(&f.store, "evt_1", "sale.completed", "s1", now());
    let sender = Arc::new(RecordingSender::default());
    let report = drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), now())
        .await
        .unwrap();
    assert_eq!(report.cancelled, 1);
    assert_eq!(status_of(&f.store, "evt_1").as_deref(), Some("cancelled"));
    assert!(sender.sent().is_empty());
}

#[tokio::test]
async fn sweep_reclaims_null_and_garbage_leases_dead_letters_aged_delivering() {
    let f = fixture();
    let sender = Arc::new(RecordingSender::default());
    let mut paused = cfg();
    paused.paused = true;
    // Three events materialised parked, then hand-shaped claims.
    for (event, entity) in [
        ("evt_null", "s1"),
        ("evt_garbage", "s2"),
        ("evt_aged", "s3"),
    ] {
        insert_event(&f.store, event, "sale.completed", entity, now());
    }
    drain_store(&f.global, &f.store, "store-1", &sender, &paused, now())
        .await
        .unwrap();
    f.store
        .execute_batch(
            "UPDATE webhook_deliveries SET status='delivering', attempts=1, lease_until=NULL \
             WHERE event_id='evt_null'; \
             UPDATE webhook_deliveries SET status='delivering', attempts=1, lease_until='not-a-time' \
             WHERE event_id='evt_garbage';",
        )
        .unwrap();
    f.store
        .execute(
            "UPDATE webhook_deliveries SET status='delivering', attempts=1, \
             lease_until=?1, window_started_at=?2 WHERE event_id='evt_aged'",
            rusqlite::params![
                ts(now() + chrono::Duration::hours(1)),
                ts(now() - chrono::Duration::days(8))
            ],
        )
        .unwrap();
    // Aged delivering dead-letters in the sweep even though its
    // lease is still valid; the other two reclaim and (serial
    // per endpoint) deliver one per drain.
    let report = drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), now())
        .await
        .unwrap();
    assert_eq!(report.dead_lettered, 1);
    assert_eq!(
        status_of(&f.store, "evt_aged").as_deref(),
        Some("dead_letter")
    );
    drain_repeatedly(&f, &sender, now(), 3).await;
    assert_eq!(
        status_of(&f.store, "evt_null").as_deref(),
        Some("delivered")
    );
    assert_eq!(
        status_of(&f.store, "evt_garbage").as_deref(),
        Some("delivered")
    );
    let ep = crate::webhooks::get_on(&f.global, "store-1", &f.endpoint_id)
        .unwrap()
        .unwrap();
    assert_eq!(ep.consecutive_dead_letters, 0, "success resets the counter");
}

#[tokio::test]
async fn unparseable_window_is_not_aged_and_still_delivers() {
    // A corrupt window timestamp must not dead-letter the row:
    // age is only proven by a parseable window past the cap.
    let f = fixture();
    insert_event(&f.store, "evt_1", "sale.completed", "s1", now());
    let sender = Arc::new(RecordingSender::default());
    let mut paused = cfg();
    paused.paused = true;
    drain_store(&f.global, &f.store, "store-1", &sender, &paused, now())
        .await
        .unwrap();
    f.store
        .execute(
            "UPDATE webhook_deliveries SET window_started_at='garbage'",
            [],
        )
        .unwrap();
    let report = drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), now())
        .await
        .unwrap();
    assert_eq!(report.delivered, 1);
    assert_eq!(report.dead_lettered, 0);
}

#[tokio::test]
async fn unusable_window_restamps_so_age_cap_eventually_dead_letters() {
    // A window that cannot prove age -- unparseable, or parseable
    // but far in the future -- must not exempt a failing delivery
    // from the age cap forever: without a restamp it retries
    // 6-hourly indefinitely and never dead-letters. The sweep
    // restamps it to `now` (the row still gets its full window and
    // still delivers if the endpoint recovers), so past the cap it
    // dead-letters like any aged row.
    for corrupt in [
        "garbage".to_string(),
        ts(now() + chrono::Duration::days(3650)),
    ] {
        let f = fixture();
        insert_event(&f.store, "evt_1", "sale.completed", "s1", now());
        let sender = Arc::new(RecordingSender::with(vec![SendOutcome::HttpFailure {
            status: 500,
            retry_after: None,
        }]));
        let mut paused = cfg();
        paused.paused = true;
        drain_store(&f.global, &f.store, "store-1", &sender, &paused, now())
            .await
            .unwrap();
        f.store
            .execute(
                "UPDATE webhook_deliveries SET window_started_at=?1",
                [&corrupt],
            )
            .unwrap();
        let report = drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), now())
            .await
            .unwrap();
        assert_eq!(
            report.failed, 1,
            "corrupt window {corrupt:?} still attempts"
        );
        assert_eq!(report.dead_lettered, 0);
        let window: String = f
            .store
            .query_row(
                "SELECT window_started_at FROM webhook_deliveries",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            window,
            ts(now()),
            "unusable window {corrupt:?} restamps to now so the cap can fire"
        );
        let report = drain_store(
            &f.global,
            &f.store,
            "store-1",
            &sender,
            &cfg(),
            now() + chrono::Duration::days(8),
        )
        .await
        .unwrap();
        assert_eq!(
            report.dead_lettered, 1,
            "past the restamped cap: {report:?}"
        );
        assert_eq!(status_of(&f.store, "evt_1").as_deref(), Some("dead_letter"));
        assert_eq!(sender.sent().len(), 1, "no send past the age cap");
    }
}

#[tokio::test]
async fn claim_respects_busy_endpoint_and_concurrency_bounds() {
    let f = fixture();
    // Second endpoint on the same store.
    let second = create_on(
        &f.global,
        NewWebhook {
            store_id: "store-1".to_string(),
            name: "second".to_string(),
            url: "https://example.com/other".to_string(),
            class: DestinationClass::PublicHttps,
            event_types: vec!["sale.completed".to_string()],
            created_by: "user-owner".to_string(),
            own_ports: vec![3099],
        },
        now(),
    )
    .unwrap();
    insert_event(&f.store, "evt_1", "sale.completed", "s1", now());
    let sender = Arc::new(RecordingSender::default());
    let mut paused = cfg();
    paused.paused = true;
    drain_store(&f.global, &f.store, "store-1", &sender, &paused, now())
        .await
        .unwrap();
    // Global cap 1: only one of the two endpoints claims.
    let mut capped = cfg();
    capped.max_concurrent = 1;
    let report = drain_store(&f.global, &f.store, "store-1", &sender, &capped, now())
        .await
        .unwrap();
    assert_eq!(report.claimed, 1);
    // max_concurrent 0 still claims one (floor of 1, never a
    // silently stalled drain).
    let mut zero = cfg();
    zero.max_concurrent = 0;
    let report = drain_store(&f.global, &f.store, "store-1", &sender, &zero, now())
        .await
        .unwrap();
    assert_eq!(report.claimed, 1);
    assert_eq!(sender.sent().len(), 2);

    // Busy endpoint: an unexpired delivering lease blocks the
    // next pending row for that endpoint only.
    insert_event(&f.store, "evt_2", "sale.completed", "s2", now());
    insert_event(&f.store, "evt_3", "sale.completed", "s3", now());
    drain_store(&f.global, &f.store, "store-1", &sender, &paused, now())
        .await
        .unwrap();
    f.store
        .execute(
            "UPDATE webhook_deliveries SET status='delivering', lease_until=?1 \
             WHERE endpoint_id=?2 AND event_id='evt_2'",
            rusqlite::params![ts(now() + chrono::Duration::hours(1)), f.endpoint_id],
        )
        .unwrap();
    let report = drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), now())
        .await
        .unwrap();
    // One row goes to the second endpoint; the first endpoint's
    // pending row stays behind its busy lease.
    assert_eq!(report.claimed, 1);
    let pending: i64 = f
        .store
        .query_row(
            "SELECT COUNT(*) FROM webhook_deliveries \
             WHERE endpoint_id=?1 AND status='pending'",
            [&f.endpoint_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(pending, 1);
    let _ = second;
}

#[tokio::test]
async fn claim_row_vanishing_mid_claim_is_skipped() {
    // Concurrent delete between candidate read and claim update:
    // changed == 0 skips the row instead of sending for it.
    let f = fixture();
    insert_event(&f.store, "evt_1", "sale.completed", "s1", now());
    let sender = Arc::new(RecordingSender::default());
    let mut paused = cfg();
    paused.paused = true;
    drain_store(&f.global, &f.store, "store-1", &sender, &paused, now())
        .await
        .unwrap();
    f.store
        .execute_batch(
            "CREATE TRIGGER vanish BEFORE UPDATE ON webhook_deliveries \
             BEGIN DELETE FROM webhook_deliveries WHERE id = OLD.id; END;",
        )
        .unwrap();
    let report = drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), now())
        .await
        .unwrap();
    assert_eq!(report.claimed, 0);
    assert!(sender.sent().is_empty());
}

fn fabricated_claim(f: &Fixture, window_started_at: DateTime<Utc>) -> Claimed {
    let endpoint = crate::webhooks::get_on(&f.global, "store-1", &f.endpoint_id)
        .unwrap()
        .unwrap();
    Claimed {
        delivery_id: "del_fabricated".to_string(),
        endpoint,
        event_id: "evt_1".to_string(),
        event_type: "sale.completed".to_string(),
        body: "{}".to_string(),
        attempts: 1,
        lease_until: None,
        window_started_at: ts(window_started_at),
    }
}

#[tokio::test]
async fn record_outcome_aged_failure_dead_letters_with_code() {
    // Failure recorded after the window aged out (send started
    // inside it): dead-letter with the failure's own code, and
    // the endpoint counter bumps.
    let f = fixture();
    insert_event(&f.store, "evt_1", "sale.completed", "s1", now());
    let sender = Arc::new(RecordingSender::default());
    let mut paused = cfg();
    paused.paused = true;
    drain_store(&f.global, &f.store, "store-1", &sender, &paused, now())
        .await
        .unwrap();
    let delivery_id: String = f
        .store
        .query_row("SELECT id FROM webhook_deliveries", [], |r| r.get(0))
        .unwrap();
    let mut claimed = fabricated_claim(&f, now() - chrono::Duration::days(8));
    claimed.delivery_id = delivery_id;
    f.store
        .execute(
            "UPDATE webhook_deliveries SET status='delivering', attempts=1",
            [],
        )
        .unwrap();
    let outcome = SendOutcome::Transport { code: "timeout" };
    let (d, failed, dead) =
        record_outcome(&f.global, &f.store, "store-1", &claimed, &outcome, now()).unwrap();
    assert_eq!((d, failed, dead), (0, 0, 1));
    let (status, _, err) = delivery_status(&f.store);
    assert_eq!(
        (status.as_str(), err.as_deref()),
        ("dead_letter", Some("timeout"))
    );
    let ep = crate::webhooks::get_on(&f.global, "store-1", &f.endpoint_id)
        .unwrap()
        .unwrap();
    assert_eq!(ep.consecutive_dead_letters, 1);
    assert!(ep.last_failure_at.is_some());
}

#[tokio::test]
async fn record_outcome_retry_after_rules_per_status() {
    // 503 honours Retry-After like 429; a hint below the backoff
    // never shortens it; other statuses ignore the hint.
    for (status, hint_secs, expect_hint) in
        [(503, 3600, true), (429, 10, false), (500, 3600, false)]
    {
        let f = fixture();
        insert_event(&f.store, "evt_1", "sale.completed", "s1", now());
        let sender = Arc::new(RecordingSender::with(vec![SendOutcome::HttpFailure {
            status,
            retry_after: Some(Duration::from_secs(hint_secs)),
        }]));
        drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), now())
            .await
            .unwrap();
        let next: String = f
            .store
            .query_row("SELECT next_attempt_at FROM webhook_deliveries", [], |r| {
                r.get(0)
            })
            .unwrap();
        if expect_hint {
            assert_eq!(
                next,
                ts(now() + chrono::Duration::seconds(3600)),
                "{status}"
            );
        } else {
            // Backoff for attempt 1 is 60 s + <10% jitter.
            assert!(
                next > ts(now() + chrono::Duration::seconds(59)),
                "{status}: {next}"
            );
            assert!(
                next <= ts(now() + chrono::Duration::seconds(66)),
                "{status}: {next}"
            );
        }
        let ep = crate::webhooks::get_on(&f.global, "store-1", &f.endpoint_id)
            .unwrap()
            .unwrap();
        assert!(ep.last_failure_at.is_some());
        assert!(ep.active, "only 410 disables");
    }
}

#[tokio::test]
async fn gone_410_still_disables_when_audit_home_broken() {
    // Best-effort audit: a missing audit_log must not stop the
    // disable (D8 disable discipline).
    let f = fixture();
    insert_event(&f.store, "evt_1", "sale.completed", "s1", now());
    f.store.execute_batch("DROP TABLE audit_log;").unwrap();
    let sender = Arc::new(RecordingSender::with(vec![SendOutcome::HttpFailure {
        status: 410,
        retry_after: None,
    }]));
    let report = drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), now())
        .await
        .unwrap();
    assert_eq!(report.dead_lettered, 1);
    let ep = crate::webhooks::get_on(&f.global, "store-1", &f.endpoint_id)
        .unwrap()
        .unwrap();
    assert!(!ep.active);
}

#[tokio::test]
async fn gone_410_for_deleted_endpoint_still_dead_letters() {
    // Endpoint deleted between claim and record: the disable
    // attempt fails NotFound and is swallowed; the row still
    // dead-letters.
    let f = fixture();
    insert_event(&f.store, "evt_1", "sale.completed", "s1", now());
    let sender = Arc::new(RecordingSender::default());
    let mut paused = cfg();
    paused.paused = true;
    drain_store(&f.global, &f.store, "store-1", &sender, &paused, now())
        .await
        .unwrap();
    let delivery_id: String = f
        .store
        .query_row("SELECT id FROM webhook_deliveries", [], |r| r.get(0))
        .unwrap();
    let mut claimed = fabricated_claim(&f, now());
    claimed.delivery_id = delivery_id;
    f.store
        .execute(
            "UPDATE webhook_deliveries SET status='delivering', attempts=1",
            [],
        )
        .unwrap();
    crate::webhooks::delete_on(&f.global, "store-1", &f.endpoint_id).unwrap();
    let outcome = SendOutcome::HttpFailure {
        status: 410,
        retry_after: None,
    };
    let (d, failed, dead) =
        record_outcome(&f.global, &f.store, "store-1", &claimed, &outcome, now()).unwrap();
    assert_eq!((d, failed, dead), (0, 0, 1));
    assert_eq!(delivery_status(&f.store).0, "dead_letter");
}

#[tokio::test]
async fn unopenable_secret_is_retryable_refusal_never_sent() {
    let f = fixture();
    insert_event(&f.store, "evt_1", "sale.completed", "s1", now());
    f.global
        .execute(
            "UPDATE webhook_endpoints_local SET secret_ciphertext='tampered' WHERE id=?1",
            [&f.endpoint_id],
        )
        .unwrap();
    let sender = Arc::new(RecordingSender::default());
    let report = drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), now())
        .await
        .unwrap();
    assert_eq!(report.failed, 1);
    assert!(sender.sent().is_empty(), "no send without the secret");
    let (status, attempts, err) = delivery_status(&f.store);
    assert_eq!(
        (status.as_str(), attempts, err.as_deref()),
        ("pending", 1, Some("secret_open_failed"))
    );
}

struct PanickingSender;

impl Sender for PanickingSender {
    fn send<'a>(
        &'a self,
        _req: SendRequest,
    ) -> Pin<Box<dyn Future<Output = SendOutcome> + Send + 'a>> {
        Box::pin(async { panic!("simulated sender panic") })
    }
}

#[tokio::test]
async fn panicked_send_leaves_row_for_lease_reclaim() {
    let f = fixture();
    insert_event(&f.store, "evt_1", "sale.completed", "s1", now());
    let sender = Arc::new(PanickingSender);
    let report = drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), now())
        .await
        .unwrap();
    assert_eq!(report.claimed, 1);
    assert_eq!(
        (report.delivered, report.failed, report.dead_lettered),
        (0, 0, 0)
    );
    // Still delivering under its lease; after expiry the reclaim
    // path redelivers with the same event id.
    assert_eq!(delivery_status(&f.store).0, "delivering");
    let good = Arc::new(RecordingSender::default());
    let later = now() + chrono::Duration::seconds(61);
    let report = drain_store(&f.global, &f.store, "store-1", &good, &cfg(), later)
        .await
        .unwrap();
    assert_eq!(report.delivered, 1);
    assert_eq!(good.sent()[0].event_id, "evt_1");
}

#[tokio::test]
async fn paused_drain_still_sweeps_and_prunes() {
    // Licence pause stops claiming, not housekeeping: aged rows
    // dead-letter and terminal rows prune while paused.
    let f = fixture();
    insert_event(
        &f.store,
        "evt_old",
        "sale.completed",
        "s1",
        now() - chrono::Duration::days(40),
    );
    insert_delivery(
        &f,
        "d_old",
        "evt_old",
        "dead_letter",
        now() - chrono::Duration::days(31),
        now() - chrono::Duration::days(38),
        now() - chrono::Duration::days(31),
    );
    insert_event(&f.store, "evt_aged", "sale.completed", "s2", now());
    let sender = Arc::new(RecordingSender::default());
    let mut paused = cfg();
    paused.paused = true;
    drain_store(&f.global, &f.store, "store-1", &sender, &paused, now())
        .await
        .unwrap();
    f.store
        .execute(
            "UPDATE webhook_deliveries SET window_started_at=?1 WHERE event_id='evt_aged'",
            [ts(now() - chrono::Duration::days(8))],
        )
        .unwrap();
    let report = drain_store(&f.global, &f.store, "store-1", &sender, &paused, now())
        .await
        .unwrap();
    assert_eq!(report.dead_lettered, 1);
    assert_eq!(report.claimed, 0);
    assert_eq!(status_of(&f.store, "evt_old"), None, "pruned while paused");
    assert!(sender.sent().is_empty());
}

#[tokio::test]
async fn cancel_endpoint_deliveries_and_requeue_refusals() {
    let f = fixture();
    for (event, entity) in [("evt_1", "s1"), ("evt_2", "s2"), ("evt_3", "s3")] {
        insert_event(&f.store, event, "sale.completed", entity, now());
    }
    let sender = Arc::new(RecordingSender::default());
    let mut paused = cfg();
    paused.paused = true;
    drain_store(&f.global, &f.store, "store-1", &sender, &paused, now())
        .await
        .unwrap();
    // Hand-shape one delivered, one pending, one delivering.
    f.store
        .execute_batch(
            "UPDATE webhook_deliveries SET status='delivered' WHERE event_id='evt_1';              UPDATE webhook_deliveries SET status='delivering' WHERE event_id='evt_3';",
        )
        .unwrap();
    // Pending + delivering cancel; delivered is untouched.
    let cancelled = cancel_endpoint_deliveries(&f.store, &f.endpoint_id, now()).unwrap();
    assert_eq!(cancelled, 2);
    assert_eq!(status_of(&f.store, "evt_1").as_deref(), Some("delivered"));
    assert_eq!(status_of(&f.store, "evt_2").as_deref(), Some("cancelled"));
    assert_eq!(status_of(&f.store, "evt_3").as_deref(), Some("cancelled"));
    assert_eq!(
        cancel_endpoint_deliveries(&f.store, "wh-unknown", now()).unwrap(),
        0
    );
    // Requeue refuses unknown and non-dead-letter rows.
    assert!(!requeue_delivery(&f.store, "del-missing", now()).unwrap());
    let delivered_id: String = f
        .store
        .query_row(
            "SELECT id FROM webhook_deliveries WHERE event_id='evt_1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!requeue_delivery(&f.store, &delivered_id, now()).unwrap());
    assert_eq!(status_of(&f.store, "evt_1").as_deref(), Some("delivered"));
    // Database errors surface, not false.
    let bare = Connection::open_in_memory().unwrap();
    assert!(matches!(
        cancel_endpoint_deliveries(&bare, &f.endpoint_id, now()),
        Err(DeliveryError::Database(_))
    ));
    assert!(matches!(
        requeue_delivery(&bare, "del-1", now()),
        Err(DeliveryError::Database(_))
    ));
    assert!(matches!(
        prune(&bare, now()),
        Err(DeliveryError::Database(_))
    ));
}

#[tokio::test]
async fn ping_refusals_and_outcomes() {
    let f = fixture();
    let sender = Arc::new(RecordingSender::default());
    // Unknown id and another store's id: same NotFound shape.
    for (store_id, endpoint_id) in [
        ("store-1", "wh-missing"),
        ("store-2", f.endpoint_id.as_str()),
    ] {
        assert!(matches!(
            ping_endpoint(
                &f.global,
                &f.store,
                store_id,
                endpoint_id,
                &sender,
                &cfg(),
                now()
            )
            .await,
            Err(DeliveryError::NotFound)
        ));
    }
    // Disabled endpoint: Invalid, and no ping event is written.
    set_active_on(
        &f.global,
        "store-1",
        &f.endpoint_id,
        false,
        Some("off"),
        now(),
    )
    .unwrap();
    assert!(matches!(
        ping_endpoint(
            &f.global,
            &f.store,
            "store-1",
            &f.endpoint_id,
            &sender,
            &cfg(),
            now()
        )
        .await,
        Err(DeliveryError::Invalid(_))
    ));
    let events: i64 = f
        .store
        .query_row("SELECT COUNT(*) FROM webhook_events", [], |r| r.get(0))
        .unwrap();
    assert_eq!(events, 0);
    set_active_on(&f.global, "store-1", &f.endpoint_id, true, None, now()).unwrap();
    // Tampered destination shape: registry refusal, no event.
    f.global
        .execute(
            "UPDATE webhook_endpoints_local SET url='http://example.com/hook' WHERE id=?1",
            [&f.endpoint_id],
        )
        .unwrap();
    assert!(matches!(
        ping_endpoint(
            &f.global,
            &f.store,
            "store-1",
            &f.endpoint_id,
            &sender,
            &cfg(),
            now()
        )
        .await,
        Err(DeliveryError::Registry(WebhookError::InvalidDestination(_)))
    ));
    f.global
        .execute(
            "UPDATE webhook_endpoints_local SET url='https://example.com/hook' WHERE id=?1",
            [&f.endpoint_id],
        )
        .unwrap();
    // Paused: materialises, reports paused, sends nothing.
    let mut paused = cfg();
    paused.paused = true;
    let out = ping_endpoint(
        &f.global,
        &f.store,
        "store-1",
        &f.endpoint_id,
        &sender,
        &paused,
        now(),
    )
    .await
    .unwrap();
    assert!(!out.delivered);
    assert_eq!(out.reason, "paused");
    assert!(out.delivery_id.is_some());
    assert!(sender.sent().is_empty());
    // Receiver failure: reason carries the stable code.
    let failing = Arc::new(RecordingSender::with(vec![SendOutcome::HttpFailure {
        status: 500,
        retry_after: None,
    }]));
    let out = ping_endpoint(
        &f.global,
        &f.store,
        "store-1",
        &f.endpoint_id,
        &failing,
        &cfg(),
        now(),
    )
    .await
    .unwrap();
    assert!(!out.delivered);
    assert_eq!(out.reason, "http_500");
    assert!(out.event_id.starts_with("evt_"));
}

#[tokio::test]
async fn ping_endpoint_busy_and_not_materialised() {
    let f = fixture();
    insert_event(&f.store, "evt_1", "sale.completed", "s1", now());
    let sender = Arc::new(RecordingSender::default());
    let mut paused = cfg();
    paused.paused = true;
    drain_store(&f.global, &f.store, "store-1", &sender, &paused, now())
        .await
        .unwrap();
    // In-flight claim with a live lease: ping queues behind it.
    f.store
        .execute(
            "UPDATE webhook_deliveries SET status='delivering', lease_until=?1",
            [ts(now() + chrono::Duration::hours(1))],
        )
        .unwrap();
    let out = ping_endpoint(
        &f.global,
        &f.store,
        "store-1",
        &f.endpoint_id,
        &sender,
        &cfg(),
        now(),
    )
    .await
    .unwrap();
    assert!(!out.delivered);
    assert_eq!(out.reason, "endpoint_busy");
    assert!(out.delivery_id.is_some());
    assert!(sender.sent().is_empty());

    // Endpoint created after the ping's clock: the creation
    // watermark keeps the ping event from materialising.
    let future = create_on(
        &f.global,
        NewWebhook {
            store_id: "store-1".to_string(),
            name: "future".to_string(),
            url: "https://example.com/future".to_string(),
            class: DestinationClass::PublicHttps,
            event_types: vec!["ping".to_string()],
            created_by: "user-owner".to_string(),
            own_ports: vec![3099],
        },
        now() + chrono::Duration::hours(1),
    )
    .unwrap();
    let out = ping_endpoint(
        &f.global,
        &f.store,
        "store-1",
        &future.endpoint.id,
        &sender,
        &cfg(),
        now(),
    )
    .await
    .unwrap();
    assert!(!out.delivered);
    assert_eq!(out.reason, "not_materialised");
    assert_eq!(out.delivery_id, None);
}

#[tokio::test]
async fn drain_with_corrupt_registry_row_fails_closed() {
    let f = fixture();
    insert_event(&f.store, "evt_1", "sale.completed", "s1", now());
    f.global
        .execute(
            "UPDATE webhook_endpoints_local SET event_types='[\"order.created\"]' WHERE id=?1",
            [&f.endpoint_id],
        )
        .unwrap();
    let sender = Arc::new(RecordingSender::default());
    assert!(matches!(
        drain_store(&f.global, &f.store, "store-1", &sender, &cfg(), now()).await,
        Err(DeliveryError::Registry(WebhookError::CorruptRow(_)))
    ));
    assert!(sender.sent().is_empty());
}

#[tokio::test]
async fn send_claimed_defaults_corrupt_class_to_public_https() {
    // claim() reads through list_on, which refuses a corrupt
    // class before it can be claimed; the send path's own parse
    // still defaults to the stricter public class rather than
    // trusting the stored spelling.
    let f = fixture();
    insert_event(&f.store, "evt_1", "sale.completed", "s1", now());
    insert_delivery(
        &f,
        "del_fabricated",
        "evt_1",
        "delivering",
        now(),
        now(),
        now(),
    );
    let mut claimed = fabricated_claim(&f, now());
    claimed.endpoint.destination_class = "bogus".to_string();
    let sender = Arc::new(RecordingSender::default());
    let mut report = DrainReport::default();
    let outcomes = send_claimed(
        &f.global,
        &f.store,
        "store-1",
        &sender,
        &cfg(),
        vec![claimed],
        now(),
        &mut report,
    )
    .await
    .unwrap();
    assert_eq!(outcomes.len(), 1);
    assert_eq!(report.delivered, 1);
    assert_eq!(sender.sent()[0].class, DestinationClass::PublicHttps);
}

#[tokio::test]
async fn ping_with_panicking_sender_reports_no_attempt() {
    let f = fixture();
    let sender = Arc::new(PanickingSender);
    let out = ping_endpoint(
        &f.global,
        &f.store,
        "store-1",
        &f.endpoint_id,
        &sender,
        &cfg(),
        now(),
    )
    .await
    .unwrap();
    assert!(!out.delivered);
    assert_eq!(out.reason, "no_attempt");
    assert!(out.delivery_id.is_some());
}

#[test]
fn stale_outcome_never_resurrects_a_row_another_worker_finished() {
    // Claim-race failure injection: worker A claims and sends
    // slowly (lease expires, machine sleeps); worker B reclaims,
    // redelivers and records `delivered`. Worker A's late failure
    // outcome must not resurrect the row to `pending` for a third
    // send, nor count as a fresh failure.
    let f = fixture();
    insert_event(&f.store, "evt_1", "sale.completed", "s1", now());
    fan_out(&f.global, &f.store, "store-1", now()).unwrap();
    let claimed = claim(&f.global, &f.store, "store-1", &cfg(), now(), None).unwrap();
    assert_eq!(claimed.len(), 1);
    // Worker B finishes the row while A is still in flight.
    f.store
        .execute(
            "UPDATE webhook_deliveries SET status='delivered', lease_until=NULL, \
             delivered_at=?1, updated_at=?1 WHERE id=?2",
            rusqlite::params![ts(now()), claimed[0].delivery_id],
        )
        .unwrap();
    let (delivered, failed, dead) = record_outcome(
        &f.global,
        &f.store,
        "store-1",
        &claimed[0],
        &SendOutcome::HttpFailure {
            status: 500,
            retry_after: None,
        },
        now(),
    )
    .unwrap();
    assert_eq!((delivered, failed, dead), (0, 0, 0));
    assert_eq!(delivery_status(&f.store).0, "delivered");

    // Twin: a row cancelled in flight (endpoint deleted) stays
    // cancelled when the in-flight attempt later reports success.
    let f = fixture();
    insert_event(&f.store, "evt_1", "sale.completed", "s1", now());
    fan_out(&f.global, &f.store, "store-1", now()).unwrap();
    let claimed = claim(&f.global, &f.store, "store-1", &cfg(), now(), None).unwrap();
    assert_eq!(claimed.len(), 1);
    assert_eq!(
        cancel_endpoint_deliveries(&f.store, &f.endpoint_id, now()).unwrap(),
        1
    );
    let (delivered, failed, dead) = record_outcome(
        &f.global,
        &f.store,
        "store-1",
        &claimed[0],
        &SendOutcome::Delivered { status: 200 },
        now(),
    )
    .unwrap();
    assert_eq!((delivered, failed, dead), (0, 0, 0));
    assert_eq!(delivery_status(&f.store).0, "cancelled");
}

#[test]
fn stale_outcome_never_overwrites_a_reclaimed_delivery() {
    // Twin of the finished-row case above: worker A's lease
    // expires mid-send, worker B reclaims AND re-claims the row
    // (status back to `delivering`, attempts bumped, fresh
    // lease) and is still in flight when A's late outcome
    // lands. Status alone cannot tell the claims apart: A's
    // failure must not flip B's live claim to `pending` (which
    // would discard B's success and send a third time), and
    // A's late 410 must not dead-letter B's claim or disable
    // the endpoint under it.
    let f = fixture();
    insert_event(&f.store, "evt_1", "sale.completed", "s1", now());
    fan_out(&f.global, &f.store, "store-1", now()).unwrap();
    let claimed_a = claim(&f.global, &f.store, "store-1", &cfg(), now(), None).unwrap();
    assert_eq!(claimed_a.len(), 1);
    // B reclaims the expired lease and re-claims for attempt 2.
    f.store
        .execute(
            "UPDATE webhook_deliveries SET status='delivering', attempts=2, \
             lease_until=?1 WHERE id=?2",
            rusqlite::params![
                ts(now() + chrono::Duration::seconds(120)),
                claimed_a[0].delivery_id
            ],
        )
        .unwrap();
    let (delivered, failed, dead) = record_outcome(
        &f.global,
        &f.store,
        "store-1",
        &claimed_a[0],
        &SendOutcome::HttpFailure {
            status: 500,
            retry_after: None,
        },
        now(),
    )
    .unwrap();
    assert_eq!((delivered, failed, dead), (0, 0, 0));
    let (status, attempts, _) = delivery_status(&f.store);
    assert_eq!(status, "delivering");
    assert_eq!(attempts, 2);

    // Twin: A's late 410 against B's live claim.
    let (delivered, failed, dead) = record_outcome(
        &f.global,
        &f.store,
        "store-1",
        &claimed_a[0],
        &SendOutcome::HttpFailure {
            status: 410,
            retry_after: None,
        },
        now(),
    )
    .unwrap();
    assert_eq!((delivered, failed, dead), (0, 0, 0));
    assert_eq!(delivery_status(&f.store).0, "delivering");
    let endpoint = crate::webhooks::get_on(&f.global, "store-1", &f.endpoint_id)
        .unwrap()
        .unwrap();
    assert!(endpoint.active);

    // Each identity half alone must refuse: same attempts as A
    // (a requeue reset the counter) under a different lease,
    // then A's exact lease under a bumped attempt count.
    for (attempts, lease) in [
        (1, ts(now() + chrono::Duration::seconds(120))),
        (2, ts(now() + chrono::Duration::seconds(60))),
    ] {
        f.store
            .execute(
                "UPDATE webhook_deliveries SET status='delivering', attempts=?1, \
                 lease_until=?2 WHERE id=?3",
                rusqlite::params![attempts, lease, claimed_a[0].delivery_id],
            )
            .unwrap();
        let (delivered, failed, dead) = record_outcome(
            &f.global,
            &f.store,
            "store-1",
            &claimed_a[0],
            &SendOutcome::Delivered { status: 200 },
            now(),
        )
        .unwrap();
        assert_eq!((delivered, failed, dead), (0, 0, 0));
        assert_eq!(delivery_status(&f.store).0, "delivering");
    }
}
