//! Wire-contract tests for `qris_auto`: the `sync_client` charge/status
//! round-trips against a loopback server pinning path, bearer header, and
//! response parsing (the same idiom as the `request_token` wire test in
//! `sync_tests.rs`), plus the camelCase IPC DTO shapes. No `BridgeCtx`
//! needed — the scoped auth chain is exercised where it is enforced.

use super::*;

use std::sync::Arc;

/// Serve one canned HTTP response on a loopback port and capture the raw
/// request (headers + full body) for assertions. reqwest may split headers
/// and body across writes, so reads continue until Content-Length is met.
async fn serve_once(
    response_body: &'static str,
    status: &'static str,
) -> (String, Arc<tokio::sync::Mutex<Option<String>>>) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let server_url = format!("http://{}", listener.local_addr().unwrap());
    let captured: Arc<tokio::sync::Mutex<Option<String>>> = Arc::new(tokio::sync::Mutex::new(None));
    let captured_server = captured.clone();
    tokio::spawn(async move {
        let Ok((mut socket, _)) = listener.accept().await else {
            return;
        };
        let mut acc: Vec<u8> = Vec::new();
        let mut buf = vec![0_u8; 16 * 1024];
        // Until headers terminate and the declared body has fully arrived.
        for _ in 0..8 {
            let Ok(n) = socket.read(&mut buf).await else {
                break;
            };
            if n == 0 {
                break;
            }
            acc.extend_from_slice(&buf[..n]);
            let head_end = match acc.windows(4).position(|w| w == b"\r\n\r\n") {
                Some(p) => p,
                None => continue,
            };
            let head = String::from_utf8_lossy(&acc[..head_end]).into_owned();
            let cl: usize = head
                .lines()
                .find_map(|l| {
                    let (k, v) = l.split_once(':')?;
                    k.trim()
                        .eq_ignore_ascii_case("content-length")
                        .then(|| v.trim().parse().ok())
                        .flatten()
                })
                .unwrap_or(0);
            if acc.len() >= head_end + 4 + cl {
                break;
            }
        }
        let request = String::from_utf8_lossy(&acc).into_owned();
        *captured_server.lock().await = Some(request);
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            response_body.len(),
            response_body
        );
        let _ = socket.write_all(response.as_bytes()).await;
    });
    (server_url, captured)
}

#[tokio::test]
async fn qris_charge_posts_order_shape_with_bearer() {
    // Response uses the LIVE cloud wire shape (snake_case, expires field).
    let body = r#"{"order_id":"QRIS-WIRE-1","qr_string":"0002010201...","status":"qr_issued","amount_minor":15000,"currency":"IDR","sale_id":"sale-7","expires_in_secs":300}"#;
    let (server_url, captured) = serve_once(body, "200 OK").await;
    let config = SyncConfig {
        server_url,
        api_key: Some("jwt-abc".into()),
    };

    let result = sync_client::qris_charge_on_server(&config, "sale-7", 15000, Some("idem-1"))
        .await
        .expect("charge round-trip");
    assert_eq!(result.order_id, "QRIS-WIRE-1");
    assert_eq!(result.qr_string.as_deref(), Some("0002010201..."));
    assert_eq!(result.expires_in_secs, 300);

    let request = captured.lock().await.clone().unwrap();
    assert!(
        request.starts_with("POST /api/payment/midtrans/qris HTTP/1.1"),
        "wrong path: {request}"
    );
    assert!(
        request
            .to_ascii_lowercase()
            .contains("authorization: bearer jwt-abc"),
        "charge did not carry the sync bearer token: {request}"
    );
    assert!(
        request.contains("idempotency_key"),
        "body lost the key: {request}"
    );
}

#[tokio::test]
async fn qris_status_reads_braced_path_and_404_maps_to_server_error() {
    let body = r#"{"order_id":"QRIS-WIRE-2","status":"settlement","settled":true}"#;
    let (server_url, captured) = serve_once(body, "200 OK").await;
    let config = SyncConfig {
        server_url: server_url.clone(),
        api_key: Some("jwt-abc".into()),
    };

    let result = sync_client::qris_status_from_server(&config, "QRIS-WIRE-2")
        .await
        .expect("status round-trip");
    assert!(result.settled);
    let request = captured.lock().await.clone().unwrap();
    assert!(
        request.starts_with("GET /api/payment/midtrans/QRIS-WIRE-2/status HTTP/1.1"),
        "order id must ride in the path: {request}"
    );

    // Uniform-miss 404 from the cloud must surface as a typed Server error
    // (never an auth refresh loop — the caller cannot distinguish "not mine"
    // from "not there", by design).
    let (server_url, _cap) = serve_once(r#"no such order"#, "404 Not Found").await;
    let config = SyncConfig {
        server_url,
        api_key: None,
    };
    let err = sync_client::qris_status_from_server(&config, "gone")
        .await
        .expect_err("404 must not parse as success");
    match err {
        sync_client::SyncHttpError::Server { status: 404, .. } => {}
        other => panic!("expected typed 404, got {other:?}"),
    }
}

#[test]
fn charge_dto_is_camel_case_for_ipc() {
    let dto: QrisAutoChargeDto = sync_client::QrisChargeResult {
        order_id: "o-1".into(),
        qr_string: None,
        status: "qr_issued".into(),
        amount_minor: 2500,
        currency: "IDR".into(),
        sale_id: "s-1".into(),
        expires_in_secs: 300,
    }
    .into();
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["orderId"], "o-1");
    assert_eq!(json["amountMinor"], 2500);
    assert_eq!(json["expiresInSecs"], 300);
    assert!(json["qrString"].is_null());
}

#[test]
fn status_dto_is_camel_case_for_ipc() {
    let dto: QrisAutoStatusDto = sync_client::QrisStatusResult {
        order_id: "o-1".into(),
        status: "expire".into(),
        settled: false,
    }
    .into();
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["orderId"], "o-1");
    assert_eq!(json["status"], "expire");
    assert!(json["settled"] == false);
}

/// The charge amount travels from the UI to the gateway without being compared
/// to the sale it names: the UI passes `effectiveTotalInCartCurrency`, the cloud
/// handler validates only `amount_minor > 0` (`payment_api.rs:213`), and the QR
/// that gets issued is for whatever figure arrived. This pins the local
/// invariant — a charge settles the sale's own stored total, or it is refused
/// before any network call.
#[test]
fn a_charge_must_equal_the_sale_total() {
    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, user_id, created_at)
         VALUES ('sale-qris', 25000, 'IDR', 1, 'completed', 'user-1', '2025-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let store = Store::new(&conn);

    // Exact total: the only accepted amount.
    assert!(
        assert_charge_matches_the_sale(&store, "sale-qris", 25000).is_ok(),
        "the sale's own total must be accepted"
    );

    // A recomputed or stale figure must never become a live QR.
    for wrong in [20000, 30000, 0, -25000] {
        let err = assert_charge_matches_the_sale(&store, "sale-qris", wrong)
            .expect_err("a charge that is not the sale total must be refused");
        assert!(
            err.to_string().contains("does not match sale"),
            "amount {wrong} must be reported as a mismatch, got: {err}"
        );
    }

    // An unknown sale cannot be charged at all.
    let err = assert_charge_matches_the_sale(&store, "sale-missing", 25000)
        .expect_err("an unknown sale must be refused");
    assert!(err.to_string().contains("not found"), "got: {err}");
}

// ── low15: scoped charge/status authz, binding, expiry ──────────────

use crate::testing::TestBridge as Low15TestBridge;

fn low15_seed_sale(tb: &Low15TestBridge, sale_id: &str, total_minor: i64, currency: &str) {
    let conn = tb.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    db.execute(
        "INSERT INTO sales (id, total_minor, currency, line_count, status, user_id, created_at)
         VALUES (?1, ?2, ?3, 1, 'completed', 'cashier-1', '2026-01-01T00:00:00.000Z')",
        rusqlite::params![sale_id, total_minor, currency],
    )
    .unwrap();
}

fn low15_point_sync_at(tb: &Low15TestBridge, server_url: &str) {
    let conn = tb.db_manager().open_store("store-pin").unwrap();
    let db = conn.lock().unwrap();
    kasirmu_core::Settings::set_sync_enabled(&db, true).unwrap();
    kasirmu_core::Settings::set_sync_server_url(&db, server_url).unwrap();
    kasirmu_core::Settings::set_sync_api_key(&db, "low15-fixture").unwrap();
}

#[tokio::test]
async fn low15_charge_and_status_scoped_happy_path() {
    let tb = Low15TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SALES_PROCESS)
        .await;
    low15_seed_sale(&tb, "low15-sale-1", 42_000, "IDR");

    let body = r#"{"order_id":"QRIS-LOW15-1","qr_string":"000201010212","status":"qr_issued","amount_minor":42000,"currency":"IDR","sale_id":"low15-sale-1","expires_in_secs":180}"#;
    let (server_url, captured) = serve_once(body, "200 OK").await;
    low15_point_sync_at(&tb, &server_url);

    let dto = qris_auto_charge_scoped(
        &tb.ctx(),
        &token,
        "low15-sale-1",
        42_000,
        Some("low15-idem-1".into()),
    )
    .await
    .unwrap();
    assert_eq!(dto.order_id, "QRIS-LOW15-1");
    assert_eq!(dto.qr_string.as_deref(), Some("000201010212"));
    assert_eq!(dto.status, "qr_issued");
    assert_eq!(dto.amount_minor, 42_000);
    assert_eq!(dto.currency, "IDR");
    assert_eq!(dto.sale_id, "low15-sale-1");
    assert_eq!(dto.expires_in_secs, 180);
    let request = captured.lock().await.clone().unwrap();
    assert!(request.contains("low15-sale-1"), "{request}");
    assert!(request.contains("42000"), "{request}");
    assert!(request.contains("low15-idem-1"), "{request}");

    // Settlement poll against a fresh loopback endpoint.
    let body = r#"{"order_id":"QRIS-LOW15-1","status":"settlement","settled":true}"#;
    let (server_url, _captured) = serve_once(body, "200 OK").await;
    low15_point_sync_at(&tb, &server_url);
    let status = qris_auto_status_scoped(&tb.ctx(), &token, "QRIS-LOW15-1")
        .await
        .unwrap();
    assert_eq!(status.order_id, "QRIS-LOW15-1");
    assert_eq!(status.status, "settlement");
    assert!(status.settled);
}

#[tokio::test]
async fn low15_charge_scoped_refuses_before_network() {
    let tb = Low15TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SALES_PROCESS)
        .await;
    low15_seed_sale(&tb, "low15-sale-idr", 42_000, "IDR");
    low15_seed_sale(&tb, "low15-sale-usd", 42_000, "USD");

    // A live loopback endpoint stands ready: any charge that escapes the
    // local binding check would succeed against it and be captured.
    let body = r#"{"order_id":"QRIS-LOW15-X","qr_string":"000201","status":"qr_issued","amount_minor":1,"currency":"IDR","sale_id":"x","expires_in_secs":60}"#;
    let (server_url, captured) = serve_once(body, "200 OK").await;
    low15_point_sync_at(&tb, &server_url);
    let ctx = tb.ctx();

    // Amount mismatch: stale/recomputed UI total, zero, and negative.
    for wrong in [41_999, 42_001, 0, -42_000] {
        let err = qris_auto_charge_scoped(&ctx, &token, "low15-sale-idr", wrong, None)
            .await
            .expect_err("mismatched amount must be refused");
        assert!(
            matches!(&err, BridgeError::Invalid(msg) if msg.contains("does not match")),
            "amount {wrong}: got {err:?}"
        );
    }

    // Non-IDR sale cannot be charged over QRIS even at its exact total.
    let err = qris_auto_charge_scoped(&ctx, &token, "low15-sale-usd", 42_000, None)
        .await
        .expect_err("USD sale must be refused");
    assert!(
        matches!(&err, BridgeError::Invalid(msg) if msg.contains("only IDR")),
        "got {err:?}"
    );

    // Unknown sale cannot be charged at all.
    let err = qris_auto_charge_scoped(&ctx, &token, "low15-sale-missing", 42_000, None)
        .await
        .expect_err("missing sale must be refused");
    assert!(
        matches!(&err, BridgeError::Invalid(msg) if msg.contains("not found")),
        "got {err:?}"
    );

    assert!(
        captured.lock().await.is_none(),
        "no refused charge may reach the network"
    );
}

#[tokio::test]
async fn low15_qris_scoped_auth_and_unconfigured_refusals() {
    let tb = Low15TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SALES_PROCESS)
        .await;
    let view_token = tb
        .token_granting(kasirmu_core::permissions::SALES_VIEW)
        .await;
    low15_seed_sale(&tb, "low15-sale-2", 10_000, "IDR");
    let ctx = tb.ctx();

    // Unknown session refuses both entry points.
    assert!(matches!(
        qris_auto_charge_scoped(&ctx, "low15-no-such-session", "low15-sale-2", 10_000, None).await,
        Err(BridgeError::InvalidSession)
    ));
    assert!(matches!(
        qris_auto_status_scoped(&ctx, "low15-no-such-session", "QRIS-LOW15-2").await,
        Err(BridgeError::InvalidSession)
    ));

    // sales:view is not sales:process.
    let err = qris_auto_charge_scoped(&ctx, &view_token, "low15-sale-2", 10_000, None)
        .await
        .expect_err("sales:view must not charge");
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "got {err:?}"
    );
    let err = qris_auto_status_scoped(&ctx, &view_token, "QRIS-LOW15-2")
        .await
        .expect_err("sales:view must not poll status");
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "got {err:?}"
    );

    // Authorized but cloud sync unconfigured: a typed refusal naming the
    // missing setup, on both entry points, before any network attempt.
    let err = qris_auto_charge_scoped(&ctx, &token, "low15-sale-2", 10_000, None)
        .await
        .expect_err("unconfigured sync must refuse the charge");
    assert!(
        matches!(&err, BridgeError::Invalid(msg) if msg.contains("not configured")),
        "got {err:?}"
    );
    let err = qris_auto_status_scoped(&ctx, &token, "QRIS-LOW15-2")
        .await
        .expect_err("unconfigured sync must refuse the poll");
    assert!(
        matches!(&err, BridgeError::Invalid(msg) if msg.contains("not configured")),
        "got {err:?}"
    );
}

#[tokio::test]
async fn low15_status_scoped_expired_and_server_error() {
    let tb = Low15TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SALES_PROCESS)
        .await;

    // An expired QR is a definitive not-settled answer, not an error:
    // the cashier must be able to re-issue.
    let body = r#"{"order_id":"QRIS-LOW15-OLD","status":"expire","settled":false}"#;
    let (server_url, _captured) = serve_once(body, "200 OK").await;
    low15_point_sync_at(&tb, &server_url);
    let status = qris_auto_status_scoped(&tb.ctx(), &token, "QRIS-LOW15-OLD")
        .await
        .unwrap();
    assert_eq!(status.status, "expire");
    assert!(!status.settled);

    // A cloud 404 surfaces as an internal error carrying the status,
    // never as a fabricated settled/unsettled answer.
    let (server_url, _captured) = serve_once("no such order", "404 Not Found").await;
    low15_point_sync_at(&tb, &server_url);
    let err = qris_auto_status_scoped(&tb.ctx(), &token, "QRIS-LOW15-GONE")
        .await
        .expect_err("404 must surface as an error");
    assert!(
        matches!(&err, BridgeError::Internal(msg) if msg.contains("404")),
        "got {err:?}"
    );

    // A charge the cloud rejects likewise surfaces, with its status.
    low15_seed_sale(&tb, "low15-sale-3", 10_000, "IDR");
    let (server_url, _captured) = serve_once("gateway down", "502 Bad Gateway").await;
    low15_point_sync_at(&tb, &server_url);
    let err = qris_auto_charge_scoped(&tb.ctx(), &token, "low15-sale-3", 10_000, None)
        .await
        .expect_err("502 must surface as an error");
    assert!(
        matches!(&err, BridgeError::Internal(msg) if msg.contains("502")),
        "got {err:?}"
    );
}

// ── Slice 33d: qris fault doors ─────────────────────────────────────
//
// The low15 sweep pinned auth, binding and the cloud round-trip, but
// no fault ever reached `session_config`: a poisoned store lock, a
// broken settings table, an unopenable store, or a broken sales table
// on the pre-network binding check. Each must refuse typed — never as
// "not configured", never as a fabricated status, and never by
// letting the charge reach the network.

#[tokio::test]
async fn s33d_poisoned_store_lock_is_internal_for_charge_and_status() {
    let tb = Low15TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SALES_PROCESS)
        .await;
    low15_seed_sale(&tb, "s33d-sale-poison", 10_000, "IDR");
    let store_conn = tb.db_manager().open_store("store-pin").unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = store_conn.lock().unwrap();
        panic!("poison the store lock for the test");
    });
    assert!(poisoner.join().is_err(), "the poisoner must panic");

    let ctx = tb.ctx();
    let charge = qris_auto_charge_scoped(&ctx, &token, "s33d-sale-poison", 10_000, None).await;
    assert!(
        matches!(&charge, Err(BridgeError::Internal(msg)) if msg.contains("store db lock")),
        "charge with a poisoned store lock must refuse Internal: {charge:?}"
    );
    let status = qris_auto_status_scoped(&ctx, &token, "QRIS-S33D-POISON").await;
    assert!(
        matches!(&status, Err(BridgeError::Internal(msg)) if msg.contains("store db lock")),
        "status with a poisoned store lock must refuse Internal: {status:?}"
    );
}

#[tokio::test]
async fn s33d_broken_settings_table_is_core_not_unconfigured() {
    let tb = Low15TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SALES_PROCESS)
        .await;
    low15_seed_sale(&tb, "s33d-sale-settings", 10_000, "IDR");
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("DROP TABLE settings;").unwrap();
    }
    let ctx = tb.ctx();
    // A broken settings table is a store fault (Core), distinct from
    // the honest "cloud sync is not configured" Invalid a fresh store
    // returns: folding the two would send the cashier to Settings to
    // fix a database that cannot be read at all.
    let charge = qris_auto_charge_scoped(&ctx, &token, "s33d-sale-settings", 10_000, None).await;
    assert!(
        matches!(&charge, Err(BridgeError::Core { .. })),
        "broken settings must fault as Core on charge: {charge:?}"
    );
    let status = qris_auto_status_scoped(&ctx, &token, "QRIS-S33D-SETTINGS").await;
    assert!(
        matches!(&status, Err(BridgeError::Core { .. })),
        "broken settings must fault as Core on status: {status:?}"
    );
}

#[tokio::test]
async fn s33d_broken_sales_table_refuses_charge_before_network() {
    let tb = Low15TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SALES_PROCESS)
        .await;
    low15_seed_sale(&tb, "s33d-sale-broken", 10_000, "IDR");
    let body = r#"{"order_id":"QRIS-S33D-X","qr_string":"000201","status":"qr_issued","amount_minor":10000,"currency":"IDR","sale_id":"s33d-sale-broken","expires_in_secs":60}"#;
    let (server_url, captured) = serve_once(body, "200 OK").await;
    low15_point_sync_at(&tb, &server_url);
    {
        let conn = tb.db_manager().open_store("store-pin").unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE sales;")
            .unwrap();
    }
    let err = qris_auto_charge_scoped(&tb.ctx(), &token, "s33d-sale-broken", 10_000, None)
        .await
        .expect_err("a charge whose sale cannot be read must refuse");
    assert!(
        matches!(&err, BridgeError::Core { .. }),
        "broken sales table must fault as Core, not as a missing sale: {err:?}"
    );
    assert!(
        captured.lock().await.is_none(),
        "no charge may reach the network when the binding check cannot read the sale"
    );
}

#[tokio::test]
async fn s33d_unopenable_store_is_internal_for_charge_and_status() {
    use kasirmu_core::session::SessionContext;

    let tb = Low15TestBridge::new();
    let _token = tb
        .token_granting(kasirmu_core::permissions::SALES_PROCESS)
        .await;
    // Same authorized user/role, but the session names a store id the
    // manager refuses to open (path traversal): `session_config` must
    // surface that as Internal, not as unconfigured sync.
    tb.sessions().write().unwrap().insert(
        "s33d-escape".into(),
        SessionContext::new(
            "user-pin-sales:process".into(),
            "role-pin-sales:process".into(),
            "terminal-s33d".into(),
            "../s33d-escape".into(),
            "s33d-instance".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    let ctx = tb.ctx();
    let charge = qris_auto_charge_scoped(&ctx, "s33d-escape", "s33d-sale-x", 10_000, None).await;
    assert!(
        matches!(&charge, Err(BridgeError::Internal(msg)) if msg.contains("opening store db")),
        "unopenable store must refuse Internal on charge: {charge:?}"
    );
    let status = qris_auto_status_scoped(&ctx, "s33d-escape", "QRIS-S33D-ESCAPE").await;
    assert!(
        matches!(&status, Err(BridgeError::Internal(msg)) if msg.contains("opening store db")),
        "unopenable store must refuse Internal on status: {status:?}"
    );
}

// ── Slice 35b: one pre-network door, refusal precedence ─────────────

#[tokio::test]
async fn s35b_unconfigured_refusal_precedes_the_sale_binding_check() {
    // The charge's config read and sale binding now share one
    // open/lock. The refusal order must not move with that merge: an
    // unconfigured device answers "not configured" even when the
    // sale binding would also refuse, so the cashier is sent to
    // Settings → Cloud Sync first, not told their total is wrong.
    let tb = Low15TestBridge::new();
    let token = tb
        .token_granting(kasirmu_core::permissions::SALES_PROCESS)
        .await;
    low15_seed_sale(&tb, "s35b-sale", 10_000, "IDR");
    let ctx = tb.ctx();

    for (sale_id, amount) in [("s35b-sale", 9_999), ("s35b-sale-missing", 10_000)] {
        let err = qris_auto_charge_scoped(&ctx, &token, sale_id, amount, None)
            .await
            .expect_err("unconfigured sync must refuse the charge");
        assert!(
            matches!(&err, BridgeError::Invalid(msg) if msg.contains("not configured")),
            "sale {sale_id} amount {amount}: got {err:?}"
        );
    }
}
