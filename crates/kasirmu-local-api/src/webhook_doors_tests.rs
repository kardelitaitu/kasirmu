//! Service-layer tests for the webhook IPC doors (ADR-89 D9).

use super::*;
use chrono::TimeZone;

fn now() -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 30, 12, 0, 0).unwrap()
}

fn conn() -> Connection {
    kasirmu_core::migrations::fresh_db()
}

fn create(
    global: &Connection,
    store_id: &str,
    cap: Option<i64>,
) -> Result<CreatedWebhookDto, WebhookDoorError> {
    create_webhook(
        global,
        store_id,
        "accounting hook",
        "https://example.com/hooks/kasir?token=query-secret",
        "public_https",
        vec!["sale.completed".into(), "refund.created".into()],
        "user-owner",
        &[3099],
        cap,
        now(),
    )
}

#[test]
fn create_shows_secret_once_and_list_carries_host_not_secret() {
    let global = conn();
    let created = create(&global, "store-1", Some(5)).unwrap();
    assert!(created.secret.starts_with("whsec_"));
    assert_eq!(created.endpoint.host, "example.com");
    assert_eq!(created.endpoint.destination_class, "public_https");
    assert_eq!(created.endpoint.secret_prefix, &created.secret[..12]);
    let debug = format!("{created:?}");
    assert!(debug.contains("<redacted>"), "{debug}");
    assert!(!debug.contains(&created.secret));

    let listed = list_webhooks(&global, "store-1").unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].host, "example.com");
    let json = serde_json::to_string(&listed).unwrap();
    assert!(!json.contains(&created.secret), "list leaked secret");
    assert!(list_webhooks(&global, "store-2").unwrap().is_empty());
    // The id-addressed fetch the shell authorizes against.
    let fetched = get_webhook(&global, &created.endpoint.id).unwrap().unwrap();
    assert_eq!(fetched.store_id, "store-1");
    assert!(get_webhook(&global, "nope").unwrap().is_none());
}

#[test]
fn cap_zero_is_a_tier_refusal_and_cap_reached_is_numeric() {
    let global = conn();
    let err = create(&global, "store-1", Some(0)).unwrap_err();
    assert!(matches!(err, WebhookDoorError::Invalid(_)), "{err:?}");
    assert!(err.to_string().contains("tier"), "{err}");
    assert!(err.to_string().contains('0'), "{err}");
    assert!(list_webhooks(&global, "store-1").unwrap().is_empty());

    create(&global, "store-1", Some(1)).unwrap();
    let err = create(&global, "store-1", Some(1)).unwrap_err();
    assert!(err.to_string().contains("1 active of 1"), "{err}");
    // Another store has its own count; unlimited never refuses.
    create(&global, "store-2", Some(1)).unwrap();
    create(&global, "store-1", None).unwrap();
}

#[test]
fn enable_enforces_cap_disable_frees_it_and_active_enable_is_noop() {
    let global = conn();
    let a = create(&global, "store-1", Some(1)).unwrap();
    let b = create(&global, "store-1", None).unwrap();
    let b = set_webhook_active(
        &global,
        "store-1",
        &b.endpoint.id,
        false,
        Some("pause"),
        Some(1),
        now(),
    )
    .unwrap();
    assert!(!b.active);
    assert_eq!(b.pause_reason.as_deref(), Some("pause"));
    // Projected 2 > cap 1 refuses, naming both numbers.
    let err =
        set_webhook_active(&global, "store-1", &b.id, true, None, Some(1), now()).unwrap_err();
    assert!(err.to_string().contains("2"), "{err}");
    assert!(err.to_string().contains('1'), "{err}");
    // Cap 0 on enable is the tier refusal.
    let err =
        set_webhook_active(&global, "store-1", &b.id, true, None, Some(0), now()).unwrap_err();
    assert!(err.to_string().contains("tier"), "{err}");
    // Already-active enable does not double-count against the cap.
    let a2 = set_webhook_active(
        &global,
        "store-1",
        &a.endpoint.id,
        true,
        None,
        Some(1),
        now(),
    )
    .unwrap();
    assert!(a2.active);
    // Disabling a frees the slot; enabling b then fits and clears reason.
    set_webhook_active(
        &global,
        "store-1",
        &a.endpoint.id,
        false,
        None,
        Some(0),
        now(),
    )
    .unwrap();
    let b = set_webhook_active(&global, "store-1", &b.id, true, None, Some(1), now()).unwrap();
    assert!(b.active);
    assert!(b.pause_reason.is_none());
}

#[tokio::test]
async fn update_rotate_delete_and_unknown_shapes() {
    let global = conn();
    let created = create(&global, "store-1", Some(5)).unwrap();
    let id = created.endpoint.id.clone();
    let updated = update_webhook(
        &global,
        "store-1",
        &id,
        "renamed",
        "https://hooks.example.org/x",
        "public_https",
        vec!["ping".into()],
        &[3099],
        now(),
    )
    .unwrap();
    assert_eq!(updated.name, "renamed");
    assert_eq!(updated.host, "hooks.example.org");
    assert_eq!(updated.event_types, ["ping"]);
    assert!(updated.active, "update never touches active");

    // Unknown id and another store's id: identical Invalid shape.
    for (store, target) in [("store-1", "nope"), ("store-2", id.as_str())] {
        let err = update_webhook(
            &global,
            store,
            target,
            "x",
            "https://example.com/x",
            "public_https",
            vec!["ping".into()],
            &[3099],
            now(),
        )
        .unwrap_err();
        assert_eq!(err.to_string(), "webhook endpoint not found");
        let err = rotate_webhook_secret(&global, store, target, now()).unwrap_err();
        assert_eq!(err.to_string(), "webhook endpoint not found");
        let store_conn = conn();
        let sender = std::sync::Arc::new(RecordingSender::default());
        let err = ping_webhook(
            &global,
            &store_conn,
            store,
            target,
            &sender,
            &drain_cfg(),
            now(),
        )
        .await
        .unwrap_err();
        assert_eq!(err.to_string(), "webhook endpoint not found");
    }

    let rotated = rotate_webhook_secret(&global, "store-1", &id, now()).unwrap();
    assert_ne!(rotated.secret, created.secret);
    assert_eq!(rotated.endpoint.secret_prefix, &rotated.secret[..12]);
    assert!(!format!("{rotated:?}").contains(&rotated.secret));

    assert!(delete_webhook(&global, "store-1", &id).unwrap());
    assert!(!delete_webhook(&global, "store-1", &id).unwrap());
    assert!(list_webhooks(&global, "store-1").unwrap().is_empty());
}

#[test]
fn create_refusals_name_the_problem_without_the_query() {
    let global = conn();
    for (class, url, events) in [
        (
            "bogus",
            "https://example.com/x?token=query-secret",
            vec!["ping".to_string()],
        ),
        (
            "public_https",
            "http://example.com/x?token=query-secret",
            vec!["ping".to_string()],
        ),
        (
            "public_https",
            "https://example.com/x",
            vec!["stock.changed".to_string()],
        ),
        ("public_https", "https://example.com/x", vec![]),
        (
            "private",
            "http://localhost:3099/x",
            vec!["ping".to_string()],
        ),
    ] {
        let err = create_webhook(
            &global,
            "store-1",
            "hook",
            url,
            class,
            events,
            "user-owner",
            &[3099],
            Some(5),
            now(),
        )
        .unwrap_err();
        assert!(matches!(err, WebhookDoorError::Invalid(_)), "{err:?}");
        assert!(!err.to_string().contains("query-secret"), "{err}");
    }
    assert!(list_webhooks(&global, "store-1").unwrap().is_empty());
}

#[test]
fn audit_details_carry_host_class_events_never_secret_or_query() {
    let global = conn();
    let created = create(&global, "store-1", Some(5)).unwrap();
    write_webhook_audit(
        &global,
        "user-owner",
        ACTION_WEBHOOK_CREATE,
        &created.endpoint,
    )
    .unwrap();
    let (action, target_id, details): (String, String, String) = global
        .query_row(
            "SELECT action, target_id, details FROM audit_log ORDER BY rowid DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(action, "local_api.webhook.create");
    assert_eq!(target_id, created.endpoint.id);
    assert!(details.contains("example.com"), "{details}");
    assert!(details.contains("public_https"), "{details}");
    assert!(details.contains("sale.completed"), "{details}");
    assert!(!details.contains(&created.secret), "{details}");
    assert!(!details.contains("query-secret"), "{details}");
    assert!(!details.contains("token"), "{details}");
}

/// Store-id normalisation parity across the webhook doors:
/// creation trims the bound store, so the tier-cap count and the
/// list must resolve the same padded spelling to that store —
/// otherwise each padded create counts zero active endpoints and
/// the per-store cap never fires, while the list hides the
/// endpoints that were created.
#[test]
fn padded_store_spelling_cannot_bypass_the_cap_or_hide_endpoints() {
    let global = conn();
    let created = create(&global, " store-1 ", Some(1)).unwrap();
    assert_eq!(created.endpoint.store_id, "store-1");

    let listed = list_webhooks(&global, " store-1 ").unwrap();
    assert_eq!(listed.len(), 1, "padded list must see the endpoint");

    let err = create(&global, " store-1 ", Some(1)).unwrap_err();
    assert!(matches!(err, WebhookDoorError::Invalid(_)), "{err:?}");
    assert_eq!(list_webhooks(&global, "store-1").unwrap().len(), 1);
}

// ── ADR-89 daemon/door slice: real ping, delivery log, requeue, tick ──

use crate::webhooks::delivery::DrainConfig;
use crate::webhooks::sender::{ReqwestSender, SendOutcome, SendRequest, Sender, SystemResolver};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
struct RecordingSender {
    requests: Arc<Mutex<Vec<SendRequest>>>,
}

impl Sender for RecordingSender {
    fn send<'a>(
        &'a self,
        req: SendRequest,
    ) -> Pin<Box<dyn Future<Output = SendOutcome> + Send + 'a>> {
        self.requests.lock().unwrap().push(req);
        Box::pin(async { SendOutcome::Delivered { status: 200 } })
    }
}

fn drain_cfg() -> DrainConfig {
    DrainConfig {
        own_ports: vec![3099, 3100],
        ..DrainConfig::default()
    }
}

fn seed_delivery(
    store: &Connection,
    id: &str,
    endpoint_id: &str,
    event_id: &str,
    status: &str,
    created_at: &str,
) {
    store
        .execute(
            "INSERT INTO webhook_events (id, type, entity_id, endpoint_id, store_id, occurred_at, body, created_at) \
             VALUES (?1, 'sale.completed', ?2, NULL, 'store-1', ?3, '{\"id\":\"x\"}', ?3) \
             ON CONFLICT(id) DO NOTHING",
            rusqlite::params![event_id, format!("sale-{event_id}"), created_at],
        )
        .unwrap();
    store
        .execute(
            "INSERT INTO webhook_deliveries \
             (id, endpoint_id, event_id, status, attempts, next_attempt_at, lease_until, \
              last_error, window_started_at, delivered_at, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, 2, '2026-12-30T13:00:00.000Z', NULL, \
                     CASE WHEN ?4 = 'dead_letter' THEN 'http_500' ELSE NULL END, \
                     ?5, NULL, ?5, ?5)",
            rusqlite::params![id, endpoint_id, event_id, status, created_at],
        )
        .unwrap();
}

#[tokio::test]
async fn ping_delivers_to_loopback_receiver_and_audits_shape() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let captured = Arc::new(Mutex::new(String::new()));
    let sink = Arc::clone(&captured);
    tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let mut buf = vec![0u8; 8192];
        let n = sock.read(&mut buf).await.unwrap();
        *sink.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).into_owned();
        sock.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
            .await
            .unwrap();
    });
    let global = conn();
    let store = conn();
    let created = create_webhook(
        &global,
        "store-1",
        "local hook",
        &format!("http://127.0.0.1:{port}/hook?token=query-secret"),
        "private",
        vec!["ping".into()],
        "user-owner",
        &[3099, 3100],
        Some(5),
        now(),
    )
    .unwrap();
    let sender = Arc::new(ReqwestSender::new(SystemResolver));
    let ping = ping_webhook(
        &global,
        &store,
        "store-1",
        &created.endpoint.id,
        &sender,
        &drain_cfg(),
        now(),
    )
    .await
    .unwrap();
    assert_eq!(ping.endpoint_id, created.endpoint.id);
    assert!(ping.validated);
    assert!(ping.delivered, "reason: {}", ping.reason);
    assert_eq!(ping.reason, "");
    let request = captured.lock().unwrap().clone();
    assert!(request.contains("x-oz-event: ping"), "{request}");
    assert!(!request.contains(&created.secret), "secret on wire raw");
    // The ping delivery is in the log, delivered, terminal next-attempt.
    let log = list_webhook_deliveries(&store, Some(&created.endpoint.id), None).unwrap();
    assert_eq!(log.len(), 1);
    assert_eq!(log[0].status, "delivered");
    assert_eq!(log[0].event_type, "ping");
    assert_eq!(log[0].next_attempt_at, None);
}

#[tokio::test]
async fn ping_disabled_and_foreign_refuse_before_sending() {
    let global = conn();
    let store = conn();
    let created = create(&global, "store-1", Some(5)).unwrap();
    let sender = Arc::new(RecordingSender::default());
    // Foreign store: not-found shape.
    let err = ping_webhook(
        &global,
        &store,
        "store-2",
        &created.endpoint.id,
        &sender,
        &drain_cfg(),
        now(),
    )
    .await
    .unwrap_err();
    assert_eq!(err.to_string(), "webhook endpoint not found");
    set_webhook_active(
        &global,
        "store-1",
        &created.endpoint.id,
        false,
        None,
        Some(5),
        now(),
    )
    .unwrap();
    let err = ping_webhook(
        &global,
        &store,
        "store-1",
        &created.endpoint.id,
        &sender,
        &drain_cfg(),
        now(),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, WebhookDoorError::Invalid(_)), "{err:?}");
    assert!(sender.requests.lock().unwrap().is_empty());
}

#[test]
fn delivery_log_is_bounded_newest_first_and_carries_no_secret_or_query() {
    let store = conn();
    for i in 0..5 {
        seed_delivery(
            &store,
            &format!("del-{i}"),
            "ep-1",
            &format!("evt-{i}"),
            "pending",
            &format!("2026-12-30T12:0{i}:00.000Z"),
        );
    }
    seed_delivery(
        &store,
        "del-other",
        "ep-2",
        "evt-other",
        "dead_letter",
        "2026-12-30T12:09:00.000Z",
    );
    let log = list_webhook_deliveries(&store, Some("ep-1"), Some(3)).unwrap();
    assert_eq!(
        log.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(),
        ["del-4", "del-3", "del-2"]
    );
    assert_eq!(log[0].event_type, "sale.completed");
    assert_eq!(log[0].entity_id, "sale-evt-4");
    assert_eq!(log[0].attempts, 2);
    assert!(log[0].next_attempt_at.is_some());
    // Clamps: 0 -> 1, huge -> 200 (here: all rows), None -> default 50.
    assert_eq!(
        list_webhook_deliveries(&store, None, Some(0))
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        list_webhook_deliveries(&store, None, Some(10_000))
            .unwrap()
            .len(),
        6
    );
    assert_eq!(
        list_webhook_deliveries(&store, None, None).unwrap().len(),
        6
    );
    let json = serde_json::to_string(&log).unwrap();
    assert!(!json.contains("whsec_"), "{json}");
    assert!(!json.contains("token"), "{json}");
    assert!(json.contains("\"endpointId\":\"ep-1\""), "{json}");
    assert!(json.contains("\"nextAttemptAt\""), "{json}");
    // Dead letter: terminal, stable-code error, no next attempt.
    let dead = get_webhook_delivery(&store, "del-other").unwrap().unwrap();
    assert_eq!(dead.last_error.as_deref(), Some("http_500"));
    assert_eq!(dead.next_attempt_at, None);
    assert!(get_webhook_delivery(&store, "nope").unwrap().is_none());
}

#[test]
fn requeue_only_dead_letter_and_resets_window() {
    let store = conn();
    seed_delivery(
        &store,
        "del-dead",
        "ep-1",
        "evt-a",
        "dead_letter",
        "2026-12-20T12:00:00.000Z",
    );
    seed_delivery(
        &store,
        "del-pending",
        "ep-1",
        "evt-b",
        "pending",
        "2026-12-30T12:00:00.000Z",
    );
    let err = requeue_webhook_delivery(&store, "del-pending", now()).unwrap_err();
    assert!(matches!(err, WebhookDoorError::Invalid(_)), "{err:?}");
    assert!(err.to_string().contains("dead_letter"), "{err}");
    assert!(err.to_string().contains("pending"), "{err}");
    let err = requeue_webhook_delivery(&store, "nope", now()).unwrap_err();
    assert_eq!(err.to_string(), "webhook delivery not found");
    let requeued = requeue_webhook_delivery(&store, "del-dead", now()).unwrap();
    assert_eq!(requeued.status, "pending");
    assert_eq!(requeued.attempts, 0);
    assert_eq!(requeued.last_error, None);
    assert!(requeued.next_attempt_at.is_some());
    // Second requeue now refuses: no longer dead-lettered.
    assert!(requeue_webhook_delivery(&store, "del-dead", now()).is_err());
}

#[tokio::test]
async fn tick_cheap_skips_without_endpoints_and_drains_every_store() {
    let global = conn();
    let sender = Arc::new(RecordingSender::default());
    assert!(!webhook_registry_has_endpoints(&global).unwrap());
    let skipped = drain_webhook_tick(
        &global,
        vec![("store-1".into(), conn())],
        &sender,
        &drain_cfg(),
        now(),
    )
    .await
    .unwrap();
    assert!(skipped.is_none(), "no endpoints: drain skipped entirely");

    // Two stores, one endpoint each, one captured event each.
    let mut stores = Vec::new();
    for store_id in ["store-1", "store-2"] {
        create(&global, store_id, Some(5)).unwrap();
        let store = conn();
        store
            .execute(
                "INSERT INTO webhook_events (id, type, entity_id, endpoint_id, store_id, occurred_at, body) \
                 VALUES (?1, 'sale.completed', 'sale-1', NULL, ?2, ?3, '{\"id\":\"x\"}')",
                rusqlite::params![
                    format!("evt-{store_id}"),
                    store_id,
                    now().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
                ],
            )
            .unwrap();
        stores.push((store_id.to_string(), store));
    }
    assert!(webhook_registry_has_endpoints(&global).unwrap());
    let reports = drain_webhook_tick(&global, stores, &sender, &drain_cfg(), now())
        .await
        .unwrap()
        .expect("endpoints exist: tick drains");
    assert_eq!(reports.len(), 2);
    for (store_id, report) in &reports {
        let report = report.as_ref().unwrap();
        assert_eq!(report.delivered, 1, "{store_id}");
    }
    assert_eq!(sender.requests.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn tick_paused_materialises_but_never_sends() {
    let global = conn();
    create(&global, "store-1", Some(5)).unwrap();
    let store = conn();
    store
        .execute(
            "INSERT INTO webhook_events (id, type, entity_id, endpoint_id, store_id, occurred_at, body) \
             VALUES ('evt-1', 'sale.completed', 'sale-1', NULL, 'store-1', ?1, '{\"id\":\"x\"}')",
            [now().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()],
        )
        .unwrap();
    let sender = Arc::new(RecordingSender::default());
    let cfg = DrainConfig {
        paused: true,
        ..drain_cfg()
    };
    let reports = drain_webhook_tick(
        &global,
        vec![("store-1".into(), store)],
        &sender,
        &cfg,
        now(),
    )
    .await
    .unwrap()
    .unwrap();
    let report = reports[0].1.as_ref().unwrap();
    assert_eq!(report.materialised, 1);
    assert_eq!(report.delivered, 0);
    assert!(sender.requests.lock().unwrap().is_empty());
}

#[test]
fn paused_only_when_licence_lapsed_past_grace_into_read_only() {
    use kasirmu_core::subscription::SubscriptionLifecycleState as S;
    assert!(!delivery_paused(&S::Active));
    assert!(
        !delivery_paused(&S::Grace),
        "delivery continues through grace"
    );
    assert!(
        delivery_paused(&S::Expired),
        "past grace = read-only = paused"
    );
    assert!(!delivery_paused(&S::Canceled));
    assert!(!delivery_paused(&S::Paused));
    assert!(!delivery_paused(&S::Revoked));
    assert!(!delivery_paused(&S::Unavailable));
}

#[test]
fn registered_store_ids_come_from_locations() {
    let global = conn();
    global
        .execute_batch(
            "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at) VALUES
                ('store-b', 'B', '', '', 'USD', 'UTC', 0, 'x', 'x'),
                ('store-a', 'A', '', '', 'USD', 'UTC', 1, 'x', 'x');",
        )
        .unwrap();
    assert_eq!(
        registered_store_ids(&global).unwrap(),
        ["store-a", "store-b"]
    );
}

#[test]
fn requeue_across_stores_finds_bound_store_and_not_found_shape() {
    let store_a = conn();
    let store_b = conn();
    seed_delivery(
        &store_b,
        "del-x",
        "ep-1",
        "evt-x",
        "dead_letter",
        "2026-12-20T12:00:00.000Z",
    );
    // Unknown everywhere: not-found, stores handed back untouched.
    let err = requeue_delivery_across_stores(
        vec![("store-a".into(), store_a), ("store-b".into(), store_b)],
        "nope",
        now(),
    )
    .unwrap_err();
    assert_eq!(err.to_string(), "webhook delivery not found");
    let store_b = conn();
    seed_delivery(
        &store_b,
        "del-x",
        "ep-1",
        "evt-x",
        "dead_letter",
        "2026-12-20T12:00:00.000Z",
    );
    let (store_id, delivery, _conn) = requeue_delivery_across_stores(
        vec![("store-a".into(), conn()), ("store-b".into(), store_b)],
        "del-x",
        now(),
    )
    .unwrap();
    assert_eq!(store_id, "store-b");
    assert_eq!(delivery.status, "pending");
}
