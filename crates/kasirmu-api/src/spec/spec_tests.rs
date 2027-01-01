use super::*;

/// Walk every string in `v` shaped like `#/components/...` and collect
/// the JSON pointer it implies.
fn collect_refs(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Object(map) => {
            for child in map.values() {
                collect_refs(child, out);
            }
        }
        Value::Array(arr) => {
            for child in arr {
                collect_refs(child, out);
            }
        }
        Value::String(s) if s.starts_with("#/components/") => {
            out.push(s.clone());
        }
        _ => {}
    }
}

/// Resolve a `#/components/schemas/Foo/bar` pointer against the spec.
fn ref_resolves(spec: &Value, pointer: &str) -> bool {
    let mut cur = spec;
    for seg in pointer.trim_start_matches("#/").split('/') {
        match cur.get(seg) {
            Some(next) => cur = next,
            None => return false,
        }
    }
    true
}

#[test]
fn base_spec_is_well_formed() {
    let spec = base_spec();
    assert_eq!(spec["openapi"], "3.1.0");
    assert!(spec["info"]["title"].is_string());
    assert!(!spec["paths"].as_object().unwrap().is_empty());
    assert!(spec["components"]["securitySchemes"]["bearerAuth"].is_object());
    // Round-trips through JSON without panic.
    let _ = serde_json::to_string(&spec).unwrap();
}

#[test]
fn every_base_operation_is_scoped_both() {
    let spec = base_spec();
    let paths = spec["paths"].as_object().unwrap();
    let mut count = 0usize;
    for (path, item) in paths {
        for (verb, op) in item.as_object().unwrap() {
            if !is_operation_key(verb) {
                continue;
            }
            count += 1;
            assert_eq!(
                op["x-oz-scope"],
                json!(SCOPE_BOTH),
                "{verb} {path} must carry x-oz-scope=both in the base document"
            );
        }
    }
    // Sanity floor: the shared surface is ~30 operations; a wholesale
    // annotate failure must fail loudly.
    assert!(count >= 25, "only {count} operations found — broken?");
}

#[test]
fn base_paths_are_the_shared_surface_only() {
    let spec = base_spec();
    let paths = spec["paths"].as_object().unwrap();
    for path in paths.keys() {
        assert!(
            path.starts_with("/api/v1/") || path == "/api/openapi.json",
            "base spec leaked cloud-only path {path}"
        );
    }
    // The self-documenting path is part of the shared surface.
    assert!(paths.contains_key("/api/openapi.json"));
}

#[test]
fn every_base_ref_resolves() {
    let spec = base_spec();
    let mut refs = Vec::new();
    collect_refs(&spec["paths"], &mut refs);
    collect_refs(&spec["components"]["schemas"], &mut refs);
    assert!(!refs.is_empty(), "no refs found — walker broken?");
    for pointer in &refs {
        assert!(
            ref_resolves(&spec, pointer),
            "dangling $ref {pointer} — schema moved out of the base document?"
        );
    }
}

#[test]
fn local_spec_injects_loopback_server_and_title() {
    let spec = local_spec(3099);
    assert_eq!(spec["info"]["title"], "kasir.mu Local Terminal API");
    assert_eq!(spec["servers"][0]["url"], "http://127.0.0.1:3099");
    // The shared path set plus the local-only operations
    // (ADR-87 D3): exactly one more path than the base document.
    let base = base_spec();
    assert_eq!(
        spec["paths"].as_object().unwrap().len(),
        base["paths"].as_object().unwrap().len() + 1
    );
}

#[test]
fn annotate_scope_skips_non_operation_keys() {
    let mut paths = json!({
        "/x": {
            "parameters": [{ "name": "p" }],
            "get": { "summary": "s" },
            "summary": "item summary"
        }
    });
    annotate_scope(&mut paths, "cloud");
    assert_eq!(paths["/x"]["get"]["x-oz-scope"], json!("cloud"));
    assert!(paths["/x"]["parameters"].get("x-oz-scope").is_none());
    assert!(paths["/x"]["summary"].get("x-oz-scope").is_none());
}

#[test]
fn pagination_parameters_live_in_components_parameters() {
    let spec = base_spec();
    // Parameter Objects must not sit under components/schemas — they
    // are not Schema Objects (review LOW-9).
    assert!(
        spec["components"]["schemas"]
            .get("PaginationParams")
            .is_none()
    );
    for name in [
        "PaginationLimit",
        "PaginationOffset",
        "PaginationSort",
        "PaginationOrder",
        "PaginationQ",
    ] {
        let p = &spec["components"]["parameters"][name];
        assert_eq!(p["in"], "query", "{name} must be a query Parameter Object");
        assert!(p["name"].is_string(), "{name} must carry its name");
    }
    // Every path-level $ref resolves — including the new pointers.
    let mut refs = Vec::new();
    collect_refs(&spec["paths"], &mut refs);
    assert!(
        refs.iter()
            .any(|r| r == "#/components/parameters/PaginationLimit"),
        "pagination refs were not moved: {refs:?}"
    );
    for r in &refs {
        assert!(ref_resolves(&spec, r), "unresolved {r}");
    }
}

#[test]
fn local_spec_has_no_dev_mode_affordance() {
    // Canary first: the shared document does mention dev mode, so the
    // strip has a target and a wording rename cannot pass silently.
    let base = serde_json::to_string(&base_spec()).unwrap();
    assert!(base.contains("open in dev mode"));
    let local = serde_json::to_string(&local_spec(3099)).unwrap();
    assert!(
        !local.contains("open in dev mode"),
        "desktop doc must not advertise open-in-dev minting"
    );
}

// ── Schema-vs-struct field correspondence ────────────────────────────
//
// This pins the class of drift that let `UserResponse` omit `pin_hash` while
// the handler returned the full `User`, and that separately let `CategoryDto`
// declare a `created_at` the struct does not have and `TaxRateResponse`
// declare a `tenant_id` it does not have. Review cannot catch this reliably —
// a schema and a struct live in different files and neither references the
// other — so the correspondence is asserted here against the TYPES.

/// Serialized field names of a value, sorted.
fn field_names<T: serde::Serialize>(value: &T) -> Vec<String> {
    let v = serde_json::to_value(value).expect("serialize");
    let mut names: Vec<String> = v
        .as_object()
        .expect("struct serializes to an object")
        .keys()
        .cloned()
        .collect();
    names.sort();
    names
}

/// Declared property names of a component schema, sorted.
fn schema_field_names(schema: &str) -> Vec<String> {
    let spec = base_spec();
    let mut names: Vec<String> = spec["components"]["schemas"][schema]["properties"]
        .as_object()
        .unwrap_or_else(|| panic!("schema {schema} has no properties"))
        .keys()
        .cloned()
        .collect();
    names.sort();
    names
}

/// A `Category` must serialize exactly the fields `CategoryDto` declares.
/// The schema previously named a `created_at` the struct does not have while
/// omitting the `icon` it does — drift in BOTH directions at once.
#[test]
fn category_dto_matches_the_struct() {
    let category = kasirmu_core::Category {
        id: "cat-1".into(),
        name: "Drinks".into(),
        colour: "#06b6d4".into(),
        icon: "cup".into(),
    };
    assert_eq!(
        schema_field_names("CategoryDto"),
        field_names(&category),
        "CategoryDto must declare exactly the fields Category serializes"
    );
}

/// A `TaxRate` must serialize exactly the fields `TaxRateResponse` declares.
/// The schema previously named a `tenant_id` the struct does not have while
/// omitting the `updated_at` it does.
#[test]
fn tax_rate_response_matches_the_struct() {
    let rate = kasirmu_core::tax_rate::TaxRate {
        id: "tax-1".into(),
        name: "VAT 10%".into(),
        rate_bps: 1000,
        is_default: true,
        is_inclusive: false,
        created_at: "2026-01-01T00:00:00Z".into(),
        updated_at: "2026-01-02T00:00:00Z".into(),
    };
    assert_eq!(
        schema_field_names("TaxRateResponse"),
        field_names(&rate),
        "TaxRateResponse must declare exactly the fields TaxRate serializes"
    );
}

/// Every schema property must be declared required, for the components whose
/// source struct has no optional members. A partial `required` list is how a
/// schema silently stops describing its own response.
#[test]
fn fully_populated_schemas_declare_every_property_required() {
    for schema in ["CategoryDto", "TaxRateResponse"] {
        let spec = base_spec();
        let props = schema_field_names(schema);
        let mut required: Vec<String> = spec["components"]["schemas"][schema]["required"]
            .as_array()
            .unwrap_or_else(|| panic!("schema {schema} declares no required list"))
            .iter()
            .map(|v| v.as_str().expect("required entries are strings").to_owned())
            .collect();
        required.sort();
        assert_eq!(
            required, props,
            "{schema}: every property must be required, since its source struct has no optional fields"
        );
    }
}

/// ADR-87 D1: `SaleDetail` must declare exactly the fields the
/// raw-status DTO serializes — the schema previously omitted
/// customer/user/payment fields the handler served.
#[test]
fn sale_detail_matches_the_dto() {
    let dto = crate::routes::integration_list::SaleDetailDto {
        id: "s-1".into(),
        status: "refunded".into(),
        total: kasirmu_core::Money {
            minor_units: 1000,
            currency: "IDR".parse().unwrap(),
        },
        line_count: 0,
        currency: "IDR".parse().unwrap(),
        payment_method: None,
        tendered_minor: None,
        user_id: None,
        created_at: "2026-01-01T00:00:00.000Z".into(),
        updated_at: "2026-01-01T00:00:00.000Z".into(),
        lines: Vec::new(),
        discount_percent: 0,
        discount_label: None,
        subtotal: kasirmu_core::Money {
            minor_units: 1000,
            currency: "IDR".parse().unwrap(),
        },
        tax_total: kasirmu_core::Money {
            minor_units: 0,
            currency: "IDR".parse().unwrap(),
        },
        customer_id: None,
        base_currency: None,
        base_total_minor: None,
        tender_rate_millionths: None,
        tip_minor: 0,
        service_charge_minor: 0,
        version: 1,
    };
    assert_eq!(
        schema_field_names("SaleDetail"),
        field_names(&dto),
        "SaleDetail must declare exactly the fields SaleDetailDto serializes"
    );
    // Raw status: no enum may close the value set.
    let spec = base_spec();
    assert!(
        spec["components"]["schemas"]["SaleDetail"]["properties"]["status"]
            .get("enum")
            .is_none(),
        "SaleDetail.status must not carry an enum — raw stored values surface verbatim"
    );
}

/// ADR-87 D1: the list envelopes and refund schema match their
/// serialized shapes exactly.
#[test]
fn list_envelopes_and_refund_detail_match_their_structs() {
    let sales = crate::routes::integration_list::ListSalesResponse {
        sales: Vec::new(),
        has_more: false,
        next_after: None,
    };
    assert_eq!(schema_field_names("ListSalesResponse"), field_names(&sales));
    let refunds = crate::routes::integration_list::ListRefundsResponse {
        refunds: Vec::new(),
        has_more: false,
        next_after: None,
    };
    assert_eq!(
        schema_field_names("ListRefundsResponse"),
        field_names(&refunds)
    );
    let refund = kasirmu_core::Refund {
        id: "r-1".into(),
        sale_id: "s-1".into(),
        total: kasirmu_core::Money {
            minor_units: 500,
            currency: "IDR".parse().unwrap(),
        },
        reason: String::default(),
        note: String::default(),
        processed_by: "cashier-1".into(),
        created_at: "2026-01-01T00:00:00.000Z".into(),
        lines: Vec::new(),
    };
    assert_eq!(schema_field_names("RefundDetail"), field_names(&refund));
}

/// ADR-87 D1 operations exist in the base (both-scope) document.
#[test]
fn sales_and_refunds_list_operations_are_in_the_base_spec() {
    let spec = base_spec();
    assert_eq!(
        spec["paths"]["/api/v1/sales"]["get"]["operationId"],
        json!("listSales")
    );
    assert_eq!(
        spec["paths"]["/api/v1/refunds"]["get"]["operationId"],
        json!("listRefunds")
    );
}

/// ADR-87 D2: the stock-snapshot schemas declare exactly the fields
/// the DTOs serialize, and the operation is in the base (both-scope)
/// document.
#[test]
fn stock_snapshot_schemas_match_the_dtos() {
    let location = crate::routes::inventory::StockLocationEntry {
        location_id: "loc-1".into(),
        location_name: "Store".into(),
        location_type: "store".into(),
        is_active: true,
        qty: 5,
        updated_at: "2026-01-01T00:00:00.000Z".into(),
    };
    assert_eq!(
        schema_field_names("StockLocationEntry"),
        field_names(&location)
    );
    let entry = crate::routes::inventory::StockSnapshotEntry {
        sku: "SKU-A".into(),
        name: "Alpha".into(),
        stock_qty: None,
        locations: Vec::new(),
    };
    assert_eq!(
        schema_field_names("StockSnapshotEntry"),
        field_names(&entry)
    );
    let page = crate::routes::inventory::StockSnapshotResponse {
        stock: Vec::new(),
        has_more: false,
        next_after: None,
        as_of: "2026-01-01T00:00:00.000Z".into(),
    };
    assert_eq!(
        schema_field_names("StockSnapshotResponse"),
        field_names(&page)
    );

    let spec = base_spec();
    assert_eq!(
        spec["paths"]["/api/v1/inventory/stock"]["get"]["operationId"],
        json!("getStockSnapshot")
    );
    assert_eq!(
        spec["paths"]["/api/v1/inventory/stock"]["get"]["x-oz-scope"],
        json!("both"),
        "stock snapshot is a both-scope operation (ADR-87 D2)"
    );
}

/// Declared property names of a component schema in `spec`, sorted.
fn schema_field_names_in(spec: &Value, schema: &str) -> Vec<String> {
    let mut names: Vec<String> = spec["components"]["schemas"][schema]["properties"]
        .as_object()
        .unwrap_or_else(|| panic!("schema {schema} has no properties"))
        .keys()
        .cloned()
        .collect();
    names.sort();
    names
}

/// ADR-87 D3 / SCOPE_LOCAL: the daily summary is documented ONLY in
/// the local document, tagged `x-oz-scope: "local"`; the base
/// (cloud-merged) document must not contain the path or its schemas
/// — a local-only operation leaking into the cloud spec would tell
/// integrators a route exists where it answers 404.
#[test]
fn daily_summary_is_local_scope_only() {
    let base = base_spec();
    assert!(
        base["paths"].get("/api/v1/reports/daily").is_none(),
        "base/cloud spec must not document the local-only daily summary"
    );
    for schema in [
        "DailySummaryResponse",
        "DailyRevenueRow",
        "PaymentMethodRow",
    ] {
        assert!(
            base["components"]["schemas"].get(schema).is_none(),
            "base/cloud spec must not carry local-only schema {schema}"
        );
    }
    // No base operation may carry the local scope.
    for (path, item) in base["paths"].as_object().unwrap() {
        for (verb, op) in item.as_object().unwrap() {
            if is_operation_key(verb) {
                assert_ne!(
                    op["x-oz-scope"],
                    json!("local"),
                    "{verb} {path} is local-scoped in the base document"
                );
            }
        }
    }

    let local = local_spec(3099);
    let op = &local["paths"]["/api/v1/reports/daily"]["get"];
    assert_eq!(op["operationId"], json!("getDailySummary"));
    assert_eq!(
        op["x-oz-scope"],
        json!("local"),
        "daily summary must carry x-oz-scope=local in the local document"
    );
    // Every local-document operation is both- or local-scoped, and
    // the local-scoped set is exactly the daily summary.
    let mut local_ops: Vec<String> = Vec::new();
    for (path, item) in local["paths"].as_object().unwrap() {
        for (verb, operation) in item.as_object().unwrap() {
            if !is_operation_key(verb) {
                continue;
            }
            let scope = operation["x-oz-scope"].as_str().unwrap_or_default();
            assert!(
                scope == "both" || scope == "local",
                "{verb} {path} has scope {scope:?} in the local document"
            );
            if scope == "local" {
                local_ops.push(format!("{} {path}", verb.to_uppercase()));
            }
        }
    }
    assert_eq!(local_ops, ["GET /api/v1/reports/daily"]);
    // The census constant names the same set, so the cloud drift
    // tests and this document cannot disagree about what is local.
    assert_eq!(LOCAL_ONLY_OPERATIONS, &[("GET", "/api/v1/reports/daily")]);
    assert_eq!(SCOPE_LOCAL, "local");

    // Every $ref in the local document resolves inside it.
    let mut refs = Vec::new();
    collect_refs(&local["paths"], &mut refs);
    collect_refs(&local["components"]["schemas"], &mut refs);
    for pointer in &refs {
        assert!(
            ref_resolves(&local, pointer),
            "dangling $ref {pointer} in the local document"
        );
    }
}

/// ADR-87 D3: the local-only schemas declare exactly the fields the
/// response DTOs serialize.
#[test]
fn daily_summary_schemas_match_the_dtos() {
    let local = local_spec(3099);
    let body = crate::routes::reports::DailySummaryResponse {
        from: "2026-07-10".into(),
        to: "2026-07-12".into(),
        utc_offset: "+07:00".into(),
        days: Vec::new(),
        payment_methods: Vec::new(),
    };
    assert_eq!(
        schema_field_names_in(&local, "DailySummaryResponse"),
        field_names(&body)
    );
    let day = kasirmu_core::db::reports::DailyRevenueRow {
        date: "2026-07-10".into(),
        total_minor: 150000,
        currency: "IDR".into(),
        sale_count: 2,
        cogs_minor: 0,
        gross_profit_minor: 150000,
        gross_margin_percent: 100.0,
        refund_minor: 0,
        net_revenue_minor: 150000,
    };
    assert_eq!(
        schema_field_names_in(&local, "DailyRevenueRow"),
        field_names(&day)
    );
    let method = kasirmu_core::db::reports::PaymentMethodRow {
        currency: "IDR".into(),
        payment_method: "cash".into(),
        total_minor: 110000,
        sale_count: 2,
    };
    assert_eq!(
        schema_field_names_in(&local, "PaymentMethodRow"),
        field_names(&method)
    );
}

// ── ADR-87 D6: machine-readable auth extensions ─────────────────────
//
// Every operation in the base (cloud-merged) and local documents must
// carry `x-auth-class`, `x-required-permissions`, `x-admin-key` and
// `x-legacy-full-access`, generated from READ_KEY_MAP / WRITE_KEY_MAP
// plus the reasoned non-map census below. This test is the
// independent expectation: it derives the map-backed rows from the
// maps themselves and pins the factor rows (master-data admin factor,
// admin-router, public/mint, operator writes) explicitly, so a spec
// operation without a classification, a map entry without a spec
// operation, a permission-list mismatch, or a wrong admin/legacy flag
// fails naming the operation.

type AuthExpectation = (&'static str, Vec<&'static str>, bool, bool);

fn expected_auth(local: bool) -> std::collections::BTreeMap<(String, String), AuthExpectation> {
    use crate::read_tiers::{READ_KEY_MAP, WRITE_KEY_MAP, WriteClass};
    let mut expected: std::collections::BTreeMap<(String, String), AuthExpectation> =
        std::collections::BTreeMap::new();
    let mut insert = |method: &str, path: &str, row: AuthExpectation| {
        let key = (method.to_string(), path.to_string());
        assert!(
            expected.insert(key.clone(), row).is_none(),
            "duplicate auth expectation for {} {}",
            key.0,
            key.1
        );
    };
    // Scoped reads: legacy full-read on every mount, no admin factor.
    for entry in READ_KEY_MAP {
        if entry.path == "/api/v1/reports/daily" && !local {
            continue; // SCOPE_LOCAL: absent from the base/cloud document
        }
        insert(
            entry.method,
            entry.path,
            ("scoped-read", vec![entry.key], false, true),
        );
    }
    // The five grantable master-data writes whose handler keeps the
    // admin factor for legacy tokens (routes/write_auth.rs census).
    const MASTER_DATA: &[(&str, &str)] = &[
        ("POST", "/api/v1/products"),
        ("PATCH", "/api/v1/products/{sku}/stock"),
        ("POST", "/api/v1/tax-rates"),
        ("POST", "/api/v1/exchange-rates"),
        ("DELETE", "/api/v1/exchange-rates/{id}"),
    ];
    for entry in WRITE_KEY_MAP {
        let row: AuthExpectation = match entry.class {
            WriteClass::Grantable if MASTER_DATA.contains(&(entry.method, entry.path)) => (
                "grantable-master-data-write",
                entry.keys.to_vec(),
                true,
                local,
            ),
            WriteClass::Grantable => ("grantable-write", entry.keys.to_vec(), false, local),
            WriteClass::ReadClass => ("read-class-write", entry.keys.to_vec(), false, local),
            WriteClass::TerminalChannel => ("terminal-channel", Vec::new(), false, false),
            WriteClass::AdminOnly => match (entry.method, entry.path) {
                // Public mint: admin-key path, or terminal client
                // credentials in the body (cloud only).
                ("POST", "/api/v1/tokens") => ("public-mint", Vec::new(), true, false),
                // Admin-router: X-Admin-Key only, no bearer authority.
                ("POST", "/api/v1/terminals")
                | ("POST", "/api/v1/terminals/{terminal_id}/revoke")
                | ("POST", "/api/v1/tokens/revoke")
                | ("POST", "/api/v1/tokens/revoke-all")
                | ("PUT", "/api/v1/tenants/{tenant_id}/plan")
                | ("PUT", "/api/v1/settings") => ("admin-key", Vec::new(), true, false),
                // Protected admin-only writes with an in-handler
                // admin factor: scoped refused at the gate, legacy
                // accepted only on the loopback mount, with the key.
                ("POST", "/api/v1/users") | ("POST", "/api/v1/memos/sync") => {
                    ("admin-only-write", Vec::new(), true, local)
                }
                // Protected admin-only write with NO admin factor:
                // scoped refused at the gate, legacy loopback-only.
                ("POST", "/api/v1/topology/publish") => {
                    ("operator-write", Vec::new(), false, local)
                }
                other => panic!("unclassified AdminOnly operation {other:?} in auth census"),
            },
        };
        insert(entry.method, entry.path, row);
    }
    // Non-map operations: public surface and the admin-router read.
    insert(
        "GET",
        "/api/v1/health",
        ("public", Vec::new(), false, false),
    );
    insert(
        "GET",
        "/api/openapi.json",
        ("public", Vec::new(), false, false),
    );
    insert(
        "GET",
        "/api/v1/settings",
        ("admin-key", Vec::new(), true, false),
    );
    expected
}

fn spec_operations(spec: &Value) -> std::collections::BTreeMap<(String, String), Value> {
    let mut ops = std::collections::BTreeMap::new();
    for (path, item) in spec["paths"].as_object().unwrap() {
        for (verb, op) in item.as_object().unwrap() {
            if is_operation_key(verb) {
                ops.insert((verb.to_uppercase(), path.clone()), op.clone());
            }
        }
    }
    ops
}

fn assert_auth_extensions(spec: &Value, local: bool) {
    let expected = expected_auth(local);
    let ops = spec_operations(spec);
    // Both directions: no unclassified spec operation, no classified
    // operation missing from the document.
    for key in ops.keys() {
        assert!(
            expected.contains_key(key),
            "{} {} has no auth classification (map/census entry missing)",
            key.0,
            key.1
        );
    }
    for key in expected.keys() {
        assert!(
            ops.contains_key(key),
            "{} {} is classified but absent from the spec document",
            key.0,
            key.1
        );
    }
    for ((method, path), (class, permissions, admin_key, legacy)) in &expected {
        let op = &ops[&(method.clone(), path.clone())];
        assert_eq!(
            op["x-auth-class"],
            json!(class),
            "{method} {path} x-auth-class"
        );
        assert_eq!(
            op["x-required-permissions"],
            json!(permissions),
            "{method} {path} x-required-permissions must equal the gate map"
        );
        assert_eq!(
            op["x-admin-key"],
            json!(admin_key),
            "{method} {path} x-admin-key"
        );
        assert_eq!(
            op["x-legacy-full-access"],
            json!(legacy),
            "{method} {path} x-legacy-full-access"
        );
    }
}

#[test]
fn every_operation_carries_machine_readable_auth() {
    let base = base_spec();
    assert_eq!(spec_operations(&base).len(), 41, "base operation census");
    assert_auth_extensions(&base, false);
    let local = local_spec(3099);
    assert_eq!(spec_operations(&local).len(), 42, "local operation census");
    assert_auth_extensions(&local, true);
    // SCOPE_LOCAL stays pinned: daily summary only in the local doc.
    assert!(base["paths"].get("/api/v1/reports/daily").is_none());
    assert_eq!(
        local["paths"]["/api/v1/reports/daily"]["get"]["x-required-permissions"],
        json!(["reports:view"])
    );
}

#[test]
fn security_schemes_match_the_mount() {
    let base = base_spec();
    let schemes = &base["components"]["securitySchemes"];
    assert_eq!(schemes["bearerAuth"]["scheme"], json!("bearer"));
    assert_eq!(schemes["bearerAuth"]["bearerFormat"], json!("JWT"));
    assert_eq!(schemes["adminKeyAuth"]["type"], json!("apiKey"));
    assert_eq!(schemes["adminKeyAuth"]["in"], json!("header"));
    assert_eq!(schemes["adminKeyAuth"]["name"], json!("X-Admin-Key"));
    // kasir_ keys are local-only: the cloud/base document must not
    // advertise key auth anywhere.
    assert!(
        schemes.get("apiKeyAuth").is_none(),
        "base/cloud spec must not advertise kasir_ API-key auth"
    );
    assert!(
        !serde_json::to_string(&base).unwrap().contains("apiKeyAuth"),
        "base/cloud spec must not reference apiKeyAuth"
    );

    let local = local_spec(3099);
    let schemes = &local["components"]["securitySchemes"];
    assert_eq!(schemes["apiKeyAuth"]["type"], json!("http"));
    assert_eq!(schemes["apiKeyAuth"]["scheme"], json!("bearer"));
    // A scoped-read operation accepts JWT or kasir_ key locally,
    // JWT only in the base document.
    assert_eq!(
        base["paths"]["/api/v1/products"]["get"]["security"],
        json!([{ "bearerAuth": [] }])
    );
    assert_eq!(
        local["paths"]["/api/v1/products"]["get"]["security"],
        json!([{ "bearerAuth": [] }, { "apiKeyAuth": [] }])
    );
    // Admin-router operations take the admin key and no bearer.
    assert_eq!(
        local["paths"]["/api/v1/settings"]["get"]["security"],
        json!([{ "adminKeyAuth": [] }])
    );
    // Public operations declare no security requirement.
    assert_eq!(
        local["paths"]["/api/v1/health"]["get"]["security"],
        json!([])
    );
    // The terminal channel and admin-only writes never accept a
    // kasir_ key (no terminal identity; scoped gate refusal).
    for (path, verb) in [
        ("/api/v1/memos/{memo_id}/ack", "post"),
        ("/api/v1/topology/revisions/pull", "get"),
    ] {
        assert_eq!(
            local["paths"][path][verb]["security"],
            json!([{ "bearerAuth": [] }]),
            "{verb} {path} must not advertise kasir_ key auth"
        );
    }
    // Admin-only JWT writes need bearer AND admin key together.
    assert_eq!(
        local["paths"]["/api/v1/users"]["post"]["security"],
        json!([{ "bearerAuth": [], "adminKeyAuth": [] }])
    );
    // Mint: admin-key path or (cloud only) terminal credentials in
    // the body; locally the terminal path is disabled.
    assert_eq!(
        base["paths"]["/api/v1/tokens"]["post"]["security"],
        json!([{ "adminKeyAuth": [] }, {}])
    );
    assert_eq!(
        local["paths"]["/api/v1/tokens"]["post"]["security"],
        json!([{ "adminKeyAuth": [] }])
    );
}

/// ADR-87 residual: a cloud-only operation with no census entry
/// fails loudly, naming the operation, instead of merging into the
/// cloud document without auth extensions.
#[test]
#[should_panic(expected = "POST /api/sync/teleport has no auth classification")]
fn annotate_auth_panics_naming_unclassified_cloud_operation() {
    let mut paths = json!({
        "/api/sync/teleport": { "post": { "operationId": "syncTeleport" } }
    });
    annotate_auth(&mut paths, MountSurface::Cloud);
}

/// Cloud-only operations classify on the cloud mount only: one
/// leaking into the loopback document is unclassified there.
#[test]
#[should_panic(expected = "POST /api/sync/push has no auth classification")]
fn annotate_auth_refuses_cloud_operation_on_loopback() {
    let mut paths = json!({
        "/api/sync/push": { "post": { "operationId": "syncPush" } }
    });
    annotate_auth(&mut paths, MountSurface::Loopback);
}
