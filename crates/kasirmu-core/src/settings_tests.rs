use super::*;
use crate::migrations;

fn fresh() -> Connection {
    // O-T01: snapshot clone (~3 ms) rather than a 68-migration replay (~305 ms).
    migrations::fresh_db()
}

// ── Raw get / set / remove ───────────────────────────────────

#[test]
fn get_returns_none_for_missing_key() {
    let conn = fresh();
    assert_eq!(Settings::get(&conn, "nope").unwrap(), None);
}

#[test]
fn set_and_get_roundtrip() {
    let conn = fresh();
    Settings::set(&conn, "test.key", "hello").unwrap();
    assert_eq!(
        Settings::get(&conn, "test.key").unwrap(),
        Some("hello".into())
    );
}

#[test]
fn set_overwrites_existing() {
    let conn = fresh();
    Settings::set(&conn, "k", "v1").unwrap();
    Settings::set(&conn, "k", "v2").unwrap();
    assert_eq!(Settings::get(&conn, "k").unwrap(), Some("v2".into()));
}

#[test]
fn remove_existing_key() {
    let conn = fresh();
    Settings::set(&conn, "k", "v").unwrap();
    assert!(Settings::remove(&conn, "k").unwrap());
    assert_eq!(Settings::get(&conn, "k").unwrap(), None);
}

#[test]
fn remove_missing_key_returns_false() {
    let conn = fresh();
    assert!(!Settings::remove(&conn, "nope").unwrap());
}

// ── Batch ────────────────────────────────────────────────────

#[test]
fn set_batch_inserts_multiple() {
    let conn = fresh();
    let rows: Vec<(String, String)> = vec![("a".into(), "1".into()), ("b".into(), "2".into())];
    Settings::set_batch(&conn, &rows).unwrap();
    assert_eq!(Settings::get(&conn, "a").unwrap(), Some("1".into()));
    assert_eq!(Settings::get(&conn, "b").unwrap(), Some("2".into()));
}

#[test]
fn load_all_returns_all_rows() {
    let conn = fresh();
    Settings::set(&conn, "a", "1").unwrap();
    Settings::set(&conn, "b", "2").unwrap();
    let all = Settings::load_all(&conn).unwrap();
    // currency.default is seeded by init migration
    assert!(all.len() >= 2);
    assert!(all.contains(&("a".into(), "1".into())));
    assert!(all.contains(&("b".into(), "2".into())));
}

// ── Feature flags ────────────────────────────────────────────

#[test]
fn load_features_from_empty_db() {
    let conn = fresh();
    let reg = Settings::load_features(&conn).unwrap();
    assert_eq!(reg.count(), 0);
}

#[test]
fn save_and_load_features_roundtrip() {
    let conn = fresh();
    let reg = FeatureRegistry::simple_retail();
    Settings::save_features(&conn, &reg).unwrap();
    let loaded = Settings::load_features(&conn).unwrap();
    assert_eq!(loaded, reg);
}

#[test]
fn save_features_preserves_non_feature_settings() {
    let conn = fresh();
    Settings::set_store_name(&conn, "My Store").unwrap();
    Settings::set_default_currency(&conn, "IDR").unwrap();

    let reg = FeatureRegistry::simple_retail();
    Settings::save_features(&conn, &reg).unwrap();

    assert_eq!(
        Settings::get_store_name(&conn).unwrap(),
        Some("My Store".into())
    );
    assert_eq!(
        Settings::get_default_currency(&conn).unwrap(),
        Some("IDR".into())
    );
}

#[test]
fn prune_stale_features_removes_old_flags() {
    let conn = fresh();
    let reg = FeatureRegistry::simple_retail();
    let rows = reg.to_settings_rows();

    let mut all_rows = rows.clone();
    all_rows.push(("feature.old-flag".into(), "1".into()));
    Settings::set_batch(&conn, &all_rows).unwrap();

    let removed = Settings::prune_stale_features(&conn, &reg).unwrap();
    assert_eq!(removed, 1);
    let loaded = Settings::load_features(&conn).unwrap();
    assert_eq!(loaded, reg);
}

#[test]
fn prune_stale_features_noop_when_no_stale() {
    let conn = fresh();
    let reg = FeatureRegistry::simple_retail();
    Settings::save_features(&conn, &reg).unwrap();

    let removed = Settings::prune_stale_features(&conn, &reg).unwrap();
    assert_eq!(removed, 0);
    let loaded = Settings::load_features(&conn).unwrap();
    assert_eq!(loaded, reg);
}

// ── Typed store config ───────────────────────────────────────

#[test]
fn store_name_default_is_none() {
    let conn = fresh();
    assert_eq!(Settings::get_store_name(&conn).unwrap(), None);
}

#[test]
fn set_and_get_store_name() {
    let conn = fresh();
    Settings::set_store_name(&conn, "Acme POS").unwrap();
    assert_eq!(
        Settings::get_store_name(&conn).unwrap(),
        Some("Acme POS".into())
    );
}

#[test]
fn set_and_get_default_currency() {
    let conn = fresh();
    Settings::set_default_currency(&conn, "EUR").unwrap();
    assert_eq!(
        Settings::get_default_currency(&conn).unwrap(),
        Some("EUR".into())
    );
}

#[test]
fn tax_rounding_mode_defaults_to_half_up() {
    let conn = fresh();
    assert_eq!(
        Settings::get_tax_rounding_mode(&conn).unwrap(),
        RoundingMode::HalfUp
    );
}

#[test]
fn set_and_get_tax_rounding_mode_roundtrip() {
    let conn = fresh();
    Settings::set_tax_rounding_mode(&conn, RoundingMode::Truncate).unwrap();
    assert_eq!(
        Settings::get_tax_rounding_mode(&conn).unwrap(),
        RoundingMode::Truncate
    );
    Settings::set_tax_rounding_mode(&conn, RoundingMode::HalfUp).unwrap();
    assert_eq!(
        Settings::get_tax_rounding_mode(&conn).unwrap(),
        RoundingMode::HalfUp
    );
}

#[test]
fn set_tax_rounding_mode_str_rejects_unknown_value() {
    let conn = fresh();
    assert!(Settings::set_tax_rounding_mode_str(&conn, "bankers").is_err());
    // Valid values still round-trip.
    Settings::set_tax_rounding_mode_str(&conn, "truncate").unwrap();
    assert_eq!(
        Settings::get_tax_rounding_mode(&conn).unwrap(),
        RoundingMode::Truncate
    );
}

#[test]
fn tax_rounding_mode_unknown_wire_value_falls_back_to_half_up() {
    let conn = fresh();
    Settings::set(&conn, "tax.rounding_mode", "half_even").unwrap();
    assert_eq!(
        Settings::get_tax_rounding_mode(&conn).unwrap(),
        RoundingMode::HalfUp
    );
}

#[test]
fn wire_name_matches_serde_snake_case() {
    assert_eq!(RoundingMode::HalfUp.wire_name(), "half_up");
    assert_eq!(RoundingMode::Truncate.wire_name(), "truncate");
}

/// `kasirmu_core::Settings::set()` does NOT touch the `setting_updated`
/// delta table. This documents the architectural gap — the Tauri
/// command layer calls `Settings::set()` which bypasses the delta
/// ledger. When the commands are migrated to use `set_tracked`,
/// this test should be updated to assert the opposite.
#[test]
fn set_does_not_write_delta() {
    let conn = fresh();
    // Minimal schema — indexes from migration 100_setting_updated.sql
    // are omitted since this test only counts rows.
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS setting_updated (
            id          INTEGER PRIMARY KEY AUTOINCREMENT,
            key         TEXT    NOT NULL,
            value       TEXT    NOT NULL,
            terminal_id TEXT    NOT NULL DEFAULT 'unknown',
            version     INTEGER NOT NULL,
            created_at  TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
        )",
    )
    .unwrap();

    Settings::set(&conn, "test.delta.gap", "should-not-appear-in-delta").unwrap();

    // The settings table gets the value.
    assert_eq!(
        Settings::get(&conn, "test.delta.gap").unwrap(),
        Some("should-not-appear-in-delta".into())
    );

    // But the delta table should have zero rows — set() doesn't write deltas.
    let delta_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM setting_updated", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        delta_count, 0,
        "Settings::set() should NOT write to setting_updated"
    );
}

/// After ADR #22 Phase 0d, `kasirmu_core::Settings` delegates
/// `set_tracked` and `get_version` to `platform_core::Settings`.
/// Verify the delegation layer works end-to-end.
#[test]
fn set_tracked_delegation_writes_delta() {
    let conn = fresh();
    // Create the delta table inline (matching set_does_not_write_delta pattern).
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS setting_updated (
            id          INTEGER PRIMARY KEY AUTOINCREMENT,
            key         TEXT    NOT NULL,
            value       TEXT    NOT NULL,
            terminal_id TEXT    NOT NULL DEFAULT 'unknown',
            version     INTEGER NOT NULL,
            created_at  TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
        )",
    )
    .unwrap();
    Settings::set_tracked(&conn, "deleg.k", "deleg-v", "term-del").unwrap();
    assert_eq!(
        Settings::get(&conn, "deleg.k").unwrap(),
        Some("deleg-v".into())
    );
    assert_eq!(
        Settings::get_version(&conn, "deleg.k", "term-del").unwrap(),
        Some(1)
    );
}

/// `write_delta` delegation: standalone delta write without
/// updating the settings table.
#[test]
fn write_delta_delegation_works() {
    let conn = fresh();
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS setting_updated (
            id          INTEGER PRIMARY KEY AUTOINCREMENT,
            key         TEXT    NOT NULL,
            value       TEXT    NOT NULL,
            terminal_id TEXT    NOT NULL DEFAULT 'unknown',
            version     INTEGER NOT NULL,
            created_at  TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
        )",
    )
    .unwrap();
    Settings::write_delta(&conn, "w.k", "w-v", "term-w").unwrap();
    assert_eq!(
        Settings::get_version(&conn, "w.k", "term-w").unwrap(),
        Some(1)
    );
}

// ── Wave-2 core-door pins ────────────────────────────────────
// The kasirmu-core facade is the door other lanes actually call, so
// these pin ITS refusals and key wiring (a swapped delegation or a
// policy collapsed to TrustedLocal must fail here), without
// re-deriving platform-core's internal rules.

use crate::error::CoreError;

fn wave2_expect_validation<T: std::fmt::Debug>(result: Result<T, CoreError>, field: &str) {
    match result {
        Err(CoreError::Validation { field: actual, .. }) => assert_eq!(actual, field),
        other => panic!("expected Validation on {field}, got {other:?}"),
    }
}

#[test]
fn wave2_policy_remote_sync_refuses_hazard_secret_and_manager_keys() {
    let conn = fresh();
    Settings::set(&conn, keys::SYNC_SERVER_URL, "https://old.example").unwrap();
    Settings::set(&conn, keys::SYNC_API_KEY, "old-secret").unwrap();

    // Peer-named hazard, credential, manager-owned and destination
    // rows are all refused as Ok(false) — never an error, never a write.
    for (key, value) in [
        (keys::SYNC_SERVER_URL, "https://evil.example"),
        (keys::SYNC_API_KEY, "planted"),
        ("local_api.enabled", "1"),
        (keys::PG_SYNC_HOST, "evil-db.example"),
        ("report_schedule", "attacker@example.com"),
        ("printer.connection", "tcp://evil.example"),
    ] {
        assert!(
            !Settings::set_with_policy(&conn, key, value, IngestPolicy::RemoteSync).unwrap(),
            "RemoteSync must refuse {key}"
        );
    }
    assert_eq!(
        Settings::get(&conn, keys::SYNC_SERVER_URL).unwrap(),
        Some("https://old.example".into()),
        "refused hazard write leaves the stored destination untouched"
    );
    assert_eq!(
        Settings::get(&conn, keys::SYNC_API_KEY).unwrap(),
        Some("old-secret".into())
    );
    assert_eq!(Settings::get(&conn, "local_api.enabled").unwrap(), None);
    assert_eq!(Settings::get(&conn, "report_schedule").unwrap(), None);

    // Ordinary rows still land, and out-of-bounds rows refuse.
    assert!(
        Settings::set_with_policy(&conn, keys::STORE_NAME, "Warung", IngestPolicy::RemoteSync)
            .unwrap()
    );
    assert_eq!(
        Settings::get_store_name(&conn).unwrap(),
        Some("Warung".into())
    );
    let oversized = "x".repeat(64 * 1024 + 1);
    assert!(
        !Settings::set_with_policy(&conn, "future.note", &oversized, IngestPolicy::RemoteSync)
            .unwrap()
    );
    assert_eq!(Settings::get(&conn, "future.note").unwrap(), None);
    assert!(!Settings::set_with_policy(&conn, "bad key!", "v", IngestPolicy::RemoteSync).unwrap());

    // The deliberate asymmetry: a portable package still carries the
    // sync destination (restore), but not credentials or destinations
    // of the report/export kind. TrustedLocal filters nothing.
    assert!(
        Settings::set_with_policy(
            &conn,
            keys::SYNC_SERVER_URL,
            "https://restored.example",
            IngestPolicy::PortablePackage
        )
        .unwrap()
    );
    assert!(
        !Settings::set_with_policy(
            &conn,
            keys::SYNC_API_KEY,
            "planted",
            IngestPolicy::PortablePackage
        )
        .unwrap()
    );
    assert!(
        !Settings::set_with_policy(
            &conn,
            "cloud_export_config",
            "{}",
            IngestPolicy::PortablePackage
        )
        .unwrap()
    );
    assert!(
        Settings::set_with_policy(
            &conn,
            keys::SYNC_API_KEY,
            "locally-minted",
            IngestPolicy::TrustedLocal
        )
        .unwrap()
    );
}

#[test]
fn wave2_policy_batch_skips_refused_rows_inside_caller_transaction() {
    let mut conn = fresh();
    Settings::set(&conn, keys::SYNC_SERVER_URL, "https://old.example").unwrap();
    let rows: Vec<(String, String)> = vec![
        (keys::STORE_NAME.into(), "Batch Store".into()),
        (keys::SYNC_SERVER_URL.into(), "https://evil.example".into()),
        (keys::SYNC_API_KEY.into(), "planted".into()),
        (keys::STORE_BRANCH.into(), "Batch Branch".into()),
    ];
    {
        let tx = conn.transaction().unwrap();
        Settings::set_batch_with_policy(&tx, &rows, IngestPolicy::RemoteSync).unwrap();
        tx.commit().unwrap();
    }
    assert_eq!(
        Settings::get_store_name(&conn).unwrap(),
        Some("Batch Store".into())
    );
    assert_eq!(
        Settings::get_store_branch(&conn).unwrap(),
        Some("Batch Branch".into())
    );
    assert_eq!(
        Settings::get(&conn, keys::SYNC_SERVER_URL).unwrap(),
        Some("https://old.example".into()),
        "refused sibling must not abort or overwrite"
    );
    assert_eq!(Settings::get(&conn, keys::SYNC_API_KEY).unwrap(), None);

    // Caller owns the transaction: dropping it rolls the batch back.
    {
        let tx = conn.transaction().unwrap();
        Settings::set_batch_with_policy(
            &tx,
            &[(keys::STORE_NAME.into(), "Rolled Back".into())],
            IngestPolicy::RemoteSync,
        )
        .unwrap();
    }
    assert_eq!(
        Settings::get_store_name(&conn).unwrap(),
        Some("Batch Store".into())
    );
}

#[test]
fn wave2_stamp_newer_wins_stale_loses_and_origin_stamp_reads_back() {
    let conn = fresh();
    assert_eq!(
        Settings::origin_stamp(&conn, keys::STORE_NAME).unwrap(),
        None
    );

    assert!(
        Settings::set_with_policy_and_stamp(
            &conn,
            keys::STORE_NAME,
            "First",
            IngestPolicy::RemoteSync,
            "2026-01-01T00:00:00.000Z",
            "term-a",
        )
        .unwrap()
    );
    assert_eq!(
        Settings::origin_stamp(&conn, keys::STORE_NAME).unwrap(),
        Some(("2026-01-01T00:00:00.000Z".into(), "term-a".into()))
    );

    // Stale stamp loses and changes nothing.
    assert!(
        !Settings::set_with_policy_and_stamp(
            &conn,
            keys::STORE_NAME,
            "Stale",
            IngestPolicy::RemoteSync,
            "2025-12-31T23:59:59.999Z",
            "term-z",
        )
        .unwrap()
    );
    assert_eq!(
        Settings::get_store_name(&conn).unwrap(),
        Some("First".into())
    );

    // Equal instant resolves by terminal id; the same terminal at the
    // same instant may still land (same-millisecond successive writes).
    assert!(
        !Settings::set_with_policy_and_stamp(
            &conn,
            keys::STORE_NAME,
            "Lower Terminal",
            IngestPolicy::RemoteSync,
            "2026-01-01T00:00:00.000Z",
            "term-0",
        )
        .unwrap()
    );
    assert!(
        Settings::set_with_policy_and_stamp(
            &conn,
            keys::STORE_NAME,
            "Same Terminal Again",
            IngestPolicy::RemoteSync,
            "2026-01-01T00:00:00.000Z",
            "term-a",
        )
        .unwrap()
    );
    assert!(
        Settings::set_with_policy_and_stamp(
            &conn,
            keys::STORE_NAME,
            "Higher Terminal",
            IngestPolicy::RemoteSync,
            "2026-01-01T00:00:00.000Z",
            "term-b",
        )
        .unwrap()
    );
    assert_eq!(
        Settings::get_store_name(&conn).unwrap(),
        Some("Higher Terminal".into())
    );
    assert_eq!(
        Settings::origin_stamp(&conn, keys::STORE_NAME).unwrap(),
        Some(("2026-01-01T00:00:00.000Z".into(), "term-b".into()))
    );

    // A hazard key loses to policy no matter how new its stamp is.
    Settings::set(&conn, keys::SYNC_SERVER_URL, "https://old.example").unwrap();
    assert!(
        !Settings::set_with_policy_and_stamp(
            &conn,
            keys::SYNC_SERVER_URL,
            "https://evil.example",
            IngestPolicy::RemoteSync,
            "2999-01-01T00:00:00.000Z",
            "term-z",
        )
        .unwrap()
    );
    assert_eq!(
        Settings::get(&conn, keys::SYNC_SERVER_URL).unwrap(),
        Some("https://old.example".into())
    );
}

#[test]
fn wave2_load_exportable_excludes_secrets_device_manager_and_destination() {
    let conn = fresh();
    for (key, value) in [
        (keys::STORE_NAME, "Exportable Store"),
        (keys::SYNC_SERVER_URL, "https://sync.example"),
        ("feature.wave2", "1"),
        (keys::SYNC_API_KEY, "secret"),
        (keys::MACHINE_ID, "machine-1"),
        ("local_api.enabled", "1"),
        ("report_schedule", "owner@example.com"),
    ] {
        Settings::set(&conn, key, value).unwrap();
    }
    let exportable = Settings::load_exportable(&conn).unwrap();
    let has = |key: &str| exportable.iter().any(|(k, _)| k == key);
    assert!(has(keys::STORE_NAME));
    assert!(
        has(keys::SYNC_SERVER_URL),
        "package lane carries transport rows"
    );
    assert!(has("feature.wave2"));
    for key in [
        keys::SYNC_API_KEY,
        keys::MACHINE_ID,
        "local_api.enabled",
        "report_schedule",
    ] {
        assert!(!has(key), "{key} must not leave in a portable package");
    }
    // load_all stays the unfiltered internal read.
    let all = Settings::load_all(&conn).unwrap();
    assert!(all.iter().any(|(k, _)| k == keys::SYNC_API_KEY));
}

#[test]
fn wave2_validated_value_canonicalises_typed_and_refuses_garbage() {
    assert_eq!(
        Settings::validated_value(keys::DEFAULT_CURRENCY, " idr ", "term-a").unwrap(),
        "IDR"
    );
    assert_eq!(
        Settings::validated_value(keys::CREDIT_MAX_LIMIT, " +007500 ", "term-a").unwrap(),
        "7500"
    );
    assert_eq!(
        Settings::validated_value(keys::TAX_ROUNDING_MODE, "truncate", "term-a").unwrap(),
        "truncate"
    );
    // Unknown and hazard keys pass verbatim: this gate is typed-value
    // shape only; policy/credential doors decide hazard keys first.
    assert_eq!(
        Settings::validated_value("future.note", "  keep  ", "term-a").unwrap(),
        "  keep  "
    );
    assert_eq!(
        Settings::validated_value(keys::SYNC_SERVER_URL, "https://x.example", "term-a").unwrap(),
        "https://x.example"
    );

    wave2_expect_validation(Settings::validated_value("", "v", "term-a"), "key");
    wave2_expect_validation(
        Settings::validated_value(" store.name", "v", "term-a"),
        "key",
    );
    wave2_expect_validation(
        Settings::validated_value(keys::STORE_NAME, "v", "  "),
        "terminal_id",
    );
    wave2_expect_validation(
        Settings::validated_value(keys::DEFAULT_CURRENCY, "us d", "term-a"),
        "value",
    );
    wave2_expect_validation(
        Settings::validated_value(keys::CREDIT_MAX_LIMIT, "-1", "term-a"),
        "value",
    );
    wave2_expect_validation(
        Settings::validated_value(keys::CREDIT_MAX_LIMIT, "lots", "term-a"),
        "value",
    );
    wave2_expect_validation(
        Settings::validated_value(keys::TAX_ROUNDING_MODE, "HALF_UP", "term-a"),
        "value",
    );
    let oversized = "x".repeat(64 * 1024 + 1);
    wave2_expect_validation(
        Settings::validated_value("future.note", &oversized, "term-a"),
        "value",
    );
}

#[test]
fn wave2_tracked_doors_refuse_credential_and_garbage_without_writing() {
    let conn = fresh();
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS setting_updated (
            id          INTEGER PRIMARY KEY AUTOINCREMENT,
            key         TEXT    NOT NULL,
            value       TEXT    NOT NULL,
            terminal_id TEXT    NOT NULL DEFAULT 'unknown',
            version     INTEGER NOT NULL,
            created_at  TEXT    NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
        )",
    )
    .unwrap();

    // Single tracked door: credential refusal is an error (Platform),
    // typed garbage is Validation; neither writes.
    let err = Settings::set_tracked(&conn, keys::SYNC_API_KEY, "planted", "term-a").unwrap_err();
    assert!(matches!(err, CoreError::Platform(_)), "got {err:?}");
    assert_eq!(Settings::get(&conn, keys::SYNC_API_KEY).unwrap(), None);
    wave2_expect_validation(
        Settings::set_tracked(&conn, keys::CREDIT_MAX_LIMIT, "-5", "term-a"),
        "value",
    );
    assert_eq!(Settings::get(&conn, keys::CREDIT_MAX_LIMIT).unwrap(), None);

    // Batch tracked door canonicalises, writes values and deltas.
    let rows: Vec<(String, String)> = vec![
        (keys::STORE_NAME.into(), "Tracked Store".into()),
        (keys::DEFAULT_CURRENCY.into(), " eur ".into()),
    ];
    Settings::set_batch_tracked(&conn, &rows, "term-a").unwrap();
    assert_eq!(
        Settings::get_store_name(&conn).unwrap(),
        Some("Tracked Store".into())
    );
    assert_eq!(
        Settings::get_default_currency(&conn).unwrap(),
        Some("EUR".into()),
        "canonicalised value is what lands"
    );
    assert_eq!(
        Settings::get_version(&conn, keys::STORE_NAME, "term-a").unwrap(),
        Some(1)
    );

    // One credential row aborts the whole batch before any write.
    let poisoned: Vec<(String, String)> = vec![
        ("wave2.sibling".into(), "must-not-land".into()),
        (keys::SYNC_TERMINAL_SECRET.into(), "planted".into()),
    ];
    let err = Settings::set_batch_tracked(&conn, &poisoned, "term-a").unwrap_err();
    assert!(matches!(err, CoreError::Platform(_)), "got {err:?}");
    assert_eq!(Settings::get(&conn, "wave2.sibling").unwrap(), None);
    assert_eq!(
        Settings::get(&conn, keys::SYNC_TERMINAL_SECRET).unwrap(),
        None
    );

    // Same batch-wide shape for typed garbage.
    let garbage: Vec<(String, String)> = vec![
        ("wave2.sibling2".into(), "must-not-land".into()),
        (keys::TAX_ROUNDING_MODE.into(), "bankers".into()),
    ];
    wave2_expect_validation(
        Settings::set_batch_tracked(&conn, &garbage, "term-a"),
        "value",
    );
    assert_eq!(Settings::get(&conn, "wave2.sibling2").unwrap(), None);
}

#[test]
fn wave2_store_identity_branch_and_logo_use_distinct_keys() {
    let conn = fresh();
    Settings::remove(&conn, keys::STORE_BRANCH).unwrap();
    Settings::remove(&conn, keys::STORE_LOGO).unwrap();
    assert_eq!(Settings::get_store_branch(&conn).unwrap(), None);
    assert_eq!(Settings::get_store_logo(&conn).unwrap(), None);

    Settings::set_store_name(&conn, "Identity Store").unwrap();
    Settings::set_store_address(&conn, "1 Distinct Street").unwrap();
    Settings::set_store_tax_id(&conn, "TAX-42").unwrap();
    Settings::set_store_branch(&conn, "Branch Sentinel").unwrap();
    Settings::set_store_logo(&conn, "logo-sentinel").unwrap();
    Settings::set(&conn, "store.default_currency", "USD").unwrap();
    Settings::set_default_currency(&conn, "IDR").unwrap();

    assert_eq!(
        Settings::get_store_address(&conn).unwrap(),
        Some("1 Distinct Street".into())
    );
    assert_eq!(
        Settings::get_store_tax_id(&conn).unwrap(),
        Some("TAX-42".into())
    );
    assert_eq!(
        Settings::get_store_branch(&conn).unwrap(),
        Some("Branch Sentinel".into())
    );
    assert_eq!(
        Settings::get_store_logo(&conn).unwrap(),
        Some("logo-sentinel".into())
    );
    assert_eq!(
        Settings::get(&conn, keys::STORE_BRANCH).unwrap(),
        Some("Branch Sentinel".into())
    );
    assert_eq!(
        Settings::get_default_currency(&conn).unwrap(),
        Some("IDR".into())
    );
    assert_eq!(
        Settings::get(&conn, "store.default_currency").unwrap(),
        None,
        "setting the currency cleans up the legacy key"
    );
}

#[test]
fn wave2_receipt_display_and_margins_use_distinct_keys() {
    let conn = fresh();
    for key in [
        keys::RECEIPT_SHOW_TABLE_NUMBER,
        keys::RECEIPT_MARGIN_TOP,
        keys::RECEIPT_MARGIN_BOTTOM,
        keys::RECEIPT_MARGIN_LEFT,
        keys::RECEIPT_MARGIN_RIGHT,
    ] {
        Settings::remove(&conn, key).unwrap();
    }
    assert!(!Settings::get_receipt_show_table_number(&conn).unwrap());
    assert_eq!(Settings::get_receipt_margin_top(&conn).unwrap(), 0);
    assert_eq!(Settings::get_receipt_margin_bottom(&conn).unwrap(), 0);
    assert_eq!(Settings::get_receipt_margin_left(&conn).unwrap(), 0);
    assert_eq!(Settings::get_receipt_margin_right(&conn).unwrap(), 0);

    Settings::set_receipt_show_currency(&conn, true).unwrap();
    Settings::set_receipt_decimal_separator(&conn, "comma").unwrap();
    Settings::set_receipt_show_tax(&conn, false).unwrap();
    Settings::set_receipt_footer(&conn, "footer-sentinel").unwrap();
    Settings::set_receipt_paper_width(&conn, "narrow").unwrap();
    Settings::set_receipt_show_table_number(&conn, true).unwrap();
    Settings::set_receipt_margin_top(&conn, 11).unwrap();
    Settings::set_receipt_margin_bottom(&conn, 22).unwrap();
    Settings::set_receipt_margin_left(&conn, 33).unwrap();
    Settings::set_receipt_margin_right(&conn, 44).unwrap();

    assert!(Settings::get_receipt_show_currency(&conn).unwrap());
    assert_eq!(
        Settings::get_receipt_decimal_separator(&conn).unwrap(),
        "comma"
    );
    assert!(!Settings::get_receipt_show_tax(&conn).unwrap());
    assert_eq!(
        Settings::get_receipt_footer(&conn).unwrap(),
        "footer-sentinel"
    );
    assert_eq!(Settings::get_receipt_paper_width(&conn).unwrap(), "narrow");
    assert!(Settings::get_receipt_show_table_number(&conn).unwrap());
    assert_eq!(Settings::get_receipt_margin_top(&conn).unwrap(), 11);
    assert_eq!(Settings::get_receipt_margin_bottom(&conn).unwrap(), 22);
    assert_eq!(Settings::get_receipt_margin_left(&conn).unwrap(), 33);
    assert_eq!(Settings::get_receipt_margin_right(&conn).unwrap(), 44);
    assert_eq!(
        Settings::get(&conn, keys::RECEIPT_MARGIN_LEFT).unwrap(),
        Some("33".into())
    );
}

#[test]
fn wave2_printer_and_scanner_defaults_and_distinct_keys() {
    let conn = fresh();
    for key in [
        keys::PRINTER_CONNECTION,
        keys::PRINTER_DEVICE_PATH,
        keys::PRINTER_PAPER_SIZE,
        keys::SCANNER_DEVICE_ID,
        keys::SCANNER_INPUT_MODE,
    ] {
        Settings::remove(&conn, key).unwrap();
    }
    assert_eq!(Settings::get_printer_connection(&conn).unwrap(), "auto");
    assert_eq!(Settings::get_printer_device_path(&conn).unwrap(), "");
    assert_eq!(Settings::get_printer_paper_size(&conn).unwrap(), "80");
    assert_eq!(Settings::get_scanner_device_id(&conn).unwrap(), "");
    assert_eq!(Settings::get_scanner_input_mode(&conn).unwrap(), "auto");

    Settings::set_printer_connection(&conn, "usb").unwrap(); // closed-set value
    Settings::set_printer_device_path(&conn, "/dev/printer-sentinel").unwrap();
    Settings::set_printer_paper_size(&conn, "58").unwrap();
    Settings::set_scanner_device_id(&conn, "scanner-sentinel").unwrap();
    Settings::set_scanner_input_mode(&conn, "keyboard").unwrap();

    assert_eq!(Settings::get_printer_connection(&conn).unwrap(), "usb");
    assert_eq!(
        Settings::get_printer_device_path(&conn).unwrap(),
        "/dev/printer-sentinel"
    );
    assert_eq!(Settings::get_printer_paper_size(&conn).unwrap(), "58");
    assert_eq!(
        Settings::get_scanner_device_id(&conn).unwrap(),
        "scanner-sentinel"
    );
    assert_eq!(Settings::get_scanner_input_mode(&conn).unwrap(), "keyboard");
}

#[test]
fn wave2_credit_reminder_and_redis_typed_values() {
    let conn = fresh();
    Settings::remove(&conn, keys::CREDIT_REMINDER_INTERVAL).unwrap();
    Settings::remove(&conn, keys::REDIS_URL).unwrap();
    Settings::remove(&conn, keys::REDIS_CACHE_TTL).unwrap();
    assert_eq!(Settings::get_credit_reminder_interval(&conn).unwrap(), 24);
    assert_eq!(
        Settings::get_redis_url(&conn).unwrap(),
        "redis://localhost:6379"
    );
    assert_eq!(Settings::get_redis_cache_ttl(&conn).unwrap(), 300);

    Settings::set_credit_enabled(&conn, true).unwrap();
    Settings::set_credit_reminder_interval(&conn, 7).unwrap();
    Settings::set_credit_max_limit(&conn, 123_456).unwrap();
    Settings::set_redis_url(&conn, "redis://cache.example:6380").unwrap();
    Settings::set_redis_cache_ttl(&conn, 45).unwrap();

    assert!(Settings::is_credit_enabled(&conn).unwrap());
    assert_eq!(Settings::get_credit_reminder_interval(&conn).unwrap(), 7);
    assert_eq!(Settings::get_credit_max_limit(&conn).unwrap(), 123_456);
    assert_eq!(
        Settings::get_redis_url(&conn).unwrap(),
        "redis://cache.example:6380"
    );
    assert_eq!(Settings::get_redis_cache_ttl(&conn).unwrap(), 45);

    // Corrupt TTL refuses (Platform) rather than silently defaulting;
    // corrupt reminder interval falls back to the documented default.
    Settings::set(&conn, keys::REDIS_CACHE_TTL, "abc").unwrap();
    let err = Settings::get_redis_cache_ttl(&conn).unwrap_err();
    assert!(matches!(err, CoreError::Platform(_)), "got {err:?}");
    Settings::set(&conn, keys::CREDIT_REMINDER_INTERVAL, "abc").unwrap();
    assert_eq!(Settings::get_credit_reminder_interval(&conn).unwrap(), 24);
}

#[test]
fn wave2_rate_sync_family_and_encrypted_api_key() {
    let conn = fresh();
    for key in [
        keys::RATE_SYNC_ENABLED,
        keys::RATE_SYNC_API_KEY,
        keys::RATE_SYNC_INTERVAL,
        keys::RATE_SYNC_BASE_CURRENCY,
    ] {
        Settings::remove(&conn, key).unwrap();
    }
    assert!(!Settings::is_rate_sync_enabled(&conn).unwrap());
    assert_eq!(Settings::get_rate_sync_api_key(&conn).unwrap(), None);
    assert_eq!(Settings::get_rate_sync_interval(&conn).unwrap(), "360");
    assert_eq!(Settings::get_rate_sync_base_currency(&conn).unwrap(), "USD");

    Settings::set_rate_sync_enabled(&conn, true).unwrap();
    Settings::set_rate_sync_api_key(&conn, "rate-secret-sentinel").unwrap();
    Settings::set_rate_sync_interval(&conn, "15").unwrap();
    Settings::set_rate_sync_base_currency(&conn, "IDR").unwrap();

    assert!(Settings::is_rate_sync_enabled(&conn).unwrap());
    assert_eq!(
        Settings::get_rate_sync_api_key(&conn).unwrap(),
        Some("rate-secret-sentinel".into())
    );
    let raw = Settings::get(&conn, keys::RATE_SYNC_API_KEY)
        .unwrap()
        .unwrap();
    assert_ne!(raw, "rate-secret-sentinel", "api key is encrypted at rest");
    assert_eq!(Settings::get_rate_sync_interval(&conn).unwrap(), "15");
    assert_eq!(Settings::get_rate_sync_base_currency(&conn).unwrap(), "IDR");
}

#[test]
fn wave2_pg_sync_family_tls_refusal_and_encrypted_password() {
    let conn = fresh();
    for key in [
        keys::PG_SYNC_ENABLED,
        keys::PG_SYNC_HOST,
        keys::PG_SYNC_PORT,
        keys::PG_SYNC_DBNAME,
        keys::PG_SYNC_USER,
        keys::PG_SYNC_PASSWORD,
        keys::PG_SYNC_REQUIRE_TLS,
    ] {
        Settings::remove(&conn, key).unwrap();
    }
    assert!(!Settings::is_pg_sync_enabled(&conn).unwrap());
    assert_eq!(Settings::get_pg_sync_host(&conn).unwrap(), None);
    assert_eq!(Settings::get_pg_sync_port(&conn).unwrap(), None);
    assert_eq!(Settings::get_pg_sync_dbname(&conn).unwrap(), None);
    assert_eq!(Settings::get_pg_sync_user(&conn).unwrap(), None);
    assert_eq!(Settings::get_pg_sync_password(&conn).unwrap(), None);
    assert!(!Settings::get_pg_sync_require_tls(&conn).unwrap());

    Settings::set_pg_sync_enabled(&conn, true).unwrap();
    Settings::set_pg_sync_host(&conn, "db.example").unwrap();
    Settings::set_pg_sync_port(&conn, "5433").unwrap();
    Settings::set_pg_sync_dbname(&conn, "kasir_sentinel").unwrap();
    Settings::set_pg_sync_user(&conn, "kasir_user").unwrap();
    Settings::set_pg_sync_password(&conn, "pg-secret-sentinel").unwrap();
    Settings::set_pg_sync_require_tls(&conn, true).unwrap();

    assert!(Settings::is_pg_sync_enabled(&conn).unwrap());
    assert_eq!(
        Settings::get_pg_sync_host(&conn).unwrap(),
        Some("db.example".into())
    );
    assert_eq!(
        Settings::get_pg_sync_port(&conn).unwrap(),
        Some("5433".into())
    );
    assert_eq!(
        Settings::get_pg_sync_dbname(&conn).unwrap(),
        Some("kasir_sentinel".into())
    );
    assert_eq!(
        Settings::get_pg_sync_user(&conn).unwrap(),
        Some("kasir_user".into())
    );
    assert_eq!(
        Settings::get_pg_sync_password(&conn).unwrap(),
        Some("pg-secret-sentinel".into())
    );
    let raw = Settings::get(&conn, keys::PG_SYNC_PASSWORD)
        .unwrap()
        .unwrap();
    assert_ne!(raw, "pg-secret-sentinel", "password is encrypted at rest");
    assert!(Settings::get_pg_sync_require_tls(&conn).unwrap());

    // A corrupt TLS row refuses instead of silently dropping TLS.
    Settings::set(&conn, keys::PG_SYNC_REQUIRE_TLS, "yes").unwrap();
    let err = Settings::get_pg_sync_require_tls(&conn).unwrap_err();
    assert!(
        matches!(err, CoreError::Validation { field, .. } if field == keys::PG_SYNC_REQUIRE_TLS),
        "got {err:?}"
    );
    Settings::set_pg_sync_require_tls(&conn, false).unwrap();
    assert!(!Settings::get_pg_sync_require_tls(&conn).unwrap());
}

#[test]
fn wave2_brand_family_distinct_from_store_identity() {
    let conn = fresh();
    for key in [
        keys::BRAND_PRIMARY_COLOUR,
        keys::BRAND_LOGO_PATH,
        keys::BRAND_STORE_NAME,
    ] {
        Settings::remove(&conn, key).unwrap();
    }
    assert_eq!(Settings::get_brand_primary_colour(&conn).unwrap(), "");
    assert_eq!(Settings::get_brand_logo_path(&conn).unwrap(), None);
    assert_eq!(Settings::get_brand_store_name(&conn).unwrap(), "");

    Settings::set_store_name(&conn, "Store Sentinel").unwrap();
    Settings::set_brand_primary_colour(&conn, "#123456").unwrap();
    Settings::set_brand_logo_path(&conn, "/fixtures/brand-logo.png").unwrap();
    Settings::set_brand_store_name(&conn, "Brand Sentinel").unwrap();

    assert_eq!(
        Settings::get_brand_primary_colour(&conn).unwrap(),
        "#123456"
    );
    assert_eq!(
        Settings::get_brand_logo_path(&conn).unwrap(),
        Some("/fixtures/brand-logo.png".into())
    );
    assert_eq!(
        Settings::get_brand_store_name(&conn).unwrap(),
        "Brand Sentinel"
    );
    assert_eq!(
        Settings::get_store_name(&conn).unwrap(),
        Some("Store Sentinel".into()),
        "brand name must not clobber store name"
    );

    Settings::set_brand_primary_colour(&conn, "").unwrap();
    assert_eq!(
        Settings::get_brand_primary_colour(&conn).unwrap(),
        "",
        "empty colour clears the override"
    );
}

#[test]
fn wave2_sync_and_currency_display_distinct_keys() {
    let conn = fresh();
    Settings::set_sync_enabled(&conn, true).unwrap();
    Settings::set_sync_server_url(&conn, "https://sync.example").unwrap();
    Settings::set_sync_api_key(&conn, "sync-secret-sentinel").unwrap();
    Settings::set_currency_format(&conn, "code").unwrap();
    Settings::set_currency_symbol_position(&conn, "suffix").unwrap();
    Settings::set_currency_decimal_separator(&conn, "comma").unwrap();
    Settings::set_currency_thousands_separator(&conn, "space").unwrap();

    assert!(Settings::is_sync_enabled(&conn).unwrap());
    assert_eq!(
        Settings::get_sync_server_url(&conn).unwrap(),
        Some("https://sync.example".into())
    );
    assert_eq!(
        Settings::get_sync_api_key(&conn).unwrap(),
        Some("sync-secret-sentinel".into())
    );
    let raw = Settings::get(&conn, keys::SYNC_API_KEY).unwrap().unwrap();
    assert_ne!(raw, "sync-secret-sentinel", "api key is encrypted at rest");
    assert_eq!(Settings::get_currency_format(&conn).unwrap(), "code");
    assert_eq!(
        Settings::get_currency_symbol_position(&conn).unwrap(),
        "suffix"
    );
    assert_eq!(
        Settings::get_currency_decimal_separator(&conn).unwrap(),
        "comma"
    );
    assert_eq!(
        Settings::get_currency_thousands_separator(&conn).unwrap(),
        "space"
    );
}

#[test]
fn wave2_terminal_secret_local_api_secret_and_terminal_id_trimming() {
    let conn = fresh();
    Settings::remove(&conn, keys::SYNC_TERMINAL_SECRET).unwrap();
    Settings::remove(&conn, keys::LOCAL_API_SECRET).unwrap();
    assert_eq!(Settings::get_sync_terminal_secret(&conn).unwrap(), None);
    assert_eq!(Settings::get_local_api_secret(&conn).unwrap(), None);

    Settings::set_sync_terminal_secret(&conn, "terminal-secret-sentinel").unwrap();
    Settings::set_local_api_secret(&conn, "local-api-secret-sentinel").unwrap();
    assert_eq!(
        Settings::get_sync_terminal_secret(&conn).unwrap(),
        Some("terminal-secret-sentinel".into())
    );
    assert_eq!(
        Settings::get_local_api_secret(&conn).unwrap(),
        Some("local-api-secret-sentinel".into())
    );
    for (key, plain) in [
        (keys::SYNC_TERMINAL_SECRET, "terminal-secret-sentinel"),
        (keys::LOCAL_API_SECRET, "local-api-secret-sentinel"),
    ] {
        let raw = Settings::get(&conn, key).unwrap().unwrap();
        assert_ne!(raw, plain, "{key} is encrypted at rest");
    }

    // Legacy plaintext shape (64 lowercase hex) still reads back.
    let legacy = "a".repeat(64);
    Settings::set(&conn, keys::LOCAL_API_SECRET, &legacy).unwrap();
    assert_eq!(
        Settings::get_local_api_secret(&conn).unwrap(),
        Some(legacy.clone())
    );
    assert_eq!(Settings::get_local_api_secret(&conn).unwrap(), Some(legacy));

    Settings::set_sync_terminal_id(&conn, "  term-sentinel  ").unwrap();
    assert_eq!(
        Settings::get_sync_terminal_id(&conn).unwrap(),
        Some("term-sentinel".into())
    );
    Settings::set_sync_terminal_id(&conn, "   ").unwrap();
    assert_eq!(
        Settings::get_sync_terminal_id(&conn).unwrap(),
        None,
        "whitespace-only terminal id is unpaired, not a blank identity"
    );
}

#[test]
fn wave2_missing_settings_table_surfaces_platform_error() {
    let conn = fresh();
    conn.execute_batch("DROP TABLE settings").unwrap();
    // Every delegation surfaces the platform failure as
    // CoreError::Platform — never a panic, a default, or Ok(false).
    for result in [
        Settings::get_store_branch(&conn).map(|_| ()),
        Settings::set_store_logo(&conn, "x"),
        Settings::get_receipt_margin_top(&conn).map(|_| ()),
        Settings::set_printer_connection(&conn, "usb"),
        Settings::get_scanner_device_id(&conn).map(|_| ()),
        Settings::get_credit_reminder_interval(&conn).map(|_| ()),
        Settings::get_redis_cache_ttl(&conn).map(|_| ()),
        Settings::is_rate_sync_enabled(&conn).map(|_| ()),
        Settings::get_pg_sync_host(&conn).map(|_| ()),
        Settings::set_brand_store_name(&conn, "x"),
        Settings::load_exportable(&conn).map(|_| ()),
        Settings::set_with_policy(&conn, keys::STORE_NAME, "x", IngestPolicy::RemoteSync)
            .map(|_| ()),
    ] {
        let err = result.unwrap_err();
        assert!(matches!(err, CoreError::Platform(_)), "got {err:?}");
    }
    // The pure typed-value question needs no table.
    assert_eq!(
        Settings::validated_value(keys::STORE_NAME, "Warung", "term-a").unwrap(),
        "Warung"
    );
}
