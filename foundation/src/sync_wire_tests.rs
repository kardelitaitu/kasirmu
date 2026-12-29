use super::*;

#[test]
fn new_queue_item_sets_fields() {
    let item = OfflineQueueItem::new("complete_sale", r#"{"sale_id":"abc"}"#);
    assert_eq!(item.action, "complete_sale");
    assert_eq!(item.payload, r#"{"sale_id":"abc"}"#);
    assert!(!item.id.is_empty());
    assert!(item.created_at.contains('T'));
}

#[test]
fn queue_item_defaults_to_pending() {
    let item = OfflineQueueItem::new("void_sale", "{}");
    assert_eq!(item.status, OfflineQueueStatus::Pending);
    assert_eq!(item.retry_count, 0);
    assert!(item.last_error.is_none());
    assert!(item.synced_at.is_none());
}

#[test]
fn serde_roundtrip() {
    let item = OfflineQueueItem::new("complete_sale", r#"{"total":1000}"#);
    let json = serde_json::to_string(&item).unwrap();
    let deserialized: OfflineQueueItem = serde_json::from_str(&json).unwrap();
    assert_eq!(deserialized.id, item.id);
    assert_eq!(deserialized.action, item.action);
    assert_eq!(deserialized.payload, item.payload);
    assert_eq!(deserialized.status, item.status);
}

#[test]
fn status_roundtrip() {
    for (s, expected) in &[
        ("pending", OfflineQueueStatus::Pending),
        ("synced", OfflineQueueStatus::Synced),
        ("failed", OfflineQueueStatus::Failed),
    ] {
        assert_eq!(OfflineQueueStatus::from_stored_str(s), Some(*expected));
        assert_eq!(expected.as_stored_str(), *s);
    }
    assert_eq!(OfflineQueueStatus::from_stored_str("unknown"), None);
}

// ── OfflineQueueItem additional tests ────────────────────────────

#[test]
fn queue_item_debug_output() {
    let item = OfflineQueueItem::new("complete_sale", r#"{"total":1000}"#);
    let debug = format!("{item:?}");
    assert!(debug.contains("complete_sale"));
    assert!(debug.contains("Pending"));
    assert!(debug.contains(&item.id));
}

#[test]
fn queue_item_clone_eq() {
    let item = OfflineQueueItem::new("void_sale", "{}");
    let cloned = item.clone();
    assert_eq!(item, cloned);
    assert_eq!(item.id, cloned.id);
    assert_eq!(item.action, cloned.action);
    assert_eq!(item.payload, cloned.payload);
    assert_eq!(item.status, cloned.status);
    assert_eq!(item.retry_count, cloned.retry_count);
    assert_eq!(item.last_error, cloned.last_error);
}

#[test]
fn queue_item_json_field_names() {
    let item = OfflineQueueItem::new("complete_sale", r#"{"total":1000}"#);
    let json = serde_json::to_value(&item).unwrap();
    let obj = json.as_object().unwrap();
    assert!(obj.contains_key("id"));
    assert!(obj.contains_key("action"));
    assert!(obj.contains_key("payload"));
    assert!(obj.contains_key("status"));
    assert!(obj.contains_key("retry_count"));
    assert!(obj.contains_key("last_error"));
    assert!(obj.contains_key("created_at"));
    assert!(obj.contains_key("synced_at"));
}

#[test]
fn queue_item_with_error_field() {
    let mut item = OfflineQueueItem::new("void_sale", "{}");
    item.last_error = Some("timeout".into());
    let json = serde_json::to_string(&item).unwrap();
    let roundtripped: OfflineQueueItem = serde_json::from_str(&json).unwrap();
    assert_eq!(roundtripped.last_error, Some("timeout".into()));
}

// ── OfflineQueueStatus additional tests ──────────────────────────

#[test]
fn status_debug_output() {
    assert!(format!("{:?}", OfflineQueueStatus::Pending).contains("Pending"));
    assert!(format!("{:?}", OfflineQueueStatus::Synced).contains("Synced"));
    assert!(format!("{:?}", OfflineQueueStatus::Failed).contains("Failed"));
}

#[test]
fn status_serde_json_format() {
    assert_eq!(
        serde_json::to_value(OfflineQueueStatus::Pending).unwrap(),
        "pending"
    );
    assert_eq!(
        serde_json::to_value(OfflineQueueStatus::Synced).unwrap(),
        "synced"
    );
    assert_eq!(
        serde_json::to_value(OfflineQueueStatus::Failed).unwrap(),
        "failed"
    );
}

#[test]
fn status_serde_roundtrip() {
    for status in &[
        OfflineQueueStatus::Pending,
        OfflineQueueStatus::Synced,
        OfflineQueueStatus::Failed,
    ] {
        let json = serde_json::to_string(status).unwrap();
        let rt: OfflineQueueStatus = serde_json::from_str(&json).unwrap();
        assert_eq!(*status, rt);
    }
}

#[test]
fn status_from_stored_str_invalid_cases() {
    assert_eq!(OfflineQueueStatus::from_stored_str(""), None);
    assert_eq!(OfflineQueueStatus::from_stored_str("PENDING"), None);
    assert_eq!(OfflineQueueStatus::from_stored_str("  pending  "), None);
}

#[test]
fn status_as_stored_str_all_variants() {
    assert_eq!(OfflineQueueStatus::Pending.as_stored_str(), "pending");
    assert_eq!(OfflineQueueStatus::Synced.as_stored_str(), "synced");
    assert_eq!(OfflineQueueStatus::Failed.as_stored_str(), "failed");
}

// ── C49: the ONE queue-ordering rule ─────────────────────────────

/// The acceptance case: a LOW-priority item is queued FIRST, so the un-sorted
/// read (`ORDER BY created_at ASC`) puts it at the head and it would transmit
/// before the Critical one. After ordering, Critical leads.
#[test]
fn order_for_push_puts_critical_ahead_of_an_earlier_low_item() {
    let mut items = vec![
        OfflineQueueItem::with_priority("bulk", "{}", SyncPriority::Low),
        OfflineQueueItem::with_priority("money", "{}", SyncPriority::Critical),
        OfflineQueueItem::with_priority("catalog", "{}", SyncPriority::Normal),
    ];

    order_for_push(&mut items);

    let order: Vec<&str> = items.iter().map(|i| i.action.as_str()).collect();
    assert_eq!(
        order,
        vec!["money", "catalog", "bulk"],
        "Critical transmits before Normal, which before Low"
    );
}

/// THE determinism proof, and the reason the key is total rather than just
/// priority. Every item shares ONE priority tier AND ONE millisecond, so the
/// first two keys compare equal for every pair and only `id` can decide.
///
/// This is the case that a priority-only sort gets wrong: `created_at` is
/// millisecond precision, so such a batch would fall back to SQLite's
/// unspecified row order and could come back differently on the next read.
/// The assertion is not "this particular permutation" but "the SAME
/// permutation every time", checked over many independent shuffles of the same
/// item set — the sort must be a pure function of the key.
#[test]
fn order_for_push_is_deterministic_for_same_priority_same_millisecond_items() {
    const AT: &str = "2026-01-01T00:00:00.000Z";

    // One item set, with every timestamp pinned to the same millisecond.
    let items: Vec<OfflineQueueItem> = (0..12)
        .map(|i| {
            let mut item = OfflineQueueItem::with_priority(
                format!("action-{i}"),
                "{}",
                SyncPriority::Critical,
            );
            item.created_at = AT.to_owned();
            item
        })
        .collect();

    // A stable reference: sorted by the unique id alone, which is what the
    // total key must reduce to when the other two parts are constant.
    let mut expected_ids: Vec<String> = items.iter().map(|i| i.id.clone()).collect();
    expected_ids.sort();

    // Every independent clone of the SAME set must produce that order, no
    // matter what order it starts in. `rotate` gives each run a different
    // input permutation without changing the item set.
    for shift in 0..items.len() {
        let mut batch = items.clone();
        batch.rotate_left(shift);
        order_for_push(&mut batch);
        let got: Vec<String> = batch.iter().map(|i| i.id.clone()).collect();
        assert_eq!(
            got, expected_ids,
            "same-priority, same-millisecond items must order identically every run (rotation {shift})"
        );
    }
}

/// Within one tier the arrival order is preserved, so a batch of same-priority
/// sales keeps the order the till took them.
#[test]
fn order_for_push_preserves_arrival_order_within_a_tier() {
    let mut items = vec![
        OfflineQueueItem::with_priority("first", "{}", SyncPriority::Critical),
        OfflineQueueItem::with_priority("second", "{}", SyncPriority::Critical),
        OfflineQueueItem::with_priority("third", "{}", SyncPriority::Critical),
    ];
    for (i, item) in items.iter_mut().enumerate() {
        item.created_at = format!("2026-01-01T00:00:0{i}.000Z");
    }

    order_for_push(&mut items);

    let order: Vec<&str> = items.iter().map(|i| i.action.as_str()).collect();
    assert_eq!(order, vec!["first", "second", "third"]);
}

// ── compare_for_push: the ONE transmit key (O-M34) ──────────────────

/// `compare_for_push` must order exactly as `order_for_push` sorts — not
/// merely "roughly". `build_batches` (platform-sync) sorts an INDEX vector with
/// this comparison instead of copying its backlog, and the server matches
/// per-item outcomes back by index, so a different key would reorder a push.
///
/// The fixture mixes all three tiers and two items sharing one millisecond, so
/// both the tier key and the `id` tie-break are exercised: a comparison that
/// copied only `priority` would pass the first assertion and fail the third.
#[test]
fn compare_for_push_is_the_key_order_for_push_sorts_with() {
    const AT: &str = "2026-01-01T00:00:00.000Z";
    let mk = |action: &str, prio: SyncPriority, at: &str| {
        let mut item = OfflineQueueItem::with_priority(action, "{}", prio);
        item.created_at = at.to_owned();
        item
    };
    let base = vec![
        mk("low-old", SyncPriority::Low, "2025-12-31T23:59:59.000Z"),
        mk("crit-a", SyncPriority::Critical, AT),
        mk("normal", SyncPriority::Normal, "2026-01-01T00:00:01.000Z"),
        mk("crit-b", SyncPriority::Critical, AT),
        mk(
            "crit-first",
            SyncPriority::Critical,
            "2025-12-31T00:00:00.000Z",
        ),
        mk("low-new", SyncPriority::Low, "2026-02-01T00:00:00.000Z"),
    ];

    for shift in 0..base.len() {
        // The reference: the shared rule, sorting values in place.
        let mut in_place = base.clone();
        in_place.rotate_left(shift);
        order_for_push(&mut in_place);
        let expected: Vec<String> = in_place.iter().map(|i| i.id.clone()).collect();

        // The same input, ordered as indexes through the shared comparison.
        let mut by_index = base.clone();
        by_index.rotate_left(shift);
        let mut order: Vec<usize> = (0..by_index.len()).collect();
        order.sort_by(|&a, &b| compare_for_push(&by_index[a], &by_index[b]));
        let lifted: Vec<String> = order.iter().map(|&i| by_index[i].id.clone()).collect();

        assert_eq!(
            lifted, expected,
            "indexes ordered by compare_for_push must equal order_for_push (rotation {shift})"
        );
    }
}

/// The key is total and stable, in the three parts C49 named: tier first,
/// arrival second, and `id` to break a same-millisecond tie. Each assertion
/// names one part so a key that loses one fails at the line that says which.
#[test]
fn compare_for_push_orders_by_tier_then_arrival_then_id() {
    const AT: &str = "2026-01-01T00:00:00.000Z";
    let mut early = OfflineQueueItem::with_priority("early-critical", "{}", SyncPriority::Critical);
    early.created_at = "2025-12-31T00:00:00.000Z".to_owned();
    let mut late = OfflineQueueItem::with_priority("late-critical", "{}", SyncPriority::Critical);
    late.created_at = AT.to_owned();
    let normal = OfflineQueueItem::with_priority("normal", "{}", SyncPriority::Normal);
    let low = OfflineQueueItem::with_priority("low", "{}", SyncPriority::Low);

    // Tier beats everything: a Low item queued long ago still goes last.
    assert_eq!(compare_for_push(&normal, &low), std::cmp::Ordering::Less);
    assert_eq!(compare_for_push(&early, &normal), std::cmp::Ordering::Less);
    // Within a tier, arrival leads.
    assert_eq!(compare_for_push(&early, &late), std::cmp::Ordering::Less);
    // Same tier AND same millisecond: only the id can decide, and it does.
    let mut a = OfflineQueueItem::with_priority("twin", "{}", SyncPriority::Critical);
    let mut b = a.clone();
    a.created_at = AT.to_owned();
    b.created_at = AT.to_owned();
    a.id = "0190f5c0-0000-7000-8000-000000000000".to_owned();
    b.id = "0190f5c0-0000-7000-8000-000000000001".to_owned();
    assert_eq!(compare_for_push(&a, &b), std::cmp::Ordering::Less);
    assert_eq!(compare_for_push(&b, &a), std::cmp::Ordering::Greater);
    assert_eq!(compare_for_push(&a, &a), std::cmp::Ordering::Equal);
}

#[test]
fn queue_item_new_generates_unique_ids() {
    let a = OfflineQueueItem::new("act", "{}");
    let b = OfflineQueueItem::new("act", "{}");
    assert_ne!(a.id, b.id);
}

#[test]
fn queue_item_new_has_rfc3339_timestamp() {
    let item = OfflineQueueItem::new("act", "{}");
    assert!(item.created_at.contains('T'));
    assert!(item.created_at.ends_with('Z'));
}

// ── SyncPriority tests ─────────────────────────────────────────────

#[test]
fn sync_priority_as_str_roundtrip() {
    for (prio, expected) in [
        (SyncPriority::Critical, "critical"),
        (SyncPriority::Normal, "normal"),
        (SyncPriority::Low, "low"),
    ] {
        assert_eq!(prio.as_str(), expected);
    }
}

#[test]
fn sync_priority_from_str_lenient_known() {
    assert_eq!(
        SyncPriority::from_str_lenient("critical"),
        SyncPriority::Critical
    );
    assert_eq!(
        SyncPriority::from_str_lenient("normal"),
        SyncPriority::Normal
    );
    assert_eq!(SyncPriority::from_str_lenient("low"), SyncPriority::Low);
}

#[test]
fn sync_priority_from_str_lenient_unknown_defaults_to_normal() {
    // Unknown strings should NEVER escalate to Critical — they default to Normal
    assert_eq!(
        SyncPriority::from_str_lenient("unknown"),
        SyncPriority::Normal
    );
    assert_eq!(SyncPriority::from_str_lenient(""), SyncPriority::Normal);
    assert_eq!(
        SyncPriority::from_str_lenient("CRITICAL"),
        SyncPriority::Normal
    ); // case-sensitive
    assert_eq!(
        SyncPriority::from_str_lenient("critical "),
        SyncPriority::Normal
    ); // trailing space
}

#[test]
fn sync_priority_from_i32() {
    assert_eq!(SyncPriority::from(0), SyncPriority::Critical);
    assert_eq!(SyncPriority::from(2), SyncPriority::Low);
    assert_eq!(SyncPriority::from(1), SyncPriority::Normal);
    assert_eq!(SyncPriority::from(99), SyncPriority::Normal); // unknown → Normal
    assert_eq!(SyncPriority::from(-1), SyncPriority::Normal); // negative → Normal
}

// ── OfflineQueueStatus tests ───────────────────────────────────────

#[test]
fn offline_queue_status_stored_str_roundtrip() {
    for (status, expected) in [
        (OfflineQueueStatus::Pending, "pending"),
        (OfflineQueueStatus::Synced, "synced"),
        (OfflineQueueStatus::Failed, "failed"),
    ] {
        assert_eq!(status.as_stored_str(), expected);
        assert_eq!(OfflineQueueStatus::from_stored_str(expected), Some(status));
    }
}

#[test]
fn offline_queue_status_from_stored_str_unknown() {
    assert_eq!(OfflineQueueStatus::from_stored_str("unknown"), None);
    assert_eq!(OfflineQueueStatus::from_stored_str(""), None);
    assert_eq!(OfflineQueueStatus::from_stored_str("PENDING"), None); // case-sensitive
}

// ── OfflineQueueItem factory tests ─────────────────────────────────

#[test]
fn offline_queue_item_new_sets_defaults() {
    let item = OfflineQueueItem::new("complete_sale", r#"{"sale_id":"abc"}"#);
    assert_eq!(item.action, "complete_sale");
    assert_eq!(item.payload, r#"{"sale_id":"abc"}"#);
    assert_eq!(item.status, OfflineQueueStatus::Pending);
    assert_eq!(item.retry_count, 0);
    assert!(item.last_error.is_none());
    assert!(item.synced_at.is_none());
    assert_eq!(item.tenant_id, "default");
    assert_eq!(item.priority, SyncPriority::Normal);
    assert!(!item.id.is_empty());
    assert!(!item.created_at.is_empty());
}

#[test]
fn offline_queue_item_with_tenant() {
    let item = OfflineQueueItem::with_tenant("void_sale", "{}", "store-42");
    assert_eq!(item.tenant_id, "store-42");
    assert_eq!(item.action, "void_sale");
    assert_eq!(item.priority, SyncPriority::Normal); // default
}

#[test]
fn offline_queue_item_with_priority() {
    let item = OfflineQueueItem::with_priority("complete_sale", "{}", SyncPriority::Critical);
    assert_eq!(item.priority, SyncPriority::Critical);
    assert_eq!(item.tenant_id, "default"); // default
}

#[test]
fn offline_queue_item_with_priority_and_tenant_separate() {
    // Create via new, then manually set both
    let mut item = OfflineQueueItem::new("action", "payload");
    item.tenant_id = "custom-tenant".into();
    item.priority = SyncPriority::Low;
    assert_eq!(item.tenant_id, "custom-tenant");
    assert_eq!(item.priority, SyncPriority::Low);
}

#[test]
fn offline_queue_item_serde_roundtrip() {
    let item = OfflineQueueItem::new("complete_sale", r#"{"key":"val"}"#);
    let json = serde_json::to_string(&item).unwrap();
    let back: OfflineQueueItem = serde_json::from_str(&json).unwrap();
    assert_eq!(back.id, item.id);
    assert_eq!(back.action, item.action);
    assert_eq!(back.payload, item.payload);
    assert_eq!(back.status, item.status);
    assert_eq!(back.tenant_id, item.tenant_id);
    assert_eq!(back.priority, item.priority);
}

#[test]
fn offline_queue_item_serde_json_field_names() {
    let item = OfflineQueueItem::new("test", "{}");
    let json = serde_json::to_string(&item).unwrap();
    // Verify camelCase or snake_case field names match the expected format
    assert!(json.contains("\"action\""));
    assert!(json.contains("\"payload\""));
    assert!(json.contains("\"retryCount\"") || json.contains("\"retry_count\""));
    assert!(json.contains("\"tenantId\"") || json.contains("\"tenant_id\""));
}

// ── Wire vocabulary moved from kasirmu-core (ADR-80 extraction) ──────

#[test]
fn push_outcome_wire_shape_is_tagged_snake_case() {
    let accepted = serde_json::to_value(PushOutcome::Accepted).unwrap();
    assert_eq!(accepted["outcome"], "accepted");
    let rejected = serde_json::to_value(PushOutcome::Rejected {
        reason: "duplicate id: abc".into(),
    })
    .unwrap();
    assert_eq!(rejected["outcome"], "rejected");
    assert_eq!(rejected["reason"], "duplicate id: abc");
    let item = OfflineQueueItem::new("complete_sale", "{}");
    let conflict: PushOutcome =
        serde_json::from_value(serde_json::json!({"outcome": "conflict", "id": item.id,
            "action": item.action, "payload": item.payload, "status": "pending",
            "retry_count": 0, "last_error": null, "tenant_id": "default",
            "created_at": item.created_at, "synced_at": null}))
        .unwrap();
    assert!(matches!(conflict, PushOutcome::Conflict(_)));
}

#[test]
fn duplicate_id_predicate_matches_only_the_prefix() {
    assert!(is_duplicate_id_rejection("duplicate id: abc"));
    assert!(!is_duplicate_id_rejection("duplicate: abc"));
    assert!(!is_duplicate_id_rejection("xduplicate id: abc"));
    assert_eq!(DUPLICATE_ID_REJECTION_PREFIX, "duplicate id:");
}

#[test]
fn classify_http_status_splits_401_and_plan_gate() {
    assert!(matches!(
        classify_http_status(401, r#"{"error":"token_expired"}"#),
        SyncHttpError::AuthExpired
    ));
    assert!(matches!(
        classify_http_status(401, r#"{"error":"invalid_token"}"#),
        SyncHttpError::AuthInvalid
    ));
    assert!(matches!(
        classify_http_status(401, r#"{"error":"missing_token"}"#),
        SyncHttpError::AuthInvalid
    ));
    // Bare 401 from an older server: stale auth, refresh-and-retry.
    assert!(matches!(
        classify_http_status(401, "bare 401"),
        SyncHttpError::AuthExpired
    ));
    assert!(matches!(
        classify_http_status(403, r#"{"error":"plan_required"}"#),
        SyncHttpError::PlanRequired
    ));
    match classify_http_status(403, "Forbidden") {
        SyncHttpError::Server { status, body } => {
            assert_eq!(status, 403);
            assert_eq!(body, "Forbidden");
        }
        other => panic!("expected Server, got {other:?}"),
    }
    match classify_http_status(500, "boom") {
        SyncHttpError::Server { status, .. } => assert_eq!(status, 500),
        other => panic!("expected Server, got {other:?}"),
    }
}

#[test]
fn structured_error_code_decides_401_and_plan_classification() {
    // A revoked credential must never read as stale auth: AuthExpired
    // invites a refresh/re-mint, which is exactly what revocation ends.
    for code in ["token_revoked", "invalid_admin_key"] {
        assert!(
            matches!(
                classify_http_status(401, &format!(r#"{{"error":"{code}"}}"#)),
                SyncHttpError::AuthInvalid
            ),
            "{code} must be AuthInvalid, not refreshable"
        );
    }
    // Prose mentioning another code cannot flip the structured verdict.
    assert!(matches!(
        classify_http_status(
            401,
            r#"{"error":"invalid_token","message":"token_expired: please re-login"}"#
        ),
        SyncHttpError::AuthInvalid
    ));
    assert!(matches!(
        classify_http_status(
            401,
            r#"{"error":"token_expired","message":"invalid_token"}"#
        ),
        SyncHttpError::AuthExpired
    ));
    // A garbled structured code fails closed, never substring prose.
    assert!(matches!(
        classify_http_status(401, r#"{"error":42,"message":"token_expired"}"#),
        SyncHttpError::AuthInvalid
    ));
    // Prose plan_required cannot make an unrelated 403 terminal.
    assert!(matches!(
        classify_http_status(
            403,
            r#"{"error":"forbidden","message":"plan_required for other tenants"}"#
        ),
        SyncHttpError::Server { status: 403, .. }
    ));
    // Legacy unstructured bodies keep the substring reading.
    assert!(matches!(
        classify_http_status(401, "token_expired"),
        SyncHttpError::AuthExpired
    ));
    assert!(matches!(
        classify_http_status(403, "plan_required"),
        SyncHttpError::PlanRequired
    ));
}

#[test]
fn sync_http_error_messages_are_stable() {
    assert_eq!(
        SyncHttpError::AuthExpired.to_string(),
        "sync server rejected authentication: token expired (HTTP 401)"
    );
    assert_eq!(
        SyncHttpError::PlanRequired.to_string(),
        "cloud sync requires a paid plan (HTTP 403 plan_required)"
    );
    assert_eq!(
        SyncHttpError::Network("down".into()).to_string(),
        "sync request failed: down"
    );
    assert_eq!(
        sync_http_disabled_error().to_string(),
        "failed to build HTTP client: sync-http feature is disabled"
    );
}

#[test]
fn undelivered_batch_reports_error_without_failures() {
    let result = undelivered_batch(&SyncHttpError::Network("connection refused".into()));
    assert_eq!(result.synced, 0);
    assert_eq!(result.failed, 0);
    assert!(!result.plan_required);
    assert!(result.error.unwrap().contains("connection refused"));

    let gated = undelivered_batch(&SyncHttpError::PlanRequired);
    assert_eq!(gated.synced, 0);
    assert_eq!(gated.failed, 0);
    assert!(gated.plan_required);
    assert_eq!(
        gated.error.as_deref(),
        Some("cloud sync requires a paid plan")
    );
}

#[test]
fn response_caps_match_the_batching_contract() {
    assert_eq!(SYNC_PUSH_ACK_MAX_BYTES, 1024 * 1024);
    assert_eq!(SYNC_ERROR_BODY_MAX_BYTES, 1024 * 1024);
    assert_eq!(SYNC_SMALL_RESPONSE_MAX_BYTES, 1024 * 1024);
    assert_eq!(SYNC_PULL_PAGE_MAX_BYTES, 64 * 1024 * 1024);
    assert_eq!(SYNC_SNAPSHOT_MAX_BYTES, 64 * 1024 * 1024);
    assert_eq!(SYNC_MEMO_LIST_MAX_BYTES, 16 * 1024 * 1024);
}

#[test]
fn attempt_pull_and_ping_results_serialize() {
    let attempt = SyncAttemptResult {
        synced: 3,
        failed: 1,
        error: None,
        plan_required: false,
    };
    let json = serde_json::to_value(&attempt).unwrap();
    assert_eq!(json["synced"], 3);
    // plan_required defaults when absent (older producers).
    let legacy: SyncAttemptResult =
        serde_json::from_value(serde_json::json!({"synced": 1, "failed": 0, "error": null}))
            .unwrap();
    assert!(!legacy.plan_required);

    let pull = PullResult {
        products_pulled: 2,
        tax_rates_pulled: 1,
        users_pulled: 4,
        error: None,
    };
    assert_eq!(serde_json::to_value(&pull).unwrap()["users_pulled"], 4);

    let ping = PingResult {
        ok: true,
        status: "Connected".into(),
        latency_ms: Some(12),
        auth: Some(SyncAuthHealth::Authorized),
    };
    let json = serde_json::to_value(&ping).unwrap();
    assert_eq!(json["latencyMs"], 12);
    assert_eq!(json["auth"], "authorized");
    let no_auth = PingResult { auth: None, ..ping };
    assert!(
        serde_json::to_value(&no_auth)
            .unwrap()
            .get("auth")
            .is_none()
    );
}

#[test]
fn sync_auth_health_wire_names() {
    for (health, wire) in [
        (SyncAuthHealth::Unauthenticated, "unauthenticated"),
        (SyncAuthHealth::Authorized, "authorized"),
        (SyncAuthHealth::Rejected, "rejected"),
        (SyncAuthHealth::Unknown, "unknown"),
    ] {
        assert_eq!(serde_json::to_value(health).unwrap(), wire);
    }
}

#[test]
fn format_expiry_relative_and_fallback() {
    let in_two_hours =
        (chrono::Utc::now() + chrono::Duration::hours(2) + chrono::Duration::minutes(1))
            .to_rfc3339();
    assert_eq!(format_expiry(&in_two_hours), "expires in 2 hours");
    let past = (chrono::Utc::now() - chrono::Duration::hours(1)).to_rfc3339();
    assert_eq!(format_expiry(&past), "expired");
    assert_eq!(format_expiry("not-a-timestamp"), "expires not-a-timestamp");
}

#[test]
fn should_derive_sync_url_only_when_unconfigured() {
    assert!(should_derive_sync_url(None));
    assert!(should_derive_sync_url(Some("")));
    assert!(should_derive_sync_url(Some("   ")));
    assert!(!should_derive_sync_url(Some("https://sync.example")));
}

#[test]
fn auth_result_debug_redacts_secrets() {
    let token = TokenResult {
        ok: true,
        token: Some("secret-token-value".into()),
        status: "ok".into(),
        expires_at: None,
    };
    let debug = format!("{token:?}");
    assert!(!debug.contains("secret-token-value"), "{debug}");
    assert!(debug.contains("<redacted>"));
    let json = serde_json::to_value(&token).unwrap();
    assert_eq!(json["expiresAt"], serde_json::Value::Null);

    let registration = TerminalRegistrationResult {
        ok: true,
        terminal_id: Some("term-1".into()),
        device_secret: Some("secret-device-value".into()),
        status: "ok".into(),
    };
    let debug = format!("{registration:?}");
    assert!(!debug.contains("secret-device-value"), "{debug}");

    let plan = TenantPlanResult {
        ok: true,
        plan: Some("pro".into()),
        status: "ok".into(),
    };
    assert_eq!(serde_json::to_value(&plan).unwrap()["plan"], "pro");
}

#[test]
fn memo_wire_types_roundtrip() {
    let row = MemoPushRow {
        id: "memo-1".into(),
        author_user_id: "user-1".into(),
        author_role: "owner".into(),
        title: "Title".into(),
        body: "Body".into(),
        status: "published".into(),
        duration: "1d".into(),
        revision: 2,
        published_at: None,
        expires_at: None,
        stopped_at: None,
        stopped_by: None,
        archived_at: None,
        created_at: "2026-12-28T00:00:00Z".into(),
        updated_at: "2026-12-28T00:00:00Z".into(),
        location_ids: vec!["loc-1".into()],
        recipients: vec![MemoRecipientPush {
            id: "rec-1".into(),
            terminal_id: "term-1".into(),
            delivery_status: "pending".into(),
            delivered_at: None,
            acknowledged_at: None,
            acknowledged_by: None,
        }],
    };
    let json = serde_json::to_value(&row).unwrap();
    assert_eq!(json["recipients"][0]["terminal_id"], "term-1");

    let ack: MemoSyncAck =
        serde_json::from_value(serde_json::json!({"upserted": 1, "deleted": 0})).unwrap();
    assert_eq!(ack.upserted, 1);
    let ack_cloud: MemoAckCloud = serde_json::from_value(serde_json::json!({
        "memo_id": "memo-1", "terminal_id": "term-1",
        "delivery_status": "acknowledged",
        "acknowledged_at": "2026-12-28T01:00:00Z", "changed": true
    }))
    .unwrap();
    assert!(ack_cloud.changed);

    let active: ActiveMemosCloudResponse = serde_json::from_value(serde_json::json!({
        "memos": [{"id": "memo-1", "location_ids": [], "author_user_id": "user-1",
            "author_role": "owner", "title": "T", "body": "B", "duration": "1d",
            "revision": 1, "published_at": null, "expires_at": null,
            "created_at": "2026-12-28T00:00:00Z", "delivery_status": "pending"}],
        "cadence": {"base_interval_secs": 60, "kds_interval_secs": 120}
    }))
    .unwrap();
    assert_eq!(active.memos.len(), 1);
    assert_eq!(active.cadence.kds_interval_secs, 120);
    let _: &ActiveMemoCloud = &active.memos[0];
    let _: &MemoCadenceCloud = &active.cadence;
}
