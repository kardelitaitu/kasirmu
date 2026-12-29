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

#[test]
fn update_rotate_delete_and_unknown_shapes() {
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
        let err = ping_webhook(&global, store, target, &[3099]).unwrap_err();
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
fn ping_validates_but_never_claims_delivery() {
    let global = conn();
    let created = create(&global, "store-1", Some(5)).unwrap();
    let ping = ping_webhook(&global, "store-1", &created.endpoint.id, &[3099]).unwrap();
    assert_eq!(ping.endpoint_id, created.endpoint.id);
    assert!(ping.validated);
    assert!(!ping.delivered);
    assert_eq!(ping.reason, "delivery_engine_not_yet");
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
    let err = ping_webhook(&global, "store-1", &created.endpoint.id, &[3099]).unwrap_err();
    assert!(matches!(err, WebhookDoorError::Invalid(_)), "{err:?}");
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
