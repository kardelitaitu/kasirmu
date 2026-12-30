//! ADR-89 D4: local webhook registry store tests.
//!
//! Exercised over a freshly migrated in-memory database
//! (`kasirmu_core::migrations::fresh_db`), which is also how the
//! schema slice proves the table lands by the shared registry.

use super::*;
use chrono::TimeZone;

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 29, 12, 0, 0).unwrap()
}

fn conn() -> Connection {
    kasirmu_core::migrations::fresh_db()
}

fn req() -> NewWebhook {
    NewWebhook {
        store_id: "store-1".to_string(),
        name: "accounting hook".to_string(),
        url: "https://example.com/hooks/kasir".to_string(),
        class: DestinationClass::PublicHttps,
        event_types: vec!["sale.completed".to_string(), "refund.created".to_string()],
        created_by: "user-owner".to_string(),
        own_ports: vec![3099],
    }
}

#[test]
fn new_and_update_webhook_debug_redact_tokenised_url() {
    let mut new = req();
    new.url = "https://example.com/hook?token=query-secret".to_string();
    let debug = format!("{new:?}");
    assert!(
        !debug.contains("query-secret"),
        "NewWebhook Debug leaked URL query: {debug}"
    );
    assert!(debug.contains("<redacted>"), "{debug}");
    assert!(debug.contains("accounting hook"), "{debug}");

    let update = UpdateWebhook {
        name: "accounting hook".to_string(),
        url: "https://example.com/hook?token=query-secret".to_string(),
        class: DestinationClass::PublicHttps,
        event_types: vec!["sale.completed".to_string()],
        own_ports: vec![3099],
    };
    let debug = format!("{update:?}");
    assert!(
        !debug.contains("query-secret"),
        "UpdateWebhook Debug leaked URL query: {debug}"
    );
    assert!(debug.contains("<redacted>"), "{debug}");
}

#[test]
fn create_roundtrip_seals_secret_and_scopes_by_store() {
    let conn = conn();
    let created = create_on(&conn, req(), now()).unwrap();
    let secret = &created.secret;
    assert!(secret.starts_with("whsec_"), "format: {secret}");
    assert_eq!(secret.len(), 6 + 64);
    assert!(
        secret[6..]
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    );
    assert_eq!(created.endpoint.secret_prefix, &secret[..12]);
    assert_eq!(created.endpoint.name, "accounting hook");
    assert_eq!(created.endpoint.store_id, "store-1");
    assert_eq!(created.endpoint.destination_class, "public_https");
    assert!(created.endpoint.active);
    assert!(created.endpoint.pause_reason.is_none());
    assert_eq!(created.endpoint.consecutive_dead_letters, 0);

    // Only ciphertext is stored, and it opens back to the secret
    // through the daemon-only door.
    let ciphertext: String = conn
        .query_row(
            "SELECT secret_ciphertext FROM webhook_endpoints_local WHERE id = ?1",
            [&created.endpoint.id],
            |r| r.get(0),
        )
        .unwrap();
    assert_ne!(ciphertext, *secret);
    assert!(!ciphertext.contains(&secret[6..]));
    assert_eq!(
        decrypt_secret_on(&conn, "store-1", &created.endpoint.id).unwrap(),
        *secret
    );

    // Metadata and Debug never carry the secret or ciphertext.
    let listed = list_on(&conn, "store-1").unwrap();
    assert_eq!(listed.len(), 1);
    let json = serde_json::to_string(&listed[0]).unwrap();
    assert!(!json.contains(secret.as_str()));
    assert!(!json.contains(&ciphertext));
    let debug = format!("{created:?}");
    assert!(debug.contains("<redacted>"));
    assert!(!debug.contains(secret.as_str()));
    // The endpoint's own Debug redacts the secret prefix and the
    // (possibly tokenised) URL too, not just the full secret.
    assert!(
        !debug.contains(&created.endpoint.secret_prefix),
        "endpoint Debug leaked secret_prefix: {debug}"
    );
    assert!(
        !debug.contains("example.com/hooks"),
        "endpoint Debug leaked URL: {debug}"
    );
    let endpoint_debug = format!("{:?}", created.endpoint);
    assert!(
        !endpoint_debug.contains(&created.endpoint.secret_prefix),
        "WebhookEndpoint Debug leaked secret_prefix: {endpoint_debug}"
    );
    assert!(
        !endpoint_debug.contains("example.com/hooks"),
        "WebhookEndpoint Debug leaked URL: {endpoint_debug}"
    );

    // Store binding: another store sees nothing, by list or by id,
    // and the decrypt door refuses with the NotFound shape.
    assert!(list_on(&conn, "store-2").unwrap().is_empty());
    assert!(
        get_on(&conn, "store-2", &created.endpoint.id)
            .unwrap()
            .is_none()
    );
    assert!(matches!(
        decrypt_secret_on(&conn, "store-2", &created.endpoint.id),
        Err(WebhookError::NotFound)
    ));
    assert_eq!(count_active_on(&conn, "store-1").unwrap(), 1);
    assert_eq!(count_active_on(&conn, "store-2").unwrap(), 0);
}

#[test]
fn create_validates_name_events_and_destination() {
    let conn = conn();
    let mut bad_name = req();
    bad_name.name = "  ".to_string();
    assert!(matches!(
        create_on(&conn, bad_name, now()),
        Err(WebhookError::InvalidName(_))
    ));
    let mut long_name = req();
    long_name.name = "x".repeat(65);
    assert!(matches!(
        create_on(&conn, long_name, now()),
        Err(WebhookError::InvalidName(_))
    ));
    let mut control_name = req();
    control_name.name = "hook\u{7}".to_string();
    assert!(matches!(
        create_on(&conn, control_name, now()),
        Err(WebhookError::InvalidName(_))
    ));

    let mut empty_events = req();
    empty_events.event_types = vec![];
    assert!(matches!(
        create_on(&conn, empty_events, now()),
        Err(WebhookError::EmptyEventTypes)
    ));
    let mut unknown = req();
    unknown.event_types = vec!["sale.completed".to_string(), "order.created".to_string()];
    match create_on(&conn, unknown, now()) {
        Err(WebhookError::RejectedEventTypes(rejected)) => {
            assert_eq!(rejected, vec!["order.created".to_string()]);
        }
        other => panic!("expected RejectedEventTypes, got {other:?}"),
    }

    // Plain http to a public host is refused in the public class,
    // and the refusal never echoes the URL or its query.
    let mut http_public = req();
    http_public.url = "http://example.com/hook?token=query-secret".to_string();
    match create_on(&conn, http_public, now()) {
        Err(e @ WebhookError::InvalidDestination(_)) => {
            assert!(!e.to_string().contains("query-secret"));
            assert!(!e.to_string().contains("example.com"));
        }
        other => panic!("expected InvalidDestination, got {other:?}"),
    }

    // Loopback on the desktop's own listener port is refused even
    // in the private class (confused-deputy guard).
    let mut own_port = req();
    own_port.class = DestinationClass::Private;
    own_port.url = "http://127.0.0.1:3099/hook".to_string();
    assert!(matches!(
        create_on(&conn, own_port, now()),
        Err(WebhookError::InvalidDestination(_))
    ));

    // Nothing was inserted by any refusal.
    assert!(list_on(&conn, "store-1").unwrap().is_empty());
}

#[test]
fn create_dedupes_event_types_and_trims_name() {
    let conn = conn();
    let mut r = req();
    r.name = "  padded hook  ".to_string();
    r.event_types = vec![
        "ping".to_string(),
        "sale.voided".to_string(),
        "ping".to_string(),
    ];
    let created = create_on(&conn, r, now()).unwrap();
    assert_eq!(created.endpoint.name, "padded hook");
    assert_eq!(
        created.endpoint.event_types,
        vec!["ping".to_string(), "sale.voided".to_string()]
    );
}

#[test]
fn update_revalidates_and_is_store_scoped() {
    let conn = conn();
    let created = create_on(&conn, req(), now()).unwrap();
    let id = created.endpoint.id.clone();
    let update = UpdateWebhook {
        name: "renamed".to_string(),
        url: "https://hooks.example.com/kasir".to_string(),
        class: DestinationClass::PublicHttps,
        event_types: vec!["sale.voided".to_string()],
        own_ports: vec![3099],
    };
    // Wrong store: NotFound shape, no oracle, row unchanged.
    assert!(matches!(
        update_on(&conn, "store-2", &id, update.clone(), now()),
        Err(WebhookError::NotFound)
    ));
    let updated = update_on(&conn, "store-1", &id, update, now()).unwrap();
    assert_eq!(updated.name, "renamed");
    assert_eq!(updated.url, "https://hooks.example.com/kasir");
    assert_eq!(updated.event_types, vec!["sale.voided".to_string()]);
    // The secret survives an edit.
    assert_eq!(
        decrypt_secret_on(&conn, "store-1", &id).unwrap(),
        created.secret
    );

    // A destination edit is a new consent act: revalidated.
    let bad = UpdateWebhook {
        name: "renamed".to_string(),
        url: "http://hooks.example.com/kasir".to_string(),
        class: DestinationClass::PublicHttps,
        event_types: vec!["sale.voided".to_string()],
        own_ports: vec![3099],
    };
    assert!(matches!(
        update_on(&conn, "store-1", &id, bad, now()),
        Err(WebhookError::InvalidDestination(_))
    ));
}

#[test]
fn set_active_pauses_resumes_and_clears_reason() {
    let conn = conn();
    let created = create_on(&conn, req(), now()).unwrap();
    let id = &created.endpoint.id;
    let paused = set_active_on(&conn, "store-1", id, false, Some("licence"), now()).unwrap();
    assert!(!paused.active);
    assert_eq!(paused.pause_reason.as_deref(), Some("licence"));
    assert_eq!(count_active_on(&conn, "store-1").unwrap(), 0);
    let resumed = set_active_on(&conn, "store-1", id, true, Some("ignored"), now()).unwrap();
    assert!(resumed.active);
    assert!(resumed.pause_reason.is_none());
    assert_eq!(count_active_on(&conn, "store-1").unwrap(), 1);
    assert!(matches!(
        set_active_on(&conn, "store-2", id, false, None, now()),
        Err(WebhookError::NotFound)
    ));
}

#[test]
fn rotate_replaces_secret_shown_once() {
    let conn = conn();
    let created = create_on(&conn, req(), now()).unwrap();
    let id = created.endpoint.id.clone();
    assert!(matches!(
        rotate_on(&conn, "store-2", &id, now()),
        Err(WebhookError::NotFound)
    ));
    let rotated = rotate_on(&conn, "store-1", &id, now()).unwrap();
    assert_ne!(rotated.secret, created.secret);
    assert!(rotated.secret.starts_with("whsec_"));
    assert_eq!(rotated.endpoint.secret_prefix, &rotated.secret[..12]);
    assert_eq!(
        decrypt_secret_on(&conn, "store-1", &id).unwrap(),
        rotated.secret
    );
    let debug = format!("{rotated:?}");
    assert!(!debug.contains(rotated.secret.as_str()));
}

#[test]
fn delete_is_store_scoped() {
    let conn = conn();
    let created = create_on(&conn, req(), now()).unwrap();
    let id = &created.endpoint.id;
    assert!(!delete_on(&conn, "store-2", id).unwrap());
    assert!(get_on(&conn, "store-1", id).unwrap().is_some());
    assert!(delete_on(&conn, "store-1", id).unwrap());
    assert!(!delete_on(&conn, "store-1", id).unwrap());
    assert!(list_on(&conn, "store-1").unwrap().is_empty());
}

#[test]
fn v1_1_stock_and_product_types_are_subscribable() {
    // ADR-89 section 9: the four v1.1 types join the vocabulary;
    // the reserved stock.adjusted spelling stays refused (renamed
    // to stock.changed, latest-state not an adjustment record).
    let conn = conn();
    let mut r = req();
    r.event_types = vec![
        "stock.changed".to_string(),
        "stock.low".to_string(),
        "product.updated".to_string(),
        "product.deleted".to_string(),
    ];
    let created = create_on(&conn, r, now()).unwrap();
    assert_eq!(
        created.endpoint.event_types,
        vec![
            "stock.changed",
            "stock.low",
            "product.updated",
            "product.deleted"
        ]
    );
    assert_eq!(EVENT_TYPES.len(), 8);

    let mut renamed = req();
    renamed.event_types = vec!["stock.adjusted".to_string()];
    match create_on(&conn, renamed, now()) {
        Err(WebhookError::RejectedEventTypes(rejected)) => {
            assert_eq!(rejected, vec!["stock.adjusted".to_string()]);
        }
        other => panic!("expected RejectedEventTypes, got {other:?}"),
    }
}

#[test]
fn corrupt_row_fails_closed() {
    let conn = conn();
    conn.execute(
        "INSERT INTO webhook_endpoints_local \
         (id, store_id, name, url, destination_class, event_types, \
          secret_ciphertext, secret_prefix, created_by) \
         VALUES ('wh-x', 'store-1', 'n', 'https://example.com/h', \
                 'public_https', '[\"order.created\"]', 'cipher', \
                 'whsec_abcdef', 'user-1')",
        [],
    )
    .unwrap();
    assert!(matches!(
        list_on(&conn, "store-1"),
        Err(WebhookError::CorruptRow(_))
    ));
}

#[test]
fn wrapper_store_mirrors_the_on_functions() {
    let store = WebhookStore::from_connection(conn());
    let created = store.create(req(), now()).unwrap();
    assert_eq!(store.list("store-1").unwrap().len(), 1);
    assert_eq!(store.count_active("store-1").unwrap(), 1);
    assert!(
        store
            .get("store-1", &created.endpoint.id)
            .unwrap()
            .is_some()
    );
    assert!(store.delete("store-1", &created.endpoint.id).unwrap());
    assert!(store.list("store-1").unwrap().is_empty());
}

#[test]
fn set_active_records_disabled_intervals() {
    // ADR-89 D4 residual 1: the registry seam records each
    // disabled window so fan-out can exclude by occurred_at.
    let conn = conn();
    let created = create_on(&conn, req(), now()).unwrap();
    let id = &created.endpoint.id;
    let at = |s: i64| now() + chrono::Duration::seconds(s);
    let fmt = |t: DateTime<Utc>| t.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string();
    assert!(disabled_intervals_on(&conn, "store-1").unwrap().is_empty());
    set_active_on(&conn, "store-1", id, false, Some("off"), at(10)).unwrap();
    // Repeating the disable records no second window.
    set_active_on(&conn, "store-1", id, false, Some("still off"), at(20)).unwrap();
    let windows = disabled_intervals_on(&conn, "store-1").unwrap();
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].from, fmt(at(10)));
    assert_eq!(windows[0].until, None);
    set_active_on(&conn, "store-1", id, true, None, at(30)).unwrap();
    // Repeating the enable closes nothing twice.
    set_active_on(&conn, "store-1", id, true, None, at(40)).unwrap();
    let windows = disabled_intervals_on(&conn, "store-1").unwrap();
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].until.as_deref(), Some(fmt(at(30)).as_str()));
    // Store-scoped: another store sees no windows.
    assert!(disabled_intervals_on(&conn, "store-2").unwrap().is_empty());
    // Delete removes the endpoint's windows with it.
    assert!(delete_on(&conn, "store-1", id).unwrap());
    assert!(disabled_intervals_on(&conn, "store-1").unwrap().is_empty());
}

#[test]
fn legacy_disabled_endpoint_backfills_interval_on_transition() {
    // Disabled before the interval ledger existed (flag flipped
    // directly, updated_at stamped at the disable): the first
    // re-enable records the window from that stamp.
    let conn = conn();
    let created = create_on(&conn, req(), now()).unwrap();
    let id = &created.endpoint.id;
    let at = |s: i64| now() + chrono::Duration::seconds(s);
    let fmt = |t: DateTime<Utc>| t.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string();
    conn.execute(
        "UPDATE webhook_endpoints_local SET active = 0, updated_at = ?1 WHERE id = ?2",
        rusqlite::params![fmt(at(10)), id],
    )
    .unwrap();
    set_active_on(&conn, "store-1", id, true, None, at(30)).unwrap();
    let windows = disabled_intervals_on(&conn, "store-1").unwrap();
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].from, fmt(at(10)));
    assert_eq!(windows[0].until.as_deref(), Some(fmt(at(30)).as_str()));
}

// ── Coverage slice B: refusal/error arms ─────────────────────────

#[test]
fn error_display_and_source_cover_every_variant() {
    use std::error::Error as _;
    let destination = validate_destination_shape(
        "http://example.com/hook?token=query-secret",
        DestinationClass::PublicHttps,
        &[3099],
    )
    .unwrap_err();
    let database = Connection::open_in_memory()
        .unwrap()
        .query_row("SELECT * FROM no_such_table", [], |r| r.get::<_, i64>(0))
        .unwrap_err();
    let cases: Vec<(WebhookError, &str, bool)> = vec![
        (
            WebhookError::InvalidName("must not be empty"),
            "invalid webhook endpoint name: must not be empty",
            false,
        ),
        (
            WebhookError::InvalidStoreId,
            "invalid webhook endpoint store_id",
            false,
        ),
        (
            WebhookError::InvalidCreatedBy,
            "invalid webhook endpoint created_by",
            false,
        ),
        (
            WebhookError::InvalidPauseReason,
            "invalid webhook pause reason",
            false,
        ),
        (
            WebhookError::EmptyEventTypes,
            "webhook endpoint must subscribe to at least one event type",
            false,
        ),
        (
            WebhookError::RejectedEventTypes(vec![
                "stock.adjusted".to_string(),
                "order.created".to_string(),
            ]),
            "event types outside the webhook vocabulary: stock.adjusted, order.created",
            false,
        ),
        (WebhookError::InvalidDestination(destination), "", true),
        (WebhookError::NotFound, "webhook endpoint not found", false),
        (
            WebhookError::CorruptRow("active"),
            "stored webhook endpoint is corrupt (active); refusing",
            false,
        ),
        (
            WebhookError::SecretSealFailed,
            "could not seal the webhook signing secret; refusing",
            false,
        ),
        (
            WebhookError::SecretOpenFailed,
            "could not open the stored webhook signing secret",
            false,
        ),
        (WebhookError::Database(database), "", true),
    ];
    for (error, expected, has_source) in cases {
        let shown = error.to_string();
        if expected.is_empty() {
            assert!(!shown.is_empty(), "{error:?}");
            assert!(!shown.contains("query-secret"), "{shown}");
        } else {
            assert_eq!(shown, expected);
        }
        assert_eq!(error.source().is_some(), has_source, "{error:?}");
    }
    // From conversions land in the right variants.
    let destination = validate_destination_shape(
        "http://example.com/hook",
        DestinationClass::PublicHttps,
        &[3099],
    )
    .unwrap_err();
    assert!(matches!(
        WebhookError::from(destination),
        WebhookError::InvalidDestination(_)
    ));
}

#[test]
fn create_validates_store_and_creator_identity() {
    let conn = conn();
    for bad_store in ["", "   ", "store\u{7}1"] {
        let mut r = req();
        r.store_id = bad_store.to_string();
        assert!(
            matches!(
                create_on(&conn, r, now()),
                Err(WebhookError::InvalidStoreId)
            ),
            "store_id {bad_store:?}"
        );
    }
    for bad_creator in ["", "  ", "user\u{1b}"] {
        let mut r = req();
        r.created_by = bad_creator.to_string();
        assert!(
            matches!(
                create_on(&conn, r, now()),
                Err(WebhookError::InvalidCreatedBy)
            ),
            "created_by {bad_creator:?}"
        );
    }
    assert!(list_on(&conn, "store-1").unwrap().is_empty());
    // Boundary: a 64-char multibyte name is accepted (chars, not
    // bytes), 65 is refused.
    let mut r = req();
    r.name = "é".repeat(MAX_NAME_CHARS);
    assert!(create_on(&conn, r, now()).is_ok());
    let mut r = req();
    r.name = "é".repeat(MAX_NAME_CHARS + 1);
    assert!(matches!(
        create_on(&conn, r, now()),
        Err(WebhookError::InvalidName(_))
    ));
    // Rejected types dedupe before reporting, in request order.
    let mut r = req();
    r.event_types = vec![
        "order.created".to_string(),
        "order.created".to_string(),
        "ping".to_string(),
    ];
    match create_on(&conn, r, now()) {
        Err(WebhookError::RejectedEventTypes(rejected)) => {
            assert_eq!(rejected, vec!["order.created".to_string()]);
        }
        other => panic!("expected RejectedEventTypes, got {other:?}"),
    }
}

#[test]
fn pause_reason_validation_boundaries() {
    let conn = conn();
    let created = create_on(&conn, req(), now()).unwrap();
    let id = &created.endpoint.id;
    for bad in [
        "",
        "   ",
        "off\u{7}",
        &"x".repeat(MAX_PAUSE_REASON_CHARS + 1),
    ] {
        assert!(
            matches!(
                set_active_on(&conn, "store-1", id, false, Some(bad), now()),
                Err(WebhookError::InvalidPauseReason)
            ),
            "reason {bad:?}"
        );
    }
    // Refusals left the endpoint active.
    assert!(get_on(&conn, "store-1", id).unwrap().unwrap().active);
    let longest = "x".repeat(MAX_PAUSE_REASON_CHARS);
    let paused = set_active_on(&conn, "store-1", id, false, Some(&longest), now()).unwrap();
    assert_eq!(paused.pause_reason.as_deref(), Some(longest.as_str()));
    // No reason at all is fine, and trims like other labels.
    let resumed = set_active_on(&conn, "store-1", id, true, None, now()).unwrap();
    assert!(resumed.active);
    let paused =
        set_active_on(&conn, "store-1", id, false, Some("  maintenance  "), now()).unwrap();
    assert_eq!(paused.pause_reason.as_deref(), Some("maintenance"));
}

#[test]
fn corrupt_row_variants_fail_closed() {
    // Tampered rows: bad destination class and bad active flag
    // need the CHECK constraints lifted to simulate a row written
    // outside the registry; malformed event JSON needs no help.
    for (label, mutate) in [
        (
            "destination_class",
            "UPDATE webhook_endpoints_local SET destination_class = 'lan'",
        ),
        ("active", "UPDATE webhook_endpoints_local SET active = 2"),
        (
            "event_types",
            "UPDATE webhook_endpoints_local SET event_types = 'not json'",
        ),
        (
            "event_types",
            "UPDATE webhook_endpoints_local SET event_types = '[]'",
        ),
        (
            "event_types",
            "UPDATE webhook_endpoints_local SET event_types = '[1,2]'",
        ),
    ] {
        let conn = conn();
        let created = create_on(&conn, req(), now()).unwrap();
        conn.execute_batch("PRAGMA ignore_check_constraints = ON;")
            .unwrap();
        conn.execute(mutate, []).unwrap();
        conn.execute_batch("PRAGMA ignore_check_constraints = OFF;")
            .unwrap();
        match list_on(&conn, "store-1") {
            Err(WebhookError::CorruptRow(why)) => assert_eq!(why, label, "{mutate}"),
            other => panic!("{mutate}: expected CorruptRow({label}), got {other:?}"),
        }
        assert!(
            matches!(
                get_on(&conn, "store-1", &created.endpoint.id),
                Err(WebhookError::CorruptRow(_))
            ),
            "{mutate}: get must fail closed too"
        );
    }
}

#[test]
fn decrypt_refuses_tampered_ciphertext_and_unknown_id() {
    let conn = conn();
    let created = create_on(&conn, req(), now()).unwrap();
    assert!(matches!(
        decrypt_secret_on(&conn, "store-1", "wh-missing"),
        Err(WebhookError::NotFound)
    ));
    conn.execute(
        "UPDATE webhook_endpoints_local SET secret_ciphertext = 'tampered' WHERE id = ?1",
        [&created.endpoint.id],
    )
    .unwrap();
    assert!(matches!(
        decrypt_secret_on(&conn, "store-1", &created.endpoint.id),
        Err(WebhookError::SecretOpenFailed)
    ));
}

#[test]
fn registry_ops_on_unmigrated_db_are_database_errors() {
    // Every door surfaces a missing schema as Database, never a
    // panic or a misleading NotFound.
    let bare = Connection::open_in_memory().unwrap();
    assert!(matches!(
        create_on(&bare, req(), now()),
        Err(WebhookError::Database(_))
    ));
    assert!(matches!(
        list_on(&bare, "store-1"),
        Err(WebhookError::Database(_))
    ));
    assert!(matches!(
        get_on(&bare, "store-1", "wh-1"),
        Err(WebhookError::Database(_))
    ));
    assert!(matches!(
        count_active_on(&bare, "store-1"),
        Err(WebhookError::Database(_))
    ));
    assert!(matches!(
        delete_on(&bare, "store-1", "wh-1"),
        Err(WebhookError::Database(_))
    ));
    assert!(matches!(
        disabled_intervals_on(&bare, "store-1"),
        Err(WebhookError::Database(_))
    ));
    assert!(matches!(
        decrypt_secret_on(&bare, "store-1", "wh-1"),
        Err(WebhookError::Database(_))
    ));
    let update = UpdateWebhook {
        name: "renamed".to_string(),
        url: "https://hooks.example.com/kasir".to_string(),
        class: DestinationClass::PublicHttps,
        event_types: vec!["ping".to_string()],
        own_ports: vec![3099],
    };
    assert!(matches!(
        update_on(&bare, "store-1", "wh-1", update, now()),
        Err(WebhookError::Database(_))
    ));
    assert!(matches!(
        set_active_on(&bare, "store-1", "wh-1", false, None, now()),
        Err(WebhookError::Database(_))
    ));
    assert!(matches!(
        rotate_on(&bare, "store-1", "wh-1", now()),
        Err(WebhookError::Database(_))
    ));
}

#[test]
fn update_validates_fields_after_existence_check() {
    let conn = conn();
    let created = create_on(&conn, req(), now()).unwrap();
    let id = &created.endpoint.id;
    let base = UpdateWebhook {
        name: "renamed".to_string(),
        url: "https://hooks.example.com/kasir".to_string(),
        class: DestinationClass::PublicHttps,
        event_types: vec!["ping".to_string()],
        own_ports: vec![3099],
    };
    let mut bad_name = base.clone();
    bad_name.name = " ".to_string();
    assert!(matches!(
        update_on(&conn, "store-1", id, bad_name, now()),
        Err(WebhookError::InvalidName(_))
    ));
    let mut bad_events = base.clone();
    bad_events.event_types = vec![];
    assert!(matches!(
        update_on(&conn, "store-1", id, bad_events, now()),
        Err(WebhookError::EmptyEventTypes)
    ));
    // Unknown id wins over invalid fields: no validation oracle.
    let mut bad_name = base;
    bad_name.name = " ".to_string();
    assert!(matches!(
        update_on(&conn, "store-1", "wh-missing", bad_name, now()),
        Err(WebhookError::NotFound)
    ));
    // Row untouched by the refusals.
    assert_eq!(
        get_on(&conn, "store-1", id).unwrap().unwrap().name,
        "accounting hook"
    );
}

#[test]
fn concurrent_delete_between_check_and_write_is_notfound() {
    // A BEFORE UPDATE trigger deleting the row simulates another
    // writer removing the endpoint after the existence check:
    // update/rotate/set_active must answer NotFound, not Ok.
    let update = UpdateWebhook {
        name: "renamed".to_string(),
        url: "https://hooks.example.com/kasir".to_string(),
        class: DestinationClass::PublicHttps,
        event_types: vec!["ping".to_string()],
        own_ports: vec![3099],
    };
    for op in ["update", "rotate", "set_active"] {
        let conn = conn();
        let created = create_on(&conn, req(), now()).unwrap();
        let id = created.endpoint.id.clone();
        conn.execute_batch(
            "CREATE TRIGGER vanish BEFORE UPDATE ON webhook_endpoints_local \
             BEGIN DELETE FROM webhook_endpoints_local WHERE id = OLD.id; END;",
        )
        .unwrap();
        let verdict = match op {
            "update" => update_on(&conn, "store-1", &id, update.clone(), now()).map(|_| ()),
            "rotate" => rotate_on(&conn, "store-1", &id, now()).map(|_| ()),
            _ => set_active_on(&conn, "store-1", &id, false, None, now()).map(|_| ()),
        };
        assert!(
            matches!(verdict, Err(WebhookError::NotFound)),
            "{op}: {verdict:?}"
        );
    }
}

#[test]
fn legacy_disabled_transitions_record_intervals() {
    let conn = conn();
    let created = create_on(&conn, req(), now()).unwrap();
    let id = &created.endpoint.id;
    let at = |s: i64| now() + chrono::Duration::seconds(s);
    let fmt = |t: DateTime<Utc>| t.format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string();
    // Disabled before the ledger existed; disabling again opens
    // the window from the last lifecycle edit, not from now.
    conn.execute(
        "UPDATE webhook_endpoints_local SET active = 0, updated_at = ?1 WHERE id = ?2",
        rusqlite::params![fmt(at(10)), id],
    )
    .unwrap();
    set_active_on(&conn, "store-1", id, false, Some("still off"), at(50)).unwrap();
    let windows = disabled_intervals_on(&conn, "store-1").unwrap();
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].from, fmt(at(10)));
    assert_eq!(windows[0].until, None);
    // Re-enable closes that same window.
    set_active_on(&conn, "store-1", id, true, None, at(60)).unwrap();
    let windows = disabled_intervals_on(&conn, "store-1").unwrap();
    assert_eq!(windows[0].until.as_deref(), Some(fmt(at(60)).as_str()));

    // Clock skew: a legacy-disabled row whose updated_at is not
    // before the re-enable records no (negative) window.
    let skewed = kasirmu_core::migrations::fresh_db();
    let created = create_on(&skewed, req(), now()).unwrap();
    let id = &created.endpoint.id;
    skewed
        .execute(
            "UPDATE webhook_endpoints_local SET active = 0, updated_at = ?1 WHERE id = ?2",
            rusqlite::params![fmt(at(100)), id],
        )
        .unwrap();
    set_active_on(&skewed, "store-1", id, true, None, at(50)).unwrap();
    assert!(
        disabled_intervals_on(&skewed, "store-1")
            .unwrap()
            .is_empty()
    );
    // And a legacy disable stamped in the future clamps its
    // window start to now rather than opening in the future.
    skewed
        .execute(
            "UPDATE webhook_endpoints_local SET active = 0, updated_at = ?1 WHERE id = ?2",
            rusqlite::params![fmt(at(100)), id],
        )
        .unwrap();
    set_active_on(&skewed, "store-1", id, false, None, at(50)).unwrap();
    let windows = disabled_intervals_on(&skewed, "store-1").unwrap();
    assert_eq!(windows.len(), 1);
    assert_eq!(windows[0].from, fmt(at(50)));
}

#[test]
fn wrapper_store_full_lifecycle_and_debug() {
    let store = WebhookStore::from_connection(conn());
    assert_eq!(format!("{store:?}"), "WebhookStore { .. }");
    let created = store.create(req(), now()).unwrap();
    let id = created.endpoint.id.clone();
    let updated = store
        .update(
            "store-1",
            &id,
            UpdateWebhook {
                name: "renamed".to_string(),
                url: "https://hooks.example.com/kasir".to_string(),
                class: DestinationClass::PublicHttps,
                event_types: vec!["ping".to_string()],
                own_ports: vec![3099],
            },
            now(),
        )
        .unwrap();
    assert_eq!(updated.name, "renamed");
    let paused = store
        .set_active("store-1", &id, false, Some("off"), now())
        .unwrap();
    assert!(!paused.active);
    assert_eq!(store.count_active("store-1").unwrap(), 0);
    let rotated = store.rotate("store-1", &id, now()).unwrap();
    assert_ne!(rotated.secret, created.secret);
    assert_eq!(
        store.get("store-1", &id).unwrap().unwrap().secret_prefix,
        rotated.endpoint.secret_prefix
    );
    assert!(store.delete("store-1", &id).unwrap());
}

#[test]
fn wrapper_store_open_on_migrated_file_and_bad_path() {
    let dir =
        std::env::temp_dir().join(format!("kasirmu-webhook-store-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("global.db");
    {
        let mut migrated = Connection::open(&path).unwrap();
        kasirmu_core::migrations::run(&mut migrated).unwrap();
    }
    let store = WebhookStore::open(&path).unwrap();
    let created = store.create(req(), now()).unwrap();
    assert_eq!(store.list("store-1").unwrap().len(), 1);
    assert!(
        store
            .get("store-1", &created.endpoint.id)
            .unwrap()
            .is_some()
    );
    drop(store);
    // A path in a missing directory is a Database error.
    assert!(matches!(
        WebhookStore::open(&dir.join("missing").join("global.db")),
        Err(WebhookError::Database(_))
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn wrapper_store_recovers_poisoned_lock() {
    // A holder panicking mid-operation poisons the mutex; the
    // store takes the lock anyway (every write is one
    // transaction) instead of stalling forever.
    let store = std::sync::Arc::new(WebhookStore::from_connection(conn()));
    store.create(req(), now()).unwrap();
    let poisoner = std::sync::Arc::clone(&store);
    let handle = std::thread::spawn(move || {
        let _guard = poisoner.conn.lock().unwrap();
        panic!("simulated holder panic");
    });
    assert!(handle.join().is_err());
    assert_eq!(store.list("store-1").unwrap().len(), 1);
    assert_eq!(store.count_active("store-1").unwrap(), 1);
}

#[test]
fn delete_after_write_before_reread_is_notfound() {
    // An AFTER UPDATE trigger deleting the row simulates a
    // concurrent delete landing between the write commit and
    // the re-read: the doors answer NotFound, not a stale Ok.
    let update = UpdateWebhook {
        name: "renamed".to_string(),
        url: "https://hooks.example.com/kasir".to_string(),
        class: DestinationClass::PublicHttps,
        event_types: vec!["ping".to_string()],
        own_ports: vec![3099],
    };
    for op in ["update", "rotate", "set_active"] {
        let conn = conn();
        let created = create_on(&conn, req(), now()).unwrap();
        let id = created.endpoint.id.clone();
        conn.execute_batch(
            "CREATE TRIGGER vanish_after AFTER UPDATE ON webhook_endpoints_local \
             BEGIN DELETE FROM webhook_endpoints_local WHERE id = OLD.id; END;",
        )
        .unwrap();
        let verdict = match op {
            "update" => update_on(&conn, "store-1", &id, update.clone(), now()).map(|_| ()),
            "rotate" => rotate_on(&conn, "store-1", &id, now()).map(|_| ()),
            _ => set_active_on(&conn, "store-1", &id, false, None, now()).map(|_| ()),
        };
        assert!(
            matches!(verdict, Err(WebhookError::NotFound)),
            "{op}: {verdict:?}"
        );
    }
}
