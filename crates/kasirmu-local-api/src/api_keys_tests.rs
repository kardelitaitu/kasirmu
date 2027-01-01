//! ADR-87 D4/D5 sub-slice 4A: schema + API-key store tests.
//!
//! The store is exercised over a freshly migrated in-memory database
//! (`kasirmu_core::migrations::fresh_db`), which is also how the
//! migration tests below prove the table lands by the shared registry.

use super::*;
use chrono::TimeZone;

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 29, 12, 0, 0).unwrap()
}

fn store() -> ApiKeyStore {
    ApiKeyStore::from_connection(kasirmu_core::migrations::fresh_db())
}

fn req() -> CreateApiKey {
    CreateApiKey {
        name: "accounting sync".to_string(),
        store_id: "store-1".to_string(),
        permissions: vec!["sales:view".to_string(), "inventory:view".to_string()],
        expires_at: Some(default_expires_at(now())),
        created_by: "user-owner".to_string(),
        now: now(),
    }
}

#[test]
fn create_verify_roundtrip() {
    let store = store();
    let created = store.create(req()).unwrap();
    let plaintext = &created.plaintext;
    assert!(plaintext.starts_with("kasir_"), "format: {plaintext}");
    assert_eq!(plaintext.len(), 6 + 64);
    assert!(
        plaintext[6..]
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    );
    assert!(looks_like_api_key(plaintext));
    assert_eq!(created.metadata.key_prefix, &plaintext[..12]);
    assert_eq!(created.metadata.name, "accounting sync");
    assert_eq!(created.metadata.store_id, "store-1");
    assert_eq!(created.metadata.created_by, "user-owner");
    assert!(created.metadata.revoked_at.is_none());
    assert!(created.metadata.last_used_at.is_none());

    // Only the SHA-256 hex is stored — never the plaintext.
    let (hash, stored_prefix): (String, String) = {
        let conn = store.conn.lock().unwrap();
        conn.query_row(
            "SELECT key_hash, key_prefix FROM api_keys WHERE id = ?1",
            [&created.metadata.id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap()
    };
    assert_eq!(hash.len(), 64);
    assert_ne!(hash, *plaintext);
    assert_eq!(hash, hash_api_key(plaintext));
    assert_eq!(stored_prefix, created.metadata.key_prefix);

    match store.verify(plaintext, now()).unwrap() {
        VerifyOutcome::Valid(v) => {
            assert_eq!(v.id, created.metadata.id);
            assert_eq!(v.name, "accounting sync");
            assert_eq!(v.store_id, "store-1");
            assert_eq!(v.permissions, vec!["sales:view", "inventory:view"]);
        }
        other => panic!("expected Valid, got {other:?}"),
    }
}

#[test]
fn wrong_and_malformed_keys_are_unknown() {
    let store = store();
    let created = store.create(req()).unwrap();
    let other = format!("kasir_{}", "0".repeat(64));
    assert_ne!(other, created.plaintext);
    assert!(matches!(
        store.verify(&other, now()).unwrap(),
        VerifyOutcome::Unknown
    ));
    for bad in [
        "",
        "kasir_",
        "kasir_xyz",
        "Bearer abc",
        &created.plaintext[..20],
    ] {
        assert!(
            matches!(store.verify(bad, now()).unwrap(), VerifyOutcome::Unknown),
            "malformed {bad:?} must be Unknown, not an error oracle"
        );
        assert!(!looks_like_api_key(bad));
    }
}

#[test]
fn revoked_key_verifies_as_revoked() {
    let store = store();
    let created = store.create(req()).unwrap();
    assert!(store.revoke(&created.metadata.id, now()).unwrap());
    // Second revoke is a no-op, unknown id likewise.
    assert!(!store.revoke(&created.metadata.id, now()).unwrap());
    assert!(!store.revoke("no-such-id", now()).unwrap());
    match store.verify(&created.plaintext, now()).unwrap() {
        VerifyOutcome::Revoked(id) => {
            assert_eq!(id.id, created.metadata.id);
            assert_eq!(id.store_id, "store-1");
        }
        other => panic!("expected Revoked, got {other:?}"),
    }
    let listed = store.list().unwrap();
    assert!(listed[0].revoked_at.is_some());
}

#[test]
fn expired_key_verifies_as_expired_at_the_boundary() {
    let store = store();
    let mut r = req();
    r.expires_at = Some(now() + chrono::Duration::hours(1));
    let created = store.create(r).unwrap();
    assert!(matches!(
        store
            .verify(&created.plaintext, now() + chrono::Duration::minutes(59))
            .unwrap(),
        VerifyOutcome::Valid(_)
    ));
    // At expires_at the key is dead (expiry is exclusive).
    assert!(matches!(
        store
            .verify(&created.plaintext, now() + chrono::Duration::hours(1))
            .unwrap(),
        VerifyOutcome::Expired(_)
    ));
    assert!(matches!(
        store
            .verify(&created.plaintext, now() + chrono::Duration::days(30))
            .unwrap(),
        VerifyOutcome::Expired(_)
    ));
}

#[test]
fn never_expire_and_default_expiry() {
    assert_eq!(
        default_expires_at(now()),
        now() + chrono::Duration::days(365)
    );
    let store = store();
    let mut r = req();
    r.expires_at = None;
    let created = store.create(r).unwrap();
    assert!(created.metadata.expires_at.is_none());
    assert!(matches!(
        store
            .verify(&created.plaintext, now() + chrono::Duration::days(3650))
            .unwrap(),
        VerifyOutcome::Valid(_)
    ));
}

#[test]
fn revoked_takes_precedence_over_expired() {
    let store = store();
    let mut r = req();
    r.expires_at = Some(now() + chrono::Duration::hours(1));
    let created = store.create(r).unwrap();
    store.revoke(&created.metadata.id, now()).unwrap();
    assert!(matches!(
        store
            .verify(&created.plaintext, now() + chrono::Duration::days(1))
            .unwrap(),
        VerifyOutcome::Revoked(_)
    ));
}

#[test]
fn name_validation_refusals() {
    let store = store();
    for bad in [
        "",
        "   ",
        &"x".repeat(65),
        "line\nbreak",
        "tab\tname",
        "bell\u{7}",
    ] {
        let mut r = req();
        r.name = bad.to_string();
        assert!(
            matches!(store.create(r), Err(ApiKeyError::InvalidName(_))),
            "name {bad:?} must be refused"
        );
    }
    // 64 chars is the bound; surrounding whitespace is trimmed away.
    let mut r = req();
    r.name = format!("  {}  ", "x".repeat(64));
    let created = store.create(r).unwrap();
    assert_eq!(created.metadata.name, "x".repeat(64));
}

#[test]
fn permission_allowlist_refusals() {
    let store = store();
    // Empty list: a key granting nothing is a footgun — refused even
    // though a scopeless token claim exists elsewhere.
    let mut r = req();
    r.permissions = vec![];
    assert!(matches!(
        store.create(r),
        Err(ApiKeyError::EmptyPermissions)
    ));

    for bad in [
        "sales:void",
        "*",
        "sales:*",
        "foo:bar",
        "topology:write",
        "staff:create",
    ] {
        let mut r = req();
        r.permissions = vec!["sales:view".to_string(), bad.to_string()];
        match store.create(r) {
            Err(ApiKeyError::RejectedPermissions(rejected)) => {
                assert_eq!(rejected, vec![bad.to_string()], "refusal names the key");
            }
            other => panic!("{bad} must be refused, got {other:?}"),
        }
    }
    // Nothing was persisted by the refusals.
    assert!(store.list().unwrap().is_empty());
}

#[test]
fn duplicate_permissions_are_deduped_in_order() {
    let store = store();
    let mut r = req();
    r.permissions = vec![
        "inventory:view".to_string(),
        "sales:view".to_string(),
        "inventory:view".to_string(),
    ];
    let created = store.create(r).unwrap();
    assert_eq!(
        created.metadata.permissions,
        vec!["inventory:view", "sales:view"]
    );
}

#[test]
fn store_created_by_and_expiry_validation() {
    let store = store();
    let mut r = req();
    r.store_id = "  ".to_string();
    assert!(matches!(store.create(r), Err(ApiKeyError::InvalidStoreId)));
    let mut r = req();
    r.created_by = "".to_string();
    assert!(matches!(
        store.create(r),
        Err(ApiKeyError::InvalidCreatedBy)
    ));
    let mut r = req();
    r.expires_at = Some(now());
    assert!(matches!(store.create(r), Err(ApiKeyError::InvalidExpiry)));
    let mut r = req();
    r.expires_at = Some(now() - chrono::Duration::days(1));
    assert!(matches!(store.create(r), Err(ApiKeyError::InvalidExpiry)));
}

#[test]
fn duplicate_hash_is_impossible() {
    let store = store();
    let created = store.create(req()).unwrap();
    // The unique index refuses a second row carrying the same hash,
    // and the insert primitive maps that to DuplicateHash.
    let conn = store.conn.lock().unwrap();
    let hash = hash_api_key(&created.plaintext);
    let err = insert_row(
        &conn,
        &created.metadata.id,
        "clone",
        "store-1",
        &hash,
        &created.metadata.key_prefix,
        &["sales:view".to_string()],
        now(),
        None,
        "user-owner",
    )
    .unwrap_err();
    assert!(matches!(err, ApiKeyError::DuplicateHash), "got {err:?}");
}

#[test]
fn list_returns_metadata_only() {
    let store = store();
    let created = store.create(req()).unwrap();
    let listed = store.list().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0], created.metadata);
    let json = serde_json::to_string(&listed).unwrap();
    assert!(
        !json.contains(&created.plaintext),
        "list must not carry plaintext"
    );
    assert!(
        !json.contains(&hash_api_key(&created.plaintext)),
        "list must not carry the hash"
    );
    assert!(json.contains(&created.metadata.key_prefix));
}

#[test]
fn debug_output_redacts_plaintext_and_hash() {
    let store = store();
    let created = store.create(req()).unwrap();
    let dbg = format!("{created:?}");
    assert!(
        !dbg.contains(&created.plaintext),
        "Debug leaked plaintext: {dbg}"
    );
    assert!(!dbg.contains(&hash_api_key(&created.plaintext)));
    assert!(dbg.contains(&created.metadata.key_prefix));
    let store_dbg = format!("{store:?}");
    assert!(!store_dbg.contains(&created.plaintext));
}

#[test]
fn touch_if_stale_throttles_writes() {
    let store = store();
    let created = store.create(req()).unwrap();
    let id = &created.metadata.id;
    assert!(
        store.touch_if_stale(id, now()).unwrap(),
        "first touch writes"
    );
    assert!(
        !store.touch_if_stale(id, now()).unwrap(),
        "immediate re-touch is throttled"
    );
    assert!(
        !store
            .touch_if_stale(id, now() + chrono::Duration::minutes(9))
            .unwrap()
    );
    assert!(
        store
            .touch_if_stale(id, now() + chrono::Duration::minutes(11))
            .unwrap(),
        "stale after the throttle window"
    );
    assert!(!store.touch_if_stale("no-such-id", now()).unwrap());
    store.revoke(id, now()).unwrap();
    assert!(
        !store
            .touch_if_stale(id, now() + chrono::Duration::hours(1))
            .unwrap(),
        "revoked keys are not touched"
    );
    assert!(store.list().unwrap()[0].last_used_at.is_some());
}

#[test]
fn revoke_all_and_active_count() {
    let store = store();
    let a = store.create(req()).unwrap();
    let mut r = req();
    r.name = "second".to_string();
    let b = store.create(r).unwrap();
    let mut r = req();
    r.name = "short-lived".to_string();
    r.expires_at = Some(now() + chrono::Duration::hours(1));
    store.create(r).unwrap();

    assert_eq!(store.active_count(now()).unwrap(), 3);
    assert_eq!(
        store
            .active_count(now() + chrono::Duration::hours(2))
            .unwrap(),
        2
    );
    store.revoke(&a.metadata.id, now()).unwrap();
    assert_eq!(store.active_count(now()).unwrap(), 2);

    // D5: rotating the install secret revokes every live key; the
    // already-revoked one is not counted twice.
    assert_eq!(store.revoke_all(now()).unwrap(), 2);
    assert_eq!(store.revoke_all(now()).unwrap(), 0);
    assert_eq!(store.active_count(now()).unwrap(), 0);
    assert!(matches!(
        store.verify(&b.plaintext, now()).unwrap(),
        VerifyOutcome::Revoked(_)
    ));
}

#[test]
fn corrupt_stored_permissions_fail_closed() {
    let store = store();
    let created = store.create(req()).unwrap();
    for corrupt in [
        "not json",
        "[\"sales:void\"]",
        "[]",
        "{\"sales:view\":true}",
    ] {
        {
            let conn = store.conn.lock().unwrap();
            conn.execute(
                "UPDATE api_keys SET permissions = ?1 WHERE id = ?2",
                rusqlite::params![corrupt, created.metadata.id],
            )
            .unwrap();
        }
        assert!(
            store.verify(&created.plaintext, now()).is_err(),
            "corrupt permissions {corrupt:?} must fail closed, never Valid"
        );
    }
}

/// Synthesized claims bypass JWT validation, so the stored identity
/// must be re-judged at verify like the stored permissions: the key
/// id becomes the claims `jti` (and the write-audit `key_id`) and the
/// name becomes `sub`. A blank/padded/control id or name -- only
/// reachable through a tampered or pre-guard row, since mint refuses
/// a blank name and generates a UUID id; the schema CHECKs only
/// non-empty length on name/store_id and nothing on id, so
/// whitespace-only and blank-id rows are storable -- would
/// otherwise authenticate with an identity the JWT door refuses
/// (blank `sub`, unrevocable blank `jti`), and every write it made
/// would audit to nobody. A blank/padded `store_id` is the same
/// corruption on the binding half. All of it fails closed.
#[test]
fn corrupt_stored_identity_fails_closed() {
    let store = store();
    let created = store.create(req()).unwrap();
    let original_id = created.metadata.id.clone();
    for (column, corrupt) in [
        ("id", ""),
        ("id", "   "),
        ("id", " padded-id "),
        ("id", "two words"),
        ("name", "   "),
        ("name", " padded name "),
        ("name", "line\nbreak"),
        ("store_id", "   "),
        ("store_id", " store-1 "),
    ] {
        {
            let conn = store.conn.lock().unwrap();
            conn.execute(
                &format!("UPDATE api_keys SET {column} = ?1 WHERE key_hash = ?2"),
                rusqlite::params![corrupt, hash_api_key(&created.plaintext)],
            )
            .unwrap();
        }
        assert!(
            matches!(
                store.verify(&created.plaintext, now()),
                Err(ApiKeyError::CorruptIdentity)
            ),
            "corrupt {column} {corrupt:?} must fail closed, never Valid"
        );
        // Restore the minted row for the next case.
        {
            let conn = store.conn.lock().unwrap();
            conn.execute(
                "UPDATE api_keys SET id = ?1, name = ?2, store_id = ?3 \
                 WHERE key_hash = ?4",
                rusqlite::params![
                    original_id,
                    "accounting sync",
                    "store-1",
                    hash_api_key(&created.plaintext)
                ],
            )
            .unwrap();
        }
    }
    // The restored minted row verifies again: the refusal judged the
    // stored identity, not the presented key.
    assert!(matches!(
        store.verify(&created.plaintext, now()).unwrap(),
        VerifyOutcome::Valid(_)
    ));
}

#[test]
fn fresh_db_migration_creates_table_and_unique_hash_index() {
    let conn = kasirmu_core::migrations::fresh_db();
    let table: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='api_keys'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(table, 1);
    // The hash lookup index exists and is unique.
    let mut stmt = conn.prepare("PRAGMA index_list('api_keys')").unwrap();
    let indexes: Vec<(String, i64)> = stmt
        .query_map([], |r| Ok((r.get::<_, String>(1)?, r.get::<_, i64>(2)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert!(
        indexes
            .iter()
            .any(|(name, unique)| name == "idx_api_keys_key_hash" && *unique == 1),
        "unique hash index missing: {indexes:?}"
    );
    // Columns per ADR-87 D4.
    let mut stmt = conn.prepare("PRAGMA table_info('api_keys')").unwrap();
    let cols: Vec<String> = stmt
        .query_map([], |r| r.get::<_, String>(1))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        cols,
        vec![
            "id",
            "name",
            "store_id",
            "key_hash",
            "key_prefix",
            "permissions",
            "created_at",
            "expires_at",
            "revoked_at",
            "last_used_at",
            "created_by",
        ]
    );
}

#[test]
fn upgrade_migration_on_pre_existing_db() {
    // A database migrated up to (but not including) the api_keys
    // migration, carrying live rows, upgrades in place.
    let all = kasirmu_core::migrations::ALL;
    let pos = all
        .iter()
        .position(|m| m.id == "20261229_api_keys.sql")
        .expect("api_keys migration registered");
    let mut conn = rusqlite::Connection::open_in_memory().unwrap();
    platform_core::database::run(&mut conn, &all[..pos]).unwrap();
    let before: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='api_keys'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(before, 0, "pre-upgrade DB has no api_keys");
    conn.execute(
        "INSERT INTO sync_terminals (terminal_id, secret_hash) VALUES ('term-1', 'abc')",
        [],
    )
    .unwrap();

    kasirmu_core::migrations::run(&mut conn).unwrap();

    let kept: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sync_terminals WHERE terminal_id='term-1'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(kept, 1, "existing rows survive the upgrade");
    // And the upgraded DB serves the store.
    let store = ApiKeyStore::from_connection(conn);
    let created = store.create(req()).unwrap();
    assert!(matches!(
        store.verify(&created.plaintext, now()).unwrap(),
        VerifyOutcome::Valid(_)
    ));
    // Re-running the registry is a no-op (forward-only contract).
    let mut conn = store.conn.into_inner().unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
}

#[test]
fn registry_contains_api_keys_exactly_once() {
    let count = kasirmu_core::migrations::ALL
        .iter()
        .filter(|m| m.id == "20261229_api_keys.sql")
        .count();
    assert_eq!(count, 1);
}

#[test]
fn open_on_a_migrated_global_db_file() {
    // The production constructor: a dedicated WAL connection on the
    // already-migrated global DB file (audit-sink precedent).
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-local-api-keys");
    let path = scratch.path().join("global.sqlite");
    {
        let mut conn = rusqlite::Connection::open(&path).unwrap();
        kasirmu_core::migrations::run(&mut conn).unwrap();
    }
    let store = ApiKeyStore::open(&path).unwrap();
    let created = store.create(req()).unwrap();
    assert!(matches!(
        store.verify(&created.plaintext, now()).unwrap(),
        VerifyOutcome::Valid(_)
    ));
    // A second store on the same file sees the key: the file, not
    // the process, is the authority.
    let reopened = ApiKeyStore::open(&path).unwrap();
    assert_eq!(reopened.list().unwrap().len(), 1);
}

#[test]
fn error_display_names_the_refusal_without_secrets() {
    let cases = [
        ApiKeyError::InvalidName("must not be empty"),
        ApiKeyError::InvalidStoreId,
        ApiKeyError::InvalidCreatedBy,
        ApiKeyError::InvalidExpiry,
        ApiKeyError::EmptyPermissions,
        ApiKeyError::RejectedPermissions(vec!["sales:void".to_string()]),
        ApiKeyError::DuplicateHash,
        ApiKeyError::CorruptPermissions,
        ApiKeyError::CorruptIdentity,
    ];
    for err in cases {
        let msg = err.to_string();
        assert!(!msg.is_empty());
        assert!(!msg.contains("kasir_"), "error must not carry a key: {msg}");
    }
    assert!(
        ApiKeyError::RejectedPermissions(vec!["sales:void".to_string()])
            .to_string()
            .contains("sales:void")
    );
}

// ── ADR-87 D5: keys never travel in exports or restores (4D) ──────

/// A migrated file-backed database at `path`.
fn migrated_file_db(path: &std::path::Path) {
    let mut conn = rusqlite::Connection::open(path).unwrap();
    kasirmu_core::migrations::run(&mut conn).unwrap();
}

fn api_key_count(path: &std::path::Path) -> i64 {
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.query_row("SELECT COUNT(*) FROM api_keys", [], |r| r.get(0))
        .unwrap()
}

#[test]
fn backup_snapshot_carries_no_api_key_rows_or_hash() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-local-api-keys-backup");
    let live = scratch.path().join("global.sqlite");
    let backup = scratch.path().join("global.backup.db");
    migrated_file_db(&live);
    let store = ApiKeyStore::open(&live).unwrap();
    let created = store.create(req()).unwrap();
    let hash = hash_api_key(&created.plaintext);

    {
        let conn = rusqlite::Connection::open(&live).unwrap();
        kasirmu_core::db::Store::new(&conn)
            .backup(backup.to_str().unwrap())
            .unwrap();
    }

    assert_eq!(
        api_key_count(&backup),
        0,
        "a backup snapshot is an export arm: no api_keys rows may travel in it"
    );
    let bytes = std::fs::read(&backup).unwrap();
    assert!(
        !bytes.windows(hash.len()).any(|w| w == hash.as_bytes()),
        "the key hash must not be recoverable from the backup file bytes"
    );
    assert!(
        !bytes
            .windows(created.plaintext.len())
            .any(|w| w == created.plaintext.as_bytes()),
        "the plaintext must not be in the backup file bytes"
    );
    // The live key is untouched: stripping the snapshot is not revocation.
    assert!(matches!(
        store.verify(&created.plaintext, now()).unwrap(),
        VerifyOutcome::Valid(_)
    ));
}

#[test]
fn restore_wipes_transplanted_api_keys() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-local-api-keys-restore");
    let candidate = scratch.path().join("candidate.db");
    let live = scratch.path().join("live.db");
    migrated_file_db(&candidate);
    migrated_file_db(&live);
    let created = ApiKeyStore::open(&candidate)
        .unwrap()
        .create(req())
        .unwrap();

    kasirmu_core::db::restore_from(&candidate, &live).unwrap();

    assert_eq!(
        api_key_count(&live),
        0,
        "restore wipes api_keys: a restored hash is a credential transplant"
    );
    let restored = ApiKeyStore::open(&live).unwrap();
    assert!(
        matches!(
            restored.verify(&created.plaintext, now()).unwrap(),
            VerifyOutcome::Unknown
        ),
        "a transplanted key must not authenticate after restore"
    );
}

#[test]
fn restore_of_pre_api_keys_backup_still_works() {
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-local-api-keys-old-restore");
    let candidate = scratch.path().join("old.db");
    let live = scratch.path().join("live.db");
    // A backup from before the api_keys migration: no table at all.
    let all = kasirmu_core::migrations::ALL;
    let pos = all
        .iter()
        .position(|m| m.id == "20261229_api_keys.sql")
        .expect("api_keys migration registered");
    {
        let mut conn = rusqlite::Connection::open(&candidate).unwrap();
        platform_core::database::run(&mut conn, &all[..pos]).unwrap();
        kasirmu_core::db::Store::new(&conn)
            .set_setting("restore.marker", "old-backup")
            .unwrap();
    }
    migrated_file_db(&live);

    kasirmu_core::db::restore_from(&candidate, &live).unwrap();

    // Boot migrates the restored file; the table arrives empty.
    {
        let mut conn = rusqlite::Connection::open(&live).unwrap();
        kasirmu_core::migrations::run(&mut conn).unwrap();
        let marker: String = conn
            .query_row(
                "SELECT value FROM settings WHERE key = 'restore.marker'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(marker, "old-backup", "the old backup really restored");
    }
    assert_eq!(api_key_count(&live), 0);
    let restored = ApiKeyStore::open(&live).unwrap();
    assert!(matches!(
        restored
            .verify(&format!("kasir_{}", "0".repeat(64)), now())
            .unwrap(),
        VerifyOutcome::Unknown
    ));
}

#[test]
fn active_count_boundary_null_unparseable_and_offset() {
    // Exclusive boundary judged in Rust: at `expires_at` the key no
    // longer counts; NULL never expires; an unparseable stored expiry
    // does not count (the old text comparison counted `zzz` live);
    // an offset spelling is judged as the instant it names.
    let store = store();
    let mut never = req();
    never.name = "never".to_string();
    never.expires_at = None;
    store.create(never).unwrap();
    let mut short = req();
    short.name = "short".to_string();
    short.expires_at = Some(now() + chrono::Duration::hours(1));
    store.create(short).unwrap();
    let garbage = store.create(req()).unwrap();
    let offset = store.create(req()).unwrap();
    {
        let conn = store.lock();
        conn.execute(
            "UPDATE api_keys SET expires_at = 'zzz' WHERE id = ?1",
            rusqlite::params![garbage.metadata.id],
        )
        .unwrap();
        // 18:00+07:00 is 11:00Z, an hour before `now` (12:00Z), though
        // the text sorts after the stored `now` spelling.
        conn.execute(
            "UPDATE api_keys SET expires_at = '2026-12-29T18:00:00+07:00' WHERE id = ?1",
            rusqlite::params![offset.metadata.id],
        )
        .unwrap();
    }
    assert_eq!(
        store.active_count(now()).unwrap(),
        2,
        "never-expire + short-lived count; garbage and offset-past do not"
    );
    assert_eq!(
        store
            .active_count(now() + chrono::Duration::hours(1))
            .unwrap(),
        1,
        "at the short-lived key's expiry instant it no longer counts"
    );
}

#[test]
fn verify_judges_stored_expiry_as_instant_not_text() {
    // Twin of active_count_boundary_null_unparseable_and_offset:
    // verify must judge the stored expiry as the instant it names,
    // fail-closed. A garbage value sorting after `now` (zzz) must
    // not verify Valid forever, an offset spelling already past
    // must read Expired, and an offset spelling still future must
    // stay Valid even though its text sorts before `now`.
    let store = store();
    let garbage = store.create(req()).unwrap();
    let offset_past = store.create(req()).unwrap();
    let offset_future = store.create(req()).unwrap();
    {
        let conn = store.lock();
        for (id, value) in [
            (&garbage.metadata.id, "zzz"),
            // 18:00+07:00 is 11:00Z, before now (12:00Z).
            (&offset_past.metadata.id, "2026-12-29T18:00:00+07:00"),
            // 10:00-07:00 is 17:00Z, after now (12:00Z).
            (&offset_future.metadata.id, "2026-12-29T10:00:00-07:00"),
        ] {
            conn.execute(
                "UPDATE api_keys SET expires_at = ?1 WHERE id = ?2",
                rusqlite::params![value, id],
            )
            .unwrap();
        }
    }
    assert!(
        matches!(
            store.verify(&garbage.plaintext, now()).unwrap(),
            VerifyOutcome::Expired(_)
        ),
        "unparseable stored expiry must not verify Valid"
    );
    assert!(
        matches!(
            store.verify(&offset_past.plaintext, now()).unwrap(),
            VerifyOutcome::Expired(_)
        ),
        "offset expiry already past must read Expired"
    );
    assert!(
        matches!(
            store.verify(&offset_future.plaintext, now()).unwrap(),
            VerifyOutcome::Valid(_)
        ),
        "offset expiry still future must stay Valid"
    );
}

/// Metadata is the operator inventory of what a key grants, so it
/// must show the effective grant, not the raw stored list: a
/// parseable-but-ungrantable stored list (never-grantable key,
/// wildcard, or a valid key mixed with an ungrantable one) fails
/// verify closed as a whole, yet listed verbatim it reads as a
/// live grant -- a wildcard row would audit as full access the
/// key can never exercise, and the mixed row as a partial grant
/// verify never gives. Like unparseable permissions, it lists as
/// none and stays revocable. Duplicates list deduped, as verify
/// grants them.
#[test]
fn ungrantable_stored_permissions_list_as_none_not_a_grant() {
    let store = store();
    let created = store.create(req()).unwrap();
    for corrupt in [
        r#"["sales:void"]"#,
        r#"["*"]"#,
        r#"["sales:view","sales:void"]"#,
    ] {
        {
            let conn = store.conn.lock().unwrap();
            conn.execute(
                "UPDATE api_keys SET permissions = ?1 WHERE id = ?2",
                rusqlite::params![corrupt, created.metadata.id],
            )
            .unwrap();
        }
        assert!(
            store.verify(&created.plaintext, now()).is_err(),
            "ungrantable permissions {corrupt:?} must fail closed"
        );
        let listed = store.list().unwrap();
        assert_eq!(listed.len(), 1, "row stays listable: {listed:?}");
        assert!(
            listed[0].permissions.is_empty(),
            "ungrantable permissions {corrupt:?} list as none, never a grant: {listed:?}"
        );
    }
    {
        let conn = store.conn.lock().unwrap();
        conn.execute(
            "UPDATE api_keys SET permissions = ?1 WHERE id = ?2",
            rusqlite::params![r#"["sales:view","sales:view"]"#, created.metadata.id],
        )
        .unwrap();
    }
    let listed = store.list().unwrap();
    assert_eq!(
        listed[0].permissions,
        vec!["sales:view".to_string()],
        "duplicates list deduped, as verify grants them"
    );
}
