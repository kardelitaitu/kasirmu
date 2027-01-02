use super::*;
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use std::sync::Arc;
use tokio::sync::Mutex;
use tower::ServiceExt;

use crate::DEFAULT_CORS_ORIGINS;
use crate::router;

/// Env var names as consts: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const OZ_TOPOLOGY_SIGNING_KEY_ENV: &str = "OZ_TOPOLOGY_SIGNING_KEY";
const KASIRMU_TOPOLOGY_SIGNING_KEY_ENV: &str = "KASIRMU_TOPOLOGY_SIGNING_KEY";

const TEST_SECRET: &str = "test-secret-key-32b-length-ok!";

fn test_app() -> (axum::Router, Arc<Mutex<rusqlite::Connection>>) {
    let conn = kasirmu_core::migrations::fresh_db();
    let db = Arc::new(Mutex::new(conn));
    let state = AppState {
        db: Arc::clone(&db),
        pg: None,
        admin_key: None,
        api_secret: TEST_SECRET.to_string(),
        allow_terminal_credentials: true,
        surface: crate::mount::MountSurface::Loopback,
        db_path: ":memory:".into(),
        port: 3099,
        cors_origins: DEFAULT_CORS_ORIGINS.iter().map(|s| s.to_string()).collect(),
        image_dir: std::path::PathBuf::from("./data/images"),
    };
    (router(state), db)
}

async fn body_json(resp: axum::response::Response) -> serde_json::Value {
    let bytes = resp
        .into_body()
        .collect()
        .await
        .expect("collect body")
        .to_bytes();
    serde_json::from_slice(&bytes).expect("parse JSON body")
}

fn authed_req(
    method: &str,
    uri: &str,
    tenant_id: Option<&str>,
    body: Option<&str>,
) -> Request<Body> {
    let token = crate::auth::create_token("test-user", Some(1), tenant_id, Some(TEST_SECRET))
        .unwrap()
        .token;
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("Authorization", format!("Bearer {token}"));
    if let Some(body) = body {
        builder = builder.header("Content-Type", "application/json");
        builder.body(Body::from(body.to_owned())).unwrap()
    } else {
        builder.body(Body::empty()).unwrap()
    }
}

/// Make one rollout-control setting unreadable while every other
/// settings row (including the token-revocation record auth consults)
/// stays readable: rename the table and put a view in its place that
/// serves the named key as a non-UTF8 blob, so the flag read errors
/// exactly as a broken table would, without auth failing first.
fn corrupt_rollout_setting(conn: &rusqlite::Connection, key: &str) {
    conn.execute_batch(&format!(
        "ALTER TABLE settings RENAME TO settings_real;
         CREATE VIEW settings AS
           SELECT key, value FROM settings_real WHERE key != '{key}'
           UNION ALL SELECT '{key}', x'ff';"
    ))
    .unwrap();
}

fn seed_tenant_plan(
    db: &rusqlite::Connection,
    tenant_id: &str,
    tier_key: &str,
    max_locations: i64,
) {
    let _ = db.execute(
        "INSERT INTO tenant_subscription (
            tenant_id, tier_key, status, max_locations, max_pos_instances,
            allowed_types_json, signature, signed_payload, api_key, updated_at
        ) VALUES (
            ?1, ?2, 'active', ?3, 10, '[]', 'BOOTSTRAP', '{}', '', ''
        ) ON CONFLICT(tenant_id) DO UPDATE SET
            tier_key = excluded.tier_key,
            max_locations = excluded.max_locations",
        params![tenant_id, tier_key, max_locations],
    );
}

fn sample_valid_graph(branch_id: &str) -> (Vec<Value>, Vec<Value>) {
    let nodes = vec![
        serde_json::json!({
            "id": "branch",
            "type": "branch-location",
            "name": "Downtown Branch",
            "store_profile_id": branch_id
        }),
        serde_json::json!({
            "id": "node-pos-1",
            "type": "workspace",
            "name": "Register 1",
            "metadata": {
                "typeKey": "store-pos"
            }
        }),
    ];
    let wires = vec![serde_json::json!({
        "id": "wire-1",
        "from_node_id": "branch",
        "to_node_id": "node-pos-1",
        "direction": "one-way",
        "from_port_id": "location-out",
        "to_port_id": "location-in",
        "relationship_type": "location"
    })];
    (nodes, wires)
}

// ── T11: Eligibility Gate (ADR-66 D2) ─────────────────────────────────

#[tokio::test]
async fn single_store_tenant_free_is_rejected_with_plan_gate_exceeded() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        seed_tenant_plan(&conn, "tenant-free", "free", 1);
    }

    let (nodes, wires) = sample_valid_graph("loc-main");
    let req_body = serde_json::json!({
        "branch_id": "loc-main",
        "nodes": nodes,
        "wires": wires
    })
    .to_string();

    let resp = app
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/plan",
            Some("tenant-free"),
            Some(&req_body),
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "plan_gate_exceeded");
}

#[tokio::test]
async fn single_store_tenant_plus_is_rejected_on_publish() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        seed_tenant_plan(&conn, "tenant-plus", "plus", 1);
    }

    let (nodes, wires) = sample_valid_graph("loc-main");
    let req_body = serde_json::json!({
        "branch_id": "loc-main",
        "nodes": nodes,
        "wires": wires
    })
    .to_string();

    let resp = app
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/publish",
            Some("tenant-plus"),
            Some(&req_body),
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "plan_gate_exceeded");
}

#[tokio::test]
async fn multi_store_tenant_pro_is_admitted() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        seed_tenant_plan(&conn, "tenant-pro", "pro", 2);
    }

    let (nodes, wires) = sample_valid_graph("loc-main");
    let req_body = serde_json::json!({
        "branch_id": "loc-main",
        "nodes": nodes,
        "wires": wires
    })
    .to_string();

    let resp = app
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/plan",
            Some("tenant-pro"),
            Some(&req_body),
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["valid"].as_bool(), Some(true));
    assert_eq!(json["branchId"], "loc-main");
    assert_eq!(json["summary"]["created"], 1);
}

// ── T4: Bad Revision Rejection ─────────────────────────────────────────

#[tokio::test]
async fn invalid_semantic_graph_is_rejected_with_bad_request() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        seed_tenant_plan(&conn, "tenant-pro", "pro", 2);
    }

    // Invalid: workspace marked semantic but missing branch location
    let nodes = vec![serde_json::json!({
        "id": "node-orphan-1",
        "type": "workspace",
        "name": "Orphan Register",
        "store_profile_id": "loc-main",
        "metadata": { "typeKey": "store-pos" }
    })];
    let wires: Vec<Value> = vec![];

    let req_body = serde_json::json!({
        "branch_id": "loc-main",
        "nodes": nodes,
        "wires": wires
    })
    .to_string();

    let resp = app
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/plan",
            Some("tenant-pro"),
            Some(&req_body),
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "invalid_topology");
}

// ── T9: Location Containment ──────────────────────────────────────────

#[tokio::test]
async fn branch_profile_mismatch_is_rejected() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        seed_tenant_plan(&conn, "tenant-pro", "pro", 2);
    }

    let (nodes, wires) = sample_valid_graph("loc-branch-alpha");
    // Caller requests "loc-branch-beta" while graph declares "loc-branch-alpha"
    let req_body = serde_json::json!({
        "branch_id": "loc-branch-beta",
        "nodes": nodes,
        "wires": wires
    })
    .to_string();

    let resp = app
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/plan",
            Some("tenant-pro"),
            Some(&req_body),
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "branch_mismatch");
}

// ── T8: Branch Concurrency & Monotonicity ─────────────────────────────

#[tokio::test]
async fn optimistic_concurrency_conflict_returns_409() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        seed_tenant_plan(&conn, "tenant-pro", "pro", 2);
    }

    let (nodes, wires) = sample_valid_graph("loc-main");
    let req_body = serde_json::json!({
        "branch_id": "loc-main",
        "nodes": nodes,
        "wires": wires,
        "change_note": "Initial publish"
    })
    .to_string();

    // 1. First publish succeeds (revision 1)
    let resp1 = app
        .clone()
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/publish",
            Some("tenant-pro"),
            Some(&req_body),
        ))
        .await
        .unwrap();
    assert_eq!(resp1.status(), StatusCode::CREATED);
    let json1 = body_json(resp1).await;
    assert_eq!(json1["revision"], 1);

    // 2. Second publish presenting base_revision: 0 (or None when revision 1 exists)
    let stale_body = serde_json::json!({
        "branch_id": "loc-main",
        "nodes": nodes,
        "wires": wires,
        "base_revision": 0,
        "change_note": "Stale concurrent publish"
    })
    .to_string();

    let resp2 = app
        .clone()
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/publish",
            Some("tenant-pro"),
            Some(&stale_body),
        ))
        .await
        .unwrap();

    assert_eq!(resp2.status(), StatusCode::CONFLICT);
    let json2 = body_json(resp2).await;
    assert_eq!(json2["error"], "topology_revision_conflict");
    assert_eq!(json2["current_revision"], 1);
    assert_eq!(json2["expected_base"], 0);

    // 3. Publishing with base_revision: 1 succeeds (advances to revision 2)
    let correct_body = serde_json::json!({
        "branch_id": "loc-main",
        "nodes": nodes,
        "wires": wires,
        "base_revision": 1,
        "change_note": "Follow-up publish"
    })
    .to_string();

    let resp3 = app
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/publish",
            Some("tenant-pro"),
            Some(&correct_body),
        ))
        .await
        .unwrap();

    assert_eq!(resp3.status(), StatusCode::CREATED);
    let json3 = body_json(resp3).await;
    assert_eq!(json3["revision"], 2);
    assert_eq!(json3["baseRevision"], 1);
}

// ── T1: Cross-Tenant Isolation ────────────────────────────────────────

#[tokio::test]
async fn replication_pull_strictly_isolates_by_tenant() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        seed_tenant_plan(&conn, "tenant-alpha", "pro", 2);
        seed_tenant_plan(&conn, "tenant-beta", "pro", 2);
    }

    let (nodes, wires) = sample_valid_graph("shared-branch-name");
    let req_body = serde_json::json!({
        "branch_id": "shared-branch-name",
        "nodes": nodes,
        "wires": wires
    })
    .to_string();

    // Tenant Alpha publishes
    let resp_pub = app
        .clone()
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/publish",
            Some("tenant-alpha"),
            Some(&req_body),
        ))
        .await
        .unwrap();
    assert_eq!(resp_pub.status(), StatusCode::CREATED);

    // Tenant Beta pulls for "shared-branch-name" -> MUST receive 0 revisions
    let resp_beta = app
        .clone()
        .oneshot(authed_req(
            "GET",
            "/api/v1/topology/revisions/pull?branch_id=shared-branch-name",
            Some("tenant-beta"),
            None,
        ))
        .await
        .unwrap();

    assert_eq!(resp_beta.status(), StatusCode::OK);
    let json_beta = body_json(resp_beta).await;
    assert_eq!(json_beta["tenantId"], "tenant-beta");
    assert_eq!(json_beta["revisions"].as_array().unwrap().len(), 0);

    // Tenant Alpha pulls -> receives 1 revision
    let resp_alpha = app
        .oneshot(authed_req(
            "GET",
            "/api/v1/topology/revisions/pull?branch_id=shared-branch-name",
            Some("tenant-alpha"),
            None,
        ))
        .await
        .unwrap();

    assert_eq!(resp_alpha.status(), StatusCode::OK);
    let json_alpha = body_json(resp_alpha).await;
    assert_eq!(json_alpha["tenantId"], "tenant-alpha");
    let alpha_revs = json_alpha["revisions"].as_array().unwrap();
    assert_eq!(alpha_revs.len(), 1);
    assert_eq!(alpha_revs[0]["revision"], 1);
    assert!(alpha_revs[0]["signature"].is_string());
}

// ── Cryptographic Signing & Audit Verification ────────────────────────

#[tokio::test]
async fn publish_signs_payload_and_writes_audit_trail() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        seed_tenant_plan(&conn, "tenant-signed", "enterprise", 100);
    }

    let (nodes, wires) = sample_valid_graph("branch-hq");
    let req_body = serde_json::json!({
        "branch_id": "branch-hq",
        "org_id": "org-global",
        "nodes": nodes,
        "wires": wires,
        "change_note": "Signed revision check"
    })
    .to_string();

    let resp = app
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/publish",
            Some("tenant-signed"),
            Some(&req_body),
        ))
        .await
        .unwrap();

    assert_eq!(resp.status(), StatusCode::CREATED);
    let json = body_json(resp).await;
    let signature = json["signature"].as_str().unwrap();
    let key_id = json["keyId"].as_str().unwrap();
    assert_ne!(signature, "");
    assert_ne!(key_id, "");

    // Verify database row and audit log
    let conn = db.lock().await;
    let diagram: String = conn
        .query_row(
            "SELECT diagram FROM topology_revisions WHERE branch_id = 'branch-hq' AND revision = 1",
            [],
            |r| r.get(0),
        )
        .unwrap();

    let (_, signing_key) = resolved_topology_signing_key("test-secret-key-32b-length-ok!");
    let canonical = canonical_topology_revision_payload(
        "tenant-signed",
        "org-global",
        "branch-hq",
        1,
        None,
        &diagram,
    );
    assert!(verify_topology_revision_signature(
        &signing_key,
        &canonical,
        signature
    ));

    // Audit log check (ADR-66 D5)
    let audit_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM audit_log WHERE action = 'topology.publish' AND target_id = 'branch-hq'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(audit_count, 1, "audit_log must record published revision");
}

#[tokio::test]
async fn publish_fails_closed_when_the_audit_log_table_is_absent() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        seed_tenant_plan(&conn, "tenant-no-audit", "enterprise", 100);
        // `kasirmu-local-api` mounts this same router over the merchant's own
        // SQLite DB (see routes/products.rs), so a schema that predates
        // `audit_log` is reachable on a real hub rather than only in theory.
        conn.execute("DROP TABLE audit_log", []).unwrap();
    }

    let (nodes, wires) = sample_valid_graph("branch-no-audit");
    let req_body = serde_json::json!({
        "branch_id": "branch-no-audit",
        "org_id": "org-global",
        "nodes": nodes,
        "wires": wires,
        "change_note": "Revision whose audit record cannot be written"
    })
    .to_string();

    let resp = app
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/publish",
            Some("tenant-no-audit"),
            Some(&req_body),
        ))
        .await
        .unwrap();

    assert_eq!(
        resp.status(),
        StatusCode::INTERNAL_SERVER_ERROR,
        "an unaudited topology revision must not be reported as published"
    );

    let conn = db.lock().await;
    let revs: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM topology_revisions WHERE branch_id = 'branch-no-audit'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        revs, 0,
        "no revision row may survive without its audit record — the two share one transaction"
    );
}

/// TOPOLOGY-AUDIT-02: the publish's audit row must be INSIDE the audit hash
/// chain (migration `20261019_audit_chain_hash.sql` added `previous_hash` /
/// `hash` to `audit_log`), not a grandfathered empty-hash row beside it.
///
/// `Store::verify_audit_chain` walks `audit_log` with `WHERE hash != ''`, so a
/// row written with only the eight legacy columns is SKIPPED by the walk: it
/// can be deleted or edited out of band and the chain still reports valid.
/// Topology revision publishing is the one action ADR-66 D5 Addition 1
/// singles out as needing an immutable record, so its row is exactly the row
/// that must not be the one the chain cannot see.
#[tokio::test]
async fn publish_audit_row_joins_the_hash_chain() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        seed_tenant_plan(&conn, "tenant-chained", "enterprise", 100);
        // A live chain the publish row has to join. `log_audit_in_tx` is an
        // associated function precisely so this can be seeded from a bare
        // connection handle in the test harness.
        let mut entry = kasirmu_core::AuditEntry::new(
            "user-1",
            "sale.create",
            Some("sale"),
            Some("sale-1"),
            Some("{}"),
            "success",
        );
        entry.created_at = "2000-01-01T00:00:00.000Z".to_string();
        Store::new(&conn).log_audit(&entry).unwrap();
    }

    let (nodes, wires) = sample_valid_graph("branch-chained");
    let req_body = serde_json::json!({
        "branch_id": "branch-chained",
        "org_id": "org-global",
        "nodes": nodes,
        "wires": wires,
        "change_note": "Chained audit record check"
    })
    .to_string();

    let resp = app
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/publish",
            Some("tenant-chained"),
            Some(&req_body),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    let conn = db.lock().await;
    let store = Store::new(&conn);
    let chain = store.verify_audit_chain().unwrap();
    assert!(
        chain.is_valid,
        "a legitimate publish must not break the chain"
    );
    assert_eq!(
        chain.total_checked, 2,
        "both the seeded entry and the topology.publish row are inside the chain"
    );

    let (previous_hash, hash): (Option<String>, String) = conn
        .query_row(
            "SELECT previous_hash, hash FROM audit_log WHERE action = 'topology.publish'",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert!(
        !hash.is_empty(),
        "a publish row with an empty hash is invisible to verify_audit_chain"
    );
    let head: Option<String> = conn
        .query_row(
            "SELECT hash FROM audit_log WHERE hash != '' AND action != 'topology.publish'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        previous_hash.as_deref(),
        head.as_deref(),
        "the publish row chains onto the preceding entry, it does not restart the chain"
    );
}

#[tokio::test]
async fn kill_switch_disables_web_authoring_plan_and_publish() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        seed_tenant_plan(&conn, "tenant-kill-switch", "pro", 2);
        // Activate kill switch in settings
        conn.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES ('topology:kill_switch', '1')",
            [],
        )
        .unwrap();
    }

    let plan_req = authed_req(
        "POST",
        "/api/v1/topology/plan",
        Some("tenant-kill-switch"),
        Some(
            &serde_json::json!({
                "branch_id": "branch-1",
                "nodes": [],
                "wires": [],
            })
            .to_string(),
        ),
    );
    let plan_resp = app.clone().oneshot(plan_req).await.unwrap();
    assert_eq!(plan_resp.status(), StatusCode::SERVICE_UNAVAILABLE);

    let pub_req = authed_req(
        "POST",
        "/api/v1/topology/publish",
        Some("tenant-kill-switch"),
        Some(
            &serde_json::json!({
                "branch_id": "branch-1",
                "nodes": [],
                "wires": [],
            })
            .to_string(),
        ),
    );
    let pub_resp = app.oneshot(pub_req).await.unwrap();
    assert_eq!(pub_resp.status(), StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn shadow_mode_withholds_revisions_from_terminal_pull() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        seed_tenant_plan(&conn, "tenant-shadow", "pro", 2);
    }

    // Publish revision 1
    let (nodes, wires) = sample_valid_graph("branch-shadow");
    let pub_req = authed_req(
        "POST",
        "/api/v1/topology/publish",
        Some("tenant-shadow"),
        Some(
            &serde_json::json!({
                "branch_id": "branch-shadow",
                "nodes": nodes,
                "wires": wires,
            })
            .to_string(),
        ),
    );
    let pub_resp = app.clone().oneshot(pub_req).await.unwrap();
    assert_eq!(pub_resp.status(), StatusCode::CREATED);

    // Normal pull sees the revision
    let pull_req1 = authed_req(
        "GET",
        "/api/v1/topology/revisions/pull?branch_id=branch-shadow&since_revision=0",
        Some("tenant-shadow"),
        None,
    );
    let pull_resp1 = app.clone().oneshot(pull_req1).await.unwrap();
    assert_eq!(pull_resp1.status(), StatusCode::OK);
    let pull_json1 = body_json(pull_resp1).await;
    assert_eq!(pull_json1["revisions"].as_array().unwrap().len(), 1);

    // Activate shadow mode in settings
    {
        let conn = db.lock().await;
        conn.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES ('topology:shadow_mode', '1')",
            [],
        )
        .unwrap();
    }

    let pull_req2 = authed_req(
        "GET",
        "/api/v1/topology/revisions/pull?branch_id=branch-shadow&since_revision=0",
        Some("tenant-shadow"),
        None,
    );
    let pull_resp2 = app.oneshot(pull_req2).await.unwrap();
    assert_eq!(pull_resp2.status(), StatusCode::OK);
    let pull_json2 = body_json(pull_resp2).await;
    assert_eq!(pull_json2["revisions"].as_array().unwrap().len(), 0);
}

/// A settings table that cannot be read must NOT be read as "kill switch off".
///
/// The kill switch is the emergency brake for centralized web authoring. Both
/// helpers fell back to the environment variable on ANY error from the settings
/// read (`unwrap_or_else(|_| env …)`), so a missing or broken `settings` table
/// silently disabled the brake: `plan` computed a diff and `publish` appended a
/// signed revision while an operator believed the switch was working.
#[tokio::test]
async fn kill_switch_read_failure_blocks_plan_and_publish_instead_of_failing_open() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        seed_tenant_plan(&conn, "tenant-kill-read-fail", "pro", 2);
        corrupt_rollout_setting(&conn, "topology:kill_switch");
    }

    let plan_req = authed_req(
        "POST",
        "/api/v1/topology/plan",
        Some("tenant-kill-read-fail"),
        Some(&serde_json::json!({"branch_id": "branch-1", "nodes": [], "wires": []}).to_string()),
    );
    let plan_resp = app.clone().oneshot(plan_req).await.unwrap();
    assert_eq!(
        plan_resp.status(),
        StatusCode::INTERNAL_SERVER_ERROR,
        "an unreadable kill switch must refuse the plan, not run it"
    );
    let plan_json = body_json(plan_resp).await;
    assert_eq!(plan_json["error"], "rollout_control_check_failed");

    let (nodes, wires) = sample_valid_graph("branch-kill-read-fail");
    let pub_req = authed_req(
        "POST",
        "/api/v1/topology/publish",
        Some("tenant-kill-read-fail"),
        Some(
            &serde_json::json!({
                "branch_id": "branch-kill-read-fail",
                "nodes": nodes,
                "wires": wires,
            })
            .to_string(),
        ),
    );
    let pub_resp = app.oneshot(pub_req).await.unwrap();
    assert_eq!(
        pub_resp.status(),
        StatusCode::INTERNAL_SERVER_ERROR,
        "an unreadable kill switch must refuse the publish, not run it"
    );
    let pub_json = body_json(pub_resp).await;
    assert_eq!(pub_json["error"], "rollout_control_check_failed");

    let conn = db.lock().await;
    let revs: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM topology_revisions WHERE branch_id = 'branch-kill-read-fail'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        revs, 0,
        "no revision may be published while the kill switch is unreadable"
    );
}

/// An unreadable shadow-mode setting must NOT be read as "shadow mode off".
///
/// Shadow mode's contract is that terminals do not apply revisions while it is
/// on. The helper treated a settings read failure as "off" (falling through to
/// the env default), so a broken `settings` table handed terminals the revision
/// list an operator had meant to withhold.
#[tokio::test]
async fn shadow_mode_read_failure_refuses_pull_instead_of_returning_revisions() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        seed_tenant_plan(&conn, "tenant-shadow-read-fail", "pro", 2);
    }

    let (nodes, wires) = sample_valid_graph("branch-shadow-read-fail");
    let pub_req = authed_req(
        "POST",
        "/api/v1/topology/publish",
        Some("tenant-shadow-read-fail"),
        Some(
            &serde_json::json!({
                "branch_id": "branch-shadow-read-fail",
                "nodes": nodes,
                "wires": wires,
            })
            .to_string(),
        ),
    );
    let pub_resp = app.clone().oneshot(pub_req).await.unwrap();
    assert_eq!(pub_resp.status(), StatusCode::CREATED);

    {
        let conn = db.lock().await;
        corrupt_rollout_setting(&conn, "topology:shadow_mode");
    }

    let pull_req = authed_req(
        "GET",
        "/api/v1/topology/revisions/pull?branch_id=branch-shadow-read-fail&since_revision=0",
        Some("tenant-shadow-read-fail"),
        None,
    );
    let pull_resp = app.oneshot(pull_req).await.unwrap();
    assert_eq!(
        pull_resp.status(),
        StatusCode::INTERNAL_SERVER_ERROR,
        "an unreadable shadow-mode switch must refuse the pull, not hand terminals revisions"
    );
    let pull_json = body_json(pull_resp).await;
    assert_eq!(pull_json["error"], "rollout_control_check_failed");
    assert!(
        pull_json["revisions"].is_null(),
        "no revision list may be returned when shadow mode could not be read"
    );
}

/// A row that cannot be decoded must fail the whole pull — never be silently
/// dropped. The terminal advances its watermark from what it receives; a
/// dropped revision behind that watermark is never fetched again.
#[tokio::test]
async fn pull_fails_closed_when_a_revision_row_cannot_be_decoded() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        seed_tenant_plan(&conn, "tenant-pull-decode-fail", "pro", 2);
    }

    let (nodes, wires) = sample_valid_graph("branch-pull-decode-fail");
    let pub_req = authed_req(
        "POST",
        "/api/v1/topology/publish",
        Some("tenant-pull-decode-fail"),
        Some(
            &serde_json::json!({
                "branch_id": "branch-pull-decode-fail",
                "nodes": nodes,
                "wires": wires,
            })
            .to_string(),
        ),
    );
    let pub_resp = app.clone().oneshot(pub_req).await.unwrap();
    assert_eq!(pub_resp.status(), StatusCode::CREATED);

    {
        let conn = db.lock().await;
        conn.execute(
            "UPDATE topology_revisions SET contract_schema_version = 'not-a-number' \
             WHERE branch_id = 'branch-pull-decode-fail'",
            [],
        )
        .unwrap();
    }

    let pull_resp = app
        .oneshot(authed_req(
            "GET",
            "/api/v1/topology/revisions/pull?branch_id=branch-pull-decode-fail&since_revision=0",
            Some("tenant-pull-decode-fail"),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(
        pull_resp.status(),
        StatusCode::INTERNAL_SERVER_ERROR,
        "an undecodable revision row must refuse the pull, not drop one revision"
    );
    let pull_json = body_json(pull_resp).await;
    assert_eq!(pull_json["error"], "database_error");
    assert!(
        pull_json["revisions"].is_null(),
        "no partial revision list may be returned"
    );
}

// ── Lane C gap closure: diff / eligibility / signing / error arms ────

fn workspace_node(id: &str, name: &str, type_key: &str, purpose: &str) -> Value {
    serde_json::json!({
        "id": id,
        "type": "workspace",
        "name": name,
        "metadata": { "typeKey": type_key, "purposeKey": purpose }
    })
}

#[test]
fn diff_counts_create_update_archive_and_type_change() {
    let previous = vec![
        workspace_node("keep", "Register 1", "store-pos", "general"),
        workspace_node("rename", "Old Name", "store-pos", "general"),
        workspace_node("repurpose", "Kitchen", "kds", "general"),
        workspace_node("retype", "Counter", "store-pos", "general"),
        workspace_node("gone", "Closed", "store-pos", "general"),
        // Non-workspace nodes never enter the workspace diff.
        serde_json::json!({"id": "branch", "type": "branch-location", "name": "HQ"}),
    ];
    let desired = vec![
        workspace_node("keep", "Register 1", "store-pos", "general"),
        workspace_node("rename", "New Name", "store-pos", "general"),
        workspace_node("repurpose", "Kitchen", "kds", "kitchen-display"),
        workspace_node("retype", "Counter", "kds", "general"),
        workspace_node("fresh", "Register 2", "store-pos", "general"),
        serde_json::json!({"id": "branch", "type": "branch-location", "name": "HQ"}),
    ];
    let summary = compute_topology_plan_diff(&previous, &desired);
    // fresh is the only plain create; retype is counted once as a type
    // change, not again as create+archive.
    assert_eq!(summary.created, 1);
    assert_eq!(summary.updated, 2, "rename + repurpose");
    assert_eq!(summary.archived, 1, "gone only");
    assert_eq!(summary.type_changed, 1);
}

#[test]
fn diff_defaults_missing_metadata_and_ignores_idless_workspaces() {
    let bare = vec![serde_json::json!({"id": "w1", "type": "workspace"})];
    // Same id, explicit defaults equal to the implicit ones: no diff.
    let explicit = vec![workspace_node("w1", "", "store-pos", "general")];
    assert_eq!(
        compute_topology_plan_diff(&bare, &explicit),
        TopologyDiffSummary::default()
    );
    // A workspace without an id cannot be tracked and is ignored, as is
    // a node without a type.
    let idless = vec![
        serde_json::json!({"type": "workspace", "name": "No id"}),
        serde_json::json!({"id": "w2", "name": "No type"}),
    ];
    assert_eq!(
        compute_topology_plan_diff(&[], &idless),
        TopologyDiffSummary::default()
    );
    assert_eq!(
        compute_topology_plan_diff(&idless, &[]),
        TopologyDiffSummary::default()
    );
}

#[test]
fn eligibility_tier_and_location_matrix() {
    let conn = kasirmu_core::migrations::fresh_db();
    // No subscription row and no tenant_plan row: fail closed.
    assert!(!check_tenant_multi_store_eligibility(&conn, "ghost").unwrap());
    for (tenant, tier, max_locations, eligible) in [
        ("t-free", "free", Some(5), false),
        ("t-plus", "plus", Some(5), false),
        ("t-standard", "standard", Some(5), false),
        ("t-trial", "TRIAL", Some(5), false),
        ("t-one-time", "one_time", Some(5), false),
        ("t-pro-capped", "pro", Some(1), false),
        ("t-pro", "pro", Some(2), true),
        ("t-pro-uncapped", "Pro", Some(99), true),
        ("t-premium", "premium", Some(99), true),
        ("t-bundle-capped", "bundle", Some(1), false),
        ("t-bundle", "bundle", Some(3), true),
    ] {
        match max_locations {
            Some(max) => seed_tenant_plan(&conn, tenant, tier, max),
            None => {
                conn.execute(
                    "INSERT INTO tenant_subscription (
                        tenant_id, tier_key, status, max_locations, max_pos_instances,
                        allowed_types_json, signature, signed_payload, api_key, updated_at
                    ) VALUES (?1, ?2, 'active', NULL, 10, '[]', 'BOOTSTRAP', '{}', '', '')",
                    params![tenant, tier],
                )
                .unwrap();
            }
        }
        assert_eq!(
            check_tenant_multi_store_eligibility(&conn, tenant).unwrap(),
            eligible,
            "{tier} max_locations={max_locations:?}"
        );
    }
}

#[test]
fn eligibility_falls_back_to_tenant_plan_without_subscription() {
    let conn = kasirmu_core::migrations::fresh_db();
    Store::new(&conn)
        .set_tenant_plan("t-plan-pro", kasirmu_core::TenantPlan::Pro)
        .unwrap();
    Store::new(&conn)
        .set_tenant_plan("t-plan-free", kasirmu_core::TenantPlan::Free)
        .unwrap();
    assert!(check_tenant_multi_store_eligibility(&conn, "t-plan-pro").unwrap());
    assert!(!check_tenant_multi_store_eligibility(&conn, "t-plan-free").unwrap());
}

#[test]
fn signing_roundtrip_and_refusals() {
    let payload = canonical_topology_revision_payload("ten", "org", "br", 3, Some(2), "{}");
    let payload_no_base = canonical_topology_revision_payload("ten", "org", "br", 1, None, "{}");
    assert!(payload.starts_with("ten:org:br:3:2:"));
    assert!(payload_no_base.starts_with("ten:org:br:1:none:"));
    assert_ne!(payload, payload_no_base);

    let sig = sign_topology_revision_payload(b"key-a", &payload);
    assert!(verify_topology_revision_signature(b"key-a", &payload, &sig));
    assert!(
        !verify_topology_revision_signature(b"key-b", &payload, &sig),
        "wrong key must not verify"
    );
    assert!(
        !verify_topology_revision_signature(b"key-a", &payload_no_base, &sig),
        "signature is bound to the canonical payload"
    );
    assert!(!verify_topology_revision_signature(
        b"key-a", &payload, "not-hex"
    ));
    assert!(!verify_topology_revision_signature(b"key-a", &payload, ""));
    // Empty key still signs/verifies (HMAC accepts any length) but a
    // signature made with it must not verify under a real key.
    let empty_sig = sign_topology_revision_payload(b"", &payload);
    assert!(verify_topology_revision_signature(
        b"", &payload, &empty_sig
    ));
    assert!(!verify_topology_revision_signature(
        b"key-a", &payload, &empty_sig
    ));
}

#[test]
fn resolved_signing_key_falls_back_to_api_secret_then_dev_key() {
    // Env overrides are process-global; only assert the fallback shape
    // when neither override is set in this environment.
    if std::env::var(OZ_TOPOLOGY_SIGNING_KEY_ENV).is_err()
        && std::env::var(KASIRMU_TOPOLOGY_SIGNING_KEY_ENV).is_err()
    {
        let (key_id, key) = resolved_topology_signing_key("api-secret-value");
        assert_ne!(key_id, "");
        assert_eq!(key, b"api-secret-value");
        let (_, dev_key) = resolved_topology_signing_key("");
        assert!(!dev_key.is_empty(), "dev fallback key is never empty");
        assert_ne!(dev_key, b"api-secret-value");
    }
}

#[tokio::test]
async fn topology_routes_require_auth() {
    let (app, _db) = test_app();
    for (method, uri, body) in [
        ("POST", "/api/v1/topology/plan", Some("{}")),
        ("POST", "/api/v1/topology/publish", Some("{}")),
        ("GET", "/api/v1/topology/revisions/pull?branch_id=b1", None),
    ] {
        let mut builder = Request::builder().method(method).uri(uri);
        if body.is_some() {
            builder = builder.header("Content-Type", "application/json");
        }
        let resp = app
            .clone()
            .oneshot(builder.body(Body::from(body.unwrap_or(""))).unwrap())
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::UNAUTHORIZED, "{method} {uri}");
    }
}

#[tokio::test]
async fn plan_diff_against_published_revision_and_base_revision_echo() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        seed_tenant_plan(&conn, "tenant-diff", "pro", 2);
    }
    let (nodes, wires) = sample_valid_graph("loc-diff");
    let publish = serde_json::json!({
        "branch_id": "loc-diff", "nodes": nodes, "wires": wires
    })
    .to_string();
    let resp = app
        .clone()
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/publish",
            Some("tenant-diff"),
            Some(&publish),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    // Plan the identical graph: nothing to create/update/archive.
    let resp = app
        .clone()
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/plan",
            Some("tenant-diff"),
            Some(&publish),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["summary"]["created"], 0);
    assert_eq!(json["summary"]["updated"], 0);
    assert_eq!(json["summary"]["archived"], 0);
    assert!(json["contractSchemaVersion"].as_u64().unwrap() >= 1);

    // Plan with a renamed workspace + base_revision: one update, and the
    // caller's base_revision is echoed for the preview.
    let (mut nodes2, wires2) = sample_valid_graph("loc-diff");
    nodes2[1]["name"] = serde_json::json!("Register One");
    let plan = serde_json::json!({
        "branch_id": "loc-diff", "nodes": nodes2, "wires": wires2, "base_revision": 1
    })
    .to_string();
    let resp = app
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/plan",
            Some("tenant-diff"),
            Some(&plan),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let json = body_json(resp).await;
    assert_eq!(json["summary"]["updated"], 1);
    assert_eq!(json["baseRevision"], 1);
}

#[tokio::test]
async fn publish_refuses_branch_mismatch_invalid_graph_and_blank_step_up_pin() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        seed_tenant_plan(&conn, "tenant-refuse", "pro", 2);
    }
    // Branch mismatch on publish (plan already pins this refusal).
    let (nodes, wires) = sample_valid_graph("loc-alpha");
    let body = serde_json::json!({
        "branch_id": "loc-beta", "nodes": nodes, "wires": wires
    })
    .to_string();
    let resp = app
        .clone()
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/publish",
            Some("tenant-refuse"),
            Some(&body),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    assert_eq!(body_json(resp).await["error"], "branch_mismatch");

    // Invalid semantic graph on publish.
    let body = serde_json::json!({
        "branch_id": "loc-main",
        "nodes": [{
            "id": "orphan", "type": "workspace", "name": "Orphan",
            "store_profile_id": "loc-main", "metadata": {"typeKey": "store-pos"}
        }],
        "wires": []
    })
    .to_string();
    let resp = app
        .clone()
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/publish",
            Some("tenant-refuse"),
            Some(&body),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    assert_eq!(body_json(resp).await["error"], "invalid_topology");

    // Blank step-up PIN in the body, and blank via header.
    let (nodes, wires) = sample_valid_graph("loc-main");
    let body = serde_json::json!({
        "branch_id": "loc-main", "nodes": nodes, "wires": wires, "step_up_pin": "   "
    })
    .to_string();
    let resp = app
        .clone()
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/publish",
            Some("tenant-refuse"),
            Some(&body),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(body_json(resp).await["error"], "invalid_step_up_pin");

    let body = serde_json::json!({
        "branch_id": "loc-main", "nodes": nodes, "wires": wires
    })
    .to_string();
    let token = crate::auth::create_token(
        "test-user",
        Some(1),
        Some("tenant-refuse"),
        Some(TEST_SECRET),
    )
    .unwrap()
    .token;
    let req = Request::builder()
        .method("POST")
        .uri("/api/v1/topology/publish")
        .header("Authorization", format!("Bearer {token}"))
        .header("Content-Type", "application/json")
        .header("X-Step-Up-PIN", " ")
        .body(Body::from(body))
        .unwrap();
    let resp = app.clone().oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(body_json(resp).await["error"], "invalid_step_up_pin");

    // Nothing was published by any refusal above.
    let conn = db.lock().await;
    let revs: i64 = conn
        .query_row("SELECT COUNT(*) FROM topology_revisions", [], |r| r.get(0))
        .unwrap();
    assert_eq!(revs, 0);
}

#[tokio::test]
async fn publish_with_supplied_envelope_stores_it_verbatim() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        seed_tenant_plan(&conn, "tenant-envelope", "pro", 2);
    }
    let (nodes, wires) = sample_valid_graph("loc-env");
    let envelope = serde_json::json!({
        "schema_version": 1, "revision": 1, "nodes": nodes, "wires": wires,
        "rendered": "pre-rendered-by-author"
    });
    let body = serde_json::json!({
        "branch_id": "loc-env", "nodes": nodes, "wires": wires,
        "envelope": envelope, "change_note": "with envelope", "step_up_pin": "1234"
    })
    .to_string();
    let resp = app
        .clone()
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/publish",
            Some("tenant-envelope"),
            Some(&body),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let json = body_json(resp).await;
    assert_eq!(json["changeNote"], "with envelope");
    assert_eq!(json["publishedBy"], "test-user");
    assert!(json["id"].as_str().unwrap().starts_with("rev-"));

    let resp = app
        .oneshot(authed_req(
            "GET",
            "/api/v1/topology/revisions/pull?branch_id=loc-env",
            Some("tenant-envelope"),
            None,
        ))
        .await
        .unwrap();
    let json = body_json(resp).await;
    let diagram: Value =
        serde_json::from_str(json["revisions"][0]["diagram"].as_str().unwrap()).unwrap();
    assert_eq!(diagram["rendered"], "pre-rendered-by-author");
    assert_eq!(json["revisions"][0]["changeNote"], "with envelope");
    assert_eq!(json["revisions"][0]["pinned"].as_bool(), Some(false));
}

#[tokio::test]
async fn pull_watermark_limit_clamp_and_empty_signature_mapping() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        seed_tenant_plan(&conn, "tenant-pull", "pro", 2);
    }
    let (nodes, wires) = sample_valid_graph("loc-pull");
    for base in [None, Some(1), Some(2)] {
        let body = serde_json::json!({
            "branch_id": "loc-pull", "nodes": nodes, "wires": wires,
            "base_revision": base
        })
        .to_string();
        let resp = app
            .clone()
            .oneshot(authed_req(
                "POST",
                "/api/v1/topology/publish",
                Some("tenant-pull"),
                Some(&body),
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::CREATED, "base {base:?}");
    }
    // Watermark: strictly greater than since_revision, ascending.
    let resp = app
        .clone()
        .oneshot(authed_req(
            "GET",
            "/api/v1/topology/revisions/pull?branch_id=loc-pull&since_revision=1",
            Some("tenant-pull"),
            None,
        ))
        .await
        .unwrap();
    let json = body_json(resp).await;
    let revisions: Vec<i64> = json["revisions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["revision"].as_i64().unwrap())
        .collect();
    assert_eq!(revisions, vec![2, 3]);

    // limit=0 clamps to 1; an oversized limit clamps to the page cap
    // (all three rows fit under it).
    let resp = app
        .clone()
        .oneshot(authed_req(
            "GET",
            "/api/v1/topology/revisions/pull?branch_id=loc-pull&limit=0",
            Some("tenant-pull"),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(
        body_json(resp).await["revisions"].as_array().unwrap().len(),
        1
    );
    let resp = app
        .clone()
        .oneshot(authed_req(
            "GET",
            "/api/v1/topology/revisions/pull?branch_id=loc-pull&limit=10000",
            Some("tenant-pull"),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(
        body_json(resp).await["revisions"].as_array().unwrap().len(),
        3
    );

    // Legacy rows with empty key/signature surface as null, not "".
    {
        let conn = db.lock().await;
        conn.execute(
            "UPDATE topology_revisions SET key_id = '', signature = '' WHERE revision = 1",
            [],
        )
        .unwrap();
    }
    let resp = app
        .oneshot(authed_req(
            "GET",
            "/api/v1/topology/revisions/pull?branch_id=loc-pull&limit=1",
            Some("tenant-pull"),
            None,
        ))
        .await
        .unwrap();
    let json = body_json(resp).await;
    assert!(json["revisions"][0]["keyId"].is_null());
    assert!(json["revisions"][0]["signature"].is_null());
}

#[tokio::test]
async fn rollout_flag_vocabulary_true_and_off_values() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        seed_tenant_plan(&conn, "tenant-flags", "pro", 2);
        // "TRUE" (any case) is on; the kill switch refuses the plan.
        conn.execute(
            "INSERT OR REPLACE INTO settings (key, value) VALUES ('topology:kill_switch', 'TRUE')",
            [],
        )
        .unwrap();
    }
    let (nodes, wires) = sample_valid_graph("loc-flags");
    let body = serde_json::json!({
        "branch_id": "loc-flags", "nodes": nodes, "wires": wires
    })
    .to_string();
    let resp = app
        .clone()
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/plan",
            Some("tenant-flags"),
            Some(&body),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body_json(resp).await["error"], "kill_switch_active");

    // Any other stored value is off — including "yes" and "0" — and a
    // stored row wins over the environment fallback.
    for value in ["0", "yes", "false", ""] {
        {
            let conn = db.lock().await;
            conn.execute(
                "INSERT OR REPLACE INTO settings (key, value) VALUES ('topology:kill_switch', ?1)",
                params![value],
            )
            .unwrap();
        }
        let resp = app
            .clone()
            .oneshot(authed_req(
                "POST",
                "/api/v1/topology/plan",
                Some("tenant-flags"),
                Some(&body),
            ))
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::OK,
            "kill_switch={value:?} is off"
        );
    }
}

#[tokio::test]
async fn eligibility_read_failure_is_500_not_a_plan_gate_refusal() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        conn.execute("DROP TABLE tenant_subscription", []).unwrap();
    }
    let (nodes, wires) = sample_valid_graph("loc-elig-fail");
    let body = serde_json::json!({
        "branch_id": "loc-elig-fail", "nodes": nodes, "wires": wires
    })
    .to_string();
    for uri in ["/api/v1/topology/plan", "/api/v1/topology/publish"] {
        let resp = app
            .clone()
            .oneshot(authed_req("POST", uri, Some("tenant-x"), Some(&body)))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR, "{uri}");
        assert_eq!(body_json(resp).await["error"], "eligibility_check_failed");
    }
}

#[tokio::test]
async fn missing_revisions_table_fails_plan_publish_and_pull_closed() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        seed_tenant_plan(&conn, "tenant-no-revs", "pro", 2);
        conn.execute("DROP TABLE topology_revisions", []).unwrap();
    }
    let (nodes, wires) = sample_valid_graph("loc-no-revs");
    let body = serde_json::json!({
        "branch_id": "loc-no-revs", "nodes": nodes, "wires": wires
    })
    .to_string();
    let resp = app
        .clone()
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/plan",
            Some("tenant-no-revs"),
            Some(&body),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body_json(resp).await["error"], "database_error");

    let resp = app
        .clone()
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/publish",
            Some("tenant-no-revs"),
            Some(&body),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body_json(resp).await["error"], "concurrency_query_failed");

    let resp = app
        .oneshot(authed_req(
            "GET",
            "/api/v1/topology/revisions/pull?branch_id=loc-no-revs",
            Some("tenant-no-revs"),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body_json(resp).await["error"], "database_error");
}

#[tokio::test]
async fn plan_tolerates_null_and_malformed_previous_diagram() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        seed_tenant_plan(&conn, "tenant-diagram", "pro", 2);
    }
    let (nodes, wires) = sample_valid_graph("loc-diagram");
    let body = serde_json::json!({
        "branch_id": "loc-diagram", "nodes": nodes, "wires": wires
    })
    .to_string();
    let resp = app
        .clone()
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/publish",
            Some("tenant-diagram"),
            Some(&body),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    // Deflated (NULL) and malformed diagrams both diff against empty:
    // the one workspace reads as a fresh create, never a 500.
    for diagram in [None, Some("not json"), Some("{}")] {
        {
            let conn = db.lock().await;
            conn.execute(
                "UPDATE topology_revisions SET diagram = ?1 WHERE branch_id = 'loc-diagram'",
                params![diagram],
            )
            .unwrap();
        }
        let resp = app
            .clone()
            .oneshot(authed_req(
                "POST",
                "/api/v1/topology/plan",
                Some("tenant-diagram"),
                Some(&body),
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::OK, "diagram={diagram:?}");
        assert_eq!(body_json(resp).await["summary"]["created"], 1);
    }
}

#[tokio::test]
async fn publish_insert_failure_rolls_back_without_audit_row() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        seed_tenant_plan(&conn, "tenant-insert-fail", "pro", 2);
        conn.execute_batch(
            "CREATE TRIGGER fail_topology_insert BEFORE INSERT ON topology_revisions \
             BEGIN SELECT RAISE(ABORT, 'insert blocked'); END;",
        )
        .unwrap();
    }
    let (nodes, wires) = sample_valid_graph("loc-insert-fail");
    let body = serde_json::json!({
        "branch_id": "loc-insert-fail", "nodes": nodes, "wires": wires
    })
    .to_string();
    let resp = app
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/publish",
            Some("tenant-insert-fail"),
            Some(&body),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body_json(resp).await["error"], "revision_insert_failed");
    let conn = db.lock().await;
    let audits: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM audit_log WHERE action = 'topology.publish'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(audits, 0, "a failed insert writes no audit record");
}

#[tokio::test]
async fn publish_diff_summary_and_malformed_previous_diagram() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        seed_tenant_plan(&conn, "tenant-pub-diff", "pro", 2);
    }
    let (nodes, wires) = sample_valid_graph("loc-pub-diff");
    let body = serde_json::json!({
        "branch_id": "loc-pub-diff", "nodes": nodes, "wires": wires
    })
    .to_string();
    let resp = app
        .clone()
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/publish",
            Some("tenant-pub-diff"),
            Some(&body),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    assert_eq!(body_json(resp).await["summary"]["created"], 1);

    // Corrupt the stored diagram: the next publish diffs against empty
    // rather than failing, and still advances the revision.
    {
        let conn = db.lock().await;
        conn.execute(
            "UPDATE topology_revisions SET diagram = 'not json' WHERE branch_id = 'loc-pub-diff'",
            [],
        )
        .unwrap();
    }
    let body = serde_json::json!({
        "branch_id": "loc-pub-diff", "nodes": nodes, "wires": wires, "base_revision": 1
    })
    .to_string();
    let resp = app
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/publish",
            Some("tenant-pub-diff"),
            Some(&body),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    let json = body_json(resp).await;
    assert_eq!(json["revision"], 2);
    assert_eq!(json["summary"]["created"], 1);
}

// ── Secret redaction in Debug (check-secret-debug gate) ───────────────
//
// The step-up PIN and the revision signature are credentials: a stray
// `{:?}` in a log line must never print them. These pins fail if any of
// the three hand-written Debug impls is replaced by a derive or the
// redacted field is wired to the real value.

#[test]
fn publish_request_debug_redacts_the_step_up_pin() {
    let request = TopologyPublishRequest {
        branch_id: "branch-redact".into(),
        org_id: Some("org-redact".into()),
        base_revision: Some(7),
        change_note: Some("note-redact".into()),
        nodes: vec![serde_json::json!({"id": "node-redact"})],
        wires: vec![],
        envelope: None,
        step_up_pin: Some("pin-sentinel-918273".into()),
    };
    let rendered = format!("{request:?}");
    assert!(
        !rendered.contains("pin-sentinel-918273"),
        "step-up PIN leaked into Debug output: {rendered}"
    );
    assert!(
        rendered.contains("step_up_pin: \"<redacted>\""),
        "{rendered}"
    );
    // Non-secret fields stay visible so logs remain diagnosable.
    assert!(rendered.contains("branch-redact"), "{rendered}");
    assert!(rendered.contains("org-redact"), "{rendered}");
    assert!(rendered.contains("note-redact"), "{rendered}");
}

#[test]
fn publish_response_debug_redacts_the_signature() {
    let response = TopologyPublishResponse {
        id: "rev-redact".into(),
        branch_id: "branch-redact".into(),
        revision: 8,
        base_revision: Some(7),
        published_at: "2026-12-27T00:00:00Z".into(),
        published_by: "publisher-redact".into(),
        key_id: "key-redact".into(),
        signature: "sig-sentinel-564738".into(),
        change_note: "note-redact".into(),
        summary: TopologyDiffSummary::default(),
    };
    let rendered = format!("{response:?}");
    assert!(
        !rendered.contains("sig-sentinel-564738"),
        "signature leaked into Debug output: {rendered}"
    );
    assert!(rendered.contains("signature: \"<redacted>\""), "{rendered}");
    assert!(rendered.contains("rev-redact"), "{rendered}");
    assert!(rendered.contains("key-redact"), "{rendered}");
    assert!(rendered.contains("publisher-redact"), "{rendered}");
}

#[test]
fn revision_item_debug_redacts_the_signature() {
    let item = TopologyRevisionItem {
        id: "rev-redact".into(),
        branch_id: "branch-redact".into(),
        revision: 8,
        base_revision: Some(7),
        change_note: "note-redact".into(),
        diagram: Some("diagram-redact".into()),
        workspace_creations: 1,
        workspace_updates: 2,
        workspace_archives: 3,
        node_count: 4,
        wire_count: 5,
        contract_schema_version: 1,
        pinned: true,
        published_at: "2026-12-27T00:00:00Z".into(),
        published_by: "publisher-redact".into(),
        tenant_id: "tenant-redact".into(),
        org_id: "org-redact".into(),
        actor: "actor-redact".into(),
        key_id: Some("key-redact".into()),
        signature: Some("sig-sentinel-102938".into()),
    };
    let rendered = format!("{item:?}");
    assert!(
        !rendered.contains("sig-sentinel-102938"),
        "signature leaked into Debug output: {rendered}"
    );
    assert!(rendered.contains("signature: \"<redacted>\""), "{rendered}");
    assert!(rendered.contains("tenant-redact"), "{rendered}");
    assert!(rendered.contains("actor-redact"), "{rendered}");
    assert!(rendered.contains("diagram-redact"), "{rendered}");
}

// ── DB-error arms: previous-diagram decode ───────────────────────────
//
// A type-corrupt stored diagram (BLOB where TEXT belongs) is not the
// same as a malformed JSON string. Plan fails closed with a bare
// `database_error` (no internal detail in the body) rather than
// diffing against empty and reporting every workspace as a create.
// Publish keeps the availability stance pinned for malformed JSON
// above: an unreadable previous diagram diffs against empty and the
// revision still advances. The asymmetry is deliberate in the current
// code; these pins make any change to either side a conscious act.

#[tokio::test]
async fn plan_fails_closed_when_previous_diagram_has_wrong_type() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        seed_tenant_plan(&conn, "tenant-blob-diagram", "pro", 2);
    }
    let (nodes, wires) = sample_valid_graph("loc-blob-diagram");
    let body = serde_json::json!({
        "branch_id": "loc-blob-diagram", "nodes": nodes, "wires": wires
    })
    .to_string();
    let resp = app
        .clone()
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/publish",
            Some("tenant-blob-diagram"),
            Some(&body),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    {
        let conn = db.lock().await;
        conn.execute(
            "UPDATE topology_revisions SET diagram = x'00ff' \
             WHERE branch_id = 'loc-blob-diagram'",
            [],
        )
        .unwrap();
    }
    let resp = app
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/plan",
            Some("tenant-blob-diagram"),
            Some(&body),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "database_error");
    assert!(
        json.get("message").is_none(),
        "DB error body must not leak internals: {json}"
    );
}

#[tokio::test]
async fn publish_tolerates_null_and_blob_previous_diagram() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        seed_tenant_plan(&conn, "tenant-prev-diagram", "pro", 2);
    }
    let (nodes, wires) = sample_valid_graph("loc-prev-diagram");
    let publish = |base_revision: Option<i64>| {
        serde_json::json!({
            "branch_id": "loc-prev-diagram",
            "nodes": nodes,
            "wires": wires,
            "base_revision": base_revision
        })
        .to_string()
    };
    let resp = app
        .clone()
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/publish",
            Some("tenant-prev-diagram"),
            Some(&publish(None)),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    // NULL (deflated) then BLOB (type-corrupt) previous diagrams both
    // diff against empty: the one workspace reads as a fresh create
    // and the revision still advances, matching the malformed-JSON pin.
    for (diagram_sql, base) in [("NULL", 1), ("x'00ff'", 2)] {
        {
            let conn = db.lock().await;
            conn.execute(
                &format!(
                    "UPDATE topology_revisions SET diagram = {diagram_sql} \
                     WHERE branch_id = 'loc-prev-diagram' AND revision = {base}"
                ),
                [],
            )
            .unwrap();
        }
        let resp = app
            .clone()
            .oneshot(authed_req(
                "POST",
                "/api/v1/topology/publish",
                Some("tenant-prev-diagram"),
                Some(&publish(Some(base))),
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::CREATED, "diagram={diagram_sql}");
        let json = body_json(resp).await;
        assert_eq!(json["revision"], base + 1);
        assert_eq!(json["summary"]["created"], 1, "diagram={diagram_sql}");
    }
}

// ── DB-error arms: publish transaction lifecycle ─────────────────────
//
// Publish writes the revision and its audit record in one transaction.
// If the transaction cannot start or cannot commit, the handler must
// answer 500 and leave neither row behind — a 201 whose revision
// rolled back would tell the caller a signed revision exists when
// terminals can never pull it.

#[tokio::test]
async fn publish_transaction_start_failure_is_500_and_writes_nothing() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        seed_tenant_plan(&conn, "tenant-tx-start", "pro", 2);
        // Leave the shared connection inside an open transaction: the
        // handler's own BEGIN then fails, as it would if a previous
        // borrower leaked transaction state onto the connection.
        conn.execute_batch("BEGIN").unwrap();
    }
    let (nodes, wires) = sample_valid_graph("loc-tx-start");
    let body = serde_json::json!({
        "branch_id": "loc-tx-start", "nodes": nodes, "wires": wires
    })
    .to_string();
    let resp = app
        .clone()
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/publish",
            Some("tenant-tx-start"),
            Some(&body),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "transaction_start_failed");
    assert!(
        json.get("message").is_none(),
        "DB error body must not leak internals: {json}"
    );

    {
        let conn = db.lock().await;
        conn.execute_batch("ROLLBACK").unwrap();
        let revisions: i64 = conn
            .query_row("SELECT COUNT(*) FROM topology_revisions", [], |r| r.get(0))
            .unwrap();
        let audits: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM audit_log WHERE action = 'topology.publish'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(revisions, 0, "a refused publish writes no revision");
        assert_eq!(audits, 0, "a refused publish writes no audit record");
    }

    // Once the leaked transaction is gone the same publish succeeds:
    // the refusal left no wedged state behind.
    let resp = app
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/publish",
            Some("tenant-tx-start"),
            Some(&body),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    assert_eq!(body_json(resp).await["revision"], 1);
}

#[tokio::test]
async fn publish_commit_failure_is_500_and_revision_rolls_back() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        seed_tenant_plan(&conn, "tenant-tx-commit", "pro", 2);
        // A deferred foreign key planted by trigger: the revision and
        // audit inserts succeed inside the transaction, and only the
        // COMMIT discovers the violation — the one publish failure
        // that cannot be seen until the very end.
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE commit_trap_parent (id INTEGER PRIMARY KEY);
             CREATE TABLE commit_trap_child (
                 parent_id INTEGER REFERENCES commit_trap_parent(id)
                     DEFERRABLE INITIALLY DEFERRED
             );
             CREATE TRIGGER commit_trap AFTER INSERT ON topology_revisions
             BEGIN
                 INSERT INTO commit_trap_child VALUES (424242);
             END;",
        )
        .unwrap();
    }
    let (nodes, wires) = sample_valid_graph("loc-tx-commit");
    let body = serde_json::json!({
        "branch_id": "loc-tx-commit", "nodes": nodes, "wires": wires
    })
    .to_string();
    let resp = app
        .clone()
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/publish",
            Some("tenant-tx-commit"),
            Some(&body),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "transaction_commit_failed");
    assert!(
        json.get("message").is_none(),
        "DB error body must not leak internals: {json}"
    );

    {
        let conn = db.lock().await;
        let revisions: i64 = conn
            .query_row("SELECT COUNT(*) FROM topology_revisions", [], |r| r.get(0))
            .unwrap();
        let audits: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM audit_log WHERE action = 'topology.publish'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(revisions, 0, "a failed commit rolls the revision back");
        assert_eq!(audits, 0, "a failed commit rolls the audit record back");
        conn.execute_batch(
            "DROP TRIGGER commit_trap;
             DROP TABLE commit_trap_child;
             DROP TABLE commit_trap_parent;",
        )
        .unwrap();
    }

    // The branch is still at base: the retry publishes revision 1,
    // not a phantom revision 2 over a rolled-back row.
    let resp = app
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/publish",
            Some("tenant-tx-commit"),
            Some(&body),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);
    assert_eq!(body_json(resp).await["revision"], 1);
}

// ── DB-error arms: eligibility fallback and pull schema drift ────────
//
// Eligibility has two sources: the subscription row, then the
// tenant-plan fallback. An unreadable fallback must answer 500
// `eligibility_check_failed`, never collapse into the 403 plan gate
// (which would tell a paying tenant to upgrade during an outage) and
// never into admission. The same holds for a subscription row whose
// columns hold the wrong type: corruption is a server error, not a
// tier decision.

#[tokio::test]
async fn eligibility_fallback_read_failure_is_500_not_a_plan_gate_refusal() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        // No subscription row for the tenant, so eligibility reaches
        // the tenant-plan fallback — which is unreadable.
        conn.execute("DROP TABLE tenant_plans", []).unwrap();
    }
    let (nodes, wires) = sample_valid_graph("loc-elig-fallback");
    let body = serde_json::json!({
        "branch_id": "loc-elig-fallback", "nodes": nodes, "wires": wires
    })
    .to_string();
    for uri in ["/api/v1/topology/plan", "/api/v1/topology/publish"] {
        let resp = app
            .clone()
            .oneshot(authed_req(
                "POST",
                uri,
                Some("tenant-fallback"),
                Some(&body),
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR, "{uri}");
        let json = body_json(resp).await;
        assert_eq!(json["error"], "eligibility_check_failed", "{uri}");
        assert!(
            json.get("message").is_none(),
            "DB error body must not leak internals: {json}"
        );
    }
}

#[tokio::test]
async fn eligibility_type_corrupt_subscription_row_is_500() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        seed_tenant_plan(&conn, "tenant-blob-tier", "pro", 2);
        seed_tenant_plan(&conn, "tenant-text-cap", "pro", 2);
        // BLOB tier_key and TEXT max_locations survive column affinity
        // and fail only when decoded into String / i64.
        conn.execute(
            "UPDATE tenant_subscription SET tier_key = x'70726f' \
             WHERE tenant_id = 'tenant-blob-tier'",
            [],
        )
        .unwrap();
        conn.execute(
            "UPDATE tenant_subscription SET max_locations = 'many' \
             WHERE tenant_id = 'tenant-text-cap'",
            [],
        )
        .unwrap();
    }
    let (nodes, wires) = sample_valid_graph("loc-corrupt-sub");
    let body = serde_json::json!({
        "branch_id": "loc-corrupt-sub", "nodes": nodes, "wires": wires
    })
    .to_string();
    for tenant in ["tenant-blob-tier", "tenant-text-cap"] {
        let resp = app
            .clone()
            .oneshot(authed_req(
                "POST",
                "/api/v1/topology/plan",
                Some(tenant),
                Some(&body),
            ))
            .await
            .unwrap();
        assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR, "{tenant}");
        assert_eq!(
            body_json(resp).await["error"],
            "eligibility_check_failed",
            "{tenant}"
        );
    }
}

#[tokio::test]
async fn pull_fails_closed_when_revisions_table_drops_after_first_pull() {
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        seed_tenant_plan(&conn, "tenant-pull-drift", "pro", 2);
    }
    let (nodes, wires) = sample_valid_graph("loc-pull-drift");
    let body = serde_json::json!({
        "branch_id": "loc-pull-drift", "nodes": nodes, "wires": wires
    })
    .to_string();
    let resp = app
        .clone()
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/publish",
            Some("tenant-pull-drift"),
            Some(&body),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CREATED);

    // First pull succeeds and caches the prepared statement.
    let resp = app
        .clone()
        .oneshot(authed_req(
            "GET",
            "/api/v1/topology/revisions/pull?branch_id=loc-pull-drift",
            Some("tenant-pull-drift"),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(
        body_json(resp).await["revisions"].as_array().unwrap().len(),
        1
    );

    // The table vanishes under the cached statement (schema drift /
    // botched migration). The next pull must fail closed with a bare
    // database_error — an empty 200 would tell the terminal it is
    // caught up and strand it on a stale topology forever.
    {
        let conn = db.lock().await;
        conn.execute("DROP TABLE topology_revisions", []).unwrap();
    }
    let resp = app
        .oneshot(authed_req(
            "GET",
            "/api/v1/topology/revisions/pull?branch_id=loc-pull-drift",
            Some("tenant-pull-drift"),
            None,
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "database_error");
    assert!(
        json.get("message").is_none(),
        "DB error body must not leak internals: {json}"
    );
}

// ── Canonical-payload delimiter at the publish door ───────────────────
//
// The signed canonical payload is colon-joined with no escaping or
// length prefix (`tenant:org:branch:revision:base:diagram-hash`), and
// this door takes `org_id`/`branch_id` from the request body while the
// tenant comes from token claims. Tenant `tenant-a:hq` / org `west`
// and tenant `tenant-a` / org `hq:west` therefore share byte-identical
// canonical bytes: a signature minted here for the first scope
// verifies for the second. The replication verify door refuses
// delimiter-bearing scope fields; the publish door must refuse to
// mint such ambiguous signatures in the first place (fail closed, no
// revision row), until the canonical format is versioned on both
// signing sides.
#[tokio::test]
async fn publish_refuses_delimiter_bearing_scope_fields() {
    assert_eq!(
        canonical_topology_revision_payload("tenant-a:hq", "west", "branch-main", 1, None, "{}"),
        canonical_topology_revision_payload("tenant-a", "hq:west", "branch-main", 1, None, "{}"),
        "precondition: the two scopes share one canonical payload"
    );

    for (tenant_id, org_id, branch_id) in [
        ("tenant-a:hq", "west", "branch-main"),
        ("tenant-a", "hq:west", "branch-main"),
        ("tenant-a", "org-hq", "branch:main"),
    ] {
        let (app, db) = test_app();
        {
            let conn = db.lock().await;
            seed_tenant_plan(&conn, tenant_id, "pro", 2);
        }
        let (nodes, wires) = sample_valid_graph(branch_id);
        let req_body = serde_json::json!({
            "branch_id": branch_id,
            "org_id": org_id,
            "nodes": nodes,
            "wires": wires,
        })
        .to_string();

        let resp = app
            .oneshot(authed_req(
                "POST",
                "/api/v1/topology/publish",
                Some(tenant_id),
                Some(&req_body),
            ))
            .await
            .unwrap();

        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "delimiter-bearing scope tenant={tenant_id} org={org_id} branch={branch_id} must refuse"
        );
        let json = body_json(resp).await;
        assert_eq!(json["error"], "invalid_topology");

        let conn = db.lock().await;
        let revs: i64 = conn
            .query_row("SELECT COUNT(*) FROM topology_revisions", [], |r| r.get(0))
            .unwrap();
        assert_eq!(revs, 0, "no ambiguous signed revision may be minted");
    }
}

#[tokio::test]
async fn publish_refuses_to_mint_past_i64_ceiling() {
    // Twin of the local save door's i64-ceiling refusal: the API
    // publish door allocates `current + 1` in i64, so a stored
    // i64::MAX revision must refuse whole instead of overflowing
    // (panic in debug, wrap to a negative revision in release --
    // which then sorts oldest and no terminal can ever apply it).
    let (app, db) = test_app();
    {
        let conn = db.lock().await;
        seed_tenant_plan(&conn, "tenant-ceiling", "pro", 2);
        conn.execute(
            "INSERT INTO topology_revisions
                (id, branch_id, tenant_id, revision, contract_schema_version,
                 published_at, published_by)
             VALUES ('rev-ceiling', 'loc-ceiling', 'tenant-ceiling', ?1, 1,
                     '2027-01-02T00:00:00Z', 'seed')",
            params![i64::MAX],
        )
        .unwrap();
    }
    let (nodes, wires) = sample_valid_graph("loc-ceiling");
    let body = serde_json::json!({
        "branch_id": "loc-ceiling", "nodes": nodes, "wires": wires,
        "base_revision": i64::MAX
    })
    .to_string();
    let resp = app
        .oneshot(authed_req(
            "POST",
            "/api/v1/topology/publish",
            Some("tenant-ceiling"),
            Some(&body),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::CONFLICT);
    let json = body_json(resp).await;
    assert_eq!(json["error"], "topology_revision_ceiling");
    let conn = db.lock().await;
    let revs: i64 = conn
        .query_row("SELECT COUNT(*) FROM topology_revisions", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        revs, 1,
        "no wrapped revision may be minted past the ceiling"
    );
}
