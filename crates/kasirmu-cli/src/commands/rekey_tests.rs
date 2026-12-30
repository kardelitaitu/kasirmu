//! Tests for `oz rekey`.
//!
//! # Why the rotation case lives in this binary, and what that costs
//!
//! `kasirmu_crypto::set_install_key` is a process-global `OnceLock`: the first
//! call wins for the whole process and cannot be undone. A test that drives it
//! therefore has to be alone with it, which is why the crypto crate keeps its
//! equivalent in `tests/at_rest_key_lifecycle.rs` — a separate process.
//!
//! `rotate_at_rest_rows` is `pub(crate)`, so it cannot be reached from an
//! integration test. It runs here instead, in the lib test binary, under one
//! stated precondition: **exactly one test in this binary installs an install
//! key** (`the_sweep_re_encrypts_every_shape_under_the_installed_key`, which
//! asserts the install actually won). That is safe today because every other use
//! of `kasirmu_core::crypto` in this crate is a derivation-agnostic round trip —
//! `encrypt_*` followed by its own `decrypt_*` — so which key is selected cannot
//! change any of their outcomes. A future test that hard-codes a derivation, or
//! asserts a value does NOT decrypt, would break that and must move out.
//!
//! # What is NOT covered here, and where it is covered instead
//!
//! The two-key half of a rotation — a row sealed under the PARKED key reading
//! while the sweep runs — needs a row written under a key that is not the install
//! key, and there is no public way to encrypt under the previous slot
//! (`portable_key` deliberately never consults it, hazard H1). It is pinned at
//! the layers that can express it:
//!
//! - `kasirmu-crypto` `a_previous_install_key_is_a_read_candidate_and_never_a_writer`
//!   — the parked key is a read candidate and never a writer;
//! - `kasirmu-security` `an_interrupted_rotation_leaves_both_keys_resolvable` —
//!   after a crash between promote and sweep, a boot still reads both keys.

use super::*;
use rusqlite::{Connection, params};

use kasirmu_core::crypto::{
    AtRestFamily, decrypt_cloud_export_secret, decrypt_lan_psk, decrypt_lan_tls_key,
    decrypt_license_api_key, decrypt_local_api_secret, decrypt_payment_gateway_config,
    decrypt_profile_field, decrypt_sync_api_key, decrypt_webhook_secret, encrypt_api_key,
    encrypt_cloud_export_secret, encrypt_lan_psk, encrypt_lan_tls_key, encrypt_license_api_key,
    encrypt_local_api_secret, encrypt_payment_gateway_config, encrypt_profile_field,
    encrypt_smtp_at_rest, encrypt_sync_api_key, encrypt_webhook_secret,
    opens_under_current_key_only, rewrap_license_api_key, set_install_key,
};
use kasirmu_core::export::cloud_destination::CLOUD_EXPORT_SETTINGS_KEY;
use kasirmu_core::settings::keys;

fn fresh_db() -> Connection {
    kasirmu_core::migrations::fresh_db()
}

fn set_setting(conn: &Connection, key: &str, value: &str) {
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, ?2)",
        params![key, value],
    )
    .expect("insert a settings row");
}

fn read_setting(conn: &Connection, key: &str) -> String {
    conn.query_row(
        "SELECT value FROM settings WHERE key = ?1",
        params![key],
        |row| row.get(0),
    )
    .expect("read a settings row")
}

/// Insert a user row. `roles` is seeded first because `fresh_db` turns
/// `foreign_keys` ON, so `users.role_id` is a real foreign key.
fn add_user(conn: &Connection, id: &str, national_id: Option<&str>, pay: Option<&str>) {
    conn.execute(
        "INSERT OR IGNORE INTO roles (id, name) VALUES ('role-test', 'test-role')",
        [],
    )
    .expect("seed the test role");
    conn.execute(
        "INSERT INTO users \
         (id, username, pin_hash, display_name, role_id, national_id, monthly_take_home_minor) \
         VALUES (?1, ?1, 'x', 'Test User', 'role-test', ?2, ?3)",
        params![id, national_id, pay],
    )
    .expect("insert a user row");
}

fn read_profile(conn: &Connection, user_id: &str, column: &str) -> Option<String> {
    conn.query_row(
        // `column` is a test constant, never caller input.
        &format!("SELECT {column} FROM users WHERE id = ?1"),
        params![user_id],
        |row| row.get(0),
    )
    .expect("read a profile column")
}

/// Insert a payment gateway row. `name` is unique per tenant, so the id doubles
/// as the name here.
fn add_gateway(conn: &Connection, id: &str, config_json: &str) {
    conn.execute(
        "INSERT INTO payment_gateways (id, tenant_id, name, is_active, config_json) \
         VALUES (?1, 'default', ?1, 1, ?2)",
        params![id, config_json],
    )
    .expect("insert a payment gateway row");
}

fn read_gateway_config(conn: &Connection, id: &str) -> String {
    conn.query_row(
        "SELECT config_json FROM payment_gateways WHERE id = ?1",
        params![id],
        |row| row.get(0),
    )
    .expect("read a gateway config")
}

/// Create the ADR-89 registry table in the shape the sweep walks, when the
/// store does not have it yet. The migration that creates it in every
/// database file lands with the registry lane; until then a store may not
/// have it at all, which the walk must treat as zero rows rather than an
/// error. When the real table is present this is a no-op and
/// [`add_webhook_endpoint`] fills its NOT NULL columns.
fn create_webhook_table(conn: &Connection) {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS webhook_endpoints_local \
         (id TEXT PRIMARY KEY, secret_ciphertext TEXT)",
    )
    .expect("create the webhook registry table");
}

fn add_webhook_endpoint(conn: &Connection, id: &str, secret_ciphertext: Option<&str>) {
    create_webhook_table(conn);
    // The registry lane's table carries NOT NULL columns beyond the two the
    // sweep walks (and forbids a NULL/empty secret outright); the minimal
    // stand-in above does not. Fill whichever shape is actually present, so
    // these cases pass on both sides of that migration landing.
    let has_store_id: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM pragma_table_info('webhook_endpoints_local') \
             WHERE name = 'store_id'",
            [],
            |row| row.get(0),
        )
        .expect("inspect the webhook table shape");
    if has_store_id > 0 {
        let secret = secret_ciphertext
            .filter(|value| !value.is_empty())
            .expect("the real registry table forbids a NULL/empty secret");
        conn.execute(
            "INSERT INTO webhook_endpoints_local \
             (id, store_id, name, url, destination_class, event_types, \
              secret_ciphertext, secret_prefix, created_by) \
             VALUES (?1, 'store-test', ?1, 'https://example.com/hook', \
                     'public_https', '[\"sale.completed\"]', ?2, \
                     'whsec_abcd12', 'user-test')",
            params![id, secret],
        )
        .expect("insert a webhook endpoint row");
    } else {
        conn.execute(
            "INSERT INTO webhook_endpoints_local (id, secret_ciphertext) VALUES (?1, ?2)",
            params![id, secret_ciphertext],
        )
        .expect("insert a webhook endpoint row");
    }
}

fn read_webhook_secret(conn: &Connection, id: &str) -> Option<String> {
    conn.query_row(
        "SELECT secret_ciphertext FROM webhook_endpoints_local WHERE id = ?1",
        params![id],
        |row| row.get(0),
    )
    .expect("read a webhook endpoint row")
}

/// A `cloud_export_config` blob with a BigQuery destination and the given value
/// in the sealed service-account-key field.
fn bigquery_export_blob(service_account_key: &str) -> String {
    format!(
        r#"{{"enabled":true,"destination":{{"BigQuery":{{"project_id":"proj-1","dataset":"analytics","table":"sales","service_account_key_b64":"{service_account_key}","location":"US"}}}},"include_all_reports":true,"report_types":[]}}"#
    )
}

/// A `cloud_export_config` blob with a Snowflake destination and the given value
/// in the sealed password field.
fn snowflake_export_blob(password: &str) -> String {
    format!(
        r#"{{"enabled":true,"destination":{{"Snowflake":{{"account_url":"https://acct.snowflakecomputing.com","warehouse":"WH","database":"DB","schema":"PUBLIC","table":"SALES","username":"svc","password":"{password}"}}}},"include_all_reports":false,"report_types":["sales"]}}"#
    )
}

/// The label a family is reported under, stated as a match with NO wildcard arm.
///
/// That is the point: adding a variant to `AtRestFamily` breaks THIS file at
/// compile time, which is the only way a new install-key-derived family can
/// announce itself to the sweep. REKEY-SCOPE-01 is what happens without it —
/// `CloudExportAtRest` and `PaymentGatewayAtRest` were added to the enum and
/// never reached the walk, and nothing failed.
fn family_label(family: AtRestFamily) -> &'static str {
    match family {
        AtRestFamily::SyncApiKey => "sync_api_key",
        AtRestFamily::SyncTerminalSecret => "sync_terminal_secret",
        AtRestFamily::PgSyncPassword => "pg_sync_password",
        AtRestFamily::RateApiKey => "rate_api_key",
        AtRestFamily::LanPsk => "lan_psk",
        AtRestFamily::LocalApiSecret => "local_api_secret",
        AtRestFamily::SmtpAtRest => "smtp_password_field",
        AtRestFamily::ProfileAtRest => "profile_column",
        AtRestFamily::CloudExportAtRest => "cloud_export_credential_field",
        AtRestFamily::PaymentGatewayAtRest => "payment_gateway_config",
        AtRestFamily::LicenseApiKey => "license_api_key",
        AtRestFamily::WebhookSecret => "webhook_secret",
        AtRestFamily::LanTlsKey => "lan_tls_key",
    }
}

// ── The family mapping ───────────────────────────────────────────────────────

/// The eight whole-row families map, and nothing else does.
///
/// `license.api_key` is one of them as of the M3c follow-up: its writes are
/// install-key-derived, so a rotation must reach it. It is rewrapped through the
/// licence reader rather than the generic family path because its pre-M3c rows are
/// machine-bound; that difference lives in the visitor, not in this mapping.
///
/// `smtp_config` is the case worth pinning the other way: it IS install-key-derived,
/// but its value is a JSON blob rather than a whole-row ciphertext, so mapping it
/// here would hand the sweep a blob to decrypt as if it were a sealed value.
#[test]
fn settings_family_maps_exactly_the_eight_whole_row_families() {
    for (key, family) in [
        (keys::SYNC_API_KEY, AtRestFamily::SyncApiKey),
        (keys::SYNC_TERMINAL_SECRET, AtRestFamily::SyncTerminalSecret),
        (keys::PG_SYNC_PASSWORD, AtRestFamily::PgSyncPassword),
        (keys::RATE_SYNC_API_KEY, AtRestFamily::RateApiKey),
        (keys::LAN_SERVER_PSK, AtRestFamily::LanPsk),
        (keys::LOCAL_API_SECRET, AtRestFamily::LocalApiSecret),
        (keys::LICENSE_API_KEY, AtRestFamily::LicenseApiKey),
        (keys::LOCAL_API_LAN_TLS_KEY, AtRestFamily::LanTlsKey),
    ] {
        assert_eq!(settings_family(key), Some(family), "{key} must map");
    }

    for key in [
        keys::SMTP_CONFIG,
        // The LAN TLS certificate is public pairing material, not a
        // sealed row: a rotation must never rewrap it (ADR-88 D3).
        keys::LOCAL_API_LAN_TLS_CERT,
        CLOUD_EXPORT_SETTINGS_KEY,
        keys::STORE_NAME,
        "sync.auth_token",
        "smtp_config:tenant-a",
    ] {
        assert_eq!(
            settings_family(key),
            None,
            "{key} must not be treated as a whole-row family"
        );
    }
}

/// A family key stored under a variant spelling is still the family's row.
///
/// Skipping it would strand it: the sweep would leave it under the outgoing key,
/// and it would become unreadable the moment that key was retired. The settings
/// table is BINARY-collated, so `SYNC_API_KEY` and `" sync_api_key "` are
/// distinct rows that an exact compare walks straight past.
#[test]
fn family_lookup_folds_case_and_whitespace_so_a_variant_row_is_not_walked_past() {
    assert_eq!(
        settings_family("SYNC_API_KEY"),
        Some(AtRestFamily::SyncApiKey)
    );
    assert_eq!(
        settings_family("  sync_api_key  "),
        Some(AtRestFamily::SyncApiKey)
    );
    assert_eq!(
        settings_family("LOCAL_API.LAN_TLS_KEY"),
        Some(AtRestFamily::LanTlsKey),
        "a variant-spelled LAN TLS key row is still the family's row"
    );
    assert!(is_smtp_config_key("SMTP_CONFIG"));
    assert!(is_smtp_config_key(" smtp_config "));
    assert!(is_cloud_export_config_key(CLOUD_EXPORT_SETTINGS_KEY));
    assert!(is_cloud_export_config_key(" CLOUD_EXPORT_CONFIG "));
    // A scoped suffix is NOT folded: `credential_base` is suffix-blind by
    // decision, so a scoped name resolves to no family and is left alone rather
    // than guessed at.
    assert_eq!(settings_family("sync_api_key:tenant-a"), None);
}

// ── The SMTP blob ────────────────────────────────────────────────────────────

/// Only a non-empty string member counts as a sealed password.
#[test]
fn smtp_password_field_reads_only_a_non_empty_string_member() {
    let cases = [
        (r#"{"password":"s3cret","host":"mail"}"#, Some("s3cret")),
        (r#"{"host":"mail"}"#, None),
        (r#"{"password":""}"#, None),
        (r#"{"password":null}"#, None),
        (r#"{"password":123}"#, None),
        ("not json at all", None),
        ("[1,2,3]", None),
        ("\"a bare string\"", None),
    ];
    for (blob, expected) in cases {
        assert_eq!(
            smtp_password_field(blob).as_deref(),
            expected,
            "blob = {blob}"
        );
    }
}

/// Rewriting the password must not disturb its siblings.
///
/// `smtp_config` is one row holding several settings, only one of which is
/// sealed. A rewrite that lost `host` would silently break a working mailbox.
#[test]
fn rebuild_smtp_blob_replaces_only_the_password_member() {
    let rebuilt = rebuild_smtp_blob(
        r#"{"host":"mail.example","port":587,"username":"ops","password":"old"}"#,
        "new",
    )
    .expect("the blob rebuilds");
    let parsed: serde_json::Value =
        serde_json::from_str(&rebuilt).expect("the rebuilt blob is JSON");
    assert_eq!(
        parsed.get("password").and_then(serde_json::Value::as_str),
        Some("new")
    );
    assert_eq!(
        parsed.get("host").and_then(serde_json::Value::as_str),
        Some("mail.example")
    );
    assert_eq!(
        parsed.get("port").and_then(serde_json::Value::as_i64),
        Some(587)
    );
    assert_eq!(
        parsed.get("username").and_then(serde_json::Value::as_str),
        Some("ops")
    );
}

// ── The cloud export blob ────────────────────────────────────────────────────

/// Only a non-empty string member counts as a sealed credential, and only for
/// the one destination variant the blob actually holds.
#[test]
fn cloud_export_credential_field_reads_only_the_sealed_member_of_the_chosen_destination() {
    assert_eq!(
        cloud_export_credential_field(&bigquery_export_blob("sealed-bq")).as_deref(),
        Some("sealed-bq")
    );
    assert_eq!(
        cloud_export_credential_field(&snowflake_export_blob("sealed-sf")).as_deref(),
        Some("sealed-sf")
    );
    for blob in [
        // No destination at all, and the destination not being an object.
        r#"{"enabled":true}"#,
        r#"{"destination":"BigQuery"}"#,
        // An unknown destination variant: the sweep must not guess which field
        // is the sealed one.
        r#"{"destination":{"Redshift":{"password":"p"}}}"#,
        // A known variant whose sealed member is missing, empty, null or not a
        // string.
        r#"{"destination":{"BigQuery":{"project_id":"p"}}}"#,
        r#"{"destination":{"BigQuery":{"service_account_key_b64":""}}}"#,
        r#"{"destination":{"Snowflake":{"password":null}}}"#,
        r#"{"destination":{"Snowflake":{"password":123}}}"#,
        // Two variants in one blob is not a shape the app writes, and a sweep
        // that picked one would re-seal half the credentials.
        r#"{"destination":{"BigQuery":{"service_account_key_b64":"a"},"Snowflake":{"password":"b"}}}"#,
        "not json at all",
        "[1,2,3]",
    ] {
        assert_eq!(cloud_export_credential_field(blob), None, "blob = {blob}");
    }
}

/// Rewriting the credential must not disturb the destination it belongs to.
///
/// `cloud_export_config` is one row holding an entire export configuration, only
/// one field of which is sealed. A rewrite that lost the project id would break
/// a working export.
#[test]
fn rebuild_cloud_export_blob_replaces_only_the_credential_member() {
    let rebuilt =
        rebuild_cloud_export_blob(&snowflake_export_blob("old"), "new").expect("the blob rebuilds");
    let parsed: serde_json::Value =
        serde_json::from_str(&rebuilt).expect("the rebuilt blob is JSON");
    assert_eq!(parsed["destination"]["Snowflake"]["password"], "new");
    assert_eq!(parsed["destination"]["Snowflake"]["warehouse"], "WH");
    assert_eq!(parsed["destination"]["Snowflake"]["username"], "svc");
    assert_eq!(parsed["report_types"][0], "sales");
    assert_eq!(parsed["include_all_reports"].as_bool(), Some(false));
}

/// A blob whose destination carries no sealed credential is not in scope: it
/// cannot depend on the outgoing key, so counting it would inflate the
/// operator picture of what a rotation risks.
#[test]
fn a_cloud_export_config_without_a_credential_field_is_not_in_scope() {
    let conn = fresh_db();
    set_setting(
        &conn,
        CLOUD_EXPORT_SETTINGS_KEY,
        r#"{"enabled":false,"destination":{"BigQuery":{"project_id":"p"}}}"#,
    );

    let tally = walk_at_rest_rows(&conn, |_, _| Ok(VisitOutcome::Skip)).expect("the walk runs");
    assert_eq!(tally.cloud_export_rows, 0);
    assert_eq!(tally.total_rows(), 0);
}

// ── The walk: which rows are in scope ────────────────────────────────────────

/// The whole point of the three shapes: every install-key-derived row is found,
/// and nothing else is.
#[test]
fn the_walk_finds_every_shape_and_leaves_unrelated_keys_alone() {
    let conn = fresh_db();
    for key in [
        keys::SYNC_API_KEY,
        keys::SYNC_TERMINAL_SECRET,
        keys::PG_SYNC_PASSWORD,
        keys::RATE_SYNC_API_KEY,
        keys::LAN_SERVER_PSK,
        keys::LOCAL_API_SECRET,
        keys::LOCAL_API_LAN_TLS_KEY,
    ] {
        set_setting(&conn, key, "a-whole-row-value");
    }
    set_setting(
        &conn,
        keys::SMTP_CONFIG,
        r#"{"host":"mail","password":"a-sealed-password"}"#,
    );
    // In scope since the M3c follow-up: a licence row derives from the install key.
    set_setting(&conn, keys::LICENSE_API_KEY, "a-whole-row-licence-value");
    // Out of scope, and must not be walked: a plain non-credential key.
    set_setting(&conn, keys::STORE_NAME, "Kafe Lima");
    // A cloud export destination holding one sealed credential field, and two
    // payment gateways whose whole config column is sealed.
    set_setting(
        &conn,
        CLOUD_EXPORT_SETTINGS_KEY,
        &bigquery_export_blob("a-sealed-service-account-key"),
    );
    add_gateway(&conn, "gw-midtrans", "a-sealed-gateway-config");
    add_gateway(&conn, "gw-stripe", "another-sealed-gateway-config");
    // u-1 carries both sealed columns; u-2 carries neither.
    add_user(&conn, "u-1", Some("sealed-id"), Some("sealed-pay"));
    add_user(&conn, "u-2", None, Some(""));

    let mut seen: Vec<SweepTarget> = Vec::new();
    let tally = walk_at_rest_rows(&conn, |target, _| {
        seen.push(target.clone());
        Ok(VisitOutcome::Skip)
    })
    .expect("the walk runs");

    assert_eq!(
        tally.settings_rows, 7,
        "the seven portable whole-row settings keys"
    );
    assert_eq!(
        tally.license_rows, 1,
        "the licence api_key is a whole-row family of its own"
    );
    assert_eq!(tally.smtp_rows, 1, "the smtp_config password field");
    assert_eq!(
        tally.profile_rows, 2,
        "u-1's two columns only: u-2's are NULL and empty"
    );
    assert_eq!(
        tally.cloud_export_rows, 1,
        "the cloud_export_config credential field"
    );
    assert_eq!(
        tally.gateway_rows, 2,
        "both payment_gateways config columns"
    );
    assert_eq!(tally.total_rows(), 14);
    assert_eq!(seen.len(), 14);

    assert!(
        seen.iter().any(|target| matches!(
            target,
            SweepTarget::SettingsValue { key, family: AtRestFamily::LicenseApiKey }
                if key == keys::LICENSE_API_KEY
        )),
        "the licence api_key MUST be walked: a rotation that skips it retires the \
         install key its rows were sealed under"
    );
    assert!(
        !seen.iter().any(|target| matches!(
            target,
            SweepTarget::SettingsValue { key, .. } if key == keys::STORE_NAME
        )),
        "a non-credential settings key must not be walked"
    );
    assert!(
        !seen
            .iter()
            .any(|target| matches!(target, SweepTarget::ProfileColumn { user_id, .. } if user_id == "u-2")),
        "a NULL or empty profile column carries nothing sealed"
    );
}

/// The structural guard: every install-key-derived family is reached by the walk.
///
/// `AtRestFamily` is the authoritative list of at-rest families, and all thirteen of
/// its variants derive from the install key, so a rotation that walks fewer than
/// thirteen leaves rows under a key it is about to retire. That is REKEY-SCOPE-01:
/// `CloudExportAtRest` and `PaymentGatewayAtRest` were added to the enum, no walk
/// shape was added for them, and every test still passed because none of them
/// asked how many families exist.
///
/// The label list below is the second half of the pin. `family_label` has no
/// wildcard arm, so a NEW variant breaks this file at compile time; the
/// assertion here then fails until a fixture row and its label are added.
#[test]
fn every_at_rest_family_is_reached_by_the_walk() {
    let conn = fresh_db();
    for key in [
        keys::SYNC_API_KEY,
        keys::SYNC_TERMINAL_SECRET,
        keys::PG_SYNC_PASSWORD,
        keys::RATE_SYNC_API_KEY,
        keys::LAN_SERVER_PSK,
        keys::LOCAL_API_SECRET,
        keys::LOCAL_API_LAN_TLS_KEY,
    ] {
        set_setting(&conn, key, "a-whole-row-value");
    }
    set_setting(
        &conn,
        keys::SMTP_CONFIG,
        r#"{"host":"mail","password":"a-sealed-password"}"#,
    );
    set_setting(
        &conn,
        CLOUD_EXPORT_SETTINGS_KEY,
        &bigquery_export_blob("a-sealed-service-account-key"),
    );
    set_setting(&conn, keys::LICENSE_API_KEY, "a-whole-row-licence-value");
    add_user(&conn, "u-1", Some("sealed-id"), None);
    add_gateway(&conn, "gw-1", "a-sealed-gateway-config");
    add_webhook_endpoint(&conn, "wh-1", Some("a-sealed-webhook-secret"));

    let mut families: Vec<AtRestFamily> = Vec::new();
    walk_at_rest_rows(&conn, |target, _| {
        families.push(target.family());
        Ok(VisitOutcome::Skip)
    })
    .expect("the walk runs");

    let mut labels: Vec<&str> = families
        .iter()
        .map(|family| family_label(*family))
        .collect();
    labels.sort_unstable();
    labels.dedup();
    assert_eq!(
        labels,
        vec![
            "cloud_export_credential_field",
            "lan_psk",
            "lan_tls_key",
            "license_api_key",
            "local_api_secret",
            "payment_gateway_config",
            "pg_sync_password",
            "profile_column",
            "rate_api_key",
            "smtp_password_field",
            "sync_api_key",
            "sync_terminal_secret",
            "webhook_secret",
        ],
        "a rotation must reach every install-key-derived family, or it retires \
         the outgoing key while rows still depend on it"
    );
}

/// ADR-89: the registry table may not exist yet in a store (its migration
/// lands with the registry lane), and the registry is authoritative only in
/// the global DB while the table exists in every file — either way an absent
/// table is zero rows, never a failed rotation. A present table's sealed
/// rows are walked; NULL/empty secrets carry nothing sealed.
#[test]
fn the_walk_skips_an_absent_webhook_table_and_counts_present_rows() {
    let conn = fresh_db();
    conn.execute_batch("DROP TABLE IF EXISTS webhook_endpoints_local")
        .expect("drop the webhook table if a migration already creates it");
    let tally = walk_at_rest_rows(&conn, |_, _| Ok(VisitOutcome::Skip))
        .expect("an absent webhook table must not fail the walk");
    assert_eq!(tally.webhook_rows, 0);
    assert_eq!(tally.total_rows(), 0);

    add_webhook_endpoint(&conn, "wh-1", Some("a-sealed-webhook-secret"));
    add_webhook_endpoint(&conn, "wh-2", None);
    add_webhook_endpoint(&conn, "wh-3", Some(""));
    let mut seen: Vec<SweepTarget> = Vec::new();
    let tally = walk_at_rest_rows(&conn, |target, _| {
        seen.push(target.clone());
        Ok(VisitOutcome::Skip)
    })
    .expect("the walk runs");
    assert_eq!(tally.webhook_rows, 1, "only the sealed row is in scope");
    assert_eq!(tally.total_rows(), 1);
    assert_eq!(
        seen,
        vec![SweepTarget::WebhookSecret {
            id: "wh-1".to_string()
        }],
        "the webhook row is addressed by endpoint id, never by value"
    );
    assert_eq!(seen[0].family(), AtRestFamily::WebhookSecret);
}

/// A `smtp_config` row with no password member is not in scope.
///
/// It cannot depend on the outgoing key, so counting it would inflate the
/// operator's picture of what a rotation risks.
#[test]
fn a_smtp_config_row_with_no_password_field_is_not_in_scope() {
    let conn = fresh_db();
    set_setting(
        &conn,
        keys::SMTP_CONFIG,
        r#"{"host":"mail","username":"ops"}"#,
    );

    let tally = walk_at_rest_rows(&conn, |_, _| Ok(VisitOutcome::Skip)).expect("the walk runs");
    assert_eq!(tally.smtp_rows, 0);
    assert_eq!(tally.total_rows(), 0);
}

/// The store guard refuses a database that is not a store.
#[test]
fn require_rekey_database_refuses_a_database_that_is_not_a_store() {
    let empty = Connection::open_in_memory().expect("an empty in-memory db");
    let err = require_rekey_database(&empty).expect_err("an empty db is not a store");
    assert!(
        err.to_string().contains(SETTINGS_TABLE),
        "the refusal names the missing table, got: {err}"
    );

    let store = fresh_db();
    require_rekey_database(&store).expect("a migrated store passes");
}

// ── The rotation ─────────────────────────────────────────────────────────────

/// The slice's gate, first half: a store holding rows under the LEGACY
/// derivation and rows under an install key rekeys, and every row reads back.
///
/// This is the ONLY test in this binary that installs an install key, and the
/// install is first-call-wins for the process — so the `assert!` on it is the
/// precondition check, not decoration. See the module docstring.
#[test]
fn the_sweep_re_encrypts_every_shape_under_the_installed_key() {
    let conn = fresh_db();

    // 1. Rows written BEFORE any install key exists — sealed under whichever
    //    derivation a process with no install key selects. This is what every
    //    row on an install predating the per-install key looks like.
    let legacy_sync = encrypt_sync_api_key("legacy-sync").expect("encrypt pre-install");
    let legacy_local = encrypt_local_api_secret("legacy-local").expect("encrypt pre-install");
    let legacy_smtp = encrypt_smtp_at_rest("legacy-smtp").expect("encrypt pre-install");
    let legacy_id = encrypt_profile_field("123456789").expect("encrypt pre-install");
    let legacy_pay = encrypt_profile_field("5000000").expect("encrypt pre-install");
    set_setting(&conn, keys::SYNC_API_KEY, &legacy_sync);
    set_setting(&conn, keys::LOCAL_API_SECRET, &legacy_local);
    set_setting(
        &conn,
        keys::SMTP_CONFIG,
        &format!(r#"{{"host":"mail","password":"{legacy_smtp}"}}"#),
    );
    add_user(&conn, "u-1", Some(&legacy_id), Some(&legacy_pay));
    let legacy_bq = encrypt_cloud_export_secret("legacy-bq-key").expect("encrypt pre-install");
    let legacy_gateway = encrypt_payment_gateway_config(r#"{"server_key":"legacy-gw"}"#)
        .expect("encrypt pre-install");
    set_setting(
        &conn,
        CLOUD_EXPORT_SETTINGS_KEY,
        &bigquery_export_blob(&legacy_bq),
    );
    add_gateway(&conn, "gw-1", &legacy_gateway);
    // 1b. The licence api_key, in both shapes it can be found in: a row sealed
    //     under the pre-install closure (what M3c writes with no install key) and
    //     a PRE-M3c row sealed under the machine id, which only the licence
    //     reader's candidate chain can open. Two rows because a settings key is
    //     unique; the second is spelled in upper case, which the family lookup
    //     folds, so a rotation reaches it without treating it as unrelated.
    let legacy_licence =
        encrypt_license_api_key("legacy-licence-key").expect("encrypt pre-install");
    set_setting(&conn, keys::LICENSE_API_KEY, &legacy_licence);
    let machine_id = "machine-fp-rotation-test";
    let machine_bound =
        encrypt_api_key("machine-bound-licence-key", machine_id).expect("encrypt machine-bound");
    set_setting(&conn, "LICENSE.API_KEY", &machine_bound);
    set_setting(&conn, keys::MACHINE_ID, machine_id);
    // 1c. An ADR-89 webhook endpoint secret, sealed pre-install.
    let legacy_webhook =
        encrypt_webhook_secret("whsec_legacy-webhook-secret").expect("encrypt pre-install");
    add_webhook_endpoint(&conn, "wh-1", Some(&legacy_webhook));

    // 2. Install the key. This is what the boot path does, and it is what makes
    //    the rows above "pre-install".
    assert!(
        set_install_key([0x5A; 32]),
        "this test must be the only install-key setter in this binary"
    );

    // 3. A row written AFTER the install: already under the current key, and the
    //    sweep must still re-encrypt it rather than walk past it.
    let current_lan = encrypt_lan_psk("current-lan").expect("encrypt post-install");
    set_setting(&conn, keys::LAN_SERVER_PSK, &current_lan);

    // 4. Rotate.
    let outcome = rotate_at_rest_rows(&conn).expect("the sweep runs and verifies");

    assert_eq!(outcome.swept.settings_rows, 3, "sync, local_api, lan");
    assert_eq!(
        outcome.swept.license_rows, 2,
        "both licence api_key rows, canonical and variant spelling"
    );
    assert_eq!(outcome.swept.smtp_rows, 1);
    assert_eq!(outcome.swept.profile_rows, 2);
    assert_eq!(outcome.swept.cloud_export_rows, 1);
    assert_eq!(outcome.swept.gateway_rows, 1);
    assert_eq!(outcome.swept.webhook_rows, 1);
    assert_eq!(
        outcome.swept.rewritten, 11,
        "every in-scope row is rewritten, including the one already under the \
         current key"
    );
    assert_eq!(outcome.swept.unreadable, 0);
    assert_eq!(
        outcome.verified.not_under_current, 0,
        "every row must open under the new key alone, or the outgoing key cannot \
         be retired"
    );

    // 5. The pre-install rows actually MOVED — a sweep that reported success
    //    while leaving them under the old derivation is the failure this asserts
    //    against.
    assert_ne!(
        read_setting(&conn, keys::SYNC_API_KEY),
        legacy_sync,
        "a legacy row must have been re-encrypted"
    );
    assert_ne!(read_setting(&conn, keys::LOCAL_API_SECRET), legacy_local);

    // 6. And they still hold the same plaintext, read back through the public
    //    readers — a re-encryption that lost the value is worse than none.
    assert_eq!(
        decrypt_sync_api_key(&read_setting(&conn, keys::SYNC_API_KEY)).expect("read back"),
        "legacy-sync"
    );
    assert_eq!(
        decrypt_local_api_secret(&read_setting(&conn, keys::LOCAL_API_SECRET)).expect("read back"),
        "legacy-local"
    );
    assert_eq!(
        decrypt_lan_psk(&read_setting(&conn, keys::LAN_SERVER_PSK)).expect("read back"),
        "current-lan"
    );
    let smtp = read_setting(&conn, keys::SMTP_CONFIG);
    assert_eq!(
        smtp_password_field(&smtp)
            .and_then(|pwd| kasirmu_core::crypto::decrypt_smtp_at_rest(&pwd).ok())
            .as_deref(),
        Some("legacy-smtp"),
        "the SMTP password field survives with its siblings intact"
    );
    assert_eq!(
        decrypt_profile_field(&read_profile(&conn, "u-1", "national_id").expect("present"))
            .expect("read back"),
        "123456789"
    );
    assert_eq!(
        decrypt_profile_field(
            &read_profile(&conn, "u-1", "monthly_take_home_minor").expect("present")
        )
        .expect("read back"),
        "5000000"
    );

    // 6b. The two at-rest families the sweep used to walk past (REKEY-SCOPE-01).
    //     The cloud export destination keeps its legible identifiers while its
    //     credential field moves and still reads back.
    let blob = read_setting(&conn, CLOUD_EXPORT_SETTINGS_KEY);
    let sealed_bq = cloud_export_credential_field(&blob).expect("the credential field is present");
    assert_ne!(
        sealed_bq, legacy_bq,
        "a pre-install cloud export credential must have been re-encrypted"
    );
    assert!(
        opens_under_current_key_only(AtRestFamily::CloudExportAtRest, &sealed_bq),
        "the cloud export credential must open under the new key alone, or the          outgoing key cannot be retired"
    );
    assert_eq!(
        decrypt_cloud_export_secret(&sealed_bq).expect("read back"),
        "legacy-bq-key"
    );
    let parsed: serde_json::Value = serde_json::from_str(&blob).expect("the blob stays JSON");
    assert_eq!(
        parsed["destination"]["BigQuery"]["project_id"], "proj-1",
        "a rotation must not disturb the destination identifiers"
    );

    // 6c. And the gateway config column.
    let gateway = read_gateway_config(&conn, "gw-1");
    assert_ne!(
        gateway, legacy_gateway,
        "a pre-install gateway config must have been re-encrypted"
    );
    assert!(opens_under_current_key_only(
        AtRestFamily::PaymentGatewayAtRest,
        &gateway
    ));
    assert_eq!(
        decrypt_payment_gateway_config(&gateway).expect("read back"),
        r#"{"server_key":"legacy-gw"}"#
    );

    // 6c2. And the webhook endpoint secret column (ADR-89).
    let webhook = read_webhook_secret(&conn, "wh-1").expect("present");
    assert_ne!(
        webhook, legacy_webhook,
        "a pre-install webhook secret must have been re-encrypted"
    );
    assert!(opens_under_current_key_only(
        AtRestFamily::WebhookSecret,
        &webhook
    ));
    assert_eq!(
        decrypt_webhook_secret(&webhook).expect("read back"),
        "whsec_legacy-webhook-secret"
    );

    // 6d. The licence api_key — the M3c follow-up. Both shapes moved under the
    //     installed key, and BOTH still read through the licence reader: the
    //     machine-bound row is the migration this follow-up exists for, and an
    //     unmigratable row would have refused the rotation above (see
    //     `a_licence_row_that_cannot_be_re_sealed_refuses_the_rotation`).
    let licence = read_setting(&conn, keys::LICENSE_API_KEY);
    let migrated = read_setting(&conn, "LICENSE.API_KEY");
    assert_ne!(
        licence, legacy_licence,
        "the pre-install licence row must move"
    );
    assert_ne!(
        migrated, machine_bound,
        "the pre-M3c machine-bound row must be MIGRATED, not left behind"
    );
    for (stored, expected) in [
        (&licence, "legacy-licence-key"),
        (&migrated, "machine-bound-licence-key"),
    ] {
        assert!(
            opens_under_current_key_only(AtRestFamily::LicenseApiKey, stored),
            "a licence row must open under the new install key alone, or retiring \
             the old key makes it undecryptable"
        );
        assert_eq!(
            decrypt_license_api_key(stored, machine_id).expect("read back"),
            expected
        );
    }

    // 7. `national_id_hash` is not a sealed value and must be untouched by a
    //    rotation; here it was never set, and it must still be NULL rather than
    //    having been filled in with ciphertext.
    assert_eq!(read_profile(&conn, "u-1", "national_id_hash"), None);
}

/// A row no candidate key can open is left byte-identical, reported, and does
/// NOT block the sweep.
///
/// The temptation is to treat it as a failure. That would make a rotation
/// impossible on any store that already holds one damaged row, while the row
/// itself is unaffected either way: it was unopenable before the rotation and
/// retiring the outgoing key cannot make it more so. Both the sweep and the
/// verification reach it through the same `sealed_value` gate, so their counts
/// agree and the equality check passes.
///
/// Order-independent by construction: the fixture is ciphertext-shaped but
/// decrypts under no derivation, so it does not matter whether the install key
/// has been set by the time this runs.
#[test]
fn an_unopenable_row_is_left_byte_identical_and_does_not_block_the_sweep() {
    let conn = fresh_db();
    // Valid base64 of 48 bytes, so it passes the crate's ciphertext shape test,
    // and it is not a real envelope — no candidate key opens it.
    let damaged = "A".repeat(64);
    set_setting(&conn, keys::SYNC_API_KEY, &damaged);

    let outcome = rotate_at_rest_rows(&conn).expect("a damaged row must not abort the sweep");

    assert_eq!(outcome.swept.settings_rows, 1);
    assert_eq!(outcome.swept.rewritten, 0);
    assert_eq!(
        outcome.swept.unreadable, 1,
        "the sweep reports the row it could not read"
    );
    assert_eq!(
        outcome.verified.not_under_current, 1,
        "and the verification counts the same row, so the two agree"
    );
    assert_eq!(
        read_setting(&conn, keys::SYNC_API_KEY),
        damaged,
        "an unopenable row is left exactly as it was: destroying it would be worse \
         than leaving it, because a key restore could still read it"
    );
}

/// The licence credential is ALL-OR-NOTHING: a row the sweep cannot re-seal
/// refuses the rotation, and nothing is committed.
///
/// This is why the licence row is rewrapped through its own reader instead of the
/// generic family path: the generic path reports an unopenable row and moves on
/// (see `an_unopenable_row_is_left_byte_identical_and_does_not_block_the_sweep`),
/// which is safe for a key that cannot change meaning. A licence row can also be
/// machine-bound, so "unopenable" there may mean "still readable through the
/// machine id" — failing to migrate it and then RETIRING the install key would
/// leave a live credential undecryptable and break renewals. `run_rekey` retires
/// the parked key only after this function returns Ok, so an error here is exactly
/// what keeps the outgoing key alive.
///
/// Order-independent: the row is ciphertext-shaped but opens under no candidate,
/// so it does not matter whether another test has installed the key.
#[test]
fn a_licence_row_that_cannot_be_re_sealed_refuses_the_rotation() {
    let conn = fresh_db();
    let damaged = "A".repeat(64);
    set_setting(&conn, keys::LICENSE_API_KEY, &damaged);

    let err = rotate_at_rest_rows(&conn)
        .expect_err("an unmigratable licence row must refuse the rotation");
    assert!(
        err.to_string().contains(keys::LICENSE_API_KEY),
        "the refusal must name the credential: {err}"
    );
    assert_eq!(
        read_setting(&conn, keys::LICENSE_API_KEY),
        damaged,
        "the refused rotation must commit NOTHING: the row stays byte-identical"
    );
}

/// The licence-specific rewrap migrates a PRE-M3c machine-bound row with the
/// machine id, and fails loudly without it.
///
/// The generic family machinery cannot carry this: it has no machine id, so it
/// would call such a row unreadable. The licence reader's candidate chain opens
/// it; this helper then re-seals the plaintext under the portable install family.
/// No current-key assertions here on purpose — the one install-key setter in this
/// binary is the sweep test, and its install is first-call-wins.
#[test]
fn the_licence_rewrap_migrates_a_machine_bound_row_with_the_machine_id() {
    let machine_id = "machine-fp-m3c-followup";
    let stored = encrypt_api_key("licence-secret", machine_id).expect("encrypt the pre-M3c shape");

    let migrated = rewrap_license_api_key(&stored, Some(machine_id))
        .expect("a readable licence row must rewrap")
        .expect("a machine-bound row is stale, not already current");
    assert_ne!(migrated, stored, "migration must write new ciphertext");
    assert_eq!(
        decrypt_license_api_key(&migrated, machine_id).expect("read back"),
        "licence-secret"
    );

    // Without the machine id the row does not open. That MUST be an error, not
    // `Ok(None)`: the rotation's all-or-nothing rule treats "nothing to do" as
    // success, so a silent skip here would retire a key that still decrypts a
    // live credential.
    assert!(
        rewrap_license_api_key(&stored, None).is_err(),
        "an unreadable licence row must refuse, not report itself current"
    );
}

// ── CLI-HELP-LEGACY-OZ-NAME-01: rekey's help named the retired `oz` binary.
#[test]
fn rekey_help_names_the_kasir_binary_not_oz() {
    assert!(
        BYTES_NOT_CONTENT.contains("kasir rekey --db <copy.db>"),
        "the rekey help must name the shipped `kasir` binary"
    );
    assert!(
        !BYTES_NOT_CONTENT.contains("oz rekey"),
        "the help must not point at a binary that is not built"
    );
}

// ── The command entry: report and refusal arms ───────────────────────────────
//
// `run_rekey` itself opens the host OS keychain, so these drive the same body
// through `run_rekey_with_keyring` with an in-memory store. Every case here
// stops before `set_install_key`: the one test in this binary that installs
// an install key stays the sweep case above (see the module docstring).

use kasirmu_security::install_key::INSTALL_KEY_ENTRY;
use kasirmu_security::{InMemoryKeyring, SecurityError};

/// A keyring that claims durability, wrapping the in-memory store, so the
/// `--confirm` arms past the non-durable refusal can be reached. The cases
/// using it fail inside begin/resume, before any key is installed.
struct DurableKeyring(InMemoryKeyring);

impl Keyring for DurableKeyring {
    fn get_secret(&self, name: &str) -> Result<Option<String>, SecurityError> {
        self.0.get_secret(name)
    }

    fn set_secret(&self, name: &str, value: &str) -> Result<(), SecurityError> {
        self.0.set_secret(name, value)
    }

    fn delete_secret(&self, name: &str) -> Result<bool, SecurityError> {
        self.0.delete_secret(name)
    }

    fn is_durable(&self) -> bool {
        true
    }
}

/// A keyring whose reads fail, as a locked or broken OS store would.
struct UnreadableKeyring;

impl Keyring for UnreadableKeyring {
    fn get_secret(&self, _name: &str) -> Result<Option<String>, SecurityError> {
        Err(SecurityError::KeyUnavailable(
            "the store is locked".to_string(),
        ))
    }

    fn set_secret(&self, _name: &str, _value: &str) -> Result<(), SecurityError> {
        Err(SecurityError::KeyUnavailable(
            "the store is locked".to_string(),
        ))
    }

    fn delete_secret(&self, _name: &str) -> Result<bool, SecurityError> {
        Err(SecurityError::KeyUnavailable(
            "the store is locked".to_string(),
        ))
    }
}

fn seeded_store() -> Connection {
    let conn = fresh_db();
    set_setting(&conn, keys::SYNC_API_KEY, "sealed-row-value");
    conn
}

/// A bare run only reports: with a rotation already in flight it must neither
/// resume nor retire it, and it writes no row. Retiring the parked key on a
/// report run would strand every row still sealed under it.
#[test]
fn a_bare_rekey_run_reports_and_touches_neither_key_nor_row() {
    let conn = seeded_store();
    let keyring = InMemoryKeyring::new();
    keyring
        .set_secret(INSTALL_KEY_ENTRY, "current-entry")
        .expect("seed the current entry");
    keyring
        .set_secret(INSTALL_KEY_PREV_ENTRY, "parked-entry")
        .expect("seed the parked entry");

    run_rekey_with_keyring(&conn, &RekeyArgs { confirm: false }, &keyring)
        .expect("a bare run reports");

    assert_eq!(read_setting(&conn, keys::SYNC_API_KEY), "sealed-row-value");
    assert_eq!(
        keyring.get_secret(INSTALL_KEY_ENTRY).expect("read back"),
        Some("current-entry".to_string())
    );
    assert_eq!(
        keyring
            .get_secret(INSTALL_KEY_PREV_ENTRY)
            .expect("read back"),
        Some("parked-entry".to_string()),
        "a report run must not retire the parked key"
    );
}

/// The non-durable refusal is checked before ANY keychain write: rotating
/// into a store that does not survive a restart would re-encrypt every
/// credential under a key gone at the next boot. Both the fresh and the
/// resume shapes refuse, and neither mints, parks, or retires a key.
#[test]
fn confirm_on_a_non_durable_keychain_refuses_before_any_write() {
    for parked in [None, Some("parked-entry")] {
        let conn = seeded_store();
        let keyring = InMemoryKeyring::new();
        assert!(!keyring.is_durable(), "the fixture is the non-durable arm");
        keyring
            .set_secret(INSTALL_KEY_ENTRY, "current-entry")
            .expect("seed the current entry");
        if let Some(parked) = parked {
            keyring
                .set_secret(INSTALL_KEY_PREV_ENTRY, parked)
                .expect("seed the parked entry");
        }

        let err = run_rekey_with_keyring(&conn, &RekeyArgs { confirm: true }, &keyring)
            .expect_err("a non-durable keychain refuses the rotation");
        assert!(
            err.to_string().contains("REFUSED"),
            "the refusal says so, got: {err}"
        );
        assert_eq!(read_setting(&conn, keys::SYNC_API_KEY), "sealed-row-value");
        assert_eq!(
            keyring.get_secret(INSTALL_KEY_ENTRY).expect("read back"),
            Some("current-entry".to_string()),
            "no fresh key was promoted (parked = {parked:?})"
        );
        assert_eq!(
            keyring
                .get_secret(INSTALL_KEY_PREV_ENTRY)
                .expect("read back"),
            parked.map(str::to_string),
            "nothing was parked or retired (parked = {parked:?})"
        );
    }
}

/// A parked entry that cannot be read must stop the command, not read as
/// "no rotation in flight": proceeding on that guess could start a second
/// rotation over the first one's parked key.
#[test]
fn an_unreadable_parked_entry_stops_the_command() {
    let conn = seeded_store();

    let err = run_rekey_with_keyring(&conn, &RekeyArgs { confirm: true }, &UnreadableKeyring)
        .expect_err("an unreadable keychain refuses");
    assert!(
        format!("{err:#}").contains("parked-key"),
        "the error names the parked-key read, got: {err:#}"
    );
    assert_eq!(read_setting(&conn, keys::SYNC_API_KEY), "sealed-row-value");
}

/// Past the durability gate, a malformed entry refuses in begin/resume and
/// is never overwritten: regenerating over a key that may still decrypt live
/// rows is the brick the ordering exists to prevent. The row is untouched
/// and both entries keep their stored bytes.
#[test]
fn confirm_with_a_malformed_entry_refuses_without_overwriting_it() {
    // Resume shape: a parked entry that is not a stored key.
    let conn = seeded_store();
    let keyring = DurableKeyring(InMemoryKeyring::new());
    keyring
        .set_secret(INSTALL_KEY_ENTRY, &"ab".repeat(32))
        .expect("seed a well-formed current entry");
    keyring
        .set_secret(INSTALL_KEY_PREV_ENTRY, "not-a-stored-key")
        .expect("seed a malformed parked entry");

    let err = run_rekey_with_keyring(&conn, &RekeyArgs { confirm: true }, &keyring)
        .expect_err("a malformed parked entry refuses the resume");
    assert!(
        format!("{err:#}").contains("resuming the interrupted rotation"),
        "the error names the resume step, got: {err:#}"
    );
    assert_eq!(
        keyring
            .get_secret(INSTALL_KEY_PREV_ENTRY)
            .expect("read back"),
        Some("not-a-stored-key".to_string()),
        "the malformed parked entry was not overwritten or retired"
    );
    assert_eq!(read_setting(&conn, keys::SYNC_API_KEY), "sealed-row-value");

    // Begin shape: a current entry that is not a stored key, nothing parked.
    let conn = seeded_store();
    let keyring = DurableKeyring(InMemoryKeyring::new());
    keyring
        .set_secret(INSTALL_KEY_ENTRY, "not-a-stored-key")
        .expect("seed a malformed current entry");

    let err = run_rekey_with_keyring(&conn, &RekeyArgs { confirm: true }, &keyring)
        .expect_err("a malformed current entry refuses the rotation");
    assert!(
        format!("{err:#}").contains("beginning the rotation"),
        "the error names the begin step, got: {err:#}"
    );
    assert_eq!(
        keyring.get_secret(INSTALL_KEY_ENTRY).expect("read back"),
        Some("not-a-stored-key".to_string()),
        "the malformed current entry was not overwritten"
    );
    assert_eq!(
        keyring
            .get_secret(INSTALL_KEY_PREV_ENTRY)
            .expect("read back"),
        None,
        "nothing was parked"
    );
    assert_eq!(read_setting(&conn, keys::SYNC_API_KEY), "sealed-row-value");
}

/// The blob rebuilders refuse a shape they cannot name rather than guessing
/// where the sealed field lives: a guessed insert would leave the real
/// credential sealed under the outgoing key while reporting a clean sweep.
#[test]
fn blob_rebuilders_refuse_shapes_they_cannot_name() {
    for blob in ["not json at all", "[1,2,3]", "\"a bare string\""] {
        assert!(
            rebuild_smtp_blob(blob, "new").is_err(),
            "smtp blob = {blob}"
        );
        assert!(
            rebuild_cloud_export_blob(blob, "new").is_err(),
            "cloud export blob = {blob}"
        );
    }
    for blob in [
        // No destination object.
        r#"{"enabled":true}"#,
        r#"{"destination":"BigQuery"}"#,
        // No single known destination: unknown variant, and two variants.
        r#"{"destination":{"Redshift":{"password":"p"}}}"#,
        r#"{"destination":{"BigQuery":{"service_account_key_b64":"a"},"Snowflake":{"password":"b"}}}"#,
        // The named destination is not an object to insert into.
        r#"{"destination":{"BigQuery":"proj-1"}}"#,
    ] {
        assert!(
            rebuild_cloud_export_blob(blob, "new").is_err(),
            "cloud export blob = {blob}"
        );
    }
}

/// A cleared credential is stored as the empty string, and every reader treats
/// it as absent (the licence reader filters `!s.is_empty()` before use; the
/// SMTP, cloud-export, and profile shapes above already skip an empty sealed
/// field). The whole-value shapes must agree: counting an empty row as sealed
/// reports a cleared credential as "unreadable under every candidate key", and
/// for `license.api_key` it is worse — the all-or-nothing licence arm refuses
/// the whole rotation over a credential that does not exist, so a store whose
/// licence was cleared could never rotate its install key.
#[test]
fn cleared_empty_credentials_are_not_in_scope_and_do_not_refuse_rotation() {
    let conn = fresh_db();
    set_setting(&conn, keys::SYNC_API_KEY, "");
    set_setting(&conn, keys::LICENSE_API_KEY, "");
    add_gateway(&conn, "gw-cleared", "");

    let tally = walk_at_rest_rows(&conn, |_, _| Ok(VisitOutcome::Skip)).expect("the walk runs");
    assert_eq!(
        tally.settings_rows, 0,
        "an empty whole-row value is cleared"
    );
    assert_eq!(tally.license_rows, 0, "an empty licence value is cleared");
    assert_eq!(tally.gateway_rows, 0, "an empty gateway config is cleared");
    assert_eq!(tally.total_rows(), 0);

    let outcome =
        rotate_at_rest_rows(&conn).expect("a cleared licence row must not refuse the rotation");
    assert_eq!(outcome.swept.rewritten, 0);
    assert_eq!(outcome.swept.unreadable, 0);
    assert_eq!(outcome.verified.not_under_current, 0);
    assert_eq!(read_setting(&conn, keys::SYNC_API_KEY), "");
    assert_eq!(read_setting(&conn, keys::LICENSE_API_KEY), "");
    assert_eq!(read_gateway_config(&conn, "gw-cleared"), "");
}

/// The store guard runs BEFORE the keychain is read, and names whichever of
/// the three tables is missing first. A `--db` pointing at a file this
/// command would have created must refuse as "not a store" even when the
/// keychain is also unreadable — reporting the keychain instead would send
/// the operator to fix the wrong thing, and reading a parked key for a
/// database that cannot be swept is work with no possible outcome.
#[test]
fn rekey_refuses_a_non_store_before_touching_the_keychain() {
    let empty = Connection::open_in_memory().expect("an empty in-memory db");
    let err = run_rekey_with_keyring(&empty, &RekeyArgs { confirm: true }, &UnreadableKeyring)
        .expect_err("a non-store refuses before the keychain read");
    assert!(
        err.to_string().contains(SETTINGS_TABLE),
        "the refusal names the missing table, got: {err}"
    );
    assert!(
        !format!("{err:#}").contains("parked-key"),
        "the keychain must not be read for a non-store, got: {err:#}"
    );

    // Each missing table is named, in walk order: a store-shaped file missing
    // only the gateway table must not pass because settings and users exist —
    // its gateway configs would be walked past and stranded.
    for (ddl, missing) in [
        ("CREATE TABLE settings (key TEXT, value TEXT)", USERS_TABLE),
        (
            "CREATE TABLE settings (key TEXT, value TEXT); \
             CREATE TABLE users (id TEXT, national_id TEXT, monthly_take_home_minor TEXT)",
            PAYMENT_GATEWAYS_TABLE,
        ),
    ] {
        let conn = Connection::open_in_memory().expect("an in-memory db");
        conn.execute_batch(ddl).expect("seed a partial store");
        let err = require_rekey_database(&conn).expect_err("a partial store refuses");
        assert!(
            err.to_string().contains(missing),
            "the refusal names {missing}, got: {err}"
        );
    }
}

/// A row deleted between the walk reading it and the visitor answering is not
/// resurrected and not counted as rewritten: the write matches no row, and
/// reporting it rewritten would overstate what the rotation converted.
#[test]
fn a_row_deleted_mid_walk_is_not_counted_as_rewritten() {
    let conn = fresh_db();
    set_setting(&conn, keys::SYNC_API_KEY, "sealed-row-value");

    let tally = walk_at_rest_rows(&conn, |_, _| {
        conn.execute(
            "DELETE FROM settings WHERE key = ?1",
            params![keys::SYNC_API_KEY],
        )
        .expect("delete the row mid-walk");
        Ok(VisitOutcome::Write("replacement".to_string()))
    })
    .expect("the walk runs");

    assert_eq!(tally.settings_rows, 1);
    assert_eq!(
        tally.rewritten, 0,
        "a write that matched no row converted nothing"
    );
    let remaining: i64 = conn
        .query_row("SELECT COUNT(*) FROM settings", [], |row| row.get(0))
        .expect("count settings rows");
    assert_eq!(remaining, 0, "the deleted row must not be resurrected");
}

/// A visitor error stops the walk at that row: later rows are not visited, so
/// a refusal (the licence arm) cannot leave a half-swept store behind it
/// inside the rotation transaction.
#[test]
fn a_visitor_error_stops_the_walk_at_that_row() {
    let conn = fresh_db();
    set_setting(&conn, keys::SYNC_API_KEY, "sealed-row-value");
    add_gateway(&conn, "gw-1", "a-sealed-gateway-config");

    let mut visited = 0;
    let err = walk_at_rest_rows(&conn, |_, _| {
        visited += 1;
        bail!("visitor refusal")
    })
    .expect_err("the visitor error propagates");
    assert!(err.to_string().contains("visitor refusal"), "got: {err}");
    assert_eq!(visited, 1, "rows after the refusal are not visited");
}

/// Both visitors skip a blob carrying no sealed field, rather than treating
/// it as unreadable or not-under-current: a cleared SMTP password or cloud
/// credential cannot depend on the outgoing key, and counting it in either
/// tally would break the sweep/verification equality the rotation relies on.
#[test]
fn visitors_skip_blobs_with_no_sealed_field() {
    let smtp = SweepTarget::SmtpPasswordField {
        key: keys::SMTP_CONFIG.to_string(),
    };
    let cloud = SweepTarget::CloudExportCredentialField {
        key: CLOUD_EXPORT_SETTINGS_KEY.to_string(),
    };
    for (target, blob) in [
        (&smtp, r#"{"host":"mail"}"#),
        (&smtp, r#"{"host":"mail","password":""}"#),
        (&cloud, r#"{"enabled":true}"#),
        (
            &cloud,
            r#"{"destination":{"Snowflake":{"account_url":"https://x","password":""}}}"#,
        ),
    ] {
        assert_eq!(
            rewrap_visitor(target, blob, None).expect("rewrap skips"),
            VisitOutcome::Skip,
            "blob = {blob}"
        );
        assert_eq!(
            verify_visitor(target, blob).expect("verify skips"),
            VisitOutcome::Skip,
            "blob = {blob}"
        );
    }
}

// ── The confirmed-rotation tail ──────────────────────────────────────────────
//
// `finish_confirmed_rotation` takes its two key installers as parameters
// because the production setters write process-global OnceLocks. These cases
// drive the same body with recording stand-ins; the store rows are damaged
// ciphertext no candidate key opens, so the sweep outcome does not depend on
// which key another test installed in this binary.

/// A confirmed rotation installs BOTH keys (current first, then the parked
/// outgoing as read candidate), sweeps, and only then retires the parked
/// entry. Retiring earlier would strand every row still under the old key.
#[test]
fn a_confirmed_rotation_installs_both_keys_then_retires_the_parked_one() {
    use std::cell::RefCell;

    let conn = fresh_db();
    let damaged = "A".repeat(64);
    set_setting(&conn, keys::SYNC_API_KEY, &damaged);
    let keyring = DurableKeyring(InMemoryKeyring::new());
    keyring
        .set_secret(INSTALL_KEY_PREV_ENTRY, "parked-entry")
        .expect("seed the parked entry");

    let installed: RefCell<Vec<(&str, [u8; 32])>> = RefCell::new(Vec::new());
    finish_confirmed_rotation(
        &conn,
        &keyring,
        InstallKeyRotation {
            new_secret: [7; 32],
            outgoing: Some([9; 32]),
        },
        |secret| {
            installed.borrow_mut().push(("current", secret));
            true
        },
        |secret| {
            installed.borrow_mut().push(("previous", secret));
            true
        },
    )
    .expect("the confirmed rotation completes");

    assert_eq!(
        installed.into_inner(),
        vec![("current", [7; 32]), ("previous", [9; 32])],
        "both keys are installed, current first, before the sweep"
    );
    assert_eq!(
        keyring
            .get_secret(INSTALL_KEY_PREV_ENTRY)
            .expect("read back"),
        None,
        "the parked key is retired after the verified sweep"
    );
    assert_eq!(
        read_setting(&conn, keys::SYNC_API_KEY),
        damaged,
        "an unreadable row is left byte-identical, not destroyed"
    );
}

/// A sweep refusal (the all-or-nothing licence arm) must keep the parked key:
/// retiring it would make the unmigrated licence row undecryptable.
#[test]
fn a_refused_sweep_keeps_the_parked_key() {
    let conn = fresh_db();
    let damaged = "A".repeat(64);
    set_setting(&conn, keys::LICENSE_API_KEY, &damaged);
    let keyring = DurableKeyring(InMemoryKeyring::new());
    keyring
        .set_secret(INSTALL_KEY_PREV_ENTRY, "parked-entry")
        .expect("seed the parked entry");

    let err = finish_confirmed_rotation(
        &conn,
        &keyring,
        InstallKeyRotation {
            new_secret: [7; 32],
            outgoing: Some([9; 32]),
        },
        |_| true,
        |_| true,
    )
    .expect_err("an unmigratable licence row refuses the rotation");
    assert!(
        err.to_string().contains(keys::LICENSE_API_KEY),
        "the refusal names the credential, got: {err}"
    );
    assert_eq!(
        keyring
            .get_secret(INSTALL_KEY_PREV_ENTRY)
            .expect("read back"),
        Some("parked-entry".to_string()),
        "the parked key survives a refused sweep"
    );
    assert_eq!(read_setting(&conn, keys::LICENSE_API_KEY), damaged);
}

/// If either installer refuses — a key was already installed in this process —
/// nothing is swept and the parked key stays, because a sweep under the wrong
/// key (or without the outgoing read candidate) would strand rows.
#[test]
fn an_installer_refusal_sweeps_nothing_and_keeps_the_parked_key() {
    use std::cell::Cell;

    for current_ok in [false, true] {
        let conn = seeded_store();
        let keyring = DurableKeyring(InMemoryKeyring::new());
        keyring
            .set_secret(INSTALL_KEY_PREV_ENTRY, "parked-entry")
            .expect("seed the parked entry");
        let previous_called = Cell::new(false);

        let err = finish_confirmed_rotation(
            &conn,
            &keyring,
            InstallKeyRotation {
                new_secret: [7; 32],
                outgoing: Some([9; 32]),
            },
            |_| current_ok,
            |_| {
                previous_called.set(true);
                false
            },
        )
        .expect_err("an installer refusal stops the rotation");
        assert!(
            err.to_string().contains(if current_ok {
                "read candidate"
            } else {
                "already installed"
            }),
            "the refusal names the failed install (current_ok = {current_ok}), got: {err}"
        );
        assert_eq!(
            previous_called.get(),
            current_ok,
            "the outgoing key is installed only after the current one"
        );
        assert_eq!(
            keyring
                .get_secret(INSTALL_KEY_PREV_ENTRY)
                .expect("read back"),
            Some("parked-entry".to_string()),
            "the parked key is not retired (current_ok = {current_ok})"
        );
        assert_eq!(read_setting(&conn, keys::SYNC_API_KEY), "sealed-row-value");
    }
}

/// A first-key rotation (nothing parked, no outgoing key) completes without
/// installing a previous key and without inventing a parked entry to retire.
#[test]
fn a_first_key_rotation_installs_no_previous_key() {
    use std::cell::Cell;

    let conn = fresh_db();
    let keyring = DurableKeyring(InMemoryKeyring::new());
    let previous_called = Cell::new(false);

    finish_confirmed_rotation(
        &conn,
        &keyring,
        InstallKeyRotation {
            new_secret: [7; 32],
            outgoing: None,
        },
        |_| true,
        |_| {
            previous_called.set(true);
            true
        },
    )
    .expect("a first-key rotation completes");

    assert!(
        !previous_called.get(),
        "no outgoing key, no previous install"
    );
    assert_eq!(
        keyring
            .get_secret(INSTALL_KEY_PREV_ENTRY)
            .expect("read back"),
        None,
        "no parked entry is created or left behind"
    );
}

/// The store guard checks that the three tables EXIST, not that they carry
/// the columns the walk reads. A store-shaped file from a partial migration
/// (or a hand-made copy) must refuse at the walk, naming the table it could
/// not read — walking past a shape it cannot see would retire the outgoing
/// key over rows that were never swept.
#[test]
fn the_walk_refuses_a_store_shape_it_cannot_read() {
    for (ddl, table) in [
        ("CREATE TABLE settings (key TEXT)", SETTINGS_TABLE),
        (
            "CREATE TABLE settings (key TEXT, value TEXT); \
             CREATE TABLE users (id TEXT)",
            USERS_TABLE,
        ),
        (
            "CREATE TABLE settings (key TEXT, value TEXT); \
             CREATE TABLE users (id TEXT, national_id TEXT, monthly_take_home_minor TEXT); \
             CREATE TABLE payment_gateways (id TEXT)",
            PAYMENT_GATEWAYS_TABLE,
        ),
    ] {
        let conn = Connection::open_in_memory().expect("an in-memory db");
        conn.execute_batch(ddl).expect("seed a partial store");
        let mut visited = 0;
        let err = walk_at_rest_rows(&conn, |_, _| {
            visited += 1;
            Ok(VisitOutcome::Skip)
        })
        .expect_err("a shape the walk cannot read must refuse");
        assert!(
            format!("{err:#}").contains(&format!("reading the {table} table")),
            "the refusal names the unreadable table, got: {err:#}"
        );
        assert_eq!(visited, 0, "no row is visited past an unreadable shape");
    }
}

/// A sealed value stored as a BLOB (type corruption, a bad restore, a writer
/// that bound bytes) is not a row the walk may skip: skipping it counts the
/// store as swept while that row still depends on the outgoing key. Each
/// shape refuses, naming its table, before any visitor runs.
#[test]
fn the_walk_refuses_a_row_whose_sealed_value_is_not_text() {
    // settings whole-value shape.
    let conn = fresh_db();
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, x'00ff')",
        params![keys::SYNC_API_KEY],
    )
    .expect("seed a blob settings value");
    let mut visited = 0;
    let err = walk_at_rest_rows(&conn, |_, _| {
        visited += 1;
        Ok(VisitOutcome::Skip)
    })
    .expect_err("a blob settings value must refuse");
    assert!(
        format!("{err:#}").contains("reading the settings table"),
        "got: {err:#}"
    );
    assert_eq!(visited, 0);

    // users profile-column shape.
    let conn = fresh_db();
    conn.execute(
        "INSERT OR IGNORE INTO roles (id, name) VALUES ('role-test', 'test-role')",
        [],
    )
    .expect("seed the test role");
    conn.execute(
        "INSERT INTO users \
         (id, username, pin_hash, display_name, role_id, national_id, monthly_take_home_minor) \
         VALUES ('u-blob', 'u-blob', 'x', 'Test User', 'role-test', x'00ff', NULL)",
        [],
    )
    .expect("seed a blob profile column");
    let mut visited = 0;
    let err = walk_at_rest_rows(&conn, |_, _| {
        visited += 1;
        Ok(VisitOutcome::Skip)
    })
    .expect_err("a blob profile column must refuse");
    assert!(
        format!("{err:#}").contains("reading the users table"),
        "got: {err:#}"
    );
    assert_eq!(visited, 0);

    // payment_gateways whole-column shape.
    let conn = fresh_db();
    conn.execute(
        "INSERT INTO payment_gateways (id, tenant_id, name, is_active, config_json) \
         VALUES ('gw-blob', 'default', 'gw-blob', 1, x'00ff')",
        [],
    )
    .expect("seed a blob gateway config");
    let mut visited = 0;
    let err = walk_at_rest_rows(&conn, |_, _| {
        visited += 1;
        Ok(VisitOutcome::Skip)
    })
    .expect_err("a blob gateway config must refuse");
    assert!(
        format!("{err:#}").contains("reading the payment_gateways table"),
        "got: {err:#}"
    );
    assert_eq!(visited, 0);
}

/// A write the store refuses mid-walk (a trigger, a constraint, a read-only
/// page) must propagate naming the row it could not rewrite, and the row
/// keeps its old ciphertext. Counting it rewritten — or swallowing the
/// error and moving on — would retire the outgoing key over a row still
/// sealed under it.
#[test]
fn a_write_failure_mid_walk_propagates_and_leaves_the_row_unchanged() {
    // settings whole-value shape.
    let conn = seeded_store();
    conn.execute_batch(
        "CREATE TRIGGER refuse_settings_write BEFORE UPDATE ON settings \
         BEGIN SELECT RAISE(ABORT, 'write refused'); END;",
    )
    .expect("arm the write refusal");
    let err = walk_at_rest_rows(&conn, |_, _| Ok(VisitOutcome::Write("replacement".into())))
        .expect_err("a refused settings write must propagate");
    assert!(
        format!("{err:#}").contains("rewriting the settings row for sync_api_key"),
        "got: {err:#}"
    );
    assert_eq!(read_setting(&conn, keys::SYNC_API_KEY), "sealed-row-value");

    // users profile-column shape.
    let conn = fresh_db();
    add_user(&conn, "u-1", Some("sealed-id"), None);
    conn.execute_batch(
        "CREATE TRIGGER refuse_users_write BEFORE UPDATE ON users \
         BEGIN SELECT RAISE(ABORT, 'write refused'); END;",
    )
    .expect("arm the write refusal");
    let err = walk_at_rest_rows(&conn, |_, _| Ok(VisitOutcome::Write("replacement".into())))
        .expect_err("a refused profile write must propagate");
    assert!(
        format!("{err:#}").contains("rewriting users.national_id"),
        "got: {err:#}"
    );
    assert_eq!(
        read_profile(&conn, "u-1", "national_id"),
        Some("sealed-id".to_string())
    );

    // payment_gateways whole-column shape.
    let conn = fresh_db();
    add_gateway(&conn, "gw-1", "a-sealed-gateway-config");
    conn.execute_batch(
        "CREATE TRIGGER refuse_gateway_write BEFORE UPDATE ON payment_gateways \
         BEGIN SELECT RAISE(ABORT, 'write refused'); END;",
    )
    .expect("arm the write refusal");
    let err = walk_at_rest_rows(&conn, |_, _| Ok(VisitOutcome::Write("replacement".into())))
        .expect_err("a refused gateway write must propagate");
    assert!(
        format!("{err:#}").contains("rewriting the payment_gateways row for gw-1"),
        "got: {err:#}"
    );
    assert_eq!(
        read_gateway_config(&conn, "gw-1"),
        "a-sealed-gateway-config"
    );
}

/// The verification walk runs INSIDE the sweep transaction so that a
/// disagreement between the two instruments rolls the whole conversion
/// back. Here a trigger corrupts the rewritten row after the sweep writes
/// it (a concurrent writer, a bad page, a second process racing the
/// rotation): the sweep counts the row rewritten and readable, verification
/// finds it does not open under the new key, and the two counts disagree.
/// The rotation must refuse and the ORIGINAL ciphertext must be back in
/// place — committing the corrupted row and retiring the outgoing key is
/// exactly the stranding this ordering exists to prevent.
#[test]
fn a_verification_disagreement_rolls_the_whole_sweep_back() {
    let conn = fresh_db();
    let sealed = encrypt_sync_api_key("race-victim").expect("encrypt the row");
    set_setting(&conn, keys::SYNC_API_KEY, &sealed);
    let damaged = "A".repeat(64);
    conn.execute_batch(&format!(
        "CREATE TRIGGER corrupt_after_rewrite AFTER UPDATE OF value ON settings \
         WHEN NEW.key = '{sync}' \
         BEGIN UPDATE settings SET value = '{damaged}' WHERE key = NEW.key; END;",
        sync = keys::SYNC_API_KEY,
    ))
    .expect("arm the corrupting trigger");

    let err = rotate_at_rest_rows(&conn)
        .expect_err("a sweep/verification disagreement must refuse the rotation");
    assert!(
        err.to_string().contains("counts disagree"),
        "the refusal names the disagreement, got: {err}"
    );
    assert!(
        err.to_string().contains("NOT retired"),
        "the refusal states the outgoing key stays, got: {err}"
    );
    assert_eq!(
        read_setting(&conn, keys::SYNC_API_KEY),
        sealed,
        "the transaction rolled back: the original ciphertext is restored, \
         not the corrupted rewrite"
    );
    assert_eq!(
        decrypt_sync_api_key(&read_setting(&conn, keys::SYNC_API_KEY)).expect("read back"),
        "race-victim",
        "the restored row still opens, so no credential was lost"
    );
}

/// A keyring that reads and writes but refuses deletes, as a locked OS
/// store would at the last step of a rotation.
struct UnretireableKeyring(InMemoryKeyring);

impl Keyring for UnretireableKeyring {
    fn get_secret(&self, name: &str) -> Result<Option<String>, SecurityError> {
        self.0.get_secret(name)
    }

    fn set_secret(&self, name: &str, value: &str) -> Result<(), SecurityError> {
        self.0.set_secret(name, value)
    }

    fn delete_secret(&self, _name: &str) -> Result<bool, SecurityError> {
        Err(SecurityError::KeyUnavailable(
            "the store is locked".to_string(),
        ))
    }

    fn is_durable(&self) -> bool {
        true
    }
}

/// Retiring the parked key is the LAST step, after the verified sweep has
/// committed. If that delete fails, the error must surface — reporting a
/// completed rotation while both keys remain would hide an in-flight
/// rotation from the operator — and the state left behind must be the safe
/// one: rows already re-encrypted under the new key and readable, the
/// parked key still present, so re-running `--confirm` resumes and retires
/// it instead of starting over.
#[test]
fn a_retire_failure_after_the_verified_sweep_surfaces_and_stays_resumable() {
    let conn = fresh_db();
    // A pre-M3c machine-bound licence row: the sweep MUST migrate it, so a
    // changed row afterwards proves the sweep committed before the retire.
    let machine_id = "machine-fp-retire-test";
    let sealed = encrypt_api_key("retire-victim", machine_id).expect("encrypt the row");
    set_setting(&conn, keys::LICENSE_API_KEY, &sealed);
    set_setting(&conn, keys::MACHINE_ID, machine_id);
    let keyring = UnretireableKeyring(InMemoryKeyring::new());
    keyring
        .set_secret(INSTALL_KEY_PREV_ENTRY, "parked-entry")
        .expect("seed the parked entry");

    let err = finish_confirmed_rotation(
        &conn,
        &keyring,
        InstallKeyRotation {
            new_secret: [7; 32],
            outgoing: Some([9; 32]),
        },
        |_| true,
        |_| true,
    )
    .expect_err("a failed retire must not report a completed rotation");
    assert!(
        format!("{err:#}").contains("retiring the outgoing key"),
        "the error names the retire step, got: {err:#}"
    );
    assert_eq!(
        keyring
            .get_secret(INSTALL_KEY_PREV_ENTRY)
            .expect("read back"),
        Some("parked-entry".to_string()),
        "the parked key is still there to retire on resume"
    );
    let after = read_setting(&conn, keys::LICENSE_API_KEY);
    assert_ne!(
        after, sealed,
        "the verified sweep committed before the retire was attempted"
    );
    assert_eq!(
        decrypt_license_api_key(&after, machine_id).expect("the swept row still opens"),
        "retire-victim",
        "no credential was stranded by the failed retire"
    );
}

/// An interrupted rotation resumes by re-sweeping: rows the first attempt
/// already converted sit under the current key, and the licence arm must
/// SKIP such a row rather than rewrite it (or, worse, refuse it as
/// unmigratable). That skip is what makes resume idempotent for the one
/// all-or-nothing family.
#[test]
fn an_already_current_licence_row_is_skipped_not_rewritten_or_refused() {
    let sealed = encrypt_license_api_key("current-licence-key").expect("encrypt current shape");
    let target = SweepTarget::SettingsValue {
        key: keys::LICENSE_API_KEY.to_string(),
        family: AtRestFamily::LicenseApiKey,
    };
    assert_eq!(
        rewrap_visitor(&target, &sealed, None).expect("a current licence row rewraps cleanly"),
        VisitOutcome::Skip,
        "already under the current key: nothing to write"
    );

    let conn = fresh_db();
    set_setting(&conn, keys::LICENSE_API_KEY, &sealed);
    let outcome = rotate_at_rest_rows(&conn).expect("resume over a current row completes");
    assert_eq!(outcome.swept.license_rows, 1);
    assert_eq!(
        outcome.swept.rewritten, 0,
        "the resumed sweep does not rewrite the converted row"
    );
    assert_eq!(outcome.swept.unreadable, 0);
    assert_eq!(outcome.verified.not_under_current, 0);
    assert_eq!(read_setting(&conn, keys::LICENSE_API_KEY), sealed);
}

/// ADR-88 D3: the sealed LAN TLS private key is a plain whole-row
/// settings family, so the generic sweep rewraps it under the current
/// key — and a plaintext PEM row (sealed from birth, so corruption or
/// a transplant) is counted unreadable, never sealed over.
#[test]
fn the_sweep_rewraps_the_lan_tls_key_and_refuses_a_plaintext_pem() {
    let pem = "-----BEGIN PRIVATE KEY-----\nsynthetic\n-----END PRIVATE KEY-----\n";
    let sealed = encrypt_lan_tls_key(pem).expect("seal the LAN TLS key");

    let conn = fresh_db();
    set_setting(&conn, keys::LOCAL_API_LAN_TLS_KEY, &sealed);
    set_setting(
        &conn,
        keys::LOCAL_API_LAN_TLS_CERT,
        "-----BEGIN CERTIFICATE-----\nsynthetic\n-----END CERTIFICATE-----\n",
    );
    let tally = walk_at_rest_rows(&conn, |target, stored| rewrap_visitor(target, stored, None))
        .expect("the walk runs");
    assert_eq!(
        tally.settings_rows, 1,
        "only the sealed key row is in scope"
    );
    assert_eq!(tally.rewritten, 1);
    assert_eq!(tally.unreadable, 0);
    let after = read_setting(&conn, keys::LOCAL_API_LAN_TLS_KEY);
    assert_eq!(decrypt_lan_tls_key(&after).expect("read back"), pem);
    assert!(opens_under_current_key_only(
        AtRestFamily::LanTlsKey,
        &after
    ));
    assert!(
        read_setting(&conn, keys::LOCAL_API_LAN_TLS_CERT).contains("BEGIN CERTIFICATE"),
        "the public certificate row is never rewritten by a rotation"
    );

    // Plaintext PEM: unreadable, left byte-identical.
    let conn = fresh_db();
    set_setting(&conn, keys::LOCAL_API_LAN_TLS_KEY, pem);
    let tally = walk_at_rest_rows(&conn, |target, stored| rewrap_visitor(target, stored, None))
        .expect("the walk runs");
    assert_eq!(tally.unreadable, 1);
    assert_eq!(tally.rewritten, 0);
    assert_eq!(read_setting(&conn, keys::LOCAL_API_LAN_TLS_KEY), pem);
}
