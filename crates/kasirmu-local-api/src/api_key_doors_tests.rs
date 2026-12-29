//! Service-layer tests for the API-key IPC doors (ADR-87 D4/D5, 4C).

use super::*;
use crate::api_keys::{ApiKeyStore, VerifyOutcome};
use chrono::{TimeZone, Utc};

fn now() -> chrono::DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 29, 12, 0, 0).unwrap()
}

fn create(
    global: &rusqlite::Connection,
    store_id: &str,
    preset: Option<&str>,
    permissions: Option<Vec<String>>,
    never_expires: bool,
) -> Result<CreatedApiKeyDto, KeyDoorError> {
    create_key(
        global,
        "accounting sync",
        store_id,
        preset,
        permissions,
        never_expires,
        None,
        "user-owner",
        now(),
    )
}

fn create_expiring(
    global: &rusqlite::Connection,
    never_expires: bool,
    expires_in_days: Option<u32>,
) -> Result<CreatedApiKeyDto, KeyDoorError> {
    create_key(
        global,
        "expiry choice",
        "store-1",
        Some("dashboard"),
        None,
        never_expires,
        expires_in_days,
        "user-owner",
        now(),
    )
}

#[test]
fn create_with_preset_defaults_to_365_day_expiry() {
    let global = kasirmu_core::migrations::fresh_db();
    let created = create(&global, "store-1", Some("dashboard"), None, false).unwrap();
    assert!(created.plaintext.starts_with("kasir_"));
    assert_eq!(created.plaintext.len(), 70);
    assert_eq!(created.key.store_id, "store-1");
    assert_eq!(created.key.created_by, "user-owner");
    assert_eq!(created.key.key_prefix, &created.plaintext[..12]);
    assert_eq!(
        created.key.permissions,
        kasirmu_api::read_tiers::resolve_preset("dashboard")
            .unwrap()
            .iter()
            .map(|s| s.to_string())
            .collect::<Vec<_>>()
    );
    // 2026-12-29 + 365 days.
    assert_eq!(
        created.key.expires_at.as_deref(),
        Some("2027-12-29T12:00:00.000Z")
    );
    assert!(created.key.revoked_at.is_none());
}

#[test]
fn create_never_expires_and_explicit_permissions() {
    let global = kasirmu_core::migrations::fresh_db();
    let created = create(
        &global,
        "store-1",
        None,
        Some(vec!["sales:view".into(), "inventory:view".into()]),
        true,
    )
    .unwrap();
    assert!(created.key.expires_at.is_none());
    assert_eq!(created.key.permissions, ["sales:view", "inventory:view"]);
}

#[test]
fn create_refuses_both_neither_unknown_preset_and_ungrantable_key() {
    let global = kasirmu_core::migrations::fresh_db();
    for result in [
        create(
            &global,
            "store-1",
            Some("audit"),
            Some(vec!["sales:view".into()]),
            false,
        ),
        create(&global, "store-1", None, None, false),
        create(&global, "store-1", Some("superuser"), None, false),
        create(
            &global,
            "store-1",
            None,
            Some(vec!["sales:void".into()]),
            false,
        ),
        create(&global, "store-1", None, Some(vec![]), false),
    ] {
        assert!(
            matches!(result, Err(KeyDoorError::Invalid(_))),
            "{result:?}"
        );
    }
    assert!(list_keys(&global, "store-1").unwrap().is_empty());
}

#[test]
fn list_is_store_scoped_and_carries_no_plaintext_or_hash() {
    let global = kasirmu_core::migrations::fresh_db();
    let a = create(&global, "store-1", Some("audit"), None, false).unwrap();
    let _b = create(&global, "store-2", Some("audit"), None, false).unwrap();
    let listed = list_keys(&global, "store-1").unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, a.key.id);
    let json = serde_json::to_string(&listed).unwrap();
    assert!(!json.contains(&a.plaintext), "list leaked plaintext");
    let hash: String = global
        .query_row(
            "SELECT key_hash FROM api_keys WHERE id = ?1",
            [&a.key.id],
            |r| r.get(0),
        )
        .unwrap();
    assert!(!json.contains(&hash), "list leaked hash");
    // camelCase wire shape.
    assert!(json.contains("\"storeId\":\"store-1\""), "{json}");
    assert!(json.contains("\"keyPrefix\""), "{json}");
}

#[test]
fn revoke_roundtrip_makes_verify_fail_and_is_idempotent() {
    let global = kasirmu_core::migrations::fresh_db();
    let created = create(&global, "store-1", Some("terminal"), None, false).unwrap();
    assert!(revoke_key(&global, &created.key.id, now()).unwrap());
    assert!(!revoke_key(&global, &created.key.id, now()).unwrap());
    assert!(!revoke_key(&global, "no-such-key", now()).unwrap());
    let store = ApiKeyStore::from_connection(global);
    assert!(matches!(
        store.verify(&created.plaintext, now()).unwrap(),
        VerifyOutcome::Revoked(_)
    ));
}

#[test]
fn revoke_all_is_scoped_to_one_store() {
    let global = kasirmu_core::migrations::fresh_db();
    create(&global, "store-1", Some("audit"), None, false).unwrap();
    create(&global, "store-1", Some("audit"), None, false).unwrap();
    let other = create(&global, "store-2", Some("audit"), None, false).unwrap();
    assert_eq!(revoke_all_keys(&global, "store-1", now()).unwrap(), 2);
    assert_eq!(revoke_all_keys(&global, "store-1", now()).unwrap(), 0);
    let listed = list_keys(&global, "store-2").unwrap();
    assert_eq!(listed[0].id, other.key.id);
    assert!(listed[0].revoked_at.is_none());
}

#[test]
fn audit_rows_name_actor_key_and_permissions_without_secret() {
    let global = kasirmu_core::migrations::fresh_db();
    let store_db = kasirmu_core::migrations::fresh_db();
    let created = create(&global, "store-1", Some("dashboard"), None, false).unwrap();
    write_key_audit(
        &store_db,
        "user-owner",
        ACTION_KEY_CREATE,
        Some(&created.key),
        None,
    )
    .unwrap();
    revoke_key(&global, &created.key.id, now()).unwrap();
    write_key_audit(
        &store_db,
        "user-owner",
        ACTION_KEY_REVOKE,
        Some(&created.key),
        None,
    )
    .unwrap();

    let mut stmt = store_db
        .prepare("SELECT user_id, action, target_type, target_id, details, outcome FROM audit_log ORDER BY rowid")
        .unwrap();
    type AuditRow = (
        String,
        String,
        Option<String>,
        Option<String>,
        String,
        String,
    );
    let rows: Vec<AuditRow> = stmt
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
            ))
        })
        .unwrap()
        .map(|r| r.unwrap())
        .collect();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].0, "user-owner");
    assert_eq!(rows[0].1, "local_api.key.create");
    assert_eq!(rows[1].1, "local_api.key.revoke");
    for row in &rows {
        assert_eq!(row.2.as_deref(), Some("api_key"));
        assert_eq!(row.3.as_deref(), Some(created.key.id.as_str()));
        assert_eq!(row.5, "success");
        let details: serde_json::Value = serde_json::from_str(&row.4).unwrap();
        assert_eq!(details["key_id"], created.key.id);
        assert_eq!(details["name"], "accounting sync");
        assert_eq!(details["store_id"], "store-1");
        assert!(details["permissions"].is_array());
        assert!(details.get("token").is_none(), "AUD-06 redacted key name");
        assert!(!row.4.contains(&created.plaintext));
    }
}

#[test]
fn created_dto_debug_redacts_plaintext() {
    let global = kasirmu_core::migrations::fresh_db();
    let created = create(&global, "store-1", Some("audit"), None, false).unwrap();
    let debug = format!("{created:?}");
    assert!(!debug.contains(&created.plaintext), "{debug}");
}

/// ADR-87 D8/D9: the key door accepts all seven presets, including
/// the PII-bearing `accounting` preset with its exact key list —
/// before slice 5B naming it was refused as unknown.
#[test]
fn create_accepts_every_preset_including_accounting() {
    let global = kasirmu_core::migrations::fresh_db();
    for name in [
        "terminal",
        "dashboard",
        "audit",
        "accounting",
        "inventory-sync",
        "catalog-sync",
        "ecommerce-sync",
    ] {
        let created = create(&global, "store-1", Some(name), None, false)
            .unwrap_or_else(|e| panic!("preset {name} must create a key: {e}"));
        assert_eq!(
            created.key.permissions,
            kasirmu_api::read_tiers::resolve_preset(name)
                .unwrap()
                .iter()
                .map(|s| s.to_string())
                .collect::<Vec<_>>(),
            "preset {name}"
        );
    }
    let accounting = create(&global, "store-1", Some("accounting"), None, false).unwrap();
    assert_eq!(
        accounting.key.permissions,
        ["sales:view", "inventory:view", "reports:view"]
    );
}

/// ADR-87 slice 6: the operator picks the key lifetime in days.
/// `Some(90)` expires exactly 90 days after creation; the 365-day
/// default (pinned above) applies only when no choice is made.
#[test]
fn create_with_expires_in_days_90() {
    let global = kasirmu_core::migrations::fresh_db();
    let created = create_expiring(&global, false, Some(90)).unwrap();
    // 2026-12-29 + 90 days.
    assert_eq!(
        created.key.expires_at.as_deref(),
        Some("2027-03-29T12:00:00.000Z")
    );
}

#[test]
fn create_refuses_never_expires_with_expires_in_days() {
    let global = kasirmu_core::migrations::fresh_db();
    let result = create_expiring(&global, true, Some(90));
    assert!(
        matches!(result, Err(KeyDoorError::Invalid(_))),
        "{result:?}"
    );
    assert!(list_keys(&global, "store-1").unwrap().is_empty());
}

#[test]
fn create_refuses_expires_in_days_outside_1_to_3650() {
    let global = kasirmu_core::migrations::fresh_db();
    for days in [0, 3651] {
        let result = create_expiring(&global, false, Some(days));
        assert!(
            matches!(result, Err(KeyDoorError::Invalid(_))),
            "days {days}: {result:?}"
        );
    }
    assert!(list_keys(&global, "store-1").unwrap().is_empty());
    // The bounds themselves are accepted.
    assert!(create_expiring(&global, false, Some(1)).is_ok());
    assert!(create_expiring(&global, false, Some(3650)).is_ok());
}

/// Store-id normalisation parity across the key doors: creation
/// trims the bound store (paste noise), so list and revoke-all must
/// resolve the same padded spelling to that store — otherwise the
/// operator sees an empty list for a store with live keys and a
/// revoke-all that reports success while revoking nothing, leaving
/// the credential live. A blank store is refused, never answered
/// as "no keys".
#[test]
fn list_and_revoke_all_resolve_the_store_creation_trimmed() {
    let global = kasirmu_core::migrations::fresh_db();
    let created = create(&global, " store-1 ", Some("dashboard"), None, false).unwrap();
    assert_eq!(created.key.store_id, "store-1");

    let listed = list_keys(&global, " store-1 ").unwrap();
    assert_eq!(listed.len(), 1, "padded list must see the bound key");
    assert_eq!(listed[0].id, created.key.id);

    assert_eq!(revoke_all_keys(&global, " store-1 ", now()).unwrap(), 1);
    let store = ApiKeyStore::from_connection(global);
    assert!(matches!(
        store.verify(&created.plaintext, now()).unwrap(),
        VerifyOutcome::Revoked(_)
    ));
}

#[test]
fn list_and_revoke_all_refuse_a_blank_store() {
    let global = kasirmu_core::migrations::fresh_db();
    create(&global, "store-1", Some("dashboard"), None, false).unwrap();
    assert!(matches!(
        list_keys(&global, "  "),
        Err(KeyDoorError::Invalid(_))
    ));
    assert!(matches!(
        revoke_all_keys(&global, "", now()),
        Err(KeyDoorError::Invalid(_))
    ));
    // The refusal revoked nothing.
    assert_eq!(list_keys(&global, "store-1").unwrap().len(), 1);
}
