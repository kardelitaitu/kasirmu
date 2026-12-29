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
    unknown.event_types = vec!["sale.completed".to_string(), "stock.adjusted".to_string()];
    match create_on(&conn, unknown, now()) {
        Err(WebhookError::RejectedEventTypes(rejected)) => {
            assert_eq!(rejected, vec!["stock.adjusted".to_string()]);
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
fn corrupt_row_fails_closed() {
    let conn = conn();
    conn.execute(
        "INSERT INTO webhook_endpoints_local \
         (id, store_id, name, url, destination_class, event_types, \
          secret_ciphertext, secret_prefix, created_by) \
         VALUES ('wh-x', 'store-1', 'n', 'https://example.com/h', \
                 'public_https', '[\"stock.adjusted\"]', 'cipher', \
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
