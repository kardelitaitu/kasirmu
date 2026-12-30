use super::*;
use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
    middleware,
    routing::get,
};
use tower::ServiceExt;

// ── Preset resolution ───────────────────────────────────────────────

#[test]
fn resolve_preset_terminal_binds_read_keys() {
    let keys = resolve_preset("terminal").unwrap();
    assert!(keys.contains(&"products:read"));
    assert!(keys.contains(&"categories:read"));
    assert!(keys.contains(&"reference:read"));
    assert!(keys.contains(&"plan:read"));
    // Terminal preset must never carry PII-scoped keys.
    assert!(!keys.contains(&"sales:view"));
    assert!(!keys.contains(&"staff:read"));
}

#[test]
fn resolve_preset_dashboard_excludes_pii_routes() {
    let keys = resolve_preset("dashboard").unwrap();
    assert!(keys.contains(&"products:read"));
    // ADR-87 D2: the stock snapshot is a dashboard read.
    assert!(keys.contains(&"inventory:view"));
    assert!(keys.contains(&"reports:view"));
    assert!(keys.contains(&"analytics:view"));
    // Dashboard is derived by excluding pii-marked routes (decision 3):
    // sales:view gates the pii-flagged /api/v1/sales/{id} route.
    assert!(!keys.contains(&"sales:view"));
}

#[test]
fn resolve_preset_audit_has_audit_and_reports() {
    let keys = resolve_preset("audit").unwrap();
    assert!(keys.contains(&"audit:view"));
    assert!(keys.contains(&"reports:view"));
}

#[test]
fn resolve_preset_unknown_returns_none() {
    assert!(resolve_preset("superuser").is_none());
    assert!(resolve_preset("").is_none());
}

// ── Key validation ──────────────────────────────────────────────────

#[test]
fn validate_keys_accepts_registered_keys() {
    let keys = vec!["products:read".to_string(), "sales:view".to_string()];
    assert!(validate_keys(&keys).is_ok());
}

#[test]
fn validate_keys_rejects_unknown_keys() {
    let keys = vec!["products:read".to_string(), "not:a_key".to_string()];
    let err = validate_keys(&keys).unwrap_err();
    assert_eq!(err, vec!["not:a_key".to_string()]);
}

#[test]
fn validate_keys_accepts_new_read_tier_keys() {
    // reference:read / plan:read / categories:read were added for 0047.
    let keys = vec![
        "reference:read".to_string(),
        "plan:read".to_string(),
        "categories:read".to_string(),
    ];
    assert!(validate_keys(&keys).is_ok());
}

// ── Mint allowlist (ADR-87 D8) ──────────────────────────────────────

/// Explicit mint is an allowlist, not "any registered key": the in-app
/// keys associated with never-grantable doors are registered (asserted,
/// so this cannot rot into naming dead keys) and must still be refused
/// by name. Before D8 every one of these validated.
#[test]
fn validate_keys_rejects_never_grantable_registered_keys() {
    for key in [
        "sales:void",
        "staff:create",
        "settings:edit",
        "topology:write",
        "terminals:register",
        "terminals:delete",
        "memo:write",
        "operator:impersonate",
    ] {
        assert!(
            kasirmu_core::permission_registry::is_registered(key),
            "{key} must be registered for this pin to mean anything"
        );
        let err = validate_keys(&[key.to_string()]).unwrap_err();
        assert_eq!(err, vec![key.to_string()], "{key} must not mint");
    }
}

/// Wildcards stay rejected and pinned (ADR-87 D8) — `reference:*` is
/// the dangerous spelling now that `reference:write` exists — as are
/// empty, padded, and otherwise malformed entries: exact allowlist
/// membership admits no near-miss spelling.
#[test]
fn validate_keys_rejects_wildcards_and_malformed_keys() {
    for key in [
        "*",
        "sales:*",
        "reference:*",
        "",
        " ",
        " products:read",
        "products:read ",
        "PRODUCTS:READ",
        "products/read",
        "products:read:extra",
    ] {
        let err = validate_keys(&[key.to_string()]).unwrap_err();
        assert_eq!(err, vec![key.to_string()], "{key:?} must not mint");
    }
}

/// Every allowlist key mints individually: read-map keys (minus
/// `topology:write`, pinned refused above), grantable + read-class
/// write keys including the three ADR-87 D7 keys, and the pending-read
/// exceptions the dashboard/audit presets already carry.
#[test]
fn validate_keys_accepts_every_allowlist_key() {
    for key in [
        // READ_KEY_MAP keys.
        "products:read",
        "categories:read",
        "reference:read",
        "plan:read",
        "sales:view",
        "reports:view",
        // Grantable / read-class WRITE_KEY_MAP keys.
        "products:create",
        "inventory:adjust",
        "reference:write",
        "sales:process",
        "sales:override_price",
        "sales:status_update",
        "products:upload_images",
        "topology:read",
        // Pending-read exceptions (Phase 1 routes not landed yet;
        // reports:view left this list when ADR-87 D3 routed it).
        "analytics:view",
        "audit:view",
    ] {
        assert!(
            kasirmu_core::permission_registry::is_registered(key),
            "allowlist key {key} must be registered"
        );
        assert!(
            validate_keys(&[key.to_string()]).is_ok(),
            "allowlist key {key} must mint"
        );
    }
    // The order-push pair and the dashboard/audit read keys together.
    let pair = vec![
        "sales:process".to_string(),
        "sales:override_price".to_string(),
    ];
    assert!(validate_keys(&pair).is_ok());
    let pending = vec![
        "reports:view".to_string(),
        "analytics:view".to_string(),
        "audit:view".to_string(),
    ];
    assert!(validate_keys(&pending).is_ok());
}

/// A mixed list refuses as a whole and names exactly the rejected
/// entries, in request order — the mint door reports these back.
#[test]
fn validate_keys_names_only_the_rejected_entries() {
    let keys = vec![
        "products:read".to_string(),
        "sales:void".to_string(),
        "reference:*".to_string(),
        "reference:write".to_string(),
    ];
    let err = validate_keys(&keys).unwrap_err();
    assert_eq!(
        err,
        vec!["sales:void".to_string(), "reference:*".to_string()]
    );
}

/// Explicit mint must not be stricter than preset mint: every key a
/// server-side preset carries passes the same validation an explicit
/// list faces (terminal's `products:upload_images`, dashboard/audit's
/// pending-read keys included).
#[test]
fn validate_keys_accepts_every_preset_key_list() {
    for preset in [
        TERMINAL_PRESET,
        DASHBOARD_PRESET,
        AUDIT_PRESET,
        ACCOUNTING_PRESET,
        INVENTORY_SYNC_PRESET,
        CATALOG_SYNC_PRESET,
        ECOMMERCE_SYNC_PRESET,
    ] {
        let owned: Vec<String> = preset.iter().map(|k| k.to_string()).collect();
        assert!(
            validate_keys(&owned).is_ok(),
            "preset {preset:?} must pass mint validation"
        );
    }
}

// ── Path matching ───────────────────────────────────────────────────

#[test]
fn path_matches_concrete_route() {
    assert!(path_matches("/api/v1/products", "/api/v1/products"));
    assert!(path_matches(
        "/api/v1/products/{sku}",
        "/api/v1/products/BEV-01"
    ));
    assert!(path_matches(
        "/api/v1/exchange-rates/latest/{from}/{to}",
        "/api/v1/exchange-rates/latest/USD/IDR"
    ));
    assert!(path_matches("/api/v1/images:pack", "/api/v1/images:pack"));
    assert!(path_matches(
        "/api/v1/images/{hash16}",
        "/api/v1/images/aaaaaaaaaaaaaaaa"
    ));
}

#[test]
fn path_matches_rejects_wrong_segments() {
    assert!(!path_matches("/api/v1/products", "/api/v1/categories"));
    assert!(!path_matches(
        "/api/v1/products/{sku}",
        "/api/v1/products/BEV-01/extra"
    ));
    assert!(!path_matches(
        "/api/v1/products/{sku}",
        "/api/v1/categories/BEV-01"
    ));
}

// ── Read-gate middleware ────────────────────────────────────────────

/// Build a tiny router exercising the read gate directly (loopback mount).
fn gate_app() -> Router {
    gate_app_mount(crate::mount::MountSurface::Loopback)
}

/// [`gate_app`] on a mount declaring the given surface (ADR-75/88).
fn gate_app_mount(surface: crate::mount::MountSurface) -> Router {
    async fn ok_handler() -> StatusCode {
        StatusCode::OK
    }
    let handler = get(ok_handler);
    let any = axum::routing::any(ok_handler);
    Router::new()
        .route("/api/v1/products", handler.clone().merge(any.clone()))
        .route("/api/v1/products/{sku}", handler.clone())
        .route("/api/v1/sales/{id}", handler.clone())
        .route("/api/v1/sales", any.clone())
        .route("/api/v1/memos/sync", any.clone())
        .route("/api/v1/memos/{memo_id}/ack", any)
        .route("/api/sync/status", handler) // not in map → always passes
        .layer(middleware::from_fn_with_state(
            surface,
            read_gate_middleware,
        ))
}

fn claims(permissions: Option<Vec<String>>) -> ApiTokenClaims {
    ApiTokenClaims {
        sub: "test".into(),
        jti: "jti-1".into(),
        exp: 9_999_999_999,
        iat: 1_700_000_000,
        tenant_id: Some("tenant-a".into()),
        terminal_id: None,
        permissions,
    }
}

fn req_with_claims(uri: &str, claims: ApiTokenClaims) -> Request<Body> {
    let mut req = Request::builder().uri(uri).body(Body::empty()).unwrap();
    req.extensions_mut().insert(claims);
    req
}

#[tokio::test]
async fn gate_passes_legacy_token_without_permissions() {
    let app = gate_app();
    let resp = app
        .clone()
        .oneshot(req_with_claims("/api/v1/products", claims(None)))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn gate_passes_with_matching_permission() {
    let app = gate_app();
    let resp = app
        .clone()
        .oneshot(req_with_claims(
            "/api/v1/products",
            claims(Some(vec!["products:read".into()])),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn gate_denies_without_matching_permission() {
    let app = gate_app();
    let resp = app
        .clone()
        .oneshot(req_with_claims(
            "/api/v1/sales/00000000-0000-0000-0000-000000000000",
            claims(Some(vec!["products:read".into()])),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    let body = axum::body::to_bytes(resp.into_body(), 1024).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["error"], "insufficient_scope");
}

#[tokio::test]
async fn gate_passes_route_not_in_map() {
    let app = gate_app();
    let resp = app
        .clone()
        .oneshot(req_with_claims(
            "/api/sync/status",
            claims(Some(vec!["products:read".into()])),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn gate_uses_has_permission_wildcards() {
    // products:* grants products:read through the registry resolver.
    let app = gate_app();
    let resp = app
        .clone()
        .oneshot(req_with_claims(
            "/api/v1/products",
            claims(Some(vec!["products:*".into()])),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

// ── PII invariant (spec 0047 decision 3) ────────────────────────────

#[test]
fn every_get_route_is_gated_or_explicitly_public() {
    // CLOUD-READ-GATE-FAILS-OPEN-01. The gate bypasses any `(method, path)` that is
    // absent from READ_KEY_MAP (`read_tiers.rs` gate arm), so a new protected GET
    // added to the router without a map entry is readable by every scoped token —
    // silently. Two omissions of exactly this kind are recorded in this module's own
    // comments (`/api/v1/memos/active`, `/api/v1/topology/revisions/pull`), which is
    // why this is a test and not another comment.
    //
    // The check parses the router source rather than a live `Router`: axum does not
    // expose its route table, and the invariant is about the SOURCE that gets edited.
    const PUBLIC_GETS: &[(&str, &str)] = &[
        ("/api/v1/health", "liveness probe; public by design"),
        ("/api/openapi.json", "API description; public by design"),
        (
            "/api/v1/settings",
            "the GET is admin-key gated inside its handler (routes/settings.rs)",
        ),
    ];

    let src = include_str!("lib.rs");
    let mut gets: Vec<String> = Vec::new();
    for part in src.split(".route(").skip(1) {
        let Some(caps) = part.trim_start().split('"').nth(1) else {
            continue;
        };
        let path = caps.to_string();
        let end = part.find(".route(").unwrap_or(part.len().min(1200));
        let body = &part[..end];
        // `get(...)` or a chained `.get(...)`, but not `budget(`/`target_get(`.
        let mentions_get = body
            .split_whitespace()
            .any(|tok| tok.starts_with("get(") || tok.starts_with(".get("));
        if mentions_get {
            gets.push(path);
        }
    }

    assert!(
        !gets.is_empty(),
        "the router parse found no GET routes — the source shape changed and this guard is blind"
    );

    let mapped: Vec<&str> = READ_KEY_MAP.iter().map(|e| e.path).collect();
    let mut unguarded: Vec<String> = gets
        .iter()
        .filter(|p| !mapped.contains(&p.as_str()))
        .filter(|p| !PUBLIC_GETS.iter().any(|(allow, _)| allow == p))
        .cloned()
        .collect();
    unguarded.sort();

    assert!(
        unguarded.is_empty(),
        "these GET routes are neither in READ_KEY_MAP nor on the public allowlist, so any \
         scoped token can read them: {unguarded:?}"
    );
}

#[test]
fn dashboard_preset_disjoint_from_pii_routes() {
    // Every key the dashboard preset carries must gate only non-PII routes.
    let dashboard: Vec<&str> = DASHBOARD_PRESET.to_vec();
    for entry in READ_KEY_MAP {
        if entry.pii {
            assert!(
                !dashboard.contains(&entry.key),
                "dashboard preset leaks into PII route {} ({})",
                entry.path,
                entry.key
            );
        }
    }
}

#[test]
fn read_key_map_covers_all_protected_get_routes() {
    // API-B: this test used to assert against a HAND-TYPED list of paths, so
    // adding a route to the router without adding it to READ_KEY_MAP changed
    // nothing and the suite stayed green — which is how GET /api/v1/memos/active
    // came to be unmapped while the gate passed it through unchecked. It now
    // reads the ROUTER SOURCE and derives the route set from it.
    //
    // Parsing source is the available option: axum does not expose route
    // enumeration on `Router`. The parse is deliberately dumb (find `.route(`,
    // take the quoted path, look for a `get(` in the same call) and its failure
    // mode is a MISSED route, not a false alarm — so it can only under-report,
    // never wrongly fail.
    let src = include_str!("lib.rs");

    // Routes that are intentionally NOT in READ_KEY_MAP: public (no auth), or
    // GET-with-no-read-key because the handler does its own gate.
    let exempt: &[&str] = &[
        "/api/v1/health",    // public
        "/api/v1/settings",  // admin-key gated in the handler
        "/api/openapi.json", // public document
        "/api/v1/terminals", // POST-only registration
        "/api/v1/tokens",    // POST-only mint
    ];

    let mut get_routes: Vec<String> = Vec::new();
    for chunk in src.split(".route(").skip(1) {
        // The path is the first quoted literal in the call.
        let Some(open) = chunk.find('"') else {
            continue;
        };
        let rest = &chunk[open + 1..];
        let Some(close) = rest.find('"') else {
            continue;
        };
        let path = &rest[..close];
        // Only GET routes are read-gated. The call's own text runs to the next
        // `.route(` boundary; look for a `get(` there.
        if chunk.contains("get(") {
            get_routes.push(path.to_string());
        }
    }

    assert!(
        get_routes.len() >= 10,
        "the router parse found only {} GET routes — the parse itself broke,          so this test would pass vacuously: {get_routes:?}",
        get_routes.len()
    );

    let mut missing: Vec<&String> = Vec::new();
    for path in &get_routes {
        if exempt.contains(&path.as_str()) {
            continue;
        }
        if !READ_KEY_MAP.iter().any(|e| e.path == path) {
            missing.push(path);
        }
    }

    assert!(
        missing.is_empty(),
        "READ_KEY_MAP is missing GET route(s) that the router registers, so the \
         read gate would pass them through unchecked (API-A): {missing:?}. Add a \
         ReadKeyEntry for each, or add it to the `exempt` list with a reason."
    );
}

// ── topology replication pull (map-coverage repair) ─────────────────

#[tokio::test]
async fn topology_pull_route_is_gated_not_passed_through() {
    // The coverage test above is a SOURCE parse: it proves an entry exists but
    // says nothing about what the middleware does with it. This drives the
    // request through the middleware and asserts the 403, so a later edit that
    // renames the key or the path fails here as well as there.
    let app = matrix_app();
    let url = "/api/v1/topology/revisions/pull?branch_id=b&since_revision=0";

    // A read-scoped token without topology:write is refused.
    let denied = app
        .clone()
        .oneshot(req_with_claims(
            url,
            claims(Some(vec!["products:read".into()])),
        ))
        .await
        .unwrap();
    assert_eq!(
        denied.status(),
        StatusCode::FORBIDDEN,
        "topology pull must not be reachable by an unrelated read scope"
    );

    // The topology:write scope reaches it.
    let allowed = app
        .oneshot(req_with_claims(
            url,
            claims(Some(vec!["topology:write".into()])),
        ))
        .await
        .unwrap();
    assert_eq!(allowed.status(), StatusCode::OK);
}

// ── Tier matrix (spec 0047 F3) ──────────────────────────────────────

/// Register every READ_KEY_MAP path on a probe router.
fn matrix_app() -> Router {
    async fn ok_handler() -> StatusCode {
        StatusCode::OK
    }
    let handler = get(ok_handler);
    let mut router = Router::new();
    for entry in READ_KEY_MAP {
        router = router.route(entry.path, handler.clone());
    }
    router.layer(middleware::from_fn_with_state(
        crate::mount::MountSurface::Loopback,
        read_gate_middleware,
    ))
}

/// Concrete URL for a READ_KEY_MAP path template.
fn concrete_url(template: &str) -> String {
    template
        .replace("{sku}", "TEST-SKU")
        .replace("{id}", "00000000-0000-0000-0000-000000000000")
        .replace("{from}", "USD")
        .replace("{to}", "IDR")
        .replace("{hash16}", "aaaaaaaaaaaaaaaa")
}

/// Expected grant for a preset across the map:
/// `(path, granted)` where granted = has_permission(preset_keys, key).
fn preset_matrix(preset: &[&str]) -> Vec<(&'static str, bool)> {
    READ_KEY_MAP
        .iter()
        .map(|e| {
            let owned: Vec<String> = preset.iter().map(|k| k.to_string()).collect();
            (e.path, kasirmu_core::has_permission(&owned, e.key))
        })
        .collect()
}

#[tokio::test]
async fn tier_matrix_terminal_preset_grants_only_read_keys() {
    let app = matrix_app();
    let matrix = preset_matrix(TERMINAL_PRESET);

    // Sanity: the terminal preset must reach products/categories/reference
    // reads but never sales (PII-scoped).
    let granted: Vec<&str> = matrix.iter().filter(|(_, g)| *g).map(|(p, _)| *p).collect();
    assert!(granted.contains(&"/api/v1/products"));
    assert!(granted.contains(&"/api/v1/categories"));
    assert!(granted.contains(&"/api/v1/tenants/me/plan"));
    assert!(!granted.contains(&"/api/v1/sales/{id}"));

    for (template, expected) in &matrix {
        let resp = app
            .clone()
            .oneshot(req_with_claims(
                &concrete_url(template),
                claims(Some(
                    TERMINAL_PRESET.iter().map(|k| k.to_string()).collect(),
                )),
            ))
            .await
            .unwrap();
        let expected_status = if *expected {
            StatusCode::OK
        } else {
            StatusCode::FORBIDDEN
        };
        assert_eq!(
            resp.status(),
            expected_status,
            "terminal preset on {template}"
        );
    }
}

#[tokio::test]
async fn tier_matrix_dashboard_preset_never_reaches_pii() {
    let app = matrix_app();
    let matrix = preset_matrix(DASHBOARD_PRESET);
    for (template, expected) in &matrix {
        let resp = app
            .clone()
            .oneshot(req_with_claims(
                &concrete_url(template),
                claims(Some(
                    DASHBOARD_PRESET.iter().map(|k| k.to_string()).collect(),
                )),
            ))
            .await
            .unwrap();
        let expected_status = if *expected {
            StatusCode::OK
        } else {
            StatusCode::FORBIDDEN
        };
        assert_eq!(
            resp.status(),
            expected_status,
            "dashboard preset on {template}"
        );
    }
    // The PII route must be denied for the dashboard preset.
    let pii_resp = app
        .oneshot(req_with_claims(
            &concrete_url("/api/v1/sales/{id}"),
            claims(Some(
                DASHBOARD_PRESET.iter().map(|k| k.to_string()).collect(),
            )),
        ))
        .await
        .unwrap();
    assert_eq!(pii_resp.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn tier_matrix_grandfathered_token_without_claim_passes_everything() {
    let app = matrix_app();
    for entry in READ_KEY_MAP {
        let resp = app
            .clone()
            .oneshot(req_with_claims(&concrete_url(entry.path), claims(None)))
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::OK,
            "legacy full-read must pass {}",
            entry.path
        );
    }
}

#[tokio::test]
async fn tier_matrix_audit_preset_only_reads_audit_and_reports() {
    let app = matrix_app();
    let matrix = preset_matrix(AUDIT_PRESET);
    for (template, expected) in &matrix {
        let resp = app
            .clone()
            .oneshot(req_with_claims(
                &concrete_url(template),
                claims(Some(AUDIT_PRESET.iter().map(|k| k.to_string()).collect())),
            ))
            .await
            .unwrap();
        let expected_status = if *expected {
            StatusCode::OK
        } else {
            StatusCode::FORBIDDEN
        };
        assert_eq!(resp.status(), expected_status, "audit preset on {template}");
    }
}
/// Every `key` in [`READ_KEY_MAP`] must be a REGISTERED permission.
///
/// The map's keys are hand-typed literals, and the gate resolves them through
/// the registry, which fails CLOSED: an unregistered key denies. So a typo here
/// is not a crash — it is a route that silently 403s for every token, with
/// nothing in the failure naming the cause.
///
/// `validate_keys` cannot catch it: that function validates a TOKEN's claims at
/// mint time (`routes/tokens.rs:363`) and never sees this table. And
/// `permission_registry_tests` covers the permission CONSTANTS and the role
/// PRESETS — not the read-key map. So the one table deciding which key gates
/// which route was the only one of the three never checked against the registry.
#[test]
fn every_read_key_map_entry_names_a_registered_permission() {
    let mut unregistered: Vec<(&str, &str)> = Vec::new();
    for entry in READ_KEY_MAP {
        if !kasirmu_core::permission_registry::is_registered(entry.key) {
            unregistered.push((entry.path, entry.key));
        }
    }
    assert!(
        unregistered.is_empty(),
        "READ_KEY_MAP gates these routes with a permission the registry does not know, so \
         they 403 for every token: {unregistered:?}"
    );

    // Floor: a broken walk would make the assertion above vacuous.
    assert!(
        READ_KEY_MAP.len() >= 5,
        "the map must be walked in full, found {} entries",
        READ_KEY_MAP.len()
    );
}

/// Every key a preset grants must gate at least one route in
/// [`READ_KEY_MAP`] or [`WRITE_KEY_MAP`].
///
/// A preset key with no map entry is a DEAD GRANT: the token is minted carrying a
/// permission that opens nothing, so an operator who mints an `audit` token gets
/// one that can read no route at all. It is not a security hole — over-narrow,
/// never over-broad — but it is a contract the presets' own tests never checked,
/// because they assert the key LISTS and not what the keys reach.
///
/// The keys this currently excludes are pinned explicitly below rather than
/// silently allowed, so that wiring their routes is a deliberate edit here:
/// `reports:view` left the list when ADR-87 D3 routed the daily summary, and
/// the assertion made that shrink visible instead of letting a real grant
/// stay pinned as unusable.
#[test]
fn preset_keys_that_gate_no_route_are_pinned_explicitly() {
    // Grants that reach no route YET. Every one is a read key for a surface the
    // API does not serve (analytics and the audit trail are produced by the
    // cloud server's email bundle, not exposed as read-tier GETs).
    const NOT_YET_ROUTED: &[&str] = &["analytics:view", "audit:view"];

    let mut dead: Vec<&str> = Vec::new();
    for name in PRESET_NAMES {
        let preset = resolve_preset(name).unwrap();
        for key in preset {
            if READ_KEY_MAP.iter().any(|e| e.key == *key) {
                continue;
            }
            // A grantable/read-class write key gates a route too
            // (terminal's `products:upload_images`, ADR-87 D8).
            if WRITE_KEY_MAP.iter().any(|e| e.keys.contains(key)) {
                continue;
            }
            if !dead.contains(key) {
                dead.push(key);
            }
        }
    }
    dead.sort_unstable();
    let mut expected = NOT_YET_ROUTED.to_vec();
    expected.sort_unstable();
    assert_eq!(
        dead, expected,
        "the set of preset grants that open no route changed: a key here that is now \
         routed should be removed from NOT_YET_ROUTED (it works!), and a NEW key here \
         means a preset grants something unusable"
    );

    // Floor: the presets must actually have been walked.
    assert!(TERMINAL_PRESET.len() >= 4 && DASHBOARD_PRESET.len() >= 3);
}

// ── API-SALE-WRITE-UNSCOPED-01: a READ-TIER token must not write ─────

/// The gate mapped every READ route and let everything else through, so a token
/// minted with `read_preset: "terminal"` (or `dashboard`/`audit`) could POST a
/// sale and PATCH it to `completed`. That is the strongest write in the system and
/// the read tiers are sold as least privilege.
#[tokio::test]
async fn a_read_tier_token_cannot_post_a_sale() {
    let app = gate_app();
    let mut req = Request::builder()
        .method("POST")
        .uri("/api/v1/sales")
        .body(Body::empty())
        .unwrap();
    req.extensions_mut()
        .insert(claims(Some(vec!["products:read".into()])));
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(
        resp.status(),
        StatusCode::FORBIDDEN,
        "a read-scoped token must not create a sale"
    );
}

/// The same token must not reach a master-data write either — the map only
/// covered GETs, so nothing stopped it.
#[tokio::test]
async fn a_read_tier_token_cannot_write_master_data() {
    let app = gate_app();
    let mut req = Request::builder()
        .method("PUT")
        .uri("/api/v1/products")
        .body(Body::empty())
        .unwrap();
    req.extensions_mut()
        .insert(claims(Some(vec!["products:read".into()])));
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
}

/// The ONE write a terminal token still needs: its own memo ack channel.
/// Denying it would break message delivery to tablets, so the terminal-channel
/// classification is explicit (ADR-87 D7). Memo SYNC is a different door —
/// desktop-to-cloud replication, admin-only — and is refused below.
#[tokio::test]
async fn a_terminal_token_can_still_ack_its_memos() {
    let app = gate_app();
    let mut req = Request::builder()
        .method("POST")
        .uri("/api/v1/memos/memo-1/ack")
        .body(Body::empty())
        .unwrap();
    req.extensions_mut()
        .insert(claims(Some(vec!["products:read".into()])));
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

/// A legacy token (no `permissions` claim) keeps full reach — grandfathering is
/// deliberate, and this pins that the new arm does not touch it.
#[tokio::test]
async fn a_legacy_token_can_still_write() {
    let app = gate_app();
    let mut req = Request::builder()
        .method("POST")
        .uri("/api/v1/sales")
        .body(Body::empty())
        .unwrap();
    req.extensions_mut().insert(claims(None));
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

// ── ADR-75: legacy full-write is loopback-only ──────────────────────

fn method_req(method: &str, uri: &str, claims: ApiTokenClaims) -> Request<Body> {
    let mut req = Request::builder()
        .method(method)
        .uri(uri)
        .body(Body::empty())
        .unwrap();
    req.extensions_mut().insert(claims);
    req
}

/// D2 at the gate: every non-GET from a legacy token is refused on a
/// multi-tenant mount, including the terminal memo channel — that
/// exception belongs to scoped terminal tokens, not to unscoped ones.
#[tokio::test]
async fn adr75_legacy_write_refused_on_cloud_surface() {
    let app = gate_app_mount(crate::mount::MountSurface::Cloud);
    for (method, uri) in [
        ("POST", "/api/v1/sales"),
        (
            "PATCH",
            "/api/v1/sales/00000000-0000-0000-0000-000000000000/status",
        ),
        ("POST", "/api/v1/memos/sync"),
        ("DELETE", "/api/v1/products"),
    ] {
        let resp = app
            .clone()
            .oneshot(method_req(method, uri, claims(None)))
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            StatusCode::FORBIDDEN,
            "legacy {method} {uri} must be refused on a multi-tenant mount"
        );
        let body = axum::body::to_bytes(resp.into_body(), 1024).await.unwrap();
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["error"], "insufficient_scope");
        assert!(
            json["message"]
                .as_str()
                .unwrap_or_default()
                .contains("scoped token"),
            "refusal must name the scoped-token remedy: {json}"
        );
    }
}

/// D1 at the gate: legacy reads pass on the multi-tenant mount too.
#[tokio::test]
async fn adr75_legacy_read_passes_on_cloud_surface() {
    let app = gate_app_mount(crate::mount::MountSurface::Cloud);
    let resp = app
        .oneshot(req_with_claims("/api/v1/products", claims(None)))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
}

/// D3: scoped tokens are unchanged on the multi-tenant mount — mapped
/// reads still gate on their key and unmapped writes still refuse. The
/// memo ACK channel still passes; memo SYNC is admin-only since ADR-87
/// D7 (it was the broader half of the old terminal-write exception).
#[tokio::test]
async fn adr75_scoped_token_unchanged_on_cloud_surface() {
    let app = gate_app_mount(crate::mount::MountSurface::Cloud);
    let scoped = || claims(Some(vec!["products:read".into()]));

    let read = app
        .clone()
        .oneshot(req_with_claims("/api/v1/products", scoped()))
        .await
        .unwrap();
    assert_eq!(read.status(), StatusCode::OK);

    let write = app
        .clone()
        .oneshot(method_req("POST", "/api/v1/sales", scoped()))
        .await
        .unwrap();
    assert_eq!(write.status(), StatusCode::FORBIDDEN);

    let sync = app
        .clone()
        .oneshot(method_req("POST", "/api/v1/memos/sync", scoped()))
        .await
        .unwrap();
    assert_eq!(
        sync.status(),
        StatusCode::FORBIDDEN,
        "memo sync is admin-only (ADR-87 D7), even for a scoped token"
    );

    let ack = app
        .oneshot(method_req("POST", "/api/v1/memos/memo-1/ack", scoped()))
        .await
        .unwrap();
    assert_eq!(ack.status(), StatusCode::OK);
}

// ── ADR-87 D6/D7: write-scope gate (WRITE_KEY_MAP) ──────────────────
//
// Behaviour tests against the existing gate entry point. The probe router
// registers every mutating route template from lib.rs with an `any` handler,
// so the gate's verdict is the only thing under test (the handler gate
// replacement landed in slice 5 and is pinned in `write_auth_tests`, not
// modelled here).

/// Probe router carrying all 22 mutating templates plus one unmapped write.
fn write_gate_app(surface: crate::mount::MountSurface) -> Router {
    async fn ok_handler() -> StatusCode {
        StatusCode::OK
    }
    let any = axum::routing::any(ok_handler);
    let mut router = Router::new();
    for path in [
        "/api/v1/products",
        "/api/v1/products/{sku}/stock",
        "/api/v1/tax-rates",
        "/api/v1/exchange-rates",
        "/api/v1/exchange-rates/{id}",
        "/api/v1/sales",
        "/api/v1/sales/{id}/status",
        "/api/v1/images",
        "/api/v1/images:batch",
        "/api/v1/topology/plan",
        "/api/v1/memos/{memo_id}/ack",
        "/api/v1/tokens",
        "/api/v1/terminals",
        "/api/v1/terminals/{terminal_id}/revoke",
        "/api/v1/tokens/revoke",
        "/api/v1/tokens/revoke-all",
        "/api/v1/tenants/{tenant_id}/plan",
        "/api/v1/settings",
        "/api/v1/users",
        "/api/v1/topology/publish",
        "/api/v1/memos/sync",
        "/api/v1/unmapped-write",
    ] {
        router = router.route(path, any.clone());
    }
    router.layer(middleware::from_fn_with_state(
        surface,
        read_gate_middleware,
    ))
}

fn scoped(keys: &[&str]) -> ApiTokenClaims {
    claims(Some(keys.iter().map(|k| k.to_string()).collect()))
}

/// Drive one request through the gate; returns (status, JSON body or Null).
async fn gate_verdict(
    app: &Router,
    method: &str,
    uri: &str,
    claims: ApiTokenClaims,
) -> (StatusCode, serde_json::Value) {
    let resp = app
        .clone()
        .oneshot(method_req(method, uri, claims))
        .await
        .unwrap();
    let status = resp.status();
    let body = axum::body::to_bytes(resp.into_body(), 4096).await.unwrap();
    let json = serde_json::from_slice(&body).unwrap_or(serde_json::Value::Null);
    (status, json)
}

fn required_of(json: &serde_json::Value) -> Vec<String> {
    json["required"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|v| v.as_str().unwrap_or_default().to_string())
                .collect()
        })
        .unwrap_or_default()
}

/// Every grantable write passes with exactly its listed key(s) — no more.
#[tokio::test]
async fn grantable_writes_pass_with_exact_keys() {
    let app = write_gate_app(crate::mount::MountSurface::Loopback);
    for (method, uri, keys) in [
        ("POST", "/api/v1/products", &["products:create"][..]),
        (
            "PATCH",
            "/api/v1/products/SKU-1/stock",
            &["inventory:adjust"][..],
        ),
        ("POST", "/api/v1/tax-rates", &["reference:write"][..]),
        ("POST", "/api/v1/exchange-rates", &["reference:write"][..]),
        (
            "DELETE",
            "/api/v1/exchange-rates/rate-1",
            &["reference:write"][..],
        ),
        (
            "POST",
            "/api/v1/sales",
            &["sales:process", "sales:override_price"][..],
        ),
        (
            "PATCH",
            "/api/v1/sales/sale-1/status",
            &["sales:status_update"][..],
        ),
        ("PUT", "/api/v1/images", &["products:upload_images"][..]),
        ("POST", "/api/v1/images", &["products:upload_images"][..]),
        (
            "POST",
            "/api/v1/images:batch",
            &["products:upload_images"][..],
        ),
    ] {
        let (status, _) = gate_verdict(&app, method, uri, scoped(keys)).await;
        assert_eq!(status, StatusCode::OK, "{method} {uri} with {keys:?}");
    }
}

/// A missing grantable key is a 403 naming exactly the missing key(s).
#[tokio::test]
async fn grantable_write_missing_key_names_required() {
    let app = write_gate_app(crate::mount::MountSurface::Loopback);
    for keys in [&["products:read"][..], &[][..]] {
        let (status, json) = gate_verdict(&app, "POST", "/api/v1/products", scoped(keys)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "claim {keys:?}");
        assert_eq!(json["error"], "insufficient_scope");
        assert_eq!(required_of(&json), vec!["products:create".to_string()]);
    }
}

/// Sale create needs BOTH keys (price is client-supplied); holding one
/// names the other, holding neither names both in map order.
#[tokio::test]
async fn sales_create_needs_both_keys() {
    let app = write_gate_app(crate::mount::MountSurface::Loopback);
    for (keys, missing) in [
        (&["sales:process"][..], vec!["sales:override_price"]),
        (&["sales:override_price"][..], vec!["sales:process"]),
        (&[][..], vec!["sales:process", "sales:override_price"]),
    ] {
        let (status, json) = gate_verdict(&app, "POST", "/api/v1/sales", scoped(keys)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "claim {keys:?}");
        assert_eq!(json["error"], "insufficient_scope");
        assert_eq!(
            required_of(&json),
            missing.iter().map(|k| k.to_string()).collect::<Vec<_>>(),
            "claim {keys:?}"
        );
    }
}

/// Write scopes match by EXACT claim membership: a wildcard claim that
/// would satisfy `has_permission` must not satisfy a write.
#[tokio::test]
async fn wildcard_claim_does_not_satisfy_a_write() {
    let app = write_gate_app(crate::mount::MountSurface::Loopback);
    for (method, uri, keys, missing) in [
        (
            "POST",
            "/api/v1/sales",
            &["sales:*"][..],
            vec!["sales:process", "sales:override_price"],
        ),
        (
            "POST",
            "/api/v1/products",
            &["products:*"][..],
            vec!["products:create"],
        ),
        (
            "POST",
            "/api/v1/products",
            &["*"][..],
            vec!["products:create"],
        ),
    ] {
        let (status, json) = gate_verdict(&app, method, uri, scoped(keys)).await;
        assert_eq!(
            status,
            StatusCode::FORBIDDEN,
            "{method} {uri} claim {keys:?}"
        );
        assert_eq!(
            required_of(&json),
            missing.iter().map(|k| k.to_string()).collect::<Vec<_>>()
        );
    }
}

/// Topology plan is read-class despite POST: `topology:read` exactly.
#[tokio::test]
async fn topology_plan_is_read_class() {
    let app = write_gate_app(crate::mount::MountSurface::Loopback);
    let (status, _) = gate_verdict(
        &app,
        "POST",
        "/api/v1/topology/plan",
        scoped(&["topology:read"]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    for keys in [&["topology:write"][..], &["topology:*"][..], &[][..]] {
        let (status, json) =
            gate_verdict(&app, "POST", "/api/v1/topology/plan", scoped(keys)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "claim {keys:?}");
        assert_eq!(required_of(&json), vec!["topology:read".to_string()]);
    }
}

/// Memo ack is the terminal channel: the gate passes any scoped claim,
/// including an empty one — the handler's terminal-identity check is
/// the real gate there.
#[tokio::test]
async fn memo_ack_passes_gate_for_any_scoped_claim() {
    let app = write_gate_app(crate::mount::MountSurface::Loopback);
    for keys in [&[][..], &["products:read"][..]] {
        let (status, _) =
            gate_verdict(&app, "POST", "/api/v1/memos/memo-1/ack", scoped(keys)).await;
        assert_eq!(status, StatusCode::OK, "claim {keys:?}");
    }
}

/// Memo sync is admin-only: the old broader terminal-write exception
/// for sync is closed for scoped tokens.
#[tokio::test]
async fn memo_sync_refused_for_scoped_token() {
    let app = write_gate_app(crate::mount::MountSurface::Loopback);
    let (status, json) =
        gate_verdict(&app, "POST", "/api/v1/memos/sync", scoped(TERMINAL_PRESET)).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(json["error"], "insufficient_scope");
    assert_eq!(required_of(&json), Vec::<String>::new());
}

/// Admin-only writes refuse every scoped claim, even one smuggling the
/// in-app registry keys for those doors (they are not API scopes).
#[tokio::test]
async fn admin_only_writes_refused_even_with_smuggled_keys() {
    let app = write_gate_app(crate::mount::MountSurface::Loopback);
    let smuggled = scoped(&[
        "settings:edit",
        "topology:write",
        "staff:create",
        "terminals:register",
        "terminals:delete",
        "memo:write",
        "operator:impersonate",
        "sales:void",
        // …plus every grantable write key, for good measure.
        "products:create",
        "inventory:adjust",
        "reference:write",
        "sales:process",
        "sales:override_price",
        "sales:status_update",
        "products:upload_images",
        "topology:read",
    ]);
    for (method, uri) in [
        ("POST", "/api/v1/tokens"),
        ("POST", "/api/v1/terminals"),
        ("POST", "/api/v1/terminals/term-1/revoke"),
        ("POST", "/api/v1/tokens/revoke"),
        ("POST", "/api/v1/tokens/revoke-all"),
        ("PUT", "/api/v1/tenants/tenant-1/plan"),
        ("PUT", "/api/v1/settings"),
        ("POST", "/api/v1/users"),
        ("POST", "/api/v1/topology/publish"),
        ("POST", "/api/v1/memos/sync"),
    ] {
        let (status, json) = gate_verdict(&app, method, uri, smuggled.clone()).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{method} {uri}");
        assert_eq!(json["error"], "insufficient_scope", "{method} {uri}");
        assert_eq!(
            required_of(&json),
            Vec::<String>::new(),
            "{method} {uri} is never grantable, so no key is named"
        );
    }
}

/// An unmapped non-GET fails closed for scoped tokens.
#[tokio::test]
async fn unmapped_write_refused_fail_closed() {
    let app = write_gate_app(crate::mount::MountSurface::Loopback);
    let (status, json) = gate_verdict(
        &app,
        "POST",
        "/api/v1/unmapped-write",
        scoped(&["products:create", "sales:process", "sales:override_price"]),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(json["error"], "insufficient_scope");
    assert_eq!(required_of(&json), Vec::<String>::new());
}

/// Scoped write gating is mount-independent: the ADR-75 multi-tenant
/// refusal is about legacy tokens, not scoped ones.
#[tokio::test]
async fn scoped_write_gate_same_on_cloud_surface() {
    let app = write_gate_app(crate::mount::MountSurface::Cloud);
    let (status, _) = gate_verdict(
        &app,
        "POST",
        "/api/v1/products",
        scoped(&["products:create"]),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, json) = gate_verdict(&app, "POST", "/api/v1/products", scoped(&[])).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(required_of(&json), vec!["products:create".to_string()]);

    let (status, _) = gate_verdict(&app, "POST", "/api/v1/memos/memo-1/ack", scoped(&[])).await;
    assert_eq!(status, StatusCode::OK);
}

/// Legacy (`permissions: None`) behaviour is unchanged this slice:
/// full write on loopback (admin-only doors included — the handler
/// admin-key gate is their check), refused on multi-tenant.
#[tokio::test]
async fn legacy_write_behaviour_unchanged() {
    let loopback = write_gate_app(crate::mount::MountSurface::Loopback);
    for (method, uri) in [
        ("POST", "/api/v1/sales"),
        ("PUT", "/api/v1/settings"),
        ("POST", "/api/v1/memos/sync"),
        ("POST", "/api/v1/users"),
    ] {
        let (status, _) = gate_verdict(&loopback, method, uri, claims(None)).await;
        assert_eq!(status, StatusCode::OK, "legacy loopback {method} {uri}");
    }

    let multi = write_gate_app(crate::mount::MountSurface::Cloud);
    for (method, uri) in [
        ("POST", "/api/v1/sales"),
        ("PUT", "/api/v1/settings"),
        ("POST", "/api/v1/memos/sync"),
    ] {
        let (status, json) = gate_verdict(&multi, method, uri, claims(None)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "legacy multi {method} {uri}");
        assert_eq!(json["error"], "insufficient_scope");
        assert!(
            json["message"]
                .as_str()
                .unwrap_or_default()
                .contains("scoped token"),
            "legacy refusal keeps naming the remedy: {json}"
        );
    }
}

/// ADR-87 D8: the terminal preset gains `products:upload_images` so a
/// paired terminal can push images through the gate; dashboard/audit
/// carry no grantable write key.
#[tokio::test]
async fn terminal_preset_carries_upload_images() {
    assert!(
        TERMINAL_PRESET.contains(&"products:upload_images"),
        "terminal preset must carry products:upload_images (ADR-87 D8)"
    );
    let app = write_gate_app(crate::mount::MountSurface::Loopback);
    for (method, uri) in [
        ("PUT", "/api/v1/images"),
        ("POST", "/api/v1/images"),
        ("POST", "/api/v1/images:batch"),
    ] {
        let (status, _) = gate_verdict(&app, method, uri, scoped(TERMINAL_PRESET)).await;
        assert_eq!(status, StatusCode::OK, "terminal preset {method} {uri}");
    }
    for preset in [DASHBOARD_PRESET, AUDIT_PRESET] {
        for write_key in [
            "products:create",
            "inventory:adjust",
            "reference:write",
            "sales:process",
            "sales:override_price",
            "sales:status_update",
            "products:upload_images",
        ] {
            assert!(
                !preset.contains(&write_key),
                "read preset {preset:?} must not carry grantable write key {write_key}"
            );
        }
    }
}

/// Read-gate 403s name the missing key too, same `required` shape as
/// write refusals (error value stays `insufficient_scope`).
#[tokio::test]
async fn read_gate_403_names_required_key() {
    let app = gate_app();
    let resp = app
        .oneshot(req_with_claims(
            "/api/v1/sales/00000000-0000-0000-0000-000000000000",
            scoped(&["products:read"]),
        ))
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    let body = axum::body::to_bytes(resp.into_body(), 1024).await.unwrap();
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["error"], "insufficient_scope");
    assert_eq!(required_of(&json), vec!["sales:view".to_string()]);
}

// ── ADR-87 D6 census: every mutating route is classified ────────────

/// Extract every non-GET `(method, path)` the router registers, by
/// parsing `lib.rs` source (axum does not expose its route table; the
/// invariant is about the SOURCE that gets edited — same reasoning as
/// `every_get_route_is_gated_or_explicitly_public`).
///
/// Per `.route(` call: the path is the first quoted literal, and the
/// call body runs to the matching close paren (string-aware), so
/// chained `.post(...)` / `.put(...)` and `axum::routing::delete(...)`
/// forms are seen, and later code in the function is not.
fn mutating_routes_in_router_source() -> Vec<(String, String)> {
    let src = include_str!("lib.rs");
    let mut routes: Vec<(String, String)> = Vec::new();
    for part in src.split(".route(").skip(1) {
        // Path: first quoted literal in the call.
        let Some(open) = part.find('"') else { continue };
        let rest = &part[open + 1..];
        let Some(close) = rest.find('"') else {
            continue;
        };
        let path = rest[..close].to_string();

        // Call body: from just after `.route(` (depth 1) to the paren
        // that closes it, skipping string literals.
        let bytes = part.as_bytes();
        let mut depth = 1usize;
        let mut i = 0usize;
        let mut in_str = false;
        while i < bytes.len() && depth > 0 {
            match bytes[i] {
                b'"' if i == 0 || bytes[i - 1] != b'\\' => in_str = !in_str,
                b'(' if !in_str => depth += 1,
                b')' if !in_str => depth -= 1,
                _ => {}
            }
            i += 1;
        }
        let body = &part[..i];

        for (token, method) in [
            ("post(", "POST"),
            ("put(", "PUT"),
            ("patch(", "PATCH"),
            ("delete(", "DELETE"),
        ] {
            // Every occurrence whose preceding byte is not an identifier
            // char, so `target_post(` does not count but `post(`,
            // `.post(` and `axum::routing::delete(` all do.
            let mut from = 0usize;
            while let Some(at) = body[from..].find(token) {
                let at = from + at;
                let prev_ok = at == 0
                    || !(body.as_bytes()[at - 1].is_ascii_alphanumeric()
                        || body.as_bytes()[at - 1] == b'_');
                if prev_ok {
                    routes.push((method.to_string(), path.clone()));
                }
                from = at + token.len();
            }
        }
    }
    routes
}

#[test]
fn every_mutating_route_is_classified() {
    use std::collections::BTreeSet;

    let routed: BTreeSet<(String, String)> =
        mutating_routes_in_router_source().into_iter().collect();
    let mapped: BTreeSet<(String, String)> = WRITE_KEY_MAP
        .iter()
        .map(|e| (e.method.to_string(), e.path.to_string()))
        .collect();

    // Exact set equality: no unclassified route, no stale entry.
    assert_eq!(
        routed,
        mapped,
        "WRITE_KEY_MAP must classify every mutating route exactly once \
         (ADR-87 D6): routed-only = {:?}, mapped-only = {:?}",
        routed.difference(&mapped).collect::<Vec<_>>(),
        mapped.difference(&routed).collect::<Vec<_>>()
    );
    // No duplicates hiding inside the set equality, and the D7 census
    // counts hold: 22 = 10 grantable + 1 read-class + 1 terminal + 10 admin
    // (the tenth grantable is the `images:batch` alias, ADR-87 D8).
    assert_eq!(WRITE_KEY_MAP.len(), 22, "D7 census total");
    assert_eq!(mapped.len(), WRITE_KEY_MAP.len(), "duplicate map entries");
    for (class, expected) in [
        (WriteClass::Grantable, 10),
        (WriteClass::ReadClass, 1),
        (WriteClass::TerminalChannel, 1),
        (WriteClass::AdminOnly, 10),
    ] {
        assert_eq!(
            WRITE_KEY_MAP.iter().filter(|e| e.class == class).count(),
            expected,
            "{class:?} count"
        );
    }

    // Every entry is reasoned; grantable/read-class keys are registered
    // (an unregistered key would 403 every token, silently); the other
    // classes carry no keys, so nothing can be minted against them.
    for entry in WRITE_KEY_MAP {
        assert!(
            !entry.reason.trim().is_empty(),
            "{} {} has no classification reason",
            entry.method,
            entry.path
        );
        match entry.class {
            WriteClass::Grantable | WriteClass::ReadClass => {
                assert!(
                    !entry.keys.is_empty(),
                    "{} {} is grantable but names no key",
                    entry.method,
                    entry.path
                );
                for key in entry.keys {
                    assert!(
                        kasirmu_core::permission_registry::is_registered(key),
                        "{} {} gates on unregistered key {key}",
                        entry.method,
                        entry.path
                    );
                }
            }
            WriteClass::TerminalChannel | WriteClass::AdminOnly => {
                assert!(
                    entry.keys.is_empty(),
                    "{} {} must carry no grantable key",
                    entry.method,
                    entry.path
                );
            }
        }
    }

    let grantable_keys: BTreeSet<&str> = WRITE_KEY_MAP
        .iter()
        .filter(|e| matches!(e.class, WriteClass::Grantable | WriteClass::ReadClass))
        .flat_map(|e| e.keys.iter().copied())
        .collect();

    // Dashboard/audit are read presets: zero grantable write keys.
    for preset in [DASHBOARD_PRESET, AUDIT_PRESET] {
        for key in preset {
            assert!(
                !grantable_keys.contains(key),
                "read preset {preset:?} carries grantable write key {key}"
            );
        }
    }

    // No preset may carry a never-grantable-associated in-app key.
    // These exist for in-app roles and are explicitly not API scopes
    // (ADR-87 D7); each is asserted registered so the list cannot rot
    // into naming keys that no longer exist.
    const NEVER_GRANTABLE_KEYS: &[&str] = &[
        "sales:void",
        "staff:create",
        "settings:edit",
        "topology:write",
        "terminals:register",
        "terminals:delete",
        "memo:write",
        "operator:impersonate",
    ];
    for key in NEVER_GRANTABLE_KEYS {
        assert!(
            kasirmu_core::permission_registry::is_registered(key),
            "never-grantable list names unregistered key {key} — update the list"
        );
        for name in PRESET_NAMES {
            let preset = resolve_preset(name).unwrap();
            assert!(
                !preset.contains(key),
                "preset {preset:?} carries never-grantable key {key}"
            );
        }
    }

    // Mint-allowlist shape (ADR-87 D8, enforced at mint by
    // validate_keys): the pending-read exceptions live in production
    // (PENDING_READ_EXCEPTIONS, the same list mint validation reads);
    // this census grades them. Dashboard/audit carry analytics/audit
    // reads whose routes have not landed yet (reports:view left the
    // list when ADR-87 D3 routed it); each exception must still be
    // unrouted and still carried by a preset, so the list shrinks
    // deliberately when the
    // routes land instead of rotting.
    let read_keys: BTreeSet<&str> = READ_KEY_MAP.iter().map(|e| e.key).collect();
    for (key, reason) in PENDING_READ_EXCEPTIONS {
        assert!(!reason.trim().is_empty(), "exception {key} needs a reason");
        assert!(
            !read_keys.contains(key) && !grantable_keys.contains(key),
            "pending-read exception {key} is routed now — remove the exception"
        );
        assert!(
            PRESET_NAMES
                .iter()
                .any(|name| resolve_preset(name).unwrap().contains(key)),
            "pending-read exception {key} is carried by no preset — remove it"
        );
    }
    // Every preset key passes the same mint validation an explicit
    // list faces — one allowlist, graded here against the presets so
    // explicit mint can never be stricter than preset mint.
    for name in PRESET_NAMES {
        let preset = resolve_preset(name).unwrap();
        for key in preset {
            assert!(
                validate_keys(&[key.to_string()]).is_ok(),
                "preset {preset:?} key {key} is outside the mint allowlist \
                 (read map + grantable writes + named pending-read exceptions)"
            );
        }
    }
}

// ── Integration presets (ADR-87 D8, slice 5B) ───────────────────────

/// Exact contents of the four integration presets. `accounting` is
/// PII-bearing (sales/refunds reads); `ecommerce-sync` deliberately
/// lacks `sales:view` so an order-push credential cannot bulk-read
/// customer data, and carries neither half of the order-push pair
/// (`sales:process` + `sales:override_price` need an explicit grant).
#[test]
fn integration_presets_have_exact_contents() {
    assert_eq!(
        resolve_preset("accounting"),
        Some(&["sales:view", "inventory:view", "reports:view"][..])
    );
    assert_eq!(
        resolve_preset("inventory-sync"),
        Some(&["products:read", "inventory:view", "inventory:adjust"][..])
    );
    assert_eq!(
        resolve_preset("catalog-sync"),
        Some(
            &[
                "products:read",
                "products:create",
                "categories:read",
                "reference:read",
                "products:upload_images",
            ][..]
        )
    );
    assert_eq!(
        resolve_preset("ecommerce-sync"),
        Some(
            &[
                "products:read",
                "inventory:view",
                "inventory:adjust",
                "products:create",
                "sales:status_update",
            ][..]
        )
    );
    let ecommerce = resolve_preset("ecommerce-sync").unwrap();
    for absent in ["sales:view", "sales:process", "sales:override_price"] {
        assert!(
            !ecommerce.contains(&absent),
            "ecommerce-sync must not carry {absent} (ADR-87 D8)"
        );
    }
}

/// Every preset the mint doors name — the three read presets and the
/// four integration presets — resolves and passes the same mint
/// allowlist an explicit list faces; and the keys ruled into no
/// integration preset (`reference:write` is explicit-grant only,
/// `sales:override_price` pairs only with an explicit
/// `sales:process`, `topology:write` is never an API scope) appear
/// in none of them.
#[test]
fn every_named_preset_is_mint_allowlisted() {
    for name in [
        "terminal",
        "dashboard",
        "audit",
        "accounting",
        "inventory-sync",
        "catalog-sync",
        "ecommerce-sync",
    ] {
        let keys = resolve_preset(name).unwrap_or_else(|| panic!("preset {name} must resolve"));
        let owned: Vec<String> = keys.iter().map(|k| k.to_string()).collect();
        assert!(
            validate_keys(&owned).is_ok(),
            "preset {name} {keys:?} must pass mint validation"
        );
    }
    for name in [
        "accounting",
        "inventory-sync",
        "catalog-sync",
        "ecommerce-sync",
    ] {
        let keys = resolve_preset(name).unwrap();
        for forbidden in ["reference:write", "sales:override_price", "topology:write"] {
            assert!(
                !keys.contains(&forbidden),
                "integration preset {name} must not carry {forbidden}"
            );
        }
    }
}

// ── ADR-87 D8: image-push client path ↔ router contract ─────────────

/// The desktop image-push client posts batches to a path literal in
/// `platform/sync/src/image_push.rs`; the router must register exactly
/// that path for POST, classified grantable on
/// `products:upload_images`. This drift shipped once (client
/// `images:batch`, router only `images`), so the two sources are
/// pinned together here rather than by convention.
#[test]
fn image_push_client_batch_path_is_registered_and_classified() {
    let client = include_str!("../../../platform/sync/src/image_push.rs");
    // The client's batch URL is a `"{}/api/v1/images:batch"` format
    // literal; extract the path half of the first such literal.
    let literal = client
        .split('"')
        .find(|part| part.ends_with("/api/v1/images:batch"))
        .expect("image_push.rs must carry the batch path literal");
    let client_path = literal.strip_prefix("{}").unwrap_or(literal);
    assert_eq!(client_path, "/api/v1/images:batch");

    let routed = mutating_routes_in_router_source();
    assert!(
        routed.contains(&("POST".to_string(), client_path.to_string())),
        "router must register POST {client_path} for the image-push client; \
         routed mutating routes: {routed:?}"
    );
    let entry = WRITE_KEY_MAP
        .iter()
        .find(|e| e.method == "POST" && e.path == client_path)
        .expect("batch alias must be classified in WRITE_KEY_MAP");
    assert_eq!(entry.class, WriteClass::Grantable);
    assert_eq!(entry.keys, &["products:upload_images"]);
}
