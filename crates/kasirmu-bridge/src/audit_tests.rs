use super::*;

use crate::testing::seeded_row_reaches_a_paid_tier;
use crate::testing::seeded_row_verdict_for_tier;
use crate::testing::{FAIL_CLOSED_GATES_LOCKED, FAIL_CLOSED_STATE, FAIL_CLOSED_TIER, TestBridge};
use kasirmu_core::subscription::TenantSubscription;

// ── AuditEntryDto ───────────────────────────────────────────────────

#[test]
fn audit_entry_dto_serialize() {
    let dto = AuditEntryDto {
        id: "a2".into(),
        user_id: "u2".into(),
        action: "login".into(),
        target_type: None,
        target_id: None,
        details: String::default(),
        outcome: "success".into(),
        created_at: "2025-02-01T00:00:00.000Z".into(),
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["action"], "login");
    assert!(json["target_type"].is_null());
}

// ── ListAuditLogArgs ────────────────────────────────────────────────

#[test]
fn list_audit_log_args_deserialize_minimal() {
    let json = r#"{}"#;
    let args: ListAuditLogArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.limit, 100);
    assert_eq!(args.offset, 0);
}

#[test]
fn list_audit_log_args_deserialize_full() {
    let json = r#"{"limit":50,"offset":10}"#;
    let args: ListAuditLogArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.limit, 50);
    assert_eq!(args.offset, 10);
}

#[test]
fn list_audit_log_args_debug() {
    let args = ListAuditLogArgs {
        limit: 25,
        offset: 0,
    };
    let d = format!("{args:?}");
    assert!(d.contains("25"));
}

// ── Export (AUD-09) ────────────────────────────────────────────

#[test]
fn export_args_deserialize_camel_case() {
    let json = r#"{"outcome":"failure","query":"sale"}"#;
    let args: ExportAuditLogArgs = serde_json::from_str(json).unwrap();
    assert_eq!(args.outcome.as_deref(), Some("failure"));
    assert_eq!(args.query.as_deref(), Some("sale"));
}

#[test]
fn export_args_deserialize_empty() {
    let json = r#"{}"#;
    let args: ExportAuditLogArgs = serde_json::from_str(json).unwrap();
    assert!(args.outcome.is_none());
    assert!(args.query.is_none());
}

#[test]
fn csv_row_quotes_embedded_quotes_and_commas() {
    // RFC-4180: embedded quotes are doubled; every field is quoted.
    let row = csv_row(&["a\"b", "c,d", "plain"]);
    assert_eq!(row, "\"a\"\"b\",\"c,d\",\"plain\"");
}

#[test]
fn csv_row_neutralises_formula_cells_after_leading_whitespace_or_control() {
    // Spreadsheets trim leading whitespace/control characters before
    // deciding a cell is a formula, so the neutralising quote must go at
    // the very start of the cell, before that padding.
    let row = csv_row(&[
        "=2+5",
        " =2+5",
        "\t@SUM(A1)",
        "\u{1}+2",
        "-2",
        "|calc",
        "%calc",
        " plain",
        "",
    ]);
    assert_eq!(
        row,
        "\"'=2+5\",\"' =2+5\",\"'\t@SUM(A1)\",\"'\u{1}+2\",\"'-2\",\"'|calc\",\"'%calc\",\" plain\",\"\""
    );
}

#[test]
fn csv_row_empty_and_nullable_fields() {
    let row = csv_row(&["id-1", "", "user-1"]);
    assert_eq!(row, "\"id-1\",\"\",\"user-1\"");
}

#[test]
fn export_dto_serialize_has_all_fields() {
    let dto = AuditExportDto {
        csv: "\u{FEFF}id\n".into(),
        row_count: 1,
        generated_at: "2026-08-01T00:00:00.000Z".into(),
        requested_by: "user-1".into(),
    };
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["row_count"], 1);
    assert_eq!(json["requested_by"], "user-1");
    assert!(json["csv"].as_str().unwrap().starts_with('\u{FEFF}'));
}

// ── the Premium+ tier gate (fix: blocking_lock panicked in every command) ──
//
// `require_audit_tier` used `state.db.blocking_lock()` on a tokio Mutex.
// tokio 1.49 implements it as `future::block_on(self.lock())`, which panics
// unconditionally when the current thread is driving async tasks — so every
// audit command was a guaranteed panic on first real use. Nothing caught it:
// no Rust test called these commands, and the E2E dev-mock answers the invoke
// in JavaScript without running Rust. These are those missing tests, and they
// fail with the panic if the gate is ever reverted.

/// Global DB with an owner (all permissions) on the given tier.
fn seeded_conn(tier_key: &str) -> rusqlite::Connection {
    let conn = crate::testing::temp_conn();
    {
        let store = Store::new(&conn);
        store.seed_default_roles().unwrap();
    }
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "UPDATE tenant_subscription SET tier_key = ?1 WHERE tenant_id = 'default'",
        [tier_key],
    )
    .unwrap();
    conn
}

/// The tier projection behind the audit gate, asserted for whichever profile
/// is running — so BOTH legs gain an assertion, not just the release one.
///
/// `seeded_row_loads()` answers WHETHER the seeded subscription row verifies
/// in the running profile, never WHY it did not. A missing default row, an
/// unreadable table, a key that will not parse, the base64 reject this fixture
/// depends on and a genuine RSA mismatch all make it false, and the product's
/// fail-closed loaders project the same Free + `unavailable` for every one of
/// them (`entitlements.rs:280-300`). A release-side arm that asserted only the
/// projection could therefore read a BROKEN FIXTURE as a profile difference,
/// so the row's existence and its own verdict are pinned first, in both
/// profiles.
fn assert_gate_projection(conn: &rusqlite::Connection, stamped_tier: &str) {
    let row = TenantSubscription::load(conn, "default")
        .expect("the tenant_subscription read must succeed")
        .expect("the seeded default row must EXIST: `seeded_row_loads() == false` is also the answer for a lost seed, and a fixture fork must never be able to read a broken migration as a profile difference");
    assert_eq!(
        row.tier.tier_key(),
        stamped_tier,
        "the fixture's tier stamp must be on the row the gate is reading"
    );
    assert_eq!(
        row.verify_signature().is_ok(),
        seeded_row_verdict_for_tier(stamped_tier),
        "the row this fixture reads must be the row the fork's predicate is about"
    );

    let store = Store::new(conn);
    let ent = build_entitlements(&store, UsageCounts::default(), true);
    assert_eq!(
        ent.loaded,
        seeded_row_verdict_for_tier(stamped_tier),
        "the read model's loaded flag must agree with the load path"
    );
    if seeded_row_verdict_for_tier(stamped_tier) {
        // Debug: the sentinel verifies, so the stamped tier reaches the gate.
        assert_eq!(
            ent.tier.tier_key(),
            stamped_tier,
            "a verifying row must project the tier the fixture stamped"
        );
    } else {
        // Release: the FAIL-CLOSED PROJECTION, named through the shared consts
        // rather than remembered strings. This is the leg the fixture used to
        // pretend did not exist.
        assert_eq!(
            ent.state.as_str(),
            FAIL_CLOSED_STATE,
            "the gate must project the harness's fail-closed state"
        );
        assert_eq!(
            ent.tier.tier_key(),
            FAIL_CLOSED_TIER,
            "the gate must project the harness's fail-closed tier"
        );
        // Assert form ONLY, never `if FAIL_CLOSED_GATES_LOCKED { .. }`: the
        // const is `false` BECAUSE the gates are locked, so as a condition it
        // silently inverts the claim it pins. This spells the audit gate's own
        // predicate (`Premium | Enterprise`, audit.rs:275) through the const.
        assert_eq!(
            matches!(
                ent.tier,
                SubscriptionTier::Premium | SubscriptionTier::Enterprise
            ),
            FAIL_CLOSED_GATES_LOCKED,
            "the audit tier gate must be locked in the fail-closed projection"
        );
    }
}

/// An app whose `tok` session is the owner, with a real store DB behind it.
fn app_for(user_id: &str, role_id: &str, tier_key: &str) -> TestBridge {
    let conn = seeded_conn(tier_key);
    let bridge = TestBridge::new().with_conn(conn);
    bridge.sessions().write().unwrap().insert(
        "tok".into(),
        kasirmu_core::session::SessionContext::new(
            user_id.into(),
            role_id.into(),
            "terminal-1".into(),
            "default".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    bridge
}

#[tokio::test]
async fn list_command_passes_the_tier_gate_without_panicking() {
    let bridge = app_for("user-owner", "role-owner", "premium");
    let ctx = bridge.ctx();
    let page = list_audit_log_scoped(
        &ctx,
        "tok",
        ListAuditLogScopedArgs {
            limit: 50,
            outcome: None,
            query: None,
            before_created_at: None,
            before_id: None,
        },
    )
    .await;
    // SHAPE 1 (fork the expectation on the product fact) + SHAPE 2 (the
    // release leg asserts the fail-closed projection, so it GAINS rather than
    // only losing).
    //
    // `seeded_conn` stamps `tier_key = 'premium'` onto the migration-seeded
    // row and leaves that row's signature alone, so whether the gate can SEE
    // the stamp is exactly what `seeded_row_verdict_for_tier("premium")`
    // answers by running the product's load path: debug verifies the
    // BOOTSTRAP_FREE sentinel and reads premium, release rejects it and fails
    // closed to Free. Both halves are product facts; the fixture was only ever
    // dishonest in claiming the debug half for both profiles. A `free` stamp is
    // the OTHER curve since 19-09-26 - it loads in both profiles, so it takes
    // the load arm in both rather than this fork.
    //
    // What this does NOT do is weaken either leg: the panic the test exists
    // for is a `blocking_lock()` on a tokio Mutex, which aborts in BOTH
    // profiles, so pinning the release leg as a clean `Err` still fails the
    // instant the gate reverts — and the tier check below is what proves the
    // denial is the fail-closed read rather than an unrelated error.
    let db = ctx.lock_global().await;
    assert_gate_projection(&db, "premium");
    if seeded_row_reaches_a_paid_tier() {
        let page = page.expect("the seeded premium row verifies, so the gate must open");
        assert_eq!(page.total, 0);
    } else {
        assert!(
            matches!(page, Err(BridgeError::PermissionDenied(_))),
            "an unverifiable row must deny cleanly, not panic: {page:?}"
        );
    }
}

#[tokio::test]
async fn review_status_command_passes_the_tier_gate_without_panicking() {
    let bridge = app_for("user-owner", "role-owner", "premium");
    let ctx = bridge.ctx();
    let status = get_audit_review_status_scoped(&ctx, "tok").await;
    // Shape 1 + 2, same fork as `list_command_passes_the_tier_gate_*`: the
    // stamped tier is visible to the gate only while the seeded row verifies.
    // The no-panic pin (a `blocking_lock()` aborts in both profiles) is kept
    // in each leg.
    let db = ctx.lock_global().await;
    assert_gate_projection(&db, "premium");
    if seeded_row_reaches_a_paid_tier() {
        assert!(status.is_ok(), "{:?}", status.err());
    } else {
        assert!(
            matches!(status, Err(BridgeError::PermissionDenied(_))),
            "an unverifiable row must deny cleanly, not panic: {status:?}"
        );
    }
}

#[tokio::test]
async fn export_command_passes_the_tier_gate_without_panicking() {
    let bridge = app_for("user-owner", "role-owner", "premium");
    let ctx = bridge.ctx();
    let exported = export_audit_log_scoped(
        &ctx,
        "tok",
        ExportAuditLogArgs {
            outcome: None,
            query: None,
        },
    )
    .await;
    // Shape 1 + 2, same fork as the sibling legs above.
    let db = ctx.lock_global().await;
    assert_gate_projection(&db, "premium");
    if seeded_row_reaches_a_paid_tier() {
        assert!(exported.is_ok(), "{:?}", exported.err());
    } else {
        assert!(
            matches!(exported, Err(BridgeError::PermissionDenied(_))),
            "an unverifiable row must deny cleanly, not panic: {exported:?}"
        );
    }
}

#[tokio::test]
async fn the_gate_still_denies_a_session_without_audit_view() {
    // Making the gate async must not have softened it: the permission check
    // still runs and still refuses.
    let bridge = app_for("user-owner", "role-owner", "premium");
    let ctx = bridge.ctx();
    let err = list_audit_log_scoped(
        &ctx,
        "tok",
        ListAuditLogScopedArgs {
            limit: 50,
            outcome: None,
            query: None,
            before_created_at: None,
            before_id: None,
        },
    )
    .await
    .err();
    // Shape 1 on the owner leg: the fixture's premium stamp is only visible
    // to the gate while the seeded row verifies, so debug opens and release
    // fails closed. The lite leg further down is what this test is NAMED for,
    // and it is kept honest on its own terms — in release the tier gate
    // answers first, which would otherwise let that leg pass for a reason that
    // has nothing to do with `audit:view`.
    let db = ctx.lock_global().await;
    assert_gate_projection(&db, "premium");
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    if seeded_row_reaches_a_paid_tier() {
        assert!(err.is_none(), "owner has audit:view: {err:?}");
    } else {
        assert!(
            matches!(err, Some(BridgeError::PermissionDenied(_))),
            "an unverifiable row must deny cleanly, not panic: {err:?}"
        );
    }

    let lite_conn = seeded_conn("premium");
    lite_conn.execute(
        r#"INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-lite', 'Lite', 'Limited', '["sales:view"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')"#,
        [],
    )
    .unwrap();
    lite_conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-lite', 'lite', 'hash', 'Lite', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let lite = TestBridge::new().with_conn(lite_conn);
    lite.sessions().write().unwrap().insert(
        "lite-tok".into(),
        kasirmu_core::session::SessionContext::new(
            "user-lite".into(),
            "role-lite".into(),
            "terminal-1".into(),
            "default".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    let lite_ctx = lite.ctx();
    let denied = list_audit_log_scoped(
        &lite_ctx,
        "lite-tok",
        ListAuditLogScopedArgs {
            limit: 50,
            outcome: None,
            query: None,
            before_created_at: None,
            before_id: None,
        },
    )
    .await;
    assert!(
        matches!(denied, Err(BridgeError::PermissionDenied(_))),
        "the gate must still refuse: {denied:?}"
    );
    // Shape 2's real work is HERE, on a leg that already went GREEN in
    // release. Gate order is tier-then-permission (`audit.rs:128-130`), so in
    // the fail-closed profile this denial comes from the TIER gate and the
    // `audit:view` check this test is named for never runs — the leg passes
    // for a reason unrelated to what it claims. Ask the permission gate
    // directly so the claim is proven in BOTH profiles:
    // `require_audit_permission` is the same gate the command calls one step
    // later, reached on its own.
    let direct = require_audit_permission(&lite_ctx, "user-lite", permissions::AUDIT_VIEW).await;
    assert!(
        matches!(direct, Err(BridgeError::PermissionDenied(_))),
        "a role without audit:view must be refused by the permission gate itself, not only by a tier gate standing in front of it: {direct:?}"
    );
    if seeded_row_reaches_a_paid_tier() {
        // And the tier gate must NOT be what rescued the owner: on a verifying
        // row the owner clears the tier gate, so the refusal above is the only
        // difference between the two sessions.
        let owner_tier = require_audit_tier(&ctx).await;
        assert!(owner_tier.is_ok(), "{:?}", owner_tier.err());
    }
}

// ── Slice 4: entitlement denial + query bounds ──────────────────────

#[tokio::test]
async fn audit_surfaces_refuse_below_premium_even_for_owner() {
    // Free loads in both profiles; Plus is denied in debug and fails
    // closed to Free in release — either way PermissionDenied, and the
    // message names the Premium requirement.
    for tier in ["plus", "pro"] {
        let bridge = app_for("user-owner", "role-owner", tier);
        let ctx = bridge.ctx();
        let denied = list_audit_log_scoped(
            &ctx,
            "tok",
            ListAuditLogScopedArgs {
                limit: 10,
                outcome: None,
                query: None,
                before_created_at: None,
                before_id: None,
            },
        )
        .await;
        match denied {
            Err(BridgeError::PermissionDenied(msg)) => {
                assert!(msg.contains("Premium"), "{tier}: {msg}");
            }
            other => panic!("{tier} must be entitlement-denied, got {other:?}"),
        }
        assert!(matches!(
            export_audit_log_scoped(
                &ctx,
                "tok",
                ExportAuditLogArgs {
                    outcome: None,
                    query: None
                },
            )
            .await,
            Err(BridgeError::PermissionDenied(_))
        ));
        assert!(matches!(
            mark_audit_reviewed_scoped(
                &ctx,
                "tok",
                MarkAuditReviewedArgs {
                    reviewed_through_created_at: "2026-01-01T00:00:00.000Z".into(),
                    reviewed_through_id: "a-1".into(),
                },
            )
            .await,
            Err(BridgeError::PermissionDenied(_))
        ));
    }
    // Free: the desktop dev upgrade promotes an active Free row to
    // Premium in debug builds only; release denies it like Plus/Pro.
    let free = app_for("user-owner", "role-owner", "free");
    let free_page = list_audit_log_scoped(
        &free.ctx(),
        "tok",
        ListAuditLogScopedArgs {
            limit: 10,
            outcome: None,
            query: None,
            before_created_at: None,
            before_id: None,
        },
    )
    .await;
    if cfg!(debug_assertions) {
        assert!(free_page.is_ok(), "dev upgrade: {free_page:?}");
    } else {
        assert!(
            matches!(free_page, Err(BridgeError::PermissionDenied(_))),
            "release Free must be denied: {free_page:?}"
        );
    }
    let bridge = app_for("user-owner", "role-owner", "premium");
    assert!(matches!(
        list_audit_log_scoped(
            &bridge.ctx(),
            "bad-token",
            ListAuditLogScopedArgs {
                limit: 10,
                outcome: None,
                query: None,
                before_created_at: None,
                before_id: None,
            },
        )
        .await,
        Err(BridgeError::InvalidSession)
    ));
}

#[test]
fn normalize_day_bound_refuses_garbage_and_rolls_the_month() {
    assert_eq!(
        normalize_day_bound("2026-01-31", false).unwrap(),
        "2026-01-31T00:00:00.000Z"
    );
    // Exclusive end bound: whole end day included via next midnight.
    assert_eq!(
        normalize_day_bound("2026-01-31", true).unwrap(),
        "2026-02-01T00:00:00.000Z"
    );
    assert_eq!(
        normalize_day_bound(" 2026-12-31 ", true).unwrap(),
        "2027-01-01T00:00:00.000Z"
    );
    for bad in ["", "31-01-2026", "2026-13-01", "2026-02-30", "yesterday"] {
        assert!(
            matches!(
                normalize_day_bound(bad, false),
                Err(BridgeError::Invalid(_))
            ),
            "{bad:?} must refuse"
        );
    }
}

#[tokio::test]
async fn security_event_query_bounds_clamp_and_cursor() {
    let conn = seeded_conn("premium");
    for i in 0..205 {
        conn.execute(
            "INSERT INTO audit_log (id, user_id, action, target_type, target_id, details, outcome, created_at)
             VALUES (?1, 'user-owner', 'login', NULL, NULL, '', ?2, ?3)",
            rusqlite::params![
                format!("a-{i:04}"),
                if i % 5 == 0 { "failure" } else { "success" },
                format!("2026-01-01T{:02}:{:02}:00.000Z", i / 60, i % 60),
            ],
        )
        .unwrap();
    }
    // A business row must never leak into the security page.
    conn.execute(
        "INSERT INTO audit_log (id, user_id, action, details, outcome, created_at)
         VALUES ('biz-1', 'user-owner', 'sale.completed', '', 'success', '2026-01-02T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let bridge = TestBridge::new().with_conn(conn);
    bridge.sessions().write().unwrap().insert(
        "tok".into(),
        kasirmu_core::session::SessionContext::new(
            "user-owner".into(),
            "role-owner".into(),
            "terminal-1".into(),
            "default".into(),
            "instance-1".into(),
            "pos".into(),
            None,
            0,
        ),
    );
    let ctx = bridge.ctx();
    let page = |limit: u64, outcome: Option<String>, before: Option<(String, String)>| {
        let ctx = bridge.ctx();
        async move {
            list_security_events_scoped(
                &ctx,
                "tok",
                ListSecurityEventsScopedArgs {
                    limit,
                    outcome,
                    query: None,
                    before_created_at: before.as_ref().map(|b| b.0.clone()),
                    before_id: before.map(|b| b.1),
                },
            )
            .await
        }
    };

    if !seeded_row_reaches_a_paid_tier() {
        // Release fail-closed leg: bounds are unreachable, denial is clean.
        assert!(matches!(
            page(10, None, None).await,
            Err(BridgeError::PermissionDenied(_))
        ));
        return;
    }

    // limit 0 clamps to 1; limit above the cap clamps to 200.
    let one = page(0, None, None).await.unwrap();
    assert_eq!(one.items.len(), 1);
    assert_eq!(one.total, 205);
    assert!(one.has_more);
    let capped = page(10_000, None, None).await.unwrap();
    assert_eq!(capped.items.len(), 200);
    assert!(capped.has_more);
    assert!(capped.items.iter().all(|e| e.action == "login"));

    // Keyset cursor walks strictly older; last page has no successor.
    let last = capped.items.last().unwrap();
    let rest = page(200, None, Some((last.created_at.clone(), last.id.clone())))
        .await
        .unwrap();
    assert_eq!(rest.items.len(), 5);
    assert!(!rest.has_more);
    assert!(rest.items.iter().all(|e| e.created_at < last.created_at));

    // Outcome filter bounds the total, not just the page.
    let failures = page(200, Some("failure".into()), None).await.unwrap();
    assert_eq!(failures.total, 41);
    assert!(failures.items.iter().all(|e| e.outcome == "failure"));
    let _ = ctx;
}

// ── Slice 6: DTO validation sweep ───────────────────────────────────

#[test]
fn slice6_scoped_audit_args_deserialize_refuses_negative_and_overflow_limit() {
    // The scoped page size is u64: negative, overflow, float and string
    // limits must fail at the wire, never clamp into a valid page.
    for json in [
        r#"{"limit":-1}"#,
        r#"{"limit":18446744073709551616}"#,
        r#"{"limit":1.5}"#,
        r#"{"limit":"50"}"#,
        r#"{"limit":50,"outcome":42}"#,
    ] {
        let parsed: Result<ListAuditLogScopedArgs, _> = serde_json::from_str(json);
        assert!(parsed.is_err(), "{json} must not deserialize");
    }
    // Absent limit defaults; an explicit zero is a clamp case for the
    // store query ([1, 200]), not a deserialize refusal.
    let args: ListAuditLogScopedArgs = serde_json::from_str("{}").unwrap();
    assert_eq!(args.limit, 100);
    let args: ListAuditLogScopedArgs = serde_json::from_str(r#"{"limit":0}"#).unwrap();
    assert_eq!(args.limit, 0);

    for json in [r#"{"limit":-5}"#, r#"{"limit":18446744073709551616}"#] {
        let parsed: Result<ListSecurityEventsScopedArgs, _> = serde_json::from_str(json);
        assert!(parsed.is_err(), "{json} must not deserialize");
    }
}

// ── Slice 22d: audit doors ──────────────────────────────────────────

fn s22d_store_conn(bridge: &TestBridge) -> std::sync::Arc<std::sync::Mutex<rusqlite::Connection>> {
    bridge.ctx().resolve_scope("tok").unwrap().1
}

/// Seed rows into the STORE audit log (the file the scoped commands read),
/// as `(id, action, target_type, target_id, details, outcome, created_at)`.
#[allow(clippy::type_complexity)]
fn s22d_seed_store(
    bridge: &TestBridge,
    rows: &[(&str, &str, Option<&str>, Option<&str>, &str, &str, &str)],
) {
    let conn = s22d_store_conn(bridge);
    let db = conn.lock().unwrap();
    for (id, action, target_type, target_id, details, outcome, created_at) in rows {
        db.execute(
            "INSERT INTO audit_log (id, user_id, action, target_type, target_id, details, outcome, created_at)
             VALUES (?1, 'user-owner', ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![id, action, target_type, target_id, details, outcome, created_at],
        )
        .unwrap();
    }
}

fn s22d_list_args(
    limit: u64,
    outcome: Option<&str>,
    query: Option<&str>,
    before: Option<(&str, &str)>,
) -> ListAuditLogScopedArgs {
    ListAuditLogScopedArgs {
        limit,
        outcome: outcome.map(str::to_string),
        query: query.map(str::to_string),
        before_created_at: before.map(|b| b.0.to_string()),
        before_id: before.map(|b| b.1.to_string()),
    }
}

/// In the paid-tier profile the door itself must answer; in the fail-closed
/// profile the tier gate answers first, and the assertion says so instead of
/// pretending the door was reached.
fn s22d_assert_internal_or_tier<T: std::fmt::Debug>(res: Result<T, BridgeError>, door: &str) {
    if seeded_row_reaches_a_paid_tier() {
        match res {
            Err(BridgeError::Internal(msg)) => {
                assert!(msg.contains("store db lock"), "{door}: {msg}")
            }
            other => panic!("{door}: a poisoned store lock must fault, got {other:?}"),
        }
    } else {
        assert!(
            matches!(res, Err(BridgeError::PermissionDenied(_))),
            "{door}: release denies at the tier gate first: {res:?}"
        );
    }
}

fn s22d_assert_invalid_or_tier<T: std::fmt::Debug>(res: Result<T, BridgeError>, door: &str) {
    if seeded_row_reaches_a_paid_tier() {
        assert!(
            matches!(res, Err(BridgeError::Invalid(_))),
            "{door}: malformed input must be Invalid, got {res:?}"
        );
    } else {
        assert!(
            matches!(res, Err(BridgeError::PermissionDenied(_))),
            "{door}: release denies at the tier gate first: {res:?}"
        );
    }
}

fn s22d_assert_db_or_tier<T: std::fmt::Debug>(res: Result<T, BridgeError>, door: &str) {
    if seeded_row_reaches_a_paid_tier() {
        assert!(
            matches!(
                res,
                Err(BridgeError::Core {
                    sub_kind: kasirmu_core::CoreErrorKind::Db,
                    ..
                })
            ),
            "{door}: a broken table must surface as a Db error, not an empty page: {res:?}"
        );
    } else {
        assert!(
            matches!(res, Err(BridgeError::PermissionDenied(_))),
            "{door}: release denies at the tier gate first: {res:?}"
        );
    }
}

#[tokio::test]
async fn slice22d_mark_reviewed_round_trip_counts_cursor_and_reaches_zero() {
    // The high-water mark is a (created_at, id) pair: entries sharing the
    // checkpoint timestamp but sorting after its id are still unreviewed.
    // And marking through the newest entry must reach a zero badge — the
    // `audit.review` event the mark itself writes is the act of reviewing,
    // not a new event awaiting review, or the badge could never clear.
    let bridge = app_for("user-owner", "role-owner", "premium");
    s22d_seed_store(
        &bridge,
        &[
            (
                "a-0",
                "sale.completed",
                None,
                None,
                "{}",
                "success",
                "2026-01-01T09:00:00.000Z",
            ),
            (
                "a-1",
                "sale.completed",
                None,
                None,
                "{}",
                "success",
                "2026-01-01T10:00:00.000Z",
            ),
            (
                "a-2",
                "sale.void",
                None,
                None,
                "{}",
                "success",
                "2026-01-01T10:00:00.000Z",
            ),
            (
                "a-3",
                "sale.completed",
                None,
                None,
                "{}",
                "success",
                "2026-01-01T10:00:00.000Z",
            ),
            (
                "a-4",
                "sale.completed",
                None,
                None,
                "{}",
                "success",
                "2026-01-01T11:00:00.000Z",
            ),
        ],
    );
    let ctx = bridge.ctx();
    let before = get_audit_review_status_scoped(&ctx, "tok").await;
    // An offset-form mark for the same instant as a-2: stored normalized to
    // the fixed-width UTC form the string comparisons rely on.
    let marked = mark_audit_reviewed_scoped(
        &ctx,
        "tok",
        MarkAuditReviewedArgs {
            reviewed_through_created_at: "2026-01-01T12:00:00.000+02:00".into(),
            reviewed_through_id: "a-2".into(),
        },
    )
    .await;
    let after = get_audit_review_status_scoped(&ctx, "tok").await;
    if seeded_row_reaches_a_paid_tier() {
        let before = before.expect("premium opens the status door");
        assert!(before.checkpoint.is_none());
        assert_eq!(
            before.unreviewed_count, 5,
            "no checkpoint: everything counts"
        );
        let marked = marked.expect("premium opens the mark door");
        assert_eq!(marked.store_id, "default");
        assert_eq!(marked.reviewer_user_id, "user-owner");
        assert_eq!(
            marked.reviewed_through_created_at,
            "2026-01-01T10:00:00.000Z"
        );
        assert_eq!(marked.reviewed_through_id, "a-2");
        assert!(!marked.id.is_empty());
        assert!(marked.reviewed_at.ends_with('Z'), "{}", marked.reviewed_at);
        let after = after.expect("status after mark");
        let cp = after.checkpoint.expect("the checkpoint just written");
        assert_eq!(cp.id, marked.id);
        assert_eq!(cp.reviewed_through_id, "a-2");
        assert_eq!(
            after.unreviewed_count, 2,
            "a-3 (same timestamp, later id) and a-4 remain; the audit.review \
             event the mark wrote must not count against itself"
        );
        // Marking through the newest entry clears the badge entirely.
        mark_audit_reviewed_scoped(
            &ctx,
            "tok",
            MarkAuditReviewedArgs {
                reviewed_through_created_at: "2026-01-01T11:00:00.000Z".into(),
                reviewed_through_id: "a-4".into(),
            },
        )
        .await
        .expect("second mark");
        let cleared = get_audit_review_status_scoped(&ctx, "tok")
            .await
            .expect("status after second mark");
        assert_eq!(
            cleared.unreviewed_count, 0,
            "the badge must be reachable to zero"
        );
    } else {
        for res in [before.map(|_| ()), marked.map(|_| ()), after.map(|_| ())] {
            assert!(
                matches!(res, Err(BridgeError::PermissionDenied(_))),
                "release denies at the tier gate: {res:?}"
            );
        }
        // The cursor count itself, asked directly so the claim holds in
        // this profile too: save the same checkpoint through the store and
        // count strictly after its (created_at, id) pair.
        let conn = s22d_store_conn(&bridge);
        let db = conn.lock().unwrap();
        let store = Store::new(&db);
        store
            .save_review_checkpoint(&kasirmu_core::AuditReviewCheckpoint {
                id: "cp-s22d".into(),
                store_id: "default".into(),
                reviewer_user_id: "user-owner".into(),
                reviewed_at: "2026-01-01T12:00:00.000Z".into(),
                reviewed_through_created_at: "2026-01-01T10:00:00.000Z".into(),
                reviewed_through_id: "a-2".into(),
            })
            .unwrap();
        assert_eq!(
            store
                .count_audit_entries_after_cursor("2026-01-01T10:00:00.000Z", "a-2")
                .unwrap(),
            2,
            "a-3 and a-4; the audit.review event must not count"
        );
    }
}

#[test]
fn slice22d_normalize_day_bound_fixed_width_and_leap() {
    // Leap day is a real day only in a leap year.
    assert_eq!(
        normalize_day_bound("2024-02-29", false).unwrap(),
        "2024-02-29T00:00:00.000Z"
    );
    assert_eq!(
        normalize_day_bound("2024-02-29", true).unwrap(),
        "2024-03-01T00:00:00.000Z"
    );
    assert!(matches!(
        normalize_day_bound("2026-02-29", false),
        Err(BridgeError::Invalid(_))
    ));
    // The bound is compared as a fixed-width string in SQLite. A bound
    // that rolls into a five-digit year ("10000-01-01...") sorts BEFORE
    // every four-digit timestamp, so it would silently invert the range;
    // it must refuse instead. The last representable day still works as
    // an inclusive start, and the day before it as an exclusive end.
    assert_eq!(
        normalize_day_bound("9999-12-31", false).unwrap(),
        "9999-12-31T00:00:00.000Z"
    );
    assert_eq!(
        normalize_day_bound("9999-12-30", true).unwrap(),
        "9999-12-31T00:00:00.000Z"
    );
    for (day, end) in [
        ("9999-12-31", true),
        ("10000-01-01", false),
        ("10000-01-01", true),
    ] {
        assert!(
            matches!(normalize_day_bound(day, end), Err(BridgeError::Invalid(_))),
            "{day} end={end} must refuse rather than break fixed-width order"
        );
    }
}

#[tokio::test]
async fn slice22d_half_cursor_is_refused_not_restarted() {
    // A keyset cursor is a pair. Half a cursor silently restarting at the
    // first page would hand the caller duplicates dressed as progress.
    let bridge = app_for("user-owner", "role-owner", "premium");
    let ctx = bridge.ctx();
    for (created, id) in [
        (Some("2026-01-01T10:00:00.000Z"), None),
        (None, Some("a-2")),
        (Some(""), Some("")),
        (Some("2026-01-01T10:00:00.000Z"), Some("")),
    ] {
        let mut args = s22d_list_args(10, None, None, None);
        args.before_created_at = created.map(str::to_string);
        args.before_id = id.map(str::to_string);
        s22d_assert_invalid_or_tier(
            list_audit_log_scoped(&ctx, "tok", args).await,
            "list half-cursor",
        );
        s22d_assert_invalid_or_tier(
            list_security_events_scoped(
                &ctx,
                "tok",
                ListSecurityEventsScopedArgs {
                    limit: 10,
                    outcome: None,
                    query: None,
                    before_created_at: created.map(str::to_string),
                    before_id: id.map(str::to_string),
                },
            )
            .await,
            "security half-cursor",
        );
    }
}

#[tokio::test]
async fn slice22d_mark_reviewed_refuses_garbage_mark() {
    // A checkpoint is a high-water mark the badge trusts. A garbage
    // timestamp or empty id would suppress or scramble the count, so the
    // mark refuses before anything is written.
    let bridge = app_for("user-owner", "role-owner", "premium");
    s22d_seed_store(
        &bridge,
        &[(
            "a-1",
            "sale.completed",
            None,
            None,
            "{}",
            "success",
            "2026-01-01T10:00:00.000Z",
        )],
    );
    let ctx = bridge.ctx();
    for (created, id) in [
        ("not-a-date", "a-1"),
        ("2026-01-01", "a-1"),
        ("2026-13-01T10:00:00.000Z", "a-1"),
        ("", "a-1"),
        ("2026-01-01T10:00:00.000Z", ""),
        ("2026-01-01T10:00:00.000Z", "   "),
    ] {
        s22d_assert_invalid_or_tier(
            mark_audit_reviewed_scoped(
                &ctx,
                "tok",
                MarkAuditReviewedArgs {
                    reviewed_through_created_at: created.into(),
                    reviewed_through_id: id.into(),
                },
            )
            .await,
            "garbage mark",
        );
    }
    if seeded_row_reaches_a_paid_tier() {
        let status = get_audit_review_status_scoped(&ctx, "tok")
            .await
            .expect("status");
        assert!(status.checkpoint.is_none(), "no refused mark may persist");
        assert_eq!(status.unreviewed_count, 1);
    }
}

#[tokio::test]
async fn slice22d_list_and_export_filter_doors() {
    let bridge = app_for("user-owner", "role-owner", "premium");
    s22d_seed_store(
        &bridge,
        &[
            (
                "r-1",
                "sale.completed",
                Some("sale"),
                Some("s-1"),
                "{\"total\":10}",
                "success",
                "2026-01-01T09:00:00.000Z",
            ),
            (
                "r-2",
                "sale.void",
                Some("sale"),
                Some("s-2"),
                "=2+5,\"quoted\"",
                "failure",
                "2026-01-01T10:00:00.000Z",
            ),
            (
                "r-3",
                "login",
                None,
                None,
                "plain",
                "success",
                "2026-01-01T11:00:00.000Z",
            ),
            (
                "r-4",
                "sale.void",
                Some("sale"),
                Some("s-3"),
                "line1\nline2",
                "failure",
                "2026-01-01T12:00:00.000Z",
            ),
        ],
    );
    let ctx = bridge.ctx();
    if !seeded_row_reaches_a_paid_tier() {
        assert!(matches!(
            list_audit_log_scoped(&ctx, "tok", s22d_list_args(10, None, None, None)).await,
            Err(BridgeError::PermissionDenied(_))
        ));
        // The filter semantics behind the gate, asked of the store directly.
        let conn = s22d_store_conn(&bridge);
        let db = conn.lock().unwrap();
        let store = Store::new(&db);
        let (items, total, _) = store
            .list_audit_entries_filtered(Some("failure"), Some("void"), None, None, 10)
            .unwrap();
        assert_eq!((items.len(), total), (2, 2));
        assert_eq!(
            store
                .list_audit_entries_export(Some("failure"), None)
                .unwrap()
                .len(),
            2
        );
        return;
    }

    // Newest-first keyset walk over the store page.
    let first = list_audit_log_scoped(&ctx, "tok", s22d_list_args(2, None, None, None))
        .await
        .expect("first page");
    assert_eq!(first.total, 4);
    assert!(first.has_more);
    assert_eq!(
        first
            .items
            .iter()
            .map(|e| e.id.as_str())
            .collect::<Vec<_>>(),
        ["r-4", "r-3"]
    );
    assert!(first.items[1].target_type.is_none());
    let last = first.items.last().unwrap();
    let second = list_audit_log_scoped(
        &ctx,
        "tok",
        s22d_list_args(2, None, None, Some((&last.created_at, &last.id))),
    )
    .await
    .expect("second page");
    assert_eq!(
        second
            .items
            .iter()
            .map(|e| e.id.as_str())
            .collect::<Vec<_>>(),
        ["r-2", "r-1"]
    );
    assert!(!second.has_more);

    // Outcome + query narrow both the page and the total; DTO fields ride
    // through untouched.
    let voids = list_audit_log_scoped(
        &ctx,
        "tok",
        s22d_list_args(10, Some("failure"), Some("void"), None),
    )
    .await
    .expect("filtered page");
    assert_eq!((voids.items.len(), voids.total), (2, 2));
    let by_target = list_audit_log_scoped(&ctx, "tok", s22d_list_args(10, None, Some("s-2"), None))
        .await
        .expect("target query");
    assert_eq!(by_target.items.len(), 1);
    assert_eq!(by_target.items[0].target_type.as_deref(), Some("sale"));
    assert_eq!(by_target.items[0].outcome, "failure");

    // Filtered export: formula cell neutralised, quotes doubled, embedded
    // newline kept inside its quoted field, success row excluded.
    let exported = export_audit_log_scoped(
        &ctx,
        "tok",
        ExportAuditLogArgs {
            outcome: Some("failure".into()),
            query: None,
        },
    )
    .await
    .expect("filtered export");
    assert_eq!(exported.row_count, 2);
    assert_eq!(exported.requested_by, "user-owner");
    assert!(exported.csv.starts_with('\u{FEFF}'));
    assert!(
        exported.csv.contains("\"'=2+5,\"\"quoted\"\"\""),
        "{}",
        exported.csv
    );
    assert!(
        exported.csv.contains("\"line1\nline2\""),
        "{}",
        exported.csv
    );
    assert!(!exported.csv.contains("login"), "{}", exported.csv);

    // The handoff is itself auditable, with its filter scope recorded.
    let handoff = list_audit_log_scoped(
        &ctx,
        "tok",
        s22d_list_args(10, None, Some("system.export"), None),
    )
    .await
    .expect("handoff row");
    assert_eq!(handoff.items.len(), 1);
    assert!(
        handoff.items[0].details.contains("\"outcome\":\"failure\""),
        "{}",
        handoff.items[0].details
    );
    assert!(
        handoff.items[0].details.contains("\"row_count\":2"),
        "{}",
        handoff.items[0].details
    );
    let all = export_audit_log_scoped(
        &ctx,
        "tok",
        ExportAuditLogArgs {
            outcome: None,
            query: None,
        },
    )
    .await
    .expect("full export");
    assert_eq!(all.row_count, 5, "four seeded rows plus the first handoff");
    assert!(all.csv.contains("system.export"));
}

#[tokio::test]
async fn slice22d_poisoned_store_lock_refuses_every_audit_door() {
    let bridge = app_for("user-owner", "role-owner", "premium");
    let conn = s22d_store_conn(&bridge);
    let poisoner = std::thread::spawn(move || {
        let _guard = conn.lock().expect("store lock");
        panic!("scripted store lock poison");
    });
    assert!(poisoner.join().is_err());
    let ctx = bridge.ctx();
    s22d_assert_internal_or_tier(
        list_audit_log_scoped(&ctx, "tok", s22d_list_args(10, None, None, None)).await,
        "list",
    );
    s22d_assert_internal_or_tier(get_audit_review_status_scoped(&ctx, "tok").await, "status");
    s22d_assert_internal_or_tier(
        mark_audit_reviewed_scoped(
            &ctx,
            "tok",
            MarkAuditReviewedArgs {
                reviewed_through_created_at: "2026-01-01T10:00:00.000Z".into(),
                reviewed_through_id: "a-1".into(),
            },
        )
        .await,
        "mark",
    );
    s22d_assert_internal_or_tier(
        export_audit_log_scoped(
            &ctx,
            "tok",
            ExportAuditLogArgs {
                outcome: None,
                query: None,
            },
        )
        .await,
        "export",
    );
    // The security export reads the global DB first; its store-lock door is
    // the self-audit write, and it must fault rather than report a handoff
    // that was never recorded.
    s22d_assert_internal_or_tier(
        export_security_events_scoped(
            &ctx,
            "tok",
            ExportSecurityEventsArgs {
                actor: None,
                date_from: None,
                date_to: None,
            },
        )
        .await,
        "security export",
    );
}

#[tokio::test]
async fn slice22d_broken_store_tables_refuse_not_empty() {
    // audit_log gone: reads and the export fault as Db errors, and a mark
    // rolls its checkpoint back with the failed audit.review insert.
    let bridge = app_for("user-owner", "role-owner", "premium");
    {
        let conn = s22d_store_conn(&bridge);
        let db = conn.lock().unwrap();
        db.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE audit_log;")
            .unwrap();
    }
    let ctx = bridge.ctx();
    s22d_assert_db_or_tier(
        list_audit_log_scoped(&ctx, "tok", s22d_list_args(10, None, None, None)).await,
        "list without audit_log",
    );
    s22d_assert_db_or_tier(
        get_audit_review_status_scoped(&ctx, "tok").await,
        "status without audit_log",
    );
    s22d_assert_db_or_tier(
        export_audit_log_scoped(
            &ctx,
            "tok",
            ExportAuditLogArgs {
                outcome: None,
                query: None,
            },
        )
        .await,
        "export without audit_log",
    );
    s22d_assert_db_or_tier(
        mark_audit_reviewed_scoped(
            &ctx,
            "tok",
            MarkAuditReviewedArgs {
                reviewed_through_created_at: "2026-01-01T10:00:00.000Z".into(),
                reviewed_through_id: "a-1".into(),
            },
        )
        .await,
        "mark without audit_log",
    );
    if seeded_row_reaches_a_paid_tier() {
        let conn = s22d_store_conn(&bridge);
        let db = conn.lock().unwrap();
        let checkpoints: i64 = db
            .query_row("SELECT COUNT(*) FROM audit_review_checkpoints", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(checkpoints, 0, "the failed mark must roll back atomically");
    }

    // Checkpoint table gone: status and mark fault, the plain list (which
    // never reads checkpoints) still answers in the paid profile.
    let bridge = app_for("user-owner", "role-owner", "premium");
    {
        let conn = s22d_store_conn(&bridge);
        let db = conn.lock().unwrap();
        db.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE audit_review_checkpoints;")
            .unwrap();
    }
    let ctx = bridge.ctx();
    s22d_assert_db_or_tier(
        get_audit_review_status_scoped(&ctx, "tok").await,
        "status without checkpoints",
    );
    s22d_assert_db_or_tier(
        mark_audit_reviewed_scoped(
            &ctx,
            "tok",
            MarkAuditReviewedArgs {
                reviewed_through_created_at: "2026-01-01T10:00:00.000Z".into(),
                reviewed_through_id: "a-1".into(),
            },
        )
        .await,
        "mark without checkpoints",
    );
    if seeded_row_reaches_a_paid_tier() {
        let page = list_audit_log_scoped(&ctx, "tok", s22d_list_args(10, None, None, None))
            .await
            .expect("the list does not read checkpoints");
        assert_eq!(page.total, 0);
    }
}

#[tokio::test]
async fn slice22d_permission_split_view_vs_export() {
    // audit:view and audit:export are separate grants: a viewer (the
    // Auditor shape) reads and marks but cannot export; an exporter-only
    // session cannot read the log it exports from.
    let conn = seeded_conn("premium");
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
           ('role-view', 'View', 'View', '[\"audit:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
           ('role-export', 'Export', 'Export', '[\"audit:export\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
           ('user-view', 'view', 'hash', 'View', 'role-view', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
           ('user-export', 'export', 'hash', 'Export', 'role-export', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let bridge = TestBridge::new().with_conn(conn);
    for (token, user, role) in [
        ("tok-view", "user-view", "role-view"),
        ("tok-export", "user-export", "role-export"),
    ] {
        bridge.sessions().write().unwrap().insert(
            token.into(),
            kasirmu_core::session::SessionContext::new(
                user.into(),
                role.into(),
                "terminal-1".into(),
                "default".into(),
                "instance-1".into(),
                "pos".into(),
                None,
                0,
            ),
        );
    }
    let ctx = bridge.ctx();
    // The permission gate itself, profile-independent.
    assert!(
        require_audit_permission(&ctx, "user-view", permissions::AUDIT_VIEW)
            .await
            .is_ok()
    );
    assert!(matches!(
        require_audit_permission(&ctx, "user-view", permissions::AUDIT_EXPORT).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        require_audit_permission(&ctx, "user-export", permissions::AUDIT_VIEW).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(
        require_audit_permission(&ctx, "user-export", permissions::AUDIT_EXPORT)
            .await
            .is_ok()
    );

    if !seeded_row_reaches_a_paid_tier() {
        // Release: the tier gate stands in front of every door; the direct
        // gate assertions above carry the split claim in this profile.
        assert!(matches!(
            list_audit_log_scoped(&ctx, "tok-view", s22d_list_args(10, None, None, None)).await,
            Err(BridgeError::PermissionDenied(_))
        ));
        return;
    }
    assert!(
        list_audit_log_scoped(&ctx, "tok-view", s22d_list_args(10, None, None, None))
            .await
            .is_ok()
    );
    assert!(
        get_audit_review_status_scoped(&ctx, "tok-view")
            .await
            .is_ok()
    );
    assert!(matches!(
        export_audit_log_scoped(
            &ctx,
            "tok-view",
            ExportAuditLogArgs {
                outcome: None,
                query: None
            }
        )
        .await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        export_security_events_scoped(
            &ctx,
            "tok-view",
            ExportSecurityEventsArgs {
                actor: None,
                date_from: None,
                date_to: None
            },
        )
        .await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        list_audit_log_scoped(&ctx, "tok-export", s22d_list_args(10, None, None, None)).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(matches!(
        get_audit_review_status_scoped(&ctx, "tok-export").await,
        Err(BridgeError::PermissionDenied(_))
    ));
    assert!(
        export_audit_log_scoped(
            &ctx,
            "tok-export",
            ExportAuditLogArgs {
                outcome: None,
                query: None
            }
        )
        .await
        .is_ok()
    );
    assert!(
        export_security_events_scoped(
            &ctx,
            "tok-export",
            ExportSecurityEventsArgs {
                actor: None,
                date_from: None,
                date_to: None
            },
        )
        .await
        .is_ok()
    );
}

#[tokio::test]
async fn slice22d_enterprise_tier_opens_audit_gate() {
    let bridge = app_for("user-owner", "role-owner", "enterprise");
    let ctx = bridge.ctx();
    let tier = require_audit_tier(&ctx).await;
    let page = list_audit_log_scoped(&ctx, "tok", s22d_list_args(10, None, None, None)).await;
    let db = ctx.lock_global().await;
    assert_gate_projection(&db, "enterprise");
    drop(db);
    if seeded_row_reaches_a_paid_tier() {
        assert!(tier.is_ok(), "Enterprise is Premium+: {:?}", tier.err());
        assert!(page.is_ok(), "{page:?}");
    } else {
        assert!(matches!(tier, Err(BridgeError::PermissionDenied(_))));
        assert!(matches!(page, Err(BridgeError::PermissionDenied(_))));
    }
}

#[test]
fn slice22d_dto_and_args_doors() {
    // From-conversions carry every field, including the Some targets the
    // empty-page tests never reach.
    let dto = AuditEntryDto::from(kasirmu_core::AuditEntry {
        id: "a-9".into(),
        user_id: "user-9".into(),
        action: "sale.void".into(),
        target_type: Some("sale".into()),
        target_id: Some("s-9".into()),
        details: "{\"reason\":\"x\"}".into(),
        outcome: "failure".into(),
        created_at: "2026-01-01T10:00:00.000Z".into(),
    });
    let json = serde_json::to_value(&dto).unwrap();
    assert_eq!(json["target_type"], "sale");
    assert_eq!(json["target_id"], "s-9");
    assert_eq!(json["outcome"], "failure");

    let cp = ReviewCheckpointDto::from(kasirmu_core::AuditReviewCheckpoint {
        id: "cp-9".into(),
        store_id: "default".into(),
        reviewer_user_id: "user-9".into(),
        reviewed_at: "2026-01-02T10:00:00.000Z".into(),
        reviewed_through_created_at: "2026-01-01T10:00:00.000Z".into(),
        reviewed_through_id: "a-9".into(),
    });
    let status = AuditReviewStatusDto {
        checkpoint: Some(cp),
        unreviewed_count: 3,
    };
    let json = serde_json::to_value(&status).unwrap();
    assert_eq!(json["checkpoint"]["reviewed_through_id"], "a-9");
    assert_eq!(json["unreviewed_count"], 3);
    let page = AuditLogPageDto {
        items: vec![dto],
        total: 7,
        has_more: true,
    };
    let json = serde_json::to_value(&page).unwrap();
    assert_eq!(json["total"], 7);
    assert_eq!(json["has_more"], true);
    assert_eq!(json["items"][0]["id"], "a-9");

    // Wire shapes: camelCase in, missing required fields refused.
    let mark: MarkAuditReviewedArgs = serde_json::from_str(
        r#"{"reviewedThroughCreatedAt":"2026-01-01T10:00:00.000Z","reviewedThroughId":"a-9"}"#,
    )
    .unwrap();
    assert_eq!(mark.reviewed_through_id, "a-9");
    for bad in [
        r#"{}"#,
        r#"{"reviewedThroughCreatedAt":"2026-01-01T10:00:00.000Z"}"#,
        r#"{"reviewed_through_created_at":"2026-01-01T10:00:00.000Z","reviewed_through_id":"a-9"}"#,
    ] {
        assert!(
            serde_json::from_str::<MarkAuditReviewedArgs>(bad).is_err(),
            "{bad}"
        );
    }
    let sec: ExportSecurityEventsArgs =
        serde_json::from_str(r#"{"actor":"system","dateFrom":"2026-08-01","dateTo":"2026-08-05"}"#)
            .unwrap();
    assert_eq!(sec.actor.as_deref(), Some("system"));
    assert_eq!(sec.date_from.as_deref(), Some("2026-08-01"));
    assert_eq!(sec.date_to.as_deref(), Some("2026-08-05"));
    assert!(serde_json::from_str::<ExportSecurityEventsArgs>(r#"{"actor":42}"#).is_err());
    let scoped: ListAuditLogScopedArgs = serde_json::from_str(
        r#"{"limit":5,"outcome":"failure","query":"void","beforeCreatedAt":"2026-01-01T10:00:00.000Z","beforeId":"a-9"}"#,
    )
    .unwrap();
    assert_eq!(scoped.limit, 5);
    assert_eq!(scoped.before_id.as_deref(), Some("a-9"));

    // Formula triggers in first position, padding-only cells, and the
    // empty export shape.
    assert_eq!(
        csv_row(&["+2", "@SUM(A1)", "   ", "\u{1}"]),
        "\"'+2\",\"'@SUM(A1)\",\"   \",\"'\u{1}\""
    );
    assert_eq!(csv_row(&["\u{a0}=2+5"]), "\"'\u{a0}=2+5\"");
    assert_eq!(
        audit_csv(&[]),
        "\u{FEFF}id,created_at,user_id,action,target_type,target_id,outcome,details\n"
    );
    assert_eq!(default_limit(), 100);
    assert_eq!(default_limit_u64(), 100);
}

// ── Slice 33b: audit fault doors ────────────────────────────────────

#[test]
fn s33b_normalize_day_bound_signed_years_refuse_not_invert() {
    // Chrono parses years outside 0000..=9999 only in signed form, so
    // these spellings reach the range guard the unsigned "10000-01-01"
    // never does (that one dies in the parser). Each must refuse as
    // out of range: a five-digit bound sorts before every real
    // timestamp, a negative bound before the epoch form, and either
    // would silently invert the export window.
    for (day, end) in [
        ("+10000-01-01", false),
        ("+10000-01-01", true),
        ("-0001-01-01", false),
        // The successor rolls into year 0000, but the day the operator
        // named is still out of range.
        ("-0001-12-31", true),
    ] {
        let refused = normalize_day_bound(day, end);
        assert!(
            matches!(&refused, Err(BridgeError::Invalid(m)) if m.contains("date out of range")),
            "{day} end={end} must refuse out of range, got {refused:?}"
        );
    }
    // The last representable day has no successor at all. No spelling
    // of it survives the parser, so the refusal is pinned at the
    // parsed-day seam the door delegates to.
    for end in [true, false] {
        let refused = normalize_parsed_day_bound("last-day", chrono::NaiveDate::MAX, end);
        assert!(
            matches!(&refused, Err(BridgeError::Invalid(m)) if m.contains("date out of range")),
            "the last representable day end={end} must refuse, got {refused:?}"
        );
    }
    // The edges of the representable window still work, in the
    // fixed-width form the string comparison relies on.
    assert_eq!(
        normalize_day_bound("0000-01-01", false).unwrap(),
        "0000-01-01T00:00:00.000Z"
    );
    assert_eq!(
        normalize_day_bound("0000-12-31", true).unwrap(),
        "0001-01-01T00:00:00.000Z"
    );
}

/// A checkpoint exists, then the audit table breaks: the status door
/// must fault on the unreviewed count rather than report a badge
/// computed from nothing. The no-checkpoint arm of the same count is
/// pinned by the broken-table test above; this is the checkpoint arm,
/// where a swallowed fault would read as "all reviewed".
#[tokio::test]
async fn s33b_review_status_count_fault_refuses_not_zero() {
    let bridge = app_for("user-owner", "role-owner", "premium");
    s22d_seed_store(
        &bridge,
        &[(
            "a-1",
            "sale.completed",
            None,
            None,
            "{}",
            "success",
            "2026-01-01T10:00:00.000Z",
        )],
    );
    {
        let conn = s22d_store_conn(&bridge);
        let db = conn.lock().unwrap();
        Store::new(&db)
            .save_review_checkpoint(&kasirmu_core::AuditReviewCheckpoint {
                id: "cp-s33b".into(),
                store_id: "default".into(),
                reviewer_user_id: "user-owner".into(),
                reviewed_at: "2026-01-01T12:00:00.000Z".into(),
                reviewed_through_created_at: "2026-01-01T09:00:00.000Z".into(),
                reviewed_through_id: "a-0".into(),
            })
            .unwrap();
        // The checkpoint table stays readable; only the count's table
        // goes, so the fault lands in the checkpoint arm specifically.
        db.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE audit_log;")
            .unwrap();
    }
    let ctx = bridge.ctx();
    s22d_assert_db_or_tier(
        get_audit_review_status_scoped(&ctx, "tok").await,
        "status with checkpoint but no audit_log",
    );
    // The fault consumed nothing: the checkpoint is still the latest.
    let conn = s22d_store_conn(&bridge);
    let db = conn.lock().unwrap();
    let checkpoint = Store::new(&db)
        .latest_review_checkpoint()
        .unwrap()
        .expect("the checkpoint survives the refused status read");
    assert_eq!(checkpoint.id, "cp-s33b");
}

/// The export handoff row is part of the export: if recording it
/// fails, the export refuses instead of handing over a CSV whose
/// handoff was never audited. A trigger that aborts only the
/// `system.export` insert stands in for the write fault, so the read
/// half demonstrably succeeded first. The recorded filter scope is
/// pinned exactly, including a query that needs JSON escaping.
#[tokio::test]
async fn s33b_export_handoff_write_fault_refuses_the_export() {
    let bridge = app_for("user-owner", "role-owner", "premium");
    s22d_seed_store(
        &bridge,
        &[(
            "r-1",
            "sale.completed",
            Some("sale"),
            Some("s-1"),
            "{}",
            "success",
            "2026-01-01T09:00:00.000Z",
        )],
    );
    let ctx = bridge.ctx();
    let args = || ExportAuditLogArgs {
        outcome: Some("success".into()),
        query: Some("sale".into()),
    };
    let first = export_audit_log_scoped(&ctx, "tok", args()).await;
    {
        let conn = s22d_store_conn(&bridge);
        let db = conn.lock().unwrap();
        db.execute_batch(
            "CREATE TRIGGER s33b_block_handoff
             BEFORE INSERT ON audit_log
             WHEN NEW.action = 'system.export'
             BEGIN SELECT RAISE(ABORT, 's33b handoff blocked'); END;",
        )
        .unwrap();
    }
    let second = export_audit_log_scoped(&ctx, "tok", args()).await;
    if seeded_row_reaches_a_paid_tier() {
        let first = first.expect("the first export lands its handoff");
        assert_eq!(first.row_count, 1);
        match second {
            Err(BridgeError::Core {
                sub_kind: kasirmu_core::CoreErrorKind::Db,
                message,
                ..
            }) => assert!(
                message.contains("s33b handoff blocked"),
                "the refusal names the write fault: {message}"
            ),
            other => panic!("an unrecordable handoff must refuse the export, got {other:?}"),
        }
        // Exactly one handoff row — the refused export added none —
        // and it records the filter scope verbatim.
        let conn = s22d_store_conn(&bridge);
        let db = conn.lock().unwrap();
        let details: Vec<String> = {
            let mut stmt = db
                .prepare("SELECT details FROM audit_log WHERE action = 'system.export'")
                .unwrap();
            stmt.query_map([], |r| r.get(0))
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap()
        };
        assert_eq!(
            details,
            [r#"{"outcome":"success","query":"sale","row_count":1}"#.to_string()],
            "one handoff, with its exact filter scope"
        );
    } else {
        for res in [first.map(|_| ()), second.map(|_| ())] {
            assert!(
                matches!(res, Err(BridgeError::PermissionDenied(_))),
                "release denies at the tier gate: {res:?}"
            );
        }
        let conn = s22d_store_conn(&bridge);
        let db = conn.lock().unwrap();
        let handoffs: i64 = db
            .query_row(
                "SELECT COUNT(*) FROM audit_log WHERE action = 'system.export'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(handoffs, 0, "a denied export records no handoff");
    }
}
