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
    // The DTO's own Debug redacts the secret prefix and the
    // tokenised URL query too, not just the full secret.
    assert!(
        !debug.contains(&created.endpoint.secret_prefix),
        "DTO Debug leaked secret_prefix: {debug}"
    );
    assert!(
        !debug.contains("token="),
        "DTO Debug leaked tokenised URL query: {debug}"
    );
    let dto_debug = format!("{:?}", created.endpoint);
    assert!(
        !dto_debug.contains(&created.endpoint.secret_prefix),
        "WebhookEndpointDto Debug leaked secret_prefix: {dto_debug}"
    );
    assert!(
        !dto_debug.contains("token="),
        "WebhookEndpointDto Debug leaked tokenised URL query: {dto_debug}"
    );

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
            vec!["order.created".to_string()],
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
    let captured = Arc::new(Mutex::new(String::default()));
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
fn delivery_log_bound_hides_rows_whose_endpoint_is_bound_elsewhere() {
    // Twin of the desktop delivery-log fix, at the shared door: a
    // row in store-1's DB naming a store-b endpoint (migration,
    // restored backup, writer drift) is another branch's delivery
    // metadata and must not list for a store-1 reader, filtered or
    // not. An orphaned row stays: delete retains dead letters for
    // the log, and no other branch claims a deleted endpoint.
    // Foreign rows must not crowd own rows out of a small limit.
    let global = conn();
    let store = conn();
    let own = create(&global, "store-1", Some(5)).unwrap();
    let foreign = create(&global, "store-b", Some(5)).unwrap();
    for (id, endpoint, at) in [
        (
            "del-own",
            own.endpoint.id.as_str(),
            "2026-12-30T12:00:00.000Z",
        ),
        ("del-orphaned", "endpoint-gone", "2026-12-30T12:01:00.000Z"),
        (
            "del-mismatched",
            foreign.endpoint.id.as_str(),
            "2026-12-30T12:02:00.000Z",
        ),
    ] {
        seed_delivery(
            &store,
            id,
            endpoint,
            &format!("evt-{id}"),
            "dead_letter",
            at,
        );
    }
    let log = list_webhook_deliveries_bound(&global, &store, "store-1", None, Some(2)).unwrap();
    assert_eq!(
        log.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(),
        ["del-orphaned", "del-own"]
    );
    let filtered =
        list_webhook_deliveries_bound(&global, &store, "store-1", Some(&foreign.endpoint.id), None)
            .unwrap();
    assert!(filtered.is_empty(), "{filtered:?}");
    let own_only =
        list_webhook_deliveries_bound(&global, &store, "store-1", Some(&own.endpoint.id), None)
            .unwrap();
    assert_eq!(
        own_only.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(),
        ["del-own"]
    );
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

#[test]
fn requeue_across_stores_bound_refuses_foreign_and_orphaned_rows() {
    // Twin of `list_webhook_deliveries_bound` for the mutation door:
    // authorizing the store DBs in the scan set is not enough when a
    // dead letter sitting in store-1's DB names an endpoint bound to
    // store-b (migration, restored backup, writer drift) -- a
    // store-1-only caller must not resurrect another branch's
    // delivery. An orphaned row (endpoint deleted) can never
    // deliver, so it refuses too, unlike the log where it stays.
    // Both answer the not-found shape and stay dead-lettered. A
    // foreign copy must not shadow the legit copy in its bound
    // store later in the scan.
    let global = conn();
    let own = create(&global, "store-1", Some(5)).unwrap();
    let foreign = create(&global, "store-b", Some(5)).unwrap();
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-local-api-requeue-bound");
    let store1_path = scratch.path().join("store-1.sqlite");
    {
        let mut c = Connection::open(&store1_path).unwrap();
        kasirmu_core::migrations::run(&mut c).unwrap();
    }
    let store1 = Connection::open(&store1_path).unwrap();
    seed_delivery(
        &store1,
        "del-mismatched",
        &foreign.endpoint.id,
        "evt-mismatched",
        "dead_letter",
        "2026-12-20T12:00:00.000Z",
    );
    seed_delivery(
        &store1,
        "del-orphaned",
        "endpoint-gone",
        "evt-orphaned",
        "dead_letter",
        "2026-12-20T12:01:00.000Z",
    );
    for delivery_id in ["del-mismatched", "del-orphaned"] {
        let store1 = Connection::open(&store1_path).unwrap();
        let err = requeue_delivery_across_stores_bound(
            &global,
            vec![("store-1".into(), store1)],
            delivery_id,
            now(),
        )
        .unwrap_err();
        assert!(
            matches!(err, WebhookDoorError::Invalid(ref m) if m == DELIVERY_NOT_FOUND),
            "{delivery_id}: {err:?}"
        );
        let check = Connection::open(&store1_path).unwrap();
        assert_eq!(
            get_webhook_delivery(&check, delivery_id)
                .unwrap()
                .unwrap()
                .status,
            "dead_letter",
            "{delivery_id} must not be requeued"
        );
    }
    // Same delivery id legitimately in its bound store, foreign
    // copy first in the scan: the bound copy requeues, and the
    // endpoint rides back for the caller's audit write.
    let store_b = conn();
    seed_delivery(
        &store_b,
        "del-mismatched",
        &foreign.endpoint.id,
        "evt-mismatched-b",
        "dead_letter",
        "2026-12-20T12:02:00.000Z",
    );
    let store1 = Connection::open(&store1_path).unwrap();
    let (store_id, delivery, _conn, endpoint) = requeue_delivery_across_stores_bound(
        &global,
        vec![("store-1".into(), store1), ("store-b".into(), store_b)],
        "del-mismatched",
        now(),
    )
    .unwrap();
    assert_eq!(store_id, "store-b");
    assert_eq!(delivery.status, "pending");
    assert_eq!(delivery.attempts, 0);
    assert_eq!(endpoint.id, foreign.endpoint.id);
    assert_eq!(endpoint.store_id, "store-b");
    let check = Connection::open(&store1_path).unwrap();
    assert_eq!(
        get_webhook_delivery(&check, "del-mismatched")
            .unwrap()
            .unwrap()
            .status,
        "dead_letter",
        "foreign copy stays untouched"
    );
    // Own-bound row requeues through the bound door as before.
    let store1 = Connection::open(&store1_path).unwrap();
    seed_delivery(
        &store1,
        "del-own",
        &own.endpoint.id,
        "evt-own",
        "dead_letter",
        "2026-12-20T12:03:00.000Z",
    );
    let (store_id, delivery, _conn, endpoint) = requeue_delivery_across_stores_bound(
        &global,
        vec![("store-1".into(), store1)],
        "del-own",
        now(),
    )
    .unwrap();
    assert_eq!(store_id, "store-1");
    assert_eq!(delivery.status, "pending");
    assert_eq!(endpoint.id, own.endpoint.id);
}

/// A destination that revalidation refuses at ping time (the
/// endpoint was registered before the port became one of the
/// desktop's own listeners) is a caller-fixable refusal, not a
/// backend failure: the door must answer `Invalid`, matching the
/// `From<WebhookError>` mapping every other door uses.
#[tokio::test]
async fn ping_destination_revalidation_refusal_is_invalid_not_internal() {
    let global = conn();
    let store = conn();
    let created = create_webhook(
        &global,
        "store-1",
        "local hook",
        "http://127.0.0.1:4001/hook",
        "private",
        vec!["ping".into()],
        "user-owner",
        &[3099],
        Some(5),
        now(),
    )
    .unwrap();
    let sender = Arc::new(RecordingSender::default());
    let cfg = DrainConfig {
        own_ports: vec![4001],
        ..DrainConfig::default()
    };
    let err = ping_webhook(
        &global,
        &store,
        "store-1",
        &created.endpoint.id,
        &sender,
        &cfg,
        now(),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, WebhookDoorError::Invalid(_)), "{err:?}");
    assert!(sender.requests.lock().unwrap().is_empty());
}

fn empty_conn() -> Connection {
    Connection::open_in_memory().unwrap()
}

fn assert_invalid<T: std::fmt::Debug>(result: Result<T, WebhookDoorError>) -> WebhookDoorError {
    let err = result.unwrap_err();
    assert!(matches!(err, WebhookDoorError::Invalid(_)), "{err:?}");
    err
}

fn assert_internal<T: std::fmt::Debug>(result: Result<T, WebhookDoorError>) -> WebhookDoorError {
    let err = result.unwrap_err();
    assert!(matches!(err, WebhookDoorError::Internal(_)), "{err:?}");
    err
}

/// Every store-addressed door resolves the store the same way:
/// blank or control-carrying spellings refuse as `Invalid` before
/// any row is read or written, so a padded/blank spelling can
/// never address a different store than creation bound.
#[tokio::test]
async fn blank_and_control_store_refused_by_every_store_addressed_door() {
    let global = conn();
    let created = create(&global, "store-1", Some(5)).unwrap();
    let id = created.endpoint.id.as_str();
    for bad_store in ["", "   ", "store\u{7}1"] {
        let err = assert_invalid(create(&global, bad_store, Some(5)));
        assert!(err.to_string().contains("store_id"), "{err}");
        assert_invalid(list_webhooks(&global, bad_store));
        assert_invalid(list_webhook_deliveries_bound(
            &global,
            &conn(),
            bad_store,
            None,
            None,
        ));
        assert_invalid(update_webhook(
            &global,
            bad_store,
            id,
            "renamed",
            "https://example.com/x",
            "public_https",
            vec!["ping".into()],
            &[3099],
            now(),
        ));
        assert_invalid(set_webhook_active(
            &global,
            bad_store,
            id,
            false,
            None,
            Some(5),
            now(),
        ));
        assert_invalid(rotate_webhook_secret(&global, bad_store, id, now()));
        assert_invalid(delete_webhook(&global, bad_store, id));
        let store = conn();
        let sender = Arc::new(RecordingSender::default());
        assert_invalid(
            ping_webhook(&global, &store, bad_store, id, &sender, &drain_cfg(), now()).await,
        );
        assert!(sender.requests.lock().unwrap().is_empty());
    }
    // Nothing was created, renamed, parked, rotated or deleted.
    let listed = list_webhooks(&global, "store-1").unwrap();
    assert_eq!(listed.len(), 1);
    assert!(listed[0].active);
    assert_eq!(listed[0].secret_prefix, created.endpoint.secret_prefix);
    // An unknown destination class on update refuses before the
    // store or the row is consulted.
    let err = assert_invalid(update_webhook(
        &global,
        "store-1",
        id,
        "renamed",
        "https://example.com/x",
        "carrier_pigeon",
        vec!["ping".into()],
        &[3099],
        now(),
    ));
    assert!(err.to_string().contains("destination class"), "{err}");
}

/// Enabling an unknown or foreign endpoint answers the not-found
/// shape (never a cap refusal that would leak the count), and
/// disabling one refuses the same way instead of reporting a park
/// that never happened. A control-carrying pause reason refuses.
#[test]
fn set_active_unknown_foreign_and_bad_pause_reason_refuse() {
    let global = conn();
    let created = create(&global, "store-1", Some(5)).unwrap();
    for (store, target) in [
        ("store-1", "nope"),
        ("store-2", created.endpoint.id.as_str()),
    ] {
        // Cap 0 would refuse an enable anyway; not-found must win
        // so the tier state of another store never leaks.
        let err = assert_invalid(set_webhook_active(
            &global,
            store,
            target,
            true,
            None,
            Some(0),
            now(),
        ));
        assert_eq!(err.to_string(), NOT_FOUND);
        let err = assert_invalid(set_webhook_active(
            &global,
            store,
            target,
            false,
            None,
            Some(5),
            now(),
        ));
        assert_eq!(err.to_string(), NOT_FOUND);
    }
    let err = assert_invalid(set_webhook_active(
        &global,
        "store-1",
        &created.endpoint.id,
        false,
        Some("parked\u{7}now"),
        Some(5),
        now(),
    ));
    assert!(!err.to_string().contains('\u{7}'), "{err}");
    assert!(list_webhooks(&global, "store-1").unwrap()[0].active);
}

/// A missing registry table is a backend failure on every door —
/// `Internal`, never the caller-fixable `Invalid` shape, and never
/// a silent empty list / `false` that reads as "no endpoints".
#[test]
fn registry_database_failures_are_internal_not_invalid() {
    let global = conn();
    global
        .execute_batch("DROP TABLE webhook_endpoints_local")
        .unwrap();
    // Cap check counts first when a positive cap is supplied.
    assert_internal(create(&global, "store-1", Some(5)));
    assert_internal(create(&global, "store-1", None));
    assert_internal(list_webhooks(&global, "store-1"));
    assert_internal(get_webhook(&global, "any-id"));
    assert_internal(update_webhook(
        &global,
        "store-1",
        "any-id",
        "renamed",
        "https://example.com/x",
        "public_https",
        vec!["ping".into()],
        &[3099],
        now(),
    ));
    assert_internal(set_webhook_active(
        &global,
        "store-1",
        "any-id",
        true,
        None,
        Some(5),
        now(),
    ));
    assert_internal(set_webhook_active(
        &global,
        "store-1",
        "any-id",
        false,
        None,
        Some(5),
        now(),
    ));
    assert_internal(rotate_webhook_secret(&global, "store-1", "any-id", now()));
    assert_internal(delete_webhook(&global, "store-1", "any-id"));
    assert_internal(webhook_registry_has_endpoints(&global));
}

/// A tampered registry row fails closed as `Internal` on the
/// id-addressed and list doors; a stored URL that no longer
/// parses still lists (empty host) so the operator can fix or
/// delete the endpoint instead of it vanishing.
#[test]
fn corrupt_endpoint_row_fails_closed_and_bad_url_lists_with_empty_host() {
    let global = conn();
    let created = create(&global, "store-1", Some(5)).unwrap();
    let id = &created.endpoint.id;
    // Simulate a tampered/legacy row the CHECK constraints would
    // refuse today — the read-side CorruptRow guard is the defence.
    global
        .execute_batch("PRAGMA ignore_check_constraints = ON")
        .unwrap();
    global
        .execute(
            "UPDATE webhook_endpoints_local SET destination_class = 'bogus' WHERE id = ?1",
            [id],
        )
        .unwrap();
    assert_internal(get_webhook(&global, id));
    assert_internal(list_webhooks(&global, "store-1"));
    global
        .execute(
            "UPDATE webhook_endpoints_local SET destination_class = 'public_https', active = 7 \
             WHERE id = ?1",
            [id],
        )
        .unwrap();
    assert_internal(get_webhook(&global, id));
    global
        .execute(
            "UPDATE webhook_endpoints_local SET active = 1, url = '::not a url' WHERE id = ?1",
            [id],
        )
        .unwrap();
    let listed = list_webhooks(&global, "store-1").unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].host, "");
    assert_eq!(get_webhook(&global, id).unwrap().unwrap().host, "");
}

/// Display renders the carried message for both kinds, and the
/// `From<WebhookError>` mapping keeps backend failures
/// (`Internal`) distinct from caller refusals (`Invalid`), with
/// not-found collapsed to the one oracle-free message.
#[test]
fn door_error_display_and_webhook_error_mapping() {
    assert_eq!(WebhookDoorError::Invalid("nope".into()).to_string(), "nope");
    assert_eq!(
        WebhookDoorError::Internal("boom".into()).to_string(),
        "boom"
    );
    let db_err = empty_conn()
        .execute_batch("SELECT * FROM missing_table")
        .unwrap_err();
    for backend in [
        WebhookError::CorruptRow("active"),
        WebhookError::SecretSealFailed,
        WebhookError::SecretOpenFailed,
        WebhookError::Database(db_err),
    ] {
        let err = WebhookDoorError::from(backend);
        assert!(matches!(err, WebhookDoorError::Internal(_)), "{err:?}");
    }
    let err = WebhookDoorError::from(WebhookError::NotFound);
    assert!(matches!(err, WebhookDoorError::Invalid(_)), "{err:?}");
    assert_eq!(err.to_string(), NOT_FOUND);
    let err = WebhookDoorError::from(WebhookError::InvalidStoreId);
    assert!(matches!(err, WebhookDoorError::Invalid(_)), "{err:?}");
}

#[derive(Clone, Default)]
struct FailingSender;

impl Sender for FailingSender {
    fn send<'a>(
        &'a self,
        _req: SendRequest,
    ) -> Pin<Box<dyn Future<Output = SendOutcome> + Send + 'a>> {
        Box::pin(async {
            SendOutcome::HttpFailure {
                status: 500,
                retry_after: None,
            }
        })
    }
}

#[derive(Clone, Default)]
struct PanickingSender;

impl Sender for PanickingSender {
    fn send<'a>(
        &'a self,
        _req: SendRequest,
    ) -> Pin<Box<dyn Future<Output = SendOutcome> + Send + 'a>> {
        Box::pin(async { panic!("sender exploded") })
    }
}

/// A receiver answering 500 is a delivered=false ping carrying
/// the stable reason code — not an error, and the reason never
/// carries the URL or its query. A store DB that cannot record
/// the ping event is `Internal`.
#[tokio::test]
async fn ping_http_failure_reports_reason_and_store_failure_is_internal() {
    let global = conn();
    let store = conn();
    let created = create(&global, "store-1", Some(5)).unwrap();
    let sender = Arc::new(FailingSender);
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
    assert!(ping.validated);
    assert!(!ping.delivered);
    assert_eq!(ping.reason, "http_500");
    assert!(!ping.reason.contains("query-secret"));

    let broken_store = empty_conn();
    let sender = Arc::new(RecordingSender::default());
    assert_internal(
        ping_webhook(
            &global,
            &broken_store,
            "store-1",
            &created.endpoint.id,
            &sender,
            &drain_cfg(),
            now(),
        )
        .await,
    );
    assert!(sender.requests.lock().unwrap().is_empty());
}

/// The shell-facing thread wrappers own their connections and
/// answer on a `Send` future: ping delivers, the tick cheap-skips
/// with no endpoints and drains when one exists, and a panicking
/// sender is absorbed as a failed attempt instead of hanging.
#[tokio::test]
async fn thread_wrappers_ping_drain_and_surface_sender_panic() {
    let global = conn();
    let created = create(&global, "store-1", Some(5)).unwrap();
    let sender = Arc::new(RecordingSender::default());
    let ping = ping_webhook_on_thread(
        global,
        conn(),
        "store-1".into(),
        created.endpoint.id.clone(),
        Arc::clone(&sender),
        drain_cfg(),
        now(),
    )
    .await
    .unwrap();
    assert!(ping.delivered, "reason: {}", ping.reason);
    assert_eq!(ping.reason, "");

    // No endpoints anywhere: the tick wrapper cheap-skips.
    let skipped = drain_webhook_tick_on_thread(
        conn(),
        vec![("store-1".into(), conn())],
        Arc::clone(&sender),
        drain_cfg(),
        now(),
    )
    .await
    .unwrap();
    assert!(skipped.is_none());

    // One endpoint + one captured event: the tick wrapper drains.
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
    let reports = drain_webhook_tick_on_thread(
        global,
        vec![("store-1".into(), store)],
        Arc::clone(&sender),
        drain_cfg(),
        now(),
    )
    .await
    .unwrap()
    .expect("endpoints exist: tick drains");
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].1.as_ref().unwrap().delivered, 1);

    // A sender that panics mid-ping is absorbed by the engine as
    // a failed attempt: the door answers delivered=false with the
    // stable no_attempt code instead of hanging or erroring.
    let global = conn();
    let created = create(&global, "store-1", Some(5)).unwrap();
    let ping = ping_webhook_on_thread(
        global,
        conn(),
        "store-1".into(),
        created.endpoint.id,
        Arc::new(PanickingSender),
        drain_cfg(),
        now(),
    )
    .await
    .unwrap();
    assert!(ping.validated);
    assert!(!ping.delivered);
    assert_eq!(ping.reason, "no_attempt");
}

/// `drain_config` carries the shell's own ports through and
/// pauses only in the read-only licence state.
#[test]
fn drain_config_carries_ports_and_pause_verdict() {
    use kasirmu_core::subscription::SubscriptionLifecycleState as S;
    let cfg = drain_config(vec![3099, 3100], &S::Expired);
    assert_eq!(cfg.own_ports, [3099, 3100]);
    assert!(cfg.paused);
    let cfg = drain_config(vec![3099], &S::Active);
    assert_eq!(cfg.own_ports, [3099]);
    assert!(!cfg.paused);
}

/// Delete-reach cancel transitions only pending/delivering rows
/// for the named endpoint, and a store DB without the ledger is
/// `Internal` at this door (the best-effort wrapper swallows it).
#[test]
fn cancel_deliveries_transitions_pending_only_and_db_error_is_internal() {
    let store = conn();
    seed_delivery(
        &store,
        "del-pending",
        "ep-1",
        "evt-a",
        "pending",
        "2026-12-30T12:00:00.000Z",
    );
    seed_delivery(
        &store,
        "del-done",
        "ep-1",
        "evt-b",
        "delivered",
        "2026-12-30T12:01:00.000Z",
    );
    seed_delivery(
        &store,
        "del-other",
        "ep-2",
        "evt-c",
        "pending",
        "2026-12-30T12:02:00.000Z",
    );
    assert_eq!(cancel_webhook_deliveries(&store, "ep-1", now()).unwrap(), 1);
    assert_eq!(
        get_webhook_delivery(&store, "del-pending")
            .unwrap()
            .unwrap()
            .status,
        "cancelled"
    );
    assert_eq!(
        get_webhook_delivery(&store, "del-done")
            .unwrap()
            .unwrap()
            .status,
        "delivered"
    );
    assert_eq!(
        get_webhook_delivery(&store, "del-other")
            .unwrap()
            .unwrap()
            .status,
        "pending"
    );
    // Second cancel is a no-op, not an error.
    assert_eq!(cancel_webhook_deliveries(&store, "ep-1", now()).unwrap(), 0);
    assert_internal(cancel_webhook_deliveries(&empty_conn(), "ep-1", now()));
}

/// The delivery ledger fails closed: a missing ledger and a
/// corrupt (wrong-type) value in any projected column surface as
/// `Internal` naming the ledger, never a partial row or a panic.
#[test]
fn delivery_ledger_missing_or_corrupt_rows_fail_closed() {
    let broken = empty_conn();
    assert_internal(list_webhook_deliveries(&broken, None, None));
    assert_internal(get_webhook_delivery(&broken, "del-1"));
    assert_internal(requeue_webhook_delivery(&broken, "del-1", now()));

    // (table, column, corrupt SQL value) for every projected
    // column of the ledger join.
    let corruptions: [(&str, &str, &str); 11] = [
        ("webhook_deliveries", "id", "X'FF'"),
        ("webhook_deliveries", "endpoint_id", "X'FF'"),
        ("webhook_deliveries", "event_id", "X'FF'"),
        ("webhook_events", "type", "X'FF'"),
        ("webhook_events", "entity_id", "X'FF'"),
        ("webhook_deliveries", "status", "X'FF'"),
        ("webhook_deliveries", "attempts", "'not-a-number'"),
        ("webhook_deliveries", "next_attempt_at", "X'FF'"),
        ("webhook_deliveries", "last_error", "X'FF'"),
        ("webhook_deliveries", "created_at", "X'FF'"),
        ("webhook_deliveries", "updated_at", "X'FF'"),
    ];
    for (table, column, value) in corruptions {
        let store = conn();
        seed_delivery(
            &store,
            "del-1",
            "ep-1",
            "evt-1",
            "dead_letter",
            "2026-12-30T12:00:00.000Z",
        );
        // Tampered-row simulation: bypass CHECK/FK guards the
        // write path enforces, as a legacy or edited DB could.
        store
            .execute_batch(&format!(
                "PRAGMA ignore_check_constraints = ON; \
                 PRAGMA foreign_keys = OFF; \
                 UPDATE {table} SET {column} = {value}"
            ))
            .unwrap();
        if column == "event_id" {
            // Keep the join matching so the corrupt value is
            // actually projected instead of filtering the row out.
            store
                .execute_batch("UPDATE webhook_events SET id = X'FF'")
                .unwrap();
        }
        let err = assert_internal(list_webhook_deliveries(&store, None, None));
        assert!(
            err.to_string().contains("webhook delivery ledger"),
            "{table}.{column}: {err}"
        );
    }
}

/// Requeue races and ledger failures: a row that stops being
/// dead-lettered between the read and the write refuses as
/// `Invalid`, a row that vanishes after the write is `Internal`
/// (the requeue claimed success it cannot show), and a ledger
/// write failure is `Internal`. Triggers inject the interleavings
/// a second connection would produce.
#[test]
fn requeue_race_vanish_and_write_failure_shapes() {
    // Lost race: the UPDATE matches nothing.
    let store = conn();
    seed_delivery(
        &store,
        "del-1",
        "ep-1",
        "evt-1",
        "dead_letter",
        "2026-12-20T12:00:00.000Z",
    );
    store
        .execute_batch(
            "CREATE TRIGGER race BEFORE UPDATE ON webhook_deliveries \
             BEGIN SELECT RAISE(IGNORE); END",
        )
        .unwrap();
    let err = assert_invalid(requeue_webhook_delivery(&store, "del-1", now()));
    assert!(err.to_string().contains("dead_letter"), "{err}");

    // Vanished after the write: success cannot be shown.
    let store = conn();
    seed_delivery(
        &store,
        "del-1",
        "ep-1",
        "evt-1",
        "dead_letter",
        "2026-12-20T12:00:00.000Z",
    );
    store
        .execute_batch(
            "CREATE TRIGGER vanish AFTER UPDATE ON webhook_deliveries \
             BEGIN DELETE FROM webhook_deliveries WHERE id = OLD.id; END",
        )
        .unwrap();
    let err = assert_internal(requeue_webhook_delivery(&store, "del-1", now()));
    assert_eq!(err.to_string(), DELIVERY_NOT_FOUND);

    // Ledger row corrupts between the write and the read-back.
    let store = conn();
    seed_delivery(
        &store,
        "del-1",
        "ep-1",
        "evt-1",
        "dead_letter",
        "2026-12-20T12:00:00.000Z",
    );
    store
        .execute_batch(
            "PRAGMA ignore_check_constraints = ON; \
             CREATE TRIGGER corrupt_ledger AFTER UPDATE ON webhook_deliveries \
             BEGIN UPDATE webhook_deliveries SET status = X'FF' WHERE id = OLD.id; END",
        )
        .unwrap();
    assert_internal(requeue_webhook_delivery(&store, "del-1", now()));

    // Ledger write failure.
    let store = conn();
    seed_delivery(
        &store,
        "del-1",
        "ep-1",
        "evt-1",
        "dead_letter",
        "2026-12-20T12:00:00.000Z",
    );
    store
        .execute_batch(
            "CREATE TRIGGER boom BEFORE UPDATE ON webhook_deliveries \
             BEGIN SELECT RAISE(ABORT, 'ledger on fire'); END",
        )
        .unwrap();
    assert_internal(requeue_webhook_delivery(&store, "del-1", now()));
}

/// The across-stores requeue propagates a broken store DB as
/// `Internal` instead of silently skipping to the not-found
/// shape, and a found-but-not-dead-lettered row refuses naming
/// its status.
#[test]
fn requeue_across_stores_propagates_db_error_and_status_refusal() {
    let err =
        requeue_delivery_across_stores(vec![("store-a".into(), empty_conn())], "del-1", now())
            .unwrap_err();
    assert!(matches!(err, WebhookDoorError::Internal(_)), "{err:?}");

    let store = conn();
    seed_delivery(
        &store,
        "del-1",
        "ep-1",
        "evt-1",
        "pending",
        "2026-12-30T12:00:00.000Z",
    );
    let err = requeue_delivery_across_stores(vec![("store-a".into(), store)], "del-1", now())
        .unwrap_err();
    assert!(matches!(err, WebhookDoorError::Invalid(_)), "{err:?}");
    assert!(err.to_string().contains("pending"), "{err}");

    // No stores at all is the plain not-found shape.
    let err = requeue_delivery_across_stores(vec![], "del-1", now()).unwrap_err();
    assert_eq!(err.to_string(), DELIVERY_NOT_FOUND);
}

/// Delete-reach cancel is best-effort: it cancels pending rows
/// in the bound store, and both an unopenable store id and a
/// broken ledger are swallowed (logged) so a delete is never
/// blocked — the drain sweep is the backstop.
#[test]
fn cancel_deliveries_best_effort_cancels_and_swallows_failures() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-local-api-webhook-cancel");
    let manager = platform_core::StoreDatabaseManager::new(
        scratch.path().to_path_buf(),
        kasirmu_core::migrations::ALL,
    );
    let (store_conn, _path) = crate::open_store_connection(&manager, "store-1").unwrap();
    seed_delivery(
        &store_conn,
        "del-1",
        "ep-1",
        "evt-1",
        "pending",
        "2026-12-30T12:00:00.000Z",
    );
    drop(store_conn);
    cancel_deliveries_best_effort(&manager, "store-1", "ep-1", now());
    let (store_conn, _path) = crate::open_store_connection(&manager, "store-1").unwrap();
    assert_eq!(
        get_webhook_delivery(&store_conn, "del-1")
            .unwrap()
            .unwrap()
            .status,
        "cancelled"
    );
    // Broken ledger: swallowed, no panic, delete proceeds.
    store_conn
        .execute_batch("DROP TABLE webhook_deliveries")
        .unwrap();
    drop(store_conn);
    cancel_deliveries_best_effort(&manager, "store-1", "ep-1", now());
    // Unopenable store id: swallowed the same way.
    cancel_deliveries_best_effort(&manager, "../escape", "ep-1", now());
}

/// Daemon registry reads fail as `Internal` when their tables
/// are missing or corrupt, and the tick propagates that instead
/// of cheap-skipping a drain that should have run.
#[tokio::test]
async fn registry_reads_and_tick_database_failures_are_internal() {
    let global = conn();
    global.execute_batch("DROP TABLE locations").unwrap();
    assert_internal(registered_store_ids(&global));

    let global = conn();
    global
        .execute_batch(
            "INSERT INTO locations (id, name, address, tax_id, currency, timezone, is_primary, created_at, updated_at) \
             VALUES (X'FF', 'B', '', '', 'USD', 'UTC', 0, 'x', 'x')",
        )
        .unwrap();
    assert_internal(registered_store_ids(&global));

    let sender = Arc::new(RecordingSender::default());
    assert_internal(
        drain_webhook_tick(
            &empty_conn(),
            vec![("store-1".into(), conn())],
            &sender,
            &drain_cfg(),
            now(),
        )
        .await,
    );
    assert!(sender.requests.lock().unwrap().is_empty());
}

/// The requeue audit row carries endpoint host/class/events plus
/// the delivery identity — never the secret, URL or query — and
/// both audit writers report a missing `audit_log` as an error
/// naming the action instead of silently dropping the row.
#[test]
fn requeue_audit_details_and_audit_write_failures() {
    let global = conn();
    let created = create(&global, "store-1", Some(5)).unwrap();
    let store = conn();
    seed_delivery(
        &store,
        "del-1",
        &created.endpoint.id,
        "evt-1",
        "dead_letter",
        "2026-12-20T12:00:00.000Z",
    );
    let delivery = get_webhook_delivery(&store, "del-1").unwrap().unwrap();
    write_webhook_requeue_audit(&store, "user-owner", &created.endpoint, &delivery).unwrap();
    let (action, target_type, target_id, details): (String, String, String, String) = store
        .query_row(
            "SELECT action, target_type, target_id, details FROM audit_log ORDER BY rowid DESC LIMIT 1",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    assert_eq!(action, ACTION_WEBHOOK_REQUEUE);
    assert_eq!(target_type, "webhook_delivery");
    assert_eq!(target_id, "del-1");
    assert!(details.contains("example.com"), "{details}");
    assert!(details.contains("evt-1"), "{details}");
    assert!(details.contains("sale.completed"), "{details}");
    assert!(!details.contains(&created.secret), "{details}");
    assert!(!details.contains("query-secret"), "{details}");

    let broken = conn();
    broken.execute_batch("DROP TABLE audit_log").unwrap();
    let err = write_webhook_audit(
        &broken,
        "user-owner",
        ACTION_WEBHOOK_CREATE,
        &created.endpoint,
    )
    .unwrap_err();
    assert!(err.contains(ACTION_WEBHOOK_CREATE), "{err}");
    let err = write_webhook_requeue_audit(&broken, "user-owner", &created.endpoint, &delivery)
        .unwrap_err();
    assert!(err.contains(ACTION_WEBHOOK_REQUEUE), "{err}");
}
