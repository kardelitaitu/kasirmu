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
