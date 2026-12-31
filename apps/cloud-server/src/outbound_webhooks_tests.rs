//! Tests for `outbound_webhooks.rs` — validation, registry CRUD,
//! fan-out filtering, HMAC signing, delivery against a live local
//! receiver, and the admin API surface.

use super::*;

use std::net::Ipv4Addr;

use axum::routing::post;
use tower::ServiceExt;

fn fresh_db() -> rusqlite::Connection {
    kasirmu_core::migrations::fresh_db()
}

/// A corrupt `events_json` must NOT widen the endpoint's subscription.
///
/// `row_to_endpoint` used `.unwrap_or_else(|_| vec![WILDCARD.to_string()])`, and
/// `endpoint_matches` reads `*` as "subscribes to every event" — so a
/// data-integrity failure silently turned a customer who deliberately subscribed
/// to ONE action into a subscriber of every event, including ones from other
/// domains. That is the same fail-blind shape as the location and clock defects,
/// with the sign flipped: the fallback is the BROADEST value instead of the
/// narrowest.
///
/// The pair of assertions matters. The first says an unreadable list matches
/// nothing; the second says a genuine wildcard still matches everything, so the
/// fix cannot be satisfied by breaking the wildcard feature itself. Without the
/// second, deleting WILDCARD support entirely would pass.
#[test]
fn a_corrupt_events_json_does_not_subscribe_the_endpoint_to_everything() {
    let corrupt = row_to_endpoint(
        "ep-1".into(),
        "tenant-1".into(),
        "https://example.test/hooks".into(),
        "secret".into(),
        "{ this is not json".into(),
        1,
        "2026-01-01T00:00:00Z".into(),
        "2026-01-01T00:00:00Z".into(),
    );
    assert!(
        corrupt.events.is_empty(),
        "an unreadable events list must subscribe to nothing, got {:?}",
        corrupt.events
    );
    assert!(
        !endpoint_matches(&corrupt, "sale.completed"),
        "a corrupt row must not receive events"
    );
    assert!(
        !endpoint_matches(&corrupt, "*"),
        "a corrupt row must not match the wildcard either"
    );

    // The positive half: a real wildcard row is unaffected and still matches all.
    let wildcard = row_to_endpoint(
        "ep-2".into(),
        "tenant-1".into(),
        "https://example.test/hooks2".into(),
        "secret".into(),
        "[\"*\"]".into(),
        1,
        "2026-01-01T00:00:00Z".into(),
        "2026-01-01T00:00:00Z".into(),
    );
    assert!(
        endpoint_matches(&wildcard, "sale.completed"),
        "a genuine wildcard subscription must keep matching every event"
    );
}

// ── Validation ──────────────────────────────────────────────────────

#[test]
fn validate_url_accepts_http_and_https() {
    assert!(validate_url("http://127.0.0.1:8090/hooks").is_ok());
    assert!(validate_url("https://scripts.example.com/oz-events?t=1").is_ok());
}

#[test]
fn validate_url_rejects_other_schemes_and_shapes() {
    assert!(validate_url("ftp://example.com").is_err());
    assert!(validate_url("https://").is_err());
    assert!(validate_url("example.com/hooks").is_err());
    assert!(validate_url("https://exa mple.com").is_err());
    assert!(validate_url(&format!("https://e.com/{}", "x".repeat(2100))).is_err());
}

#[test]
fn validate_events_enforces_vocabulary() {
    assert!(validate_events(&["complete_sale".into()]).is_ok());
    assert!(validate_events(&["*".into()]).is_ok());
    assert!(validate_events(&["complete_sale".into(), "stock.movement".into()]).is_ok());
    assert!(validate_events(&[] as &[String]).is_err());
    assert!(validate_events(&["nonsense".into()]).is_err());
}

#[test]
fn is_event_action_matches_vocabulary_only() {
    assert!(is_event_action("complete_sale"));
    assert!(is_event_action("stock.adjusted"));
    assert!(!is_event_action("settings.changed"));
    assert!(!is_event_action("*")); // wildcard is a subscription, not an event
}

// ── Registry CRUD (SQLite) ──────────────────────────────────────────

#[test]
fn registry_create_list_delete_roundtrip() {
    let db = fresh_db();
    let (ep, secret) =
        create_endpoint_sqlite(&db, "default", "https://e.com/h", &["*".into()]).unwrap();
    assert_eq!(secret.len(), 32);
    assert!(ep.active);

    let list = list_endpoints_sqlite(&db, "default").unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, ep.id);
    // Listings never expose the signing secret (EndpointRow::public drops it).
    assert!(!serde_json::to_string(&list[0]).unwrap().contains(&secret));

    assert!(delete_endpoint_sqlite(&db, "default", &ep.id).unwrap());
    assert!(!delete_endpoint_sqlite(&db, "default", &ep.id).unwrap()); // second delete: false
    assert!(list_endpoints_sqlite(&db, "default").unwrap().is_empty());
}

#[test]
fn registry_rejects_invalid_input() {
    let db = fresh_db();
    assert!(create_endpoint_sqlite(&db, "t", "ftp://bad", &["*".into()]).is_err());
    assert!(create_endpoint_sqlite(&db, "t", "https://ok", &["bogus".into()]).is_err());
}

#[test]
fn registry_is_tenant_scoped() {
    let db = fresh_db();
    create_endpoint_sqlite(&db, "acme", "https://e.com/a", &["*".into()]).unwrap();
    assert!(list_endpoints_sqlite(&db, "other").unwrap().is_empty());
    assert_eq!(list_endpoints_sqlite(&db, "acme").unwrap().len(), 1);
}

// ── Matching ────────────────────────────────────────────────────────

fn row(events: &[&str], active: bool) -> EndpointRow {
    EndpointRow {
        id: "x".into(),
        tenant_id: "default".into(),
        url: "https://e.com".into(),
        secret: "s".into(),
        events: events.iter().map(|s| s.to_string()).collect(),
        active,
        created_at: String::default(),
        updated_at: String::default(),
    }
}

#[test]
fn matching_respects_wildcard_specificity_and_active() {
    assert!(endpoint_matches(&row(&["*"], true), "complete_sale"));
    assert!(endpoint_matches(
        &row(&["complete_sale"], true),
        "complete_sale"
    ));
    assert!(!endpoint_matches(
        &row(&["complete_sale"], true),
        "void_sale"
    ));
    assert!(!endpoint_matches(&row(&["*"], false), "complete_sale")); // inactive
}

// ── Fan-out ─────────────────────────────────────────────────────────

#[tokio::test]
async fn fanout_enqueues_per_matching_endpoint_only() {
    let conn = Arc::new(Mutex::new(fresh_db()));
    {
        let db = conn.lock().await;
        // wildcard endpoint + a complete_sale-only endpoint.
        create_endpoint_sqlite(&db, "default", "https://e.com/all", &["*".into()]).unwrap();
        create_endpoint_sqlite(
            &db,
            "default",
            "https://e.com/sale",
            &["complete_sale".into()],
        )
        .unwrap();
        // A different tenant's endpoint must not receive anything.
        create_endpoint_sqlite(&db, "other", "https://e.com/nope", &["*".into()]).unwrap();
    }
    let items = [
        AcceptedItem {
            item_id: "i1",
            action: "complete_sale",
            payload: r#"{"id":"s1","status":"completed"}"#,
            created_at: "2026-09-03T00:00:00Z",
        },
        AcceptedItem {
            item_id: "i2",
            action: "void_sale",
            payload: r#"{"id":"s2"}"#,
            created_at: "2026-09-03T00:00:01Z",
        },
        AcceptedItem {
            item_id: "i3",
            action: "not_an_event",
            payload: "{}",
            created_at: "2026-09-03T00:00:02Z",
        },
    ];
    let n = fanout(&conn, &None, "default", &items).await.unwrap();
    // complete_sale → 2 endpoints; void_sale → 1 (wildcard); not_an_event → 0.
    assert_eq!(n, 3);

    let db = conn.lock().await;
    let count: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM outbox WHERE topic = 'webhook'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 3);
    // Payload carries the self-contained delivery contract.
    let payload: String = db
        .query_row(
            "SELECT payload FROM outbox WHERE topic = 'webhook' LIMIT 1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&payload).unwrap();
    assert!(v["url"].is_string() && v["secret"].is_string() && v["event"].is_string());
    assert!(v["event_id"].is_string() && v["data"].is_object());
    assert_eq!(v["tenant_id"], "default");
}

#[tokio::test]
async fn fanout_malformed_payload_still_delivers_raw() {
    let conn = Arc::new(Mutex::new(fresh_db()));
    {
        let db = conn.lock().await;
        create_endpoint_sqlite(&db, "default", "https://e.com/all", &["*".into()]).unwrap();
    }
    let items = [AcceptedItem {
        item_id: "i1",
        action: "stock.adjusted",
        payload: "not-json{{{",
        created_at: "2026-09-03T00:00:00Z",
    }];
    assert_eq!(fanout(&conn, &None, "default", &items).await.unwrap(), 1);
    let db = conn.lock().await;
    let payload: String = db
        .query_row("SELECT payload FROM outbox LIMIT 1", [], |r| r.get(0))
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&payload).unwrap();
    assert_eq!(v["data"]["data_raw"], "not-json{{{");
}

#[tokio::test]
async fn fanout_no_endpoints_is_noop() {
    let conn = Arc::new(Mutex::new(fresh_db()));
    let items = [AcceptedItem {
        item_id: "i1",
        action: "complete_sale",
        payload: "{}",
        created_at: "2026-09-03T00:00:00Z",
    }];
    assert_eq!(fanout(&conn, &None, "default", &items).await.unwrap(), 0);
}

// ── Signing ─────────────────────────────────────────────────────────

#[test]
fn signature_matches_rfc4231_test_case_2() {
    // RFC 4231 §4.2: key "Jefe", data "what do ya want for nothing?"
    let sig = signature("Jefe", b"what do ya want for nothing?");
    assert_eq!(
        sig,
        "sha256=5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
    );
}

#[test]
fn verify_signature_roundtrip_and_tamper() {
    let body = br#"{"id":"e1","type":"complete_sale"}"#;
    let sig = signature("k32", body);
    assert!(verify_signature("k32", body, &sig));
    assert!(!verify_signature("k32", b"{\"tampered\":true}", &sig));
    assert!(!verify_signature("other", body, &sig));
    assert!(!verify_signature("k32", body, "sha256=deadbeef"));
}

// ── Delivery (live local receiver) ──────────────────────────────────

#[derive(Clone, Default)]
struct Received(std::sync::Arc<Mutex<Vec<(serde_json::Value, String, String)>>>);

async fn spawn_receiver(status: u16) -> (u16, Received) {
    let state = Received::default();
    let code = StatusCode::from_u16(status).unwrap();
    let app = Router::new()
        .route(
            "/hook",
            post(
                move |axum::extract::State(s): axum::extract::State<Received>,
                      headers: HeaderMap,
                      body: String| async move {
                    let sig = headers
                        .get("X-OZ-Signature")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("")
                        .to_string();
                    let event = headers
                        .get("X-OZ-Event")
                        .and_then(|v| v.to_str().ok())
                        .unwrap_or("")
                        .to_string();
                    let json = serde_json::from_str(&body).unwrap_or(serde_json::Value::Null);
                    s.0.lock().await.push((json, sig, event));
                    (code, "")
                },
            ),
        )
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (port, state)
}

/// Request counter for servers whose answer is the point, not the payload.
#[derive(Clone, Default)]
struct Hits(std::sync::Arc<std::sync::atomic::AtomicUsize>);

/// A local server answering every request with (status, optional Location) and
/// counting the arrivals.
async fn spawn_answering(status: u16, location: Option<String>) -> (u16, Hits) {
    let hits = Hits::default();
    let app =
        Router::new()
            .route(
                "/hook",
                axum::routing::any(
                    move |axum::extract::State(state): axum::extract::State<(
                        Hits,
                        Option<String>,
                    )>| async move {
                        let (hits, location) = state;
                        hits.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        let mut resp = StatusCode::from_u16(status).unwrap().into_response();
                        if let Some(loc) = location {
                            resp.headers_mut().insert(
                                axum::http::header::LOCATION,
                                axum::http::HeaderValue::from_str(&loc).unwrap(),
                            );
                        }
                        resp
                    },
                ),
            )
            .with_state((hits.clone(), location));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (port, hits)
}

/// A self-contained outbox payload pointing at url.
fn webhook_payload(url: &str) -> String {
    serde_json::json!({
        "url": url,
        "secret": "topsecret",
        "event": "complete_sale",
        "event_id": "01abc",
        "item_id": "i1",
        "occurred_at": "2026-09-03T00:00:00Z",
        "tenant_id": "default",
        "data": {"id": "s1", "status": "completed"},
    })
    .to_string()
}

/// A vetted destination for a local receiver. The URL host stays a name, so the
/// client can only reach the receiver through the pin — which is exactly the
/// mechanism under test. This is the wire path; validate_destination is tested
/// separately and never consults it.
fn pinned_local(host: &str, port: u16) -> Destination {
    Destination {
        host: host.to_owned(),
        addrs: vec![SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port)],
    }
}

fn ip(s: &str) -> IpAddr {
    s.parse().unwrap_or_else(|_| panic!("bad test address {s}"))
}

/// DNS seam stub: answers only for the hosts it was given, never touches the
/// network.
fn fake_resolver(answers: Vec<(&'static str, Vec<IpAddr>)>) -> impl Fn(&str, u16) -> ResolveFuture {
    let answers: Vec<(String, Vec<IpAddr>)> = answers
        .into_iter()
        .map(|(h, ips)| (h.to_owned(), ips))
        .collect();
    move |host: &str, _port: u16| {
        let found = answers
            .iter()
            .find(|(h, _)| h == host)
            .map(|(_, ips)| ips.clone());
        Box::pin(async move {
            found.ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "no fake answer"))
        })
    }
}

/// DNS seam stub that fails the test by being consulted at all: a literal host
/// must never reach DNS.
fn resolver_that_must_not_run() -> impl Fn(&str, u16) -> ResolveFuture {
    |host: &str, _port: u16| {
        let host = host.to_owned();
        Box::pin(async move {
            Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("unexpected DNS lookup for {host}"),
            ))
        })
    }
}

#[tokio::test]
async fn deliver_webhook_posts_signed_self_contained_body() {
    let (port, received) = spawn_receiver(200).await;
    let payload = webhook_payload(&format!("http://hook.test:{port}/hook"));
    // hook.test does not resolve: the request reaches the receiver only because
    // the vetted address is pinned into the client, so this also proves the pin.
    let plan = plan_delivery(&payload).unwrap();
    send_pinned(&plan, &pinned_local("hook.test", port))
        .await
        .unwrap();

    let got = received.0.lock().await;
    let (body, sig, event) = &got[0];
    assert_eq!(event, "complete_sale");
    assert_eq!(body["id"], "01abc");
    assert_eq!(body["type"], "complete_sale");
    assert_eq!(body["data"]["status"], "completed");
    assert!(verify_signature(
        "topsecret",
        body.to_string().as_bytes(),
        sig
    ));
    // The delivery body must NOT leak the secret or the raw url.
    assert!(!body.to_string().contains("topsecret"));
}

#[tokio::test]
async fn deliver_webhook_non_2xx_is_error_for_retry() {
    let (port, _r) = spawn_receiver(500).await;
    let payload = webhook_payload(&format!("http://hook.test:{port}/hook"));
    let plan = plan_delivery(&payload).unwrap();
    let err = send_pinned(&plan, &pinned_local("hook.test", port))
        .await
        .unwrap_err();
    assert!(err.contains("500"), "{err}");
}

#[tokio::test]
async fn deliver_webhook_unreachable_is_error() {
    // Port 1 is reserved and nothing listens there. The pinned address is the
    // vetted loopback, so this exercises the connect-error path rather than the
    // destination policy.
    let plan = plan_delivery(&webhook_payload("http://hook.test:1/hook")).unwrap();
    assert!(
        send_pinned(&plan, &pinned_local("hook.test", 1))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn dispatcher_routes_webhook_topic_and_rejects_malformed() {
    let conn = shared_conn_for_test();
    let err = deliver_outbox_entry_sqlite(conn, TOPIC, "not json")
        .await
        .unwrap_err();
    assert!(err.contains("parse"), "{err}");
}

fn shared_conn_for_test() -> Arc<Mutex<rusqlite::Connection>> {
    Arc::new(Mutex::new(fresh_db()))
}

// ── Admin API ───────────────────────────────────────────────────────

fn router_with(admin_key: Option<String>) -> Router {
    outbound_router(OutboundState {
        db: shared_conn_for_test(),
        pg: None,
        admin_key,
    })
}

#[tokio::test]
async fn admin_api_dev_open_create_list_delete() {
    let app = router_with(None); // dev mode: gate open
    let resp = app
        .clone()
        .oneshot(
            axum::http::Request::builder()
                .method("POST")
                .uri("/api/webhooks")
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    r#"{"url":"https://e.com/h","events":["complete_sale"]}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
        .await
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let secret = v["secret"].as_str().unwrap().to_string();
    assert_eq!(v["endpoint"]["events"][0], "complete_sale");

    let resp = app
        .clone()
        .oneshot(
            axum::http::Request::builder()
                .method("GET")
                .uri("/api/webhooks")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
        .await
        .unwrap();
    let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["endpoints"].as_array().unwrap().len(), 1);
    assert!(!body.to_string().contains(&secret)); // redacted in list

    let id = v["endpoint"]["id"].as_str().unwrap().to_string();
    let resp = app
        .oneshot(
            axum::http::Request::builder()
                .method("DELETE")
                .uri(format!("/api/webhooks/{id}"))
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn admin_api_enforces_admin_key_when_configured() {
    let app = router_with(Some("letmein".into()));
    let resp = app
        .clone()
        .oneshot(
            axum::http::Request::builder()
                .method("GET")
                .uri("/api/webhooks")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    let resp = app
        .oneshot(
            axum::http::Request::builder()
                .method("GET")
                .uri("/api/webhooks")
                .header("X-Admin-Key", "letmein")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn admin_api_rejects_bad_bodies() {
    let app = router_with(None);
    let resp = app
        .oneshot(
            axum::http::Request::builder()
                .method("POST")
                .uri("/api/webhooks")
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    r#"{"url":"ftp://nope","events":["*"]}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

// ── Destination policy (SSRF) ───────────────────────────────────────

#[test]
fn address_classifier_refuses_every_reserved_range() {
    let refused = [
        // 0.0.0.0/8 "this network"
        "0.0.0.0",
        "0.1.2.3",
        // 10.0.0.0/8
        "10.0.0.1",
        "10.255.255.254",
        // 100.64.0.0/10 CGNAT
        "100.64.0.1",
        "100.127.255.254",
        // 127.0.0.0/8 loopback
        "127.0.0.1",
        "127.255.255.254",
        // 169.254.0.0/16 link-local, incl. the cloud metadata address
        "169.254.169.254",
        "169.254.0.1",
        // 172.16.0.0/12
        "172.16.0.1",
        "172.31.255.254",
        // 192.0.0.0/24, 192.0.2.0/24, 192.168.0.0/16
        "192.0.0.1",
        "192.0.2.1",
        "192.168.1.1",
        // 198.18.0.0/15, 198.51.100.0/24, 203.0.113.0/24
        "198.18.0.1",
        "198.19.255.254",
        "198.51.100.1",
        "203.0.113.1",
        // 224.0.0.0/4 multicast, 240.0.0.0/4 reserved, broadcast
        "224.0.0.1",
        "239.255.255.255",
        "240.0.0.1",
        "255.255.255.255",
        // IPv6: loopback, unspecified, ULA, link-local, multicast, docs
        "::1",
        "::",
        "fc00::1",
        "fd12:3456::1",
        "fe80::1",
        "ff02::1",
        "2001:db8::1",
        // IPv4-mapped IPv6 is judged as the embedded IPv4
        "::ffff:127.0.0.1",
        "::ffff:10.0.0.1",
        "::ffff:169.254.169.254",
    ];
    for s in refused {
        assert!(
            !is_public_unicast(ip(s)),
            "{s} must be refused as a webhook destination"
        );
    }
}

#[test]
fn address_classifier_accepts_public_unicast_and_range_boundaries() {
    let accepted = [
        "8.8.8.8",
        "1.1.1.1",
        "93.184.216.34",
        "11.0.0.1",
        // 172.15/16 and 172.32/16 sit on either side of 172.16.0.0/12
        "172.15.0.1",
        "172.32.0.1",
        // 100.63/16 and 100.128/16 sit on either side of 100.64.0.0/10
        "100.63.255.255",
        "100.128.0.1",
        // Neighbours of the /24 and /15 documentation/benchmark blocks and
        // of the 224.0.0.0/3 multicast+reserved block stay public.
        "192.0.1.1",
        "192.0.3.1",
        "198.20.0.1",
        "223.255.255.254",
        "169.253.0.1",
        "126.0.0.1",
        "128.0.0.1",
        "2001:4860:4860::8888",
        "2606:4700:4700::1111",
        "::ffff:8.8.8.8",
    ];
    for s in accepted {
        assert!(
            is_public_unicast(ip(s)),
            "{s} is public unicast and must not be refused"
        );
    }
}

#[tokio::test]
async fn destination_shape_refusals_are_typed() {
    // None of these need a DNS answer, so the stub must not be consulted.
    let cases: [(&str, BlockedDestination); 6] = [
        ("ftp://example.com/hook", BlockedDestination::Scheme),
        (
            "https://user:pw@example.com/hook",
            BlockedDestination::UserInfo,
        ),
        (
            "https://user@example.com/hook",
            BlockedDestination::UserInfo,
        ),
        ("not a url", BlockedDestination::UnparseableUrl),
        ("http://0.0.0.0/hook", BlockedDestination::NonPublicAddress),
        ("http://[::1]/hook", BlockedDestination::NonPublicAddress),
    ];
    for (url, want) in cases {
        let got = validate_destination(url, resolver_that_must_not_run()).await;
        assert_eq!(got.unwrap_err(), want, "{url}");
    }
}

#[tokio::test]
async fn a_url_without_a_usable_host_is_refused() {
    // Degenerate authorities differ in which refusal they take (parse error,
    // missing host, unresolvable); what must hold is that no send is attempted.
    for url in ["https:///nohost", "http://", "http:"] {
        let got = validate_destination(url, resolver_that_must_not_run()).await;
        assert!(got.is_err(), "{url} must be refused");
    }
}

#[tokio::test]
async fn private_literal_destination_is_refused_before_any_request() {
    let (port, received) = spawn_receiver(200).await;

    let payload = webhook_payload(&format!("http://127.0.0.1:{port}/hook"));
    let err = deliver_webhook(&payload).await.unwrap_err();
    assert!(
        err.contains("blocked") && err.contains("non_public_address"),
        "{err}"
    );
    assert!(
        !err.contains(&format!("127.0.0.1:{port}")),
        "a blocked error must not echo the target address: {err}"
    );

    // A literal host must not even be looked up.
    let err = deliver_webhook_with(&payload, resolver_that_must_not_run())
        .await
        .unwrap_err();
    assert!(err.contains("non_public_address"), "{err}");

    // Same target, other spellings: IPv6 loopback, IPv4-mapped IPv6, and the
    // numeric IPv4 form the URL parser normalises to 127.0.0.1.
    for host in [
        "[::1]",
        "[::ffff:127.0.0.1]",
        "[::ffff:10.0.0.1]",
        "2130706433",
    ] {
        let payload = webhook_payload(&format!("http://{host}:{port}/hook"));
        let err = deliver_webhook(&payload).await.unwrap_err();
        assert!(
            err.contains("non_public_address"),
            "{host} must be refused: {err}"
        );
    }

    assert_eq!(
        received.0.lock().await.len(),
        0,
        "no request may be made to a private destination"
    );
}

#[tokio::test]
async fn public_host_resolving_to_a_private_address_is_refused() {
    let public = fake_resolver(vec![("harmless.example", vec![ip("93.184.216.34")])]);
    let ok = validate_destination("https://harmless.example/hook", &public)
        .await
        .unwrap();
    assert_eq!(ok.host, "harmless.example");
    assert_eq!(
        ok.addrs,
        vec![SocketAddr::new(ip("93.184.216.34"), 443)],
        "the vetted address, with the URL's default port, must be what gets pinned"
    );

    let private = fake_resolver(vec![("harmless.example", vec![ip("10.0.0.5")])]);
    assert_eq!(
        validate_destination("https://harmless.example/hook", &private)
            .await
            .unwrap_err(),
        BlockedDestination::NonPublicAddress
    );

    // ANY non-public answer fails the send — a mixed set is the rebind shape.
    let mixed = fake_resolver(vec![(
        "harmless.example",
        vec![ip("93.184.216.34"), ip("169.254.169.254")],
    )]);
    assert_eq!(
        validate_destination("https://harmless.example/hook", &mixed)
            .await
            .unwrap_err(),
        BlockedDestination::NonPublicAddress
    );

    // End to end: typed, loud, and free of the resolved address.
    let payload = webhook_payload("https://harmless.example/hook");
    let err = deliver_webhook_with(
        &payload,
        fake_resolver(vec![("harmless.example", vec![ip("10.0.0.5")])]),
    )
    .await
    .unwrap_err();
    assert!(
        err.contains("blocked") && err.contains("non_public_address"),
        "{err}"
    );
    assert!(!err.contains("10.0.0.5"), "{err}");

    // An unresolvable host is a refusal, not a panic.
    let empty = fake_resolver(vec![]);
    assert_eq!(
        validate_destination("https://nowhere.example/hook", &empty)
            .await
            .unwrap_err(),
        BlockedDestination::Unresolvable
    );
}

#[tokio::test]
async fn redirect_to_loopback_is_not_followed() {
    let (victim_port, victim_hits) = spawn_answering(200, None).await;
    let (bait_port, bait_hits) =
        spawn_answering(302, Some(format!("http://127.0.0.1:{victim_port}/hook"))).await;

    let plan = plan_delivery(&webhook_payload(&format!(
        "http://hook.test:{bait_port}/hook"
    )))
    .unwrap();
    let err = send_pinned(&plan, &pinned_local("hook.test", bait_port))
        .await
        .unwrap_err();
    assert!(
        err.contains("302") && err.contains("redirect"),
        "a 3xx must be a delivery failure, got: {err}"
    );

    // The redirect is followed synchronously inside send(), so by now any hop
    // would have landed. Give it a beat anyway and assert nobody arrived.
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert_eq!(
        bait_hits.0.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "the bait server must be reached exactly once (via the pinned address)"
    );
    assert_eq!(
        victim_hits.0.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "the redirect target must never be contacted"
    );
}

// ── Failure arms: a broken registry must refuse, never answer empty ──

#[test]
fn sqlite_registry_doors_refuse_when_the_table_is_gone() {
    // A missing table is a deployment fault, not "no endpoints": every
    // door must surface Err so callers retry/alert instead of silently
    // dropping deliveries or reporting an empty registry.
    let db = fresh_db();
    db.execute("DROP TABLE webhook_endpoints", []).unwrap();
    assert!(create_endpoint_sqlite(&db, "t", "https://e.com/h", &["*".into()]).is_err());
    assert!(list_endpoints_sqlite(&db, "t").is_err());
    assert!(delete_endpoint_sqlite(&db, "t", "ep-1").is_err());
    assert!(active_endpoints_sqlite(&db, "t").is_err());
}

#[tokio::test]
async fn fanout_refuses_when_the_registry_cannot_be_read() {
    let conn = Arc::new(Mutex::new(fresh_db()));
    conn.lock()
        .await
        .execute("DROP TABLE webhook_endpoints", [])
        .unwrap();
    let items = [AcceptedItem {
        item_id: "i1",
        action: "complete_sale",
        payload: "{}",
        created_at: "2026-09-03T00:00:00Z",
    }];
    assert!(
        fanout(&conn, &None, "default", &items).await.is_err(),
        "fan-out must not report 0 enqueued when it never read the registry"
    );
    // Empty input short-circuits before touching the registry.
    assert_eq!(fanout(&conn, &None, "default", &[]).await.unwrap(), 0);
}

#[tokio::test]
async fn admin_api_store_failure_is_500_not_an_empty_registry() {
    let db = shared_conn_for_test();
    db.lock()
        .await
        .execute("DROP TABLE webhook_endpoints", [])
        .unwrap();
    let app = outbound_router(OutboundState {
        db,
        pg: None,
        admin_key: None,
    });
    for (method, uri) in [("GET", "/api/webhooks"), ("DELETE", "/api/webhooks/ep-1")] {
        let resp = app
            .clone()
            .oneshot(
                axum::http::Request::builder()
                    .method(method)
                    .uri(uri)
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::INTERNAL_SERVER_ERROR,
            "{method} {uri} on a broken store must be 500"
        );
    }
}

fn queue_item(id: &str, action: &str) -> kasirmu_core::offline::OfflineQueueItem {
    kasirmu_core::offline::OfflineQueueItem {
        id: id.into(),
        action: action.into(),
        payload: "{}".into(),
        status: kasirmu_core::offline::OfflineQueueStatus::Synced,
        retry_count: 0,
        last_error: None,
        tenant_id: "default".into(),
        created_at: "2026-09-03T00:00:00Z".into(),
        synced_at: None,
        priority: kasirmu_core::SyncPriority::Normal,
        origin_terminal_id: None,
        sale_id: None,
        v: 1,
    }
}

#[tokio::test]
async fn fanout_from_outcomes_only_accepted_event_actions_enqueue() {
    let conn = Arc::new(Mutex::new(fresh_db()));
    {
        let db = conn.lock().await;
        create_endpoint_sqlite(&db, "default", "https://e.com/all", &["*".into()]).unwrap();
    }
    let items = vec![
        queue_item("i1", "complete_sale"),
        queue_item("i2", "complete_sale"),
        queue_item("i3", "settings.changed"),
    ];
    let outcomes = vec![
        platform_sync::transport::PushOutcome::Accepted,
        platform_sync::transport::PushOutcome::Rejected {
            reason: "nope".into(),
        },
        platform_sync::transport::PushOutcome::Accepted,
    ];
    fanout_from_outcomes(&conn, &None, "default", &items, &outcomes).await;
    let db = conn.lock().await;
    let count: i64 = db
        .query_row(
            "SELECT COUNT(*) FROM outbox WHERE topic = 'webhook'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(count, 1, "only the accepted event action fans out");
}

#[tokio::test]
async fn fanout_from_outcomes_swallows_store_failure() {
    // A webhook failure must never turn a successful push into a 500:
    // the wrapper logs and returns even when the registry is gone.
    let conn = Arc::new(Mutex::new(fresh_db()));
    conn.lock()
        .await
        .execute("DROP TABLE webhook_endpoints", [])
        .unwrap();
    let items = vec![queue_item("i1", "complete_sale")];
    let outcomes = vec![platform_sync::transport::PushOutcome::Accepted];
    fanout_from_outcomes(&conn, &None, "default", &items, &outcomes).await;
    // No accepted event actions: also a quiet no-op.
    let items = vec![queue_item("i2", "settings.changed")];
    fanout_from_outcomes(&conn, &None, "default", &items, &outcomes).await;
}

// ── Postgres registry / fan-out / admin API ─────────────────────────
//
// The SQLite arms above prove the contract, but a PG deployment never
// executes them: `create/list/delete_endpoint_pg`, the PG branch of
// `fanout` (active-endpoint read + `enqueue_pg`), the PG branch of
// every admin handler, and `deliver_outbox_entry_pg` had no executed
// coverage at all. A PG-only divergence — tenant GUC not set, tenant
// filter dropped, secret leaking into a listing, inactive or
// other-tenant endpoints receiving events — would ship silently.
// Follows the crate's established skip pattern: ignored without the
// `pg-tests` feature, loud failure with it when the resource is
// unreachable. Every test uses a fresh tenant id so parallel runs
// against a shared database cannot see each other's rows.

const OZ_TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";

async fn pg_pool() -> Option<deadpool_postgres::Pool> {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    match crate::db::DbPool::connect_postgres(&url, false, 4, true).await {
        Ok(crate::db::DbPool::Postgres(p)) => Some(p),
        Ok(crate::db::DbPool::Sqlite(_)) => {
            eprintln!("PG integration test skipped: OZ_TEST_PG_URL is not a Postgres URL");
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but OZ_TEST_PG_URL is not a Postgres URL");
            #[cfg(not(feature = "pg-tests"))]
            None
        }
        Err(e) => {
            eprintln!("PG integration test skipped: {e}");
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
            #[cfg(not(feature = "pg-tests"))]
            None
        }
    }
}

fn pg_tenant(suffix: &str) -> String {
    format!("tenant-ob-{suffix}-{}", uuid::Uuid::new_v4().simple())
}

#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_registry_create_list_delete_is_tenant_scoped() {
    let Some(pool) = pg_pool().await else { return };
    let tenant_a = pg_tenant("reg-a");
    let tenant_b = pg_tenant("reg-b");

    let (ep_a, secret_a) = create_endpoint_pg(&pool, &tenant_a, "https://e.com/a", &["*".into()])
        .await
        .unwrap();
    assert_eq!(secret_a.len(), 32);
    assert!(ep_a.active);
    assert_eq!(ep_a.tenant_id, tenant_a);
    let (ep_b, _secret_b) = create_endpoint_pg(
        &pool,
        &tenant_b,
        "https://e.com/b",
        &["complete_sale".into()],
    )
    .await
    .unwrap();

    // Listings are tenant-scoped and never expose the signing secret.
    let list_a = list_endpoints_pg(&pool, &tenant_a).await.unwrap();
    assert_eq!(list_a.len(), 1);
    assert_eq!(list_a[0].id, ep_a.id);
    assert_eq!(list_a[0].events, vec!["*".to_string()]);
    assert!(
        !serde_json::to_string(&list_a[0])
            .unwrap()
            .contains(&secret_a),
        "PG listing must not carry the secret"
    );
    let list_b = list_endpoints_pg(&pool, &tenant_b).await.unwrap();
    assert_eq!(list_b.len(), 1);
    assert_eq!(list_b[0].id, ep_b.id);

    // Invalid registrations are refused before any row exists.
    let tenant_bad = pg_tenant("reg-bad");
    assert!(
        create_endpoint_pg(&pool, &tenant_bad, "ftp://bad", &["*".into()])
            .await
            .is_err()
    );
    assert!(
        create_endpoint_pg(&pool, &tenant_bad, "https://ok", &["bogus".into()])
            .await
            .is_err()
    );
    assert!(
        list_endpoints_pg(&pool, &tenant_bad)
            .await
            .unwrap()
            .is_empty(),
        "a refused registration must leave no row behind"
    );

    // A delete under the wrong tenant must not remove the endpoint:
    // tenant isolation is the whole point of the (tenant, id) pair.
    assert!(
        !delete_endpoint_pg(&pool, &tenant_b, &ep_a.id)
            .await
            .unwrap(),
        "cross-tenant delete must report not-found"
    );
    assert_eq!(list_endpoints_pg(&pool, &tenant_a).await.unwrap().len(), 1);

    assert!(
        delete_endpoint_pg(&pool, &tenant_a, &ep_a.id)
            .await
            .unwrap()
    );
    assert!(
        !delete_endpoint_pg(&pool, &tenant_a, &ep_a.id)
            .await
            .unwrap(),
        "second delete reports not-found"
    );
    assert!(
        list_endpoints_pg(&pool, &tenant_a)
            .await
            .unwrap()
            .is_empty()
    );
    // Tenant B is untouched by tenant A's delete.
    assert_eq!(list_endpoints_pg(&pool, &tenant_b).await.unwrap().len(), 1);
}

#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_fanout_enqueues_per_matching_active_endpoint_only() {
    let Some(pool) = pg_pool().await else { return };
    let tenant = pg_tenant("fanout");
    let other = pg_tenant("fanout-other");

    let (_all, secret_all) = create_endpoint_pg(&pool, &tenant, "https://e.com/all", &["*".into()])
        .await
        .unwrap();
    create_endpoint_pg(
        &pool,
        &tenant,
        "https://e.com/sale",
        &["complete_sale".into()],
    )
    .await
    .unwrap();
    // An inactive endpoint and another tenant's wildcard endpoint
    // must receive nothing.
    let (inactive, _secret) =
        create_endpoint_pg(&pool, &tenant, "https://e.com/off", &["*".into()])
            .await
            .unwrap();
    {
        let mut client = pool.get().await.unwrap();
        let tx = client.transaction().await.unwrap();
        tx.execute("SELECT set_config('oz.tenant_id', $1, true)", &[&tenant])
            .await
            .unwrap();
        tx.execute(
            "UPDATE webhook_endpoints SET active = 0 WHERE id = $1",
            &[&inactive.id],
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();
    }
    create_endpoint_pg(&pool, &other, "https://e.com/nope", &["*".into()])
        .await
        .unwrap();

    let conn = Arc::new(Mutex::new(fresh_db()));
    let items = [
        AcceptedItem {
            item_id: "i1",
            action: "complete_sale",
            payload: r#"{"id":"s1","status":"completed"}"#,
            created_at: "2026-09-03T00:00:00Z",
        },
        AcceptedItem {
            item_id: "i2",
            action: "void_sale",
            payload: r#"{"id":"s2"}"#,
            created_at: "2026-09-03T00:00:01Z",
        },
        AcceptedItem {
            item_id: "i3",
            action: "not_an_event",
            payload: "{}",
            created_at: "2026-09-03T00:00:02Z",
        },
    ];
    let n = fanout(&conn, &Some(pool.clone()), &tenant, &items)
        .await
        .unwrap();
    // complete_sale → 2 active endpoints; void_sale → 1 (wildcard);
    // not_an_event → 0. Inactive and other-tenant endpoints get none.
    assert_eq!(n, 3);

    let client = pool.get().await.unwrap();
    let rows = client
        .query(
            "SELECT payload FROM outbox WHERE topic = 'webhook' AND payload LIKE $1",
            &[&format!("%{tenant}%")],
        )
        .await
        .unwrap();
    assert_eq!(
        rows.len(),
        3,
        "exactly the three matched deliveries enqueue"
    );
    let mut urls: Vec<String> = Vec::new();
    for r in &rows {
        let payload: String = r.get(0);
        let v: serde_json::Value = serde_json::from_str(&payload).unwrap();
        assert_eq!(v["tenant_id"], tenant.as_str());
        assert!(v["secret"].is_string() && v["event_id"].is_string());
        assert!(v["data"].is_object());
        urls.push(v["url"].as_str().unwrap().to_string());
    }
    urls.sort();
    assert_eq!(
        urls,
        vec![
            "https://e.com/all".to_string(),
            "https://e.com/all".to_string(),
            "https://e.com/sale".to_string(),
        ],
        "inactive and other-tenant endpoints must not be enqueued"
    );
    // The wildcard delivery carries that endpoint's own secret, so
    // the receiver can verify the signature made with it.
    assert!(
        rows.iter().any(|r| {
            let payload: String = r.get(0);
            payload.contains(&secret_all)
        }),
        "fan-out payload must carry the endpoint secret for signing"
    );

    // No items is a quiet no-op on the PG branch too.
    assert_eq!(
        fanout(&conn, &Some(pool.clone()), &tenant, &[])
            .await
            .unwrap(),
        0
    );
}

#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_admin_api_create_list_delete() {
    let Some(pool) = pg_pool().await else { return };
    let tenant = pg_tenant("admin");
    let app = outbound_router(OutboundState {
        db: shared_conn_for_test(),
        pg: Some(pool),
        admin_key: Some("letmein".into()),
    });

    // The admin gate applies on the PG branch exactly as on SQLite.
    let resp = app
        .clone()
        .oneshot(
            axum::http::Request::builder()
                .method("GET")
                .uri(format!("/api/webhooks?tenant_id={tenant}"))
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    let resp = app
        .clone()
        .oneshot(
            axum::http::Request::builder()
                .method("POST")
                .uri("/api/webhooks")
                .header("content-type", "application/json")
                .header("X-Admin-Key", "letmein")
                .body(axum::body::Body::from(format!(
                    r#"{{"tenant_id":"{tenant}","url":"https://e.com/h","events":["complete_sale"]}}"#
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
        .await
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let secret = v["secret"].as_str().unwrap().to_string();
    assert_eq!(secret.len(), 32);
    assert_eq!(v["endpoint"]["tenant_id"], tenant.as_str());
    let id = v["endpoint"]["id"].as_str().unwrap().to_string();

    // A bad registration is a 400 on the PG branch, not a 500.
    let resp = app
        .clone()
        .oneshot(
            axum::http::Request::builder()
                .method("POST")
                .uri("/api/webhooks")
                .header("content-type", "application/json")
                .header("X-Admin-Key", "letmein")
                .body(axum::body::Body::from(format!(
                    r#"{{"tenant_id":"{tenant}","url":"ftp://nope","events":["*"]}}"#
                )))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);

    let resp = app
        .clone()
        .oneshot(
            axum::http::Request::builder()
                .method("GET")
                .uri(format!("/api/webhooks?tenant_id={tenant}"))
                .header("X-Admin-Key", "letmein")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
        .await
        .unwrap();
    let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(body["endpoints"].as_array().unwrap().len(), 1);
    assert!(
        !body.to_string().contains(&secret),
        "the secret is shown exactly once, at creation"
    );

    let resp = app
        .clone()
        .oneshot(
            axum::http::Request::builder()
                .method("DELETE")
                .uri(format!("/api/webhooks/{id}?tenant_id={tenant}"))
                .header("X-Admin-Key", "letmein")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);

    let resp = app
        .oneshot(
            axum::http::Request::builder()
                .method("GET")
                .uri(format!("/api/webhooks?tenant_id={tenant}"))
                .header("X-Admin-Key", "letmein")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
        .await
        .unwrap();
    let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(
        body["endpoints"].as_array().unwrap().as_slice(),
        [] as [std::string::String; 0]
    );
}

#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_dispatcher_refuses_unknown_topic_and_malformed_webhook() {
    let Some(pool) = pg_pool().await else { return };
    // email_report never enters the PG outbox; an unknown topic is a
    // loud refusal, never a silent drop.
    let err = deliver_outbox_entry_pg(pool.clone(), "email_report", "{}")
        .await
        .unwrap_err();
    assert!(err.contains("unknown outbox topic"), "{err}");
    let err = deliver_outbox_entry_pg(pool, TOPIC, "not json")
        .await
        .unwrap_err();
    assert!(err.contains("parse"), "{err}");
}

// ── Transition-prefix destinations, secret redaction, refusal codes ──

#[test]
fn transition_prefixes_are_judged_by_the_ipv4_they_embed() {
    // 6to4 (2002::/16) and NAT64 (64:ff9b::/96) embed the IPv4 target;
    // a private/metadata target must be refused, a public one accepted.
    for s in [
        "2002:7f00:0001::1",  // 6to4 -> 127.0.0.1
        "2002:a9fe:a9fe::1",  // 6to4 -> 169.254.169.254
        "64:ff9b::a9fe:a9fe", // NAT64 -> 169.254.169.254
        "64:ff9b::a00:5",     // NAT64 -> 10.0.0.5
        // Local-use NAT64 (64:ff9b:1::/48, RFC 8215) is refused whole:
        // its embedding is translator-defined, so even a public-looking
        // tail cannot be vetted.
        "64:ff9b:1::a9fe:a9fe",
        "64:ff9b:1::7f00:1",
        "64:ff9b:1::808:808",
        // Deprecated IPv4-compatible ::/96 embeds the target verbatim.
        "::7f00:1",
        "::a9fe:a9fe",
        // Teredo (2001:0000::/32) embeds an XOR-obfuscated IPv4; it is
        // never a legitimate webhook server address.
        "2001::7f00:1",
        "2001:0:4136:e378:8000:63bf:3fff:fdd2",
    ] {
        assert!(
            !is_public_unicast(ip(s)),
            "{s} embeds a non-public target and must be refused"
        );
    }
    for s in ["2002:808:808::1", "64:ff9b::808:808"] {
        assert!(
            is_public_unicast(ip(s)),
            "{s} embeds a public target and must not be refused"
        );
    }
}

#[tokio::test]
async fn transition_prefix_literal_destinations_are_refused_before_dns() {
    for host in [
        "[2002:7f00:1::1]",
        "[64:ff9b::a9fe:a9fe]",
        "[64:ff9b:1::a9fe:a9fe]",
        "[::7f00:1]",
        "[2001::7f00:1]",
    ] {
        let url = format!("http://{host}/hook");
        assert_eq!(
            validate_destination(&url, resolver_that_must_not_run())
                .await
                .unwrap_err(),
            BlockedDestination::NonPublicAddress,
            "{url}"
        );
    }
}

#[test]
fn endpoint_row_debug_never_prints_the_secret() {
    let mut r = row(&["complete_sale"], true);
    r.secret = "whsec-do-not-print-me".into();
    let printed = format!("{r:?}");
    assert!(!printed.contains("whsec-do-not-print-me"), "{printed}");
    assert!(printed.contains("<redacted>"), "{printed}");
    assert!(printed.contains("complete_sale"), "{printed}");
}

#[test]
fn blocked_destination_codes_are_stable_and_address_free() {
    let cases = [
        (BlockedDestination::UnparseableUrl, "unparseable_url"),
        (BlockedDestination::Scheme, "scheme_not_http"),
        (BlockedDestination::UserInfo, "userinfo_present"),
        (BlockedDestination::MissingHost, "missing_host"),
        (BlockedDestination::Unresolvable, "unresolvable_host"),
        (BlockedDestination::NonPublicAddress, "non_public_address"),
    ];
    for (reason, code) in cases {
        assert_eq!(reason.code(), code);
        assert_eq!(
            reason.to_string(),
            format!("webhook destination blocked: {code}")
        );
    }
}

#[tokio::test]
async fn empty_dns_answer_is_unresolvable_not_a_send() {
    // A resolver that succeeds with zero addresses (distinct from a
    // resolver error) must still refuse: there is nothing vetted to pin.
    let empty_ok =
        |_host: &str, _port: u16| -> ResolveFuture { Box::pin(async move { Ok(Vec::new()) }) };
    assert_eq!(
        validate_destination("https://nowhere.example/hook", empty_ok)
            .await
            .unwrap_err(),
        BlockedDestination::Unresolvable
    );
}

/// A resolver that never answers must not stall delivery: DNS runs
/// BEFORE the reqwest client exists, so the client's 10s timeout does
/// not cover it, and the outbox drainer delivers sequentially -- one
/// hanging lookup would hold its claim and starve every entry behind
/// it until lease expiry. The lookup itself must be bounded and fail
/// with the same classification as any other resolution failure.
#[tokio::test(start_paused = true)]
async fn hanging_dns_resolution_is_bounded_and_refused_as_unresolvable() {
    let hanging = |_host: &str, _port: u16| -> ResolveFuture {
        Box::pin(async move { std::future::pending::<std::io::Result<Vec<IpAddr>>>().await })
    };
    let task =
        tokio::spawn(
            async move { validate_destination("https://slow.example/hook", hanging).await },
        );
    // Let the spawned task register its DNS timer before advancing
    // paused time, or the bound starts after the advance.
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    // Past the 10s HTTP client timeout: DNS must give up no later.
    tokio::time::advance(std::time::Duration::from_secs(11)).await;
    let got = tokio::time::timeout(std::time::Duration::from_secs(1), task)
        .await
        .expect("validate_destination must give up on hanging DNS within its bound")
        .expect("validation task panicked");
    assert_eq!(got.unwrap_err(), BlockedDestination::Unresolvable);
}

/// The paired half: a slow resolver that answers inside the bound
/// still resolves -- the fix must bound hanging DNS, not refuse
/// merely slow DNS.
#[tokio::test(start_paused = true)]
async fn slow_dns_within_the_bound_still_resolves() {
    let slow = |_host: &str, _port: u16| -> ResolveFuture {
        Box::pin(async move {
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            Ok(vec![ip("93.184.216.34")])
        })
    };
    let task =
        tokio::spawn(async move { validate_destination("https://slow.example/hook", slow).await });
    for _ in 0..20 {
        tokio::task::yield_now().await;
    }
    tokio::time::advance(std::time::Duration::from_secs(3)).await;
    let got = tokio::time::timeout(std::time::Duration::from_secs(1), task)
        .await
        .expect("slow-but-answering DNS must complete")
        .expect("validation task panicked")
        .expect("slow DNS inside the bound must be accepted");
    assert_eq!(got.addrs, vec![SocketAddr::new(ip("93.184.216.34"), 443)]);
}

#[tokio::test]
async fn system_resolver_resolves_a_literal_without_dns() {
    let addrs = resolve_system("127.0.0.1", 8443).await.unwrap();
    assert_eq!(addrs, vec![ip("127.0.0.1")]);
}

#[tokio::test]
async fn admin_create_and_delete_refuse_without_the_key_and_change_nothing() {
    let db = shared_conn_for_test();
    let (ep, _secret) = {
        let conn = db.lock().await;
        create_endpoint_sqlite(&conn, "default", "https://e.com/h", &["*".into()]).unwrap()
    };
    let app = outbound_router(OutboundState {
        db: db.clone(),
        pg: None,
        admin_key: Some("letmein".into()),
    });

    // Unauthenticated create: refused, and no second endpoint appears.
    let resp = app
        .clone()
        .oneshot(
            axum::http::Request::builder()
                .method("POST")
                .uri("/api/webhooks")
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    r#"{"url":"https://evil.example/h","events":["*"]}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);

    // Unauthenticated (and wrong-key) delete: refused, endpoint survives.
    for key in [None, Some("wrong")] {
        let mut req = axum::http::Request::builder()
            .method("DELETE")
            .uri(format!("/api/webhooks/{}", ep.id));
        if let Some(key) = key {
            req = req.header("X-Admin-Key", key);
        }
        let resp = app
            .clone()
            .oneshot(req.body(axum::body::Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    }

    let conn = db.lock().await;
    let list = list_endpoints_sqlite(&conn, "default").unwrap();
    assert_eq!(list.len(), 1, "refused admin calls must change nothing");
    assert_eq!(list[0].id, ep.id);
}

#[tokio::test]
async fn oversized_success_body_is_capped_and_still_delivered() {
    // A receiver answering 2xx with a huge body must not make delivery
    // buffer it all or fail: the read is capped and success stands.
    let app = Router::new().route("/hook", post(|| async { "x".repeat(200_000) }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let plan = plan_delivery(&webhook_payload(&format!("http://hook.test:{port}/hook"))).unwrap();
    send_pinned(&plan, &pinned_local("hook.test", port))
        .await
        .unwrap();
}

/// The fan-out producer always embeds event_id, occurred_at, tenant_id
/// and data alongside url/secret/event. A stored payload missing any of
/// them is corrupt, and planning must refuse it by name — the same
/// refusal url/secret/event already get — instead of signing and
/// delivering a body whose id/tenant are null: the receiver's dedupe
/// key and tenant attribution would be silently destroyed, and the
/// outbox would mark the event sent, so it could never be recovered.
#[test]
fn plan_delivery_refuses_payloads_missing_producer_fields() {
    let full: serde_json::Value =
        serde_json::from_str(&webhook_payload("http://hook.test/hook")).unwrap();
    for field in ["event_id", "occurred_at", "tenant_id", "data"] {
        let mut payload = full.clone();
        payload.as_object_mut().unwrap().remove(field);
        let err = plan_delivery(&payload.to_string())
            .err()
            .unwrap_or_else(|| panic!("payload without {field} must be refused"));
        assert!(
            err.contains(field),
            "the refusal must name the missing field {field}: {err}"
        );
    }
    // Wrong-typed and empty identity fields are the same corruption:
    // an empty event_id defeats receiver dedupe exactly like a missing
    // one, and a numeric tenant_id is not the tenant that produced it.
    for (field, value) in [
        ("event_id", serde_json::json!("")),
        ("event_id", serde_json::json!(42)),
        ("tenant_id", serde_json::json!(42)),
        ("occurred_at", serde_json::json!(null)),
        // A blank secret signs with an empty HMAC key anyone can
        // forge; blank url/event are the same producer corruption.
        ("secret", serde_json::json!("")),
        ("secret", serde_json::json!("   ")),
        ("url", serde_json::json!("")),
        ("event", serde_json::json!("")),
    ] {
        let mut payload = full.clone();
        payload[field] = value;
        let err = plan_delivery(&payload.to_string())
            .err()
            .unwrap_or_else(|| panic!("payload with bad {field} must be refused"));
        assert!(err.contains(field), "must name {field}: {err}");
    }
    // The intact producer shape still plans, carrying every field.
    let plan = plan_delivery(&full.to_string()).expect("producer shape plans");
    assert_eq!(plan.event_id, "01abc");
    let body: serde_json::Value = serde_json::from_str(&plan.body).unwrap();
    assert_eq!(body["id"], "01abc");
    assert_eq!(body["tenant_id"], "default");
    assert_eq!(body["occurred_at"], "2026-09-03T00:00:00Z");
}

// ── Blank / padded tenant identity ────────────────────────────────────

/// A blank tenant is not an identity: registering under "" (or
/// whitespace) used to succeed with 201 and a one-time secret, yet the
/// endpoint could never match a fan-out for a real tenant — a silently
/// dead subscription. A padded tenant (" t-1 ") is the same orphan
/// under a look-alike key. Both must refuse loudly, on every registry
/// verb and both backends, and write nothing.
#[test]
fn registry_refuses_blank_or_padded_tenant_sqlite() {
    let db = fresh_db();
    for tenant in ["", "   ", " t-1", "t-1 "] {
        let err = create_endpoint_sqlite(&db, tenant, "https://e.com/h", &["*".into()])
            .expect_err("blank/padded tenant must not register");
        assert!(err.contains("tenant_id"), "must name tenant_id: {err}");
        assert!(
            list_endpoints_sqlite(&db, tenant).is_err(),
            "list under {tenant:?} must refuse, not answer empty"
        );
        assert!(
            delete_endpoint_sqlite(&db, tenant, "ep-1").is_err(),
            "delete under {tenant:?} must refuse, not answer not-found"
        );
    }
    let rows: i64 = db
        .query_row("SELECT COUNT(*) FROM webhook_endpoints", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, 0, "a refused tenant must leave no endpoint row");
    // The genuine tenant still registers and lists.
    create_endpoint_sqlite(&db, "t-1", "https://e.com/h", &["*".into()]).unwrap();
    assert_eq!(list_endpoints_sqlite(&db, "t-1").unwrap().len(), 1);
}

/// Interior whitespace and control characters are the same orphan
/// under a look-alike key as padding: no producer mints a tenant id
/// carrying them, so such a spelling can never match a fan-out for a
/// real tenant. The foundation identity seam refuses both; the
/// registry door must too, with the same tenant_id error.
#[test]
fn validate_tenant_id_refuses_interior_whitespace_and_control() {
    for tenant in ["t 1", "t\t1", "t\u{1}1", "t\u{7f}1"] {
        let err =
            validate_tenant_id(tenant).expect_err("interior-whitespace/control tenant must refuse");
        assert!(err.contains("tenant_id"), "must name tenant_id: {err}");
    }
    assert!(validate_tenant_id("t-1").is_ok());
}

/// The PG registry verbs refuse before touching the pool: a dead pool
/// proves the tenant guard, not a connection failure, is what answers.
#[tokio::test]
async fn registry_refuses_blank_or_padded_tenant_pg_before_pool() {
    use deadpool_postgres::Manager;
    use std::str::FromStr;

    let config =
        tokio_postgres::Config::from_str("postgres://postgres:postgres@127.0.0.1:1/postgres")
            .expect("valid dead pool URL");
    let pool = deadpool_postgres::Pool::builder(Manager::new(config, tokio_postgres::NoTls))
        .runtime(deadpool_postgres::Runtime::Tokio1)
        .max_size(1)
        .wait_timeout(Some(std::time::Duration::from_millis(200)))
        .create_timeout(Some(std::time::Duration::from_millis(200)))
        .build()
        .expect("dead pool build");
    for tenant in ["", "  ", " t-1"] {
        let err = create_endpoint_pg(&pool, tenant, "https://e.com/h", &["*".into()])
            .await
            .expect_err("blank/padded tenant must not register on PG");
        assert!(err.contains("tenant_id"), "must name tenant_id: {err}");
        assert!(list_endpoints_pg(&pool, tenant).await.is_err());
        assert!(delete_endpoint_pg(&pool, tenant, "ep-1").await.is_err());
    }
}

/// Admin surface: blank/padded tenant is a 400 on create, list and
/// delete — never a 201 dead endpoint, an empty 200, or a 204.
#[tokio::test]
async fn admin_api_refuses_blank_or_padded_tenant() {
    let app = router_with(None);
    for tenant in ["", "   ", " t-1 "] {
        let resp = app
            .clone()
            .oneshot(
                axum::http::Request::builder()
                    .method("POST")
                    .uri("/api/webhooks")
                    .header("content-type", "application/json")
                    .body(axum::body::Body::from(format!(
                        r#"{{"tenant_id":{tenant:?},"url":"https://e.com/h","events":["*"]}}"#
                    )))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "create under {tenant:?} must refuse"
        );
    }
    for uri in [
        "/api/webhooks?tenant_id=",
        "/api/webhooks?tenant_id=%20%20",
        "/api/webhooks/ep-1?tenant_id=%20t-1%20",
    ] {
        let method = if uri.contains("ep-1") {
            "DELETE"
        } else {
            "GET"
        };
        let resp = app
            .clone()
            .oneshot(
                axum::http::Request::builder()
                    .method(method)
                    .uri(uri)
                    .body(axum::body::Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "{method} {uri} must refuse"
        );
    }
    // Nothing was registered under any spelling, and the default
    // tenant path still works.
    let resp = app
        .oneshot(
            axum::http::Request::builder()
                .method("GET")
                .uri("/api/webhooks")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
        .await
        .unwrap();
    let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    assert!(body["endpoints"].as_array().unwrap().is_empty());
}

#[test]
fn webhook_client_builder_is_hardened() {
    // The redirect behaviour is proven live above
    // (`redirect_to_loopback_is_not_followed`); proxy honouring
    // cannot be proven behaviourally without mutating process env,
    // which races parallel tests, and reqwest exposes no runtime
    // getter. Pin the builder shape on source: a proxy would
    // resolve the webhook host outside the vetted address pin,
    // restoring the DNS-rebind window, and would receive the signed
    // delivery body. A builder failure already surfaces as an error
    // (`send_pinned`), never a plain fallback.
    let src = include_str!("outbound_webhooks.rs");
    assert!(
        src.contains(".no_proxy()"),
        "the webhook client must not honour env/system proxies"
    );
    assert!(
        src.contains(".redirect(reqwest::redirect::Policy::none())"),
        "the webhook client must not follow redirects past the vetted destination"
    );
    assert_eq!(
        src.matches("reqwest::Client::builder()").count(),
        1,
        "outbound_webhooks.rs must build clients only in send_pinned"
    );
    assert!(
        !src.contains("reqwest::Client::new()"),
        "no plain Client::new() fallback may return to webhook delivery"
    );
}

/// One failed enqueue must not starve the remaining endpoints.
///
/// Fan-out enqueues sequentially and used to abort on the first error
/// (`enqueue(payload).await?`). The push that produced the items is
/// already committed and a re-push of the same item ids is rejected as
/// duplicate, so nothing ever re-runs fan-out for the batch: every
/// endpoint after the failure silently lost the event forever, while
/// the push still answered success (fan-out errors are only logged).
/// Each (item, endpoint) pair is independent — attempt them all, then
/// report the failure loudly.
#[tokio::test]
async fn fanout_one_failed_enqueue_does_not_starve_later_endpoints() {
    let conn = Arc::new(Mutex::new(fresh_db()));
    {
        let db = conn.lock().await;
        create_endpoint_sqlite(&db, "default", "https://e.com/first", &["*".into()]).unwrap();
        create_endpoint_sqlite(&db, "default", "https://e.com/second", &["*".into()]).unwrap();
        // Deterministic per-row failure: the first endpoint's enqueue
        // aborts inside the store, the second's must still land.
        db.execute_batch(
            "CREATE TRIGGER fail_first_webhook_enqueue \
             BEFORE INSERT ON outbox \
             WHEN NEW.payload LIKE '%e.com/first%' \
             BEGIN SELECT RAISE(ABORT, 'injected enqueue failure'); END;",
        )
        .unwrap();
    }
    // Two items: endpoint iteration order is unspecified, so the
    // starvation must be visible whichever endpoint is visited first.
    let items = [
        AcceptedItem {
            item_id: "i1",
            action: "complete_sale",
            payload: r#"{"id":"s1"}"#,
            created_at: "2026-09-03T00:00:00Z",
        },
        AcceptedItem {
            item_id: "i2",
            action: "void_sale",
            payload: r#"{"id":"s2"}"#,
            created_at: "2026-09-03T00:00:01Z",
        },
    ];
    let result = fanout(&conn, &None, "default", &items).await;
    assert!(
        result.is_err(),
        "a failed enqueue must stay loud, not report a clean fan-out: {result:?}"
    );
    let db = conn.lock().await;
    let payloads: Vec<String> = {
        let mut stmt = db
            .prepare("SELECT payload FROM outbox WHERE topic = 'webhook'")
            .unwrap();
        stmt.query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    assert_eq!(
        payloads.len(),
        2,
        "both items must reach the surviving endpoint: {payloads:?}"
    );
    let mut events: Vec<String> = payloads
        .iter()
        .map(|payload| {
            let v: serde_json::Value = serde_json::from_str(payload).unwrap();
            assert_eq!(v["url"], "https://e.com/second");
            v["event"].as_str().unwrap().to_owned()
        })
        .collect();
    events.sort();
    assert_eq!(events, ["complete_sale", "void_sale"]);
}

#[test]
fn webhook_endpoint_and_row_debug_never_print_tokenised_url() {
    let mut r = row(&["complete_sale"], true);
    r.url = "https://e.com/hook?token=do-not-print-me".into();
    let row_printed = format!("{r:?}");
    assert!(!row_printed.contains("do-not-print-me"), "{row_printed}");
    assert!(!row_printed.contains("e.com/hook"), "{row_printed}");
    let public_printed = format!("{:?}", r.public());
    assert!(
        !public_printed.contains("do-not-print-me"),
        "{public_printed}"
    );
    assert!(!public_printed.contains("e.com/hook"), "{public_printed}");
    assert!(public_printed.contains("<redacted>"), "{public_printed}");
    assert!(public_printed.contains("complete_sale"), "{public_printed}");
}
