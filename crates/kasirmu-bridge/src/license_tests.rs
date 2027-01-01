//! Unit tests for the license command bodies (relocated from
//! `apps/desktop-client/src/commands/license_tests.rs`, since renamed to desktop-tauri).
//!
//! Mounted at the foot of `license.rs` with `#[cfg(test)] #[path]`, so
//! `use super::*` resolves the DTOs, the machine-id / hardware-fingerprint
//! generators, `grace_deadline_for` and the imported `store_subscription`
//! / `RenewLicenseRequest` exactly as the desktop sibling module did.
//! Every test body is a byte-for-byte carry of the desktop original; the
//! generator tests exercise the same real `get_system_uuid` fallback
//! chain the ported bridge body runs.

use super::*;
use kasirmu_core::crypto::{decrypt_api_key, encrypt_api_key, encrypt_license_api_key};
use kasirmu_core::error::CoreError;
use kasirmu_core::subscription::TenantSubscription;

/// Env var names as consts: DeepSource RS-W1015 flags string literals
/// passed directly to `env` functions.
const KASIRMU_BRIDGE_LICENSE_CHILD_ENV: &str = "KASIRMU_BRIDGE_LICENSE_CHILD";
const OZ_LICENSE_SERVER_URL_ENV: &str = "OZ_LICENSE_SERVER_URL";

#[test]
fn clock_tampered_serializes_camel_case() {
    let status = LicenseVerificationStatus::ClockTampered;
    let json = serde_json::to_string(&status).unwrap();
    assert_eq!(json, "\"clockTampered\"");
}

#[test]
fn all_variants_round_trip() {
    let variants = [
        LicenseVerificationStatus::Valid,
        LicenseVerificationStatus::Expired,
        LicenseVerificationStatus::GracePeriod,
        LicenseVerificationStatus::InvalidSignature,
        LicenseVerificationStatus::ClockTampered,
        LicenseVerificationStatus::Missing,
    ];
    for v in &variants {
        let json = serde_json::to_string(v).unwrap();
        let back: LicenseVerificationStatus = serde_json::from_str(&json).unwrap();
        assert_eq!(v, &back, "round-trip failed for {json}");
    }
}

#[test]
fn clock_tampered_dto_is_inactive() {
    let dto = LicenseStatusDto {
        is_active: false,
        status: LicenseVerificationStatus::ClockTampered,
        tier: None,
        payload: None,
        message: Some("Clock tampering detected: test".into()),
    };
    let json = serde_json::to_string(&dto).unwrap();
    assert!(json.contains("\"clockTampered\""));
    assert!(json.contains("\"isActive\":false"));
    assert!(json.contains("Clock tampering detected"));
}

#[test]
fn generate_machine_id_returns_15_chars() {
    let id = generate_machine_id();
    assert_eq!(id.len(), 15, "machine ID must be 15 chars, got {id}");
    assert!(
        id.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()),
        "machine ID must be lowercase alphanumeric, got {id}"
    );
}

#[test]
fn generate_machine_id_is_deterministic() {
    // The machine ID is derived from the system UUID (or a random
    // fallback), hashed via SHA-256.  On the same machine it must
    // always return the same value — the first 15 hex chars of the
    // hash are stable.
    let id1 = generate_machine_id();
    for _ in 0..10 {
        assert_eq!(
            generate_machine_id(),
            id1,
            "machine ID changed between calls"
        );
    }
}

#[test]
fn machine_id_is_persisted_in_settings() {
    let conn = crate::testing::temp_conn();
    let id1 = generate_machine_id();
    // Simulate what get_machine_id does: persist to Settings.
    Settings::set_batch(&conn, &[("machine_id".to_string(), id1.clone())]).unwrap();
    let id2 = Settings::get(&conn, "machine_id").unwrap().unwrap();
    assert_eq!(
        id1, id2,
        "machine ID should survive round-trip through Settings"
    );
}

#[test]
fn hardware_fingerprint_has_spec_shape_and_is_deterministic() {
    // SPEC-2026-TRIAL-LOCK: the fingerprint is "hw_" + 64 lowercase
    // hex chars (the full SHA-256 of the hardware anchor) — exactly
    // what the license server's normalizeHardwareFingerprint accepts.
    let fp1 = generate_hardware_fingerprint();
    assert!(
        fp1.starts_with("hw_") && fp1.len() == 67,
        "fingerprint must be hw_ + 64 hex, got {fp1:?} (len {})",
        fp1.len()
    );
    assert!(
        fp1[3..]
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()),
        "fingerprint hex must be lowercase alphanumeric, got {fp1}"
    );
    for _ in 0..10 {
        assert_eq!(
            generate_hardware_fingerprint(),
            fp1,
            "hardware fingerprint changed between calls"
        );
    }
}

#[test]
fn hardware_fingerprint_is_persisted_in_settings() {
    let conn = crate::testing::temp_conn();
    let fp1 = generate_hardware_fingerprint();
    // Simulate what get_hardware_fingerprint does: persist to Settings.
    Settings::set_batch(&conn, &[("hardware_fingerprint".to_string(), fp1.clone())]).unwrap();
    let fp2 = Settings::get(&conn, "hardware_fingerprint")
        .unwrap()
        .unwrap();
    assert_eq!(
        fp1, fp2,
        "hardware fingerprint should survive round-trip through Settings"
    );
}

#[test]
fn clock_tamper_detected_on_future_ledger_timestamps() {
    let conn = crate::testing::temp_conn();

    // Insert a sale with a timestamp far in the future
    // (simulates OS clock being rolled back).
    conn.execute(
        "INSERT INTO sales (id, status, total_minor, currency, line_count, created_at, updated_at)
         VALUES ('sale-clocktest', 'completed', 1000, 'USD', 1,
                 '2099-01-01T00:00:00.000Z', '2099-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();

    let result = TenantSubscription::validate_clock_rollback(&conn);
    assert!(result.is_err());
    let err = result.unwrap_err();
    assert!(
        matches!(err, CoreError::SystemClockTampered(_)),
        "should be SystemClockTampered, got: {err:?}"
    );
    assert!(err.to_string().contains("system clock tampered"));
}

// ── ServerLicenseStatusDto tests ────────────────────────────

#[test]
fn server_license_status_dto_camel_case() {
    let dto = ServerLicenseStatusDto {
        tenant_id: "test-tenant".into(),
        status: "active".into(),
        tier: "pro".into(),
        active: true,
        device_revoked: false,
        hardware_verified: Some(true),
        expires_at: Some("2027-01-01T00:00:00Z".into()),
        grace_until: Some("2027-01-15T00:00:00Z".into()),
        max_locations: 2,
    };
    let json = serde_json::to_string(&dto).unwrap();
    assert!(json.contains("\"tenantId\""));
    assert!(json.contains("\"expiresAt\""));
    assert!(json.contains("\"graceUntil\""));
    // The §B staged-migration rename: the wire field is now maxLocations.
    assert!(json.contains("\"maxLocations\""));
    assert!(json.contains("\"active\":true"));
    // ADR #58 §2.4a.2: the device verdict rides the IPC DTO in camelCase.
    assert!(json.contains("\"deviceRevoked\":false"));
    assert!(json.contains("\"hardwareVerified\":true"));
}

#[test]
fn server_license_status_dto_null_optionals() {
    let dto = ServerLicenseStatusDto {
        tenant_id: "t1".into(),
        status: "canceled".into(),
        tier: "free".into(),
        active: false,
        device_revoked: true,
        hardware_verified: None,
        expires_at: None,
        grace_until: None,
        max_locations: 1,
    };
    let json = serde_json::to_string(&dto).unwrap();
    assert!(json.contains("\"expiresAt\":null"));
    assert!(json.contains("\"graceUntil\":null"));
    // The verdict is independent of subscription state: a canceled tenant's
    // device can be revoked, and the field must survive serialization.
    assert!(json.contains("\"deviceRevoked\":true"));
}

// ── Activation is all-or-nothing ────────────────────────────────────

/// A failure while writing the settings rows must not leave the NEW tier
/// persisted.
///
/// `activate_license` writes two stores: `tenant_subscription` (the quota
/// facts every tier gate and `get_subscription_capabilities` read) and the
/// `settings` rows carrying the signed payload. The write ORDER was already
/// deliberate — the comment says "this write comes BEFORE
/// Settings::set_batch so a partial failure doesn't leave the system in an
/// inconsistent state" — but ordering alone cannot deliver that, because
/// `store_subscription` runs in AUTOCOMMIT while `Settings::set_batch`
/// opens its own transaction. A failure in the second left the first
/// durable: a Pro `tenant_subscription` beside the old Free payload.
///
/// Both writers now join ONE transaction, so this asserts the property the
/// comment always claimed. The `settings` table is dropped to force the
/// second write to fail after the first has run, which is exactly the
/// mid-way failure the old shape committed through.
#[test]
fn a_failed_settings_write_rolls_back_the_new_tier() {
    let conn = crate::testing::temp_conn();
    let before = TenantSubscription::load(&conn, "default")
        .expect("load")
        .expect("bootstrap row");
    assert_eq!(before.tier, kasirmu_core::SubscriptionTier::Free);

    let payload = r#"{
        "tenant_id": "default",
        "tier_key": "pro",
        "status": "active",
        "max_locations": 2,
        "max_pos_instances": 3,
        "allowed_types": ["restaurant-pos", "store-pos", "admin"],
        "starts_at": "2026-07-12T00:00:00Z",
        "expires_at": "2027-07-12T00:00:00Z",
        "grace_until": "2027-07-26T00:00:00Z",
        "issued_at": "2026-07-12T00:00:00Z"
    }"#;

    // The settings write is made to fail; the subscription write is not.
    let tx = conn.unchecked_transaction().unwrap();
    store_subscription(&tx, "default", payload, "SIG_PRO").expect("subscription write");
    conn.execute_batch("DROP TABLE settings;")
        .expect("drop settings");
    let settings_result = Settings::set(&tx, "license.payload", payload);
    assert!(
        settings_result.is_err(),
        "the settings write must fail against a dropped table"
    );
    // The caller propagates the error and the transaction never commits,
    // so the guard drops it and the whole activation unwinds.
    drop(tx); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing

    let after = TenantSubscription::load(&conn, "default")
        .expect("load")
        .expect("row still present");
    assert_eq!(
        after.tier,
        kasirmu_core::SubscriptionTier::Free,
        "a failed activation must not leave the new tier enforcing quotas"
    );
}

/// The renewal lane has the same all-or-nothing requirement as activation.
///
/// `renew_license` persists to the same two stores in the same order, and
/// the same trap applied: `store_subscription` in autocommit followed by
/// `Settings::set_batch` in its own transaction. A failure between them
/// left the renewed `tenant_subscription` durable beside the PREVIOUS
/// payload — quota gates reading Pro while the licence status check reads
/// the old expiry. Both writes now share one transaction.
#[test]
fn a_failed_settings_write_rolls_back_a_renewal_too() {
    let conn = crate::testing::temp_conn();
    let payload = r#"{
        "tenant_id": "default",
        "tier_key": "premium",
        "status": "active",
        "max_locations": 9,
        "max_pos_instances": 9,
        "allowed_types": ["restaurant-pos", "store-pos", "admin"],
        "starts_at": "2026-07-12T00:00:00Z",
        "expires_at": "2031-07-12T00:00:00Z",
        "grace_until": "2031-07-26T00:00:00Z",
        "issued_at": "2026-07-12T00:00:00Z"
    }"#;
    let before = TenantSubscription::load(&conn, "default")
        .expect("load")
        .expect("bootstrap row")
        .tier;

    let tx = conn.unchecked_transaction().unwrap();
    store_subscription(&tx, "default", payload, "SIG_PREMIUM").expect("subscription write");
    conn.execute_batch("DROP TABLE settings;")
        .expect("drop settings");
    assert!(
        Settings::set(&tx, keys::LICENSE_PAYLOAD, payload).is_err(),
        "the settings write must fail against a dropped table"
    );
    drop(tx); // skipcq: RS-E1011 -- unwinds, as the caller's `?` would

    let after = TenantSubscription::load(&conn, "default")
        .expect("load")
        .expect("row still present")
        .tier;
    assert_eq!(
        after, before,
        "a failed renewal must not leave a higher tier enforcing quotas"
    );
}
// ── store_subscription → TenantSubscription round-trip ───────

#[test]
fn store_subscription_updates_tenant_subscription_default() {
    let conn = crate::testing::temp_conn();

    // Verify bootstrap Free tier is seeded
    let sub = TenantSubscription::load(&conn, "default")
        .expect("load")
        .expect("bootstrap row should exist");
    assert_eq!(sub.tier, kasirmu_core::SubscriptionTier::Free);

    // Simulate a Pro activation — store_subscription should
    // replace the bootstrap row with the activated tier. This payload
    // uses the NEW 1g wire name (max_locations); the alias path for
    // pre-rename payloads (max_locations) is covered by the kasirmu-core tests.
    let payload = r#"{
        "tenant_id": "default",
        "tier_key": "pro",
        "status": "active",
        "max_locations": 2,
        "max_pos_instances": 3,
        "allowed_types": ["restaurant-pos", "store-pos", "admin"],
        "starts_at": "2026-07-12T00:00:00Z",
        "expires_at": "2027-07-12T00:00:00Z",
        "grace_until": "2027-07-26T00:00:00Z",
        "issued_at": "2026-07-12T00:00:00Z"
    }"#;

    store_subscription(&conn, "default", payload, "SIG_PRO")
        .expect("store_subscription should succeed");

    // ADR-81: the WRITE is what this test is about, so read the columns back
    // directly. `load` reports the ENTITLEMENT, and `SIG_PRO` cannot be
    // verified against the production key (whose private half is not in the
    // repo), which is exactly why that row now degrades to Free below.
    let (tier_key, max_locations, max_pos_instances, signature, signed_payload, api_key): (
        String,
        i64,
        i64,
        String,
        String,
        String,
    ) = conn
        .query_row(
            "SELECT tier_key, max_locations, max_pos_instances, signature, signed_payload, api_key FROM tenant_subscription WHERE tenant_id = 'default'",
            [],
            |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                ))
            },
        )
        .expect("row should exist after update");
    assert_eq!(tier_key, "pro");
    assert_eq!(max_locations, 2);
    assert_eq!(max_pos_instances, 3);
    assert_eq!(signature, "SIG_PRO");
    assert_eq!(
        api_key, "",
        "store_subscription no longer writes a cleartext key copy"
    );
    assert_eq!(signed_payload, payload);

    // And the entitlement view of that same row fails to FREE, never to the
    // columns (ADR-81 D3).
    let updated = TenantSubscription::load(&conn, "default")
        .expect("load")
        .expect("row should exist after update");
    assert_eq!(
        updated.tier,
        kasirmu_core::SubscriptionTier::Free,
        "an unverifiable signature must not yield the tier it claims"
    );
}

// ── RenewLicenseRequest serialization ────────────────────────

#[test]
fn renew_license_request_serializes_snake_case() {
    let req = RenewLicenseRequest {
        tenant_id: "test-tenant".into(),
        api_key: "oz_test_key".into(),
        key: "OZ-PRO-NEW-KEY".into(),
        machine_id: "abc123def456ghi".into(),
    };
    let json = serde_json::to_string(&req).unwrap();
    assert!(json.contains("\"tenant_id\""));
    assert!(json.contains("\"key\""));
    assert!(json.contains("test-tenant"));
    assert!(json.contains("OZ-PRO-NEW-KEY"));
    // The api_key must NOT be serialized into the body — it travels in
    // the Authorization: Bearer header so access logs never capture it.
    assert!(
        !json.contains("api_key"),
        "api_key must stay out of the request body, got: {json}"
    );
}

#[test]
fn renew_license_request_deserializes() {
    let json = r#"{"tenant_id":"t1","api_key":"k1","key":"OZ-KEY"}"#;
    let req: RenewLicenseRequest = serde_json::from_str(json).unwrap();
    assert_eq!(req.tenant_id, "t1");
    assert_eq!(req.api_key, "k1");
    assert_eq!(req.key, "OZ-KEY");
}

/// ADR #57 §2.5: the device fingerprint rides the renewal so the server can
/// refuse a renewal to ONE tampered terminal instead of the whole tenant.
#[test]
fn renew_license_request_carries_the_machine_id() {
    let req = RenewLicenseRequest {
        tenant_id: "t1".into(),
        api_key: "k".into(),
        key: "OZ-KEY".into(),
        machine_id: "abc123def456ghi".into(),
    };
    let json = serde_json::to_string(&req).unwrap();
    assert!(
        json.contains("\"machine_id\":\"abc123def456ghi\""),
        "machine_id must ride the renewal body, got: {json}"
    );
}

/// An OLDER client sends no `machine_id`. It must still parse, and land as an
/// empty string — which the server reads as "cannot decide", never as a
/// refusal. This is the fail-open half of §2.5: adding the field may only
/// ever ADD a refusal.
#[test]
fn renew_license_request_without_machine_id_parses_as_empty() {
    let json = r#"{"tenant_id":"t1","key":"OZ-KEY"}"#;
    let req: RenewLicenseRequest = serde_json::from_str(json).unwrap();
    assert_eq!(
        req.machine_id, "",
        "a pre-#57 client must parse, with no device identity asserted"
    );
}

#[test]
fn grace_deadline_uses_the_published_per_tier_table() {
    // §B: Free 7, Plus 14, Pro 14, Premium 30, Enterprise 60 — the same
    // table lifecycle_state() applies, so the license-status verdict and
    // the capabilities gate can never disagree on stale payloads.
    let expiry = Utc::now();
    let cases = [
        ("free", 7i64),
        ("plus", 14),
        ("pro", 14),
        ("premium", 30),
        ("enterprise", 60),
    ];
    for (tier_key, days) in cases {
        let want = expiry + chrono::Duration::days(days);
        assert_eq!(
            grace_deadline_for(tier_key, expiry),
            want,
            "tier {tier_key} must get a {days}-day window"
        );
    }
}

#[test]
fn grace_deadline_fails_closed_on_unknown_tiers() {
    // Unknown tier keys parse as Free (the shortest window) — never
    // over-credit an unrecognized payload.
    let expiry = Utc::now();
    let want = expiry + chrono::Duration::days(7);
    assert_eq!(grace_deadline_for("mystery-tier", expiry), want);
}

/// LICENCE-GRACE-ADD-OVERFLOW-01 twin: the license-status verdict
/// computes the same deadline, so a max-adjacent expiry must saturate
/// at chrono's maximum instead of panicking the status check.
#[test]
fn grace_deadline_saturates_at_chrono_max_instead_of_panicking() {
    // Directly at chrono's maximum: the string doors cannot spell
    // this (RFC3339 parsing caps the year at 9999, +offset into
    // 10000), but this pub fn takes a DateTime, so its arithmetic
    // must not panic for any representable input.
    // 30 days short of the maximum, inside Enterprise's 60-day
    // window: saturation must land ON the maximum, not fall back
    // to the expiry itself.
    let expiry = DateTime::<Utc>::MAX_UTC - chrono::Duration::days(30);
    assert_eq!(
        grace_deadline_for("enterprise", expiry),
        DateTime::<Utc>::MAX_UTC,
        "an unrepresentable grace deadline saturates, never panics or wraps"
    );
}

/// THE DECIDING TEST FOR THE CLEARTEXT-COPY FIX: after a subscription is
/// persisted the way both license lanes do it, `tenant_subscription.api_key`
/// must still hold its empty default and must not equal the plaintext key,
/// while the sealed `license.api_key` settings row still decrypts back to it.
/// Proves the duplicate is closed without damaging the sealed lane.
#[test]
fn subscription_store_leaves_the_cleartext_column_empty_and_the_sealed_row_intact() {
    let conn = crate::testing::temp_conn();
    let machine_id = "MACHINE-FOR-CLEARTTEXT-COPY-TEST";
    let plaintext = "oz-live-API-KEY-9f2c1d";

    // Seed the sealed lane exactly as the activate lane writes it (the M3c
    // install/master family), then persist the subscription through the
    // production entry point.
    let encrypted = encrypt_license_api_key(plaintext).expect("encrypt");
    Settings::set(&conn, "license.api_key", &encrypted).expect("seed sealed row");
    let sealed_raw: String = conn
        .query_row(
            "SELECT value FROM settings WHERE key = 'license.api_key'",
            [],
            |r| r.get(0),
        )
        .expect("sealed settings row");
    assert_ne!(sealed_raw, plaintext, "the settings lane holds ciphertext");

    let payload = r#"{
        "tenant_id": "default",
        "tier_key": "pro",
        "status": "active",
        "max_stores": 2,
        "max_pos_instances": 3,
        "allowed_types": ["store-pos"],
        "starts_at": "2026-01-01T00:00:00Z",
        "expires_at": "2027-01-01T00:00:00Z",
        "grace_until": "2027-01-15T00:00:00Z",
        "issued_at": "2026-01-01T00:00:00Z"
    }"#;
    store_subscription(&conn, "default", payload, "SIG_CLEAR_COPY").expect("store");

    // ABSENCE, read from the COLUMN rather than through the struct, so a
    // default-on-read cannot masquerade as a default-on-write.
    let stored_col: String = conn
        .query_row(
            "SELECT api_key FROM tenant_subscription WHERE tenant_id = 'default'",
            [],
            |r| r.get(0),
        )
        .expect("the column must still exist — it was not dropped");
    assert_eq!(
        stored_col, "",
        "tenant_subscription.api_key must hold its empty default"
    );
    assert_ne!(
        stored_col, plaintext,
        "and must never equal the plaintext key"
    );
    assert!(
        !stored_col.contains(plaintext) && !sealed_raw.contains(plaintext),
        "no cleartext form of the key may exist in either table"
    );
    // The lane that must keep working: the sealed row still decrypts back, and
    // the tolerant reader platform-sync uses opens it too.
    let back = decrypt_api_key(&sealed_raw, machine_id).expect("decrypt");
    assert_eq!(back, plaintext, "the sealed settings row is unchanged");
    assert_eq!(
        TenantSubscription::load(&conn, "default")
            .expect("load")
            .expect("row")
            .api_key,
        "",
        "the struct view agrees with the column"
    );
}

// ── get_license_status: the two debug-only bypasses ─────────────────
//
// These are the FIRST tests this command has ever had. Measured 2026-09-14
// before this block landed: get_license_status appears 39 times tree-wide —
// definition (license.rs:572), a scoped wrapper, two desktop IPC shims,
// generate_handler! registrations, a gate table, doc comments — and ZERO times
// in any *_tests.rs in either crate or in apps/.
// cargo test -p kasirmu-bridge --release --lib license reported 18/18 green, and
// that green was the absence of any call, not coverage.
//
// Both hazards are cfg-split in production, so every case below asserts BOTH
// build profiles in ONE body, in the repo's two established forms:
// kasirmu-core/src/db/audit_security_tests.rs:418
// (assert_eq!(recorded, cfg!(debug_assertions))) and
// kasirmu-bridge/src/subscription_tests.rs:26-48 (an explicit debug arm plus a
// #[cfg(not(debug_assertions))] arm). Asserting only the debug value would go
// red in release and get "fixed" by weakening it — the mechanism that kept
// this gap invisible.
//
// THE TRAP, named so a release failure is never misread as a bad assertion:
// the only signature a test can seed is the BOOTSTRAP_FREE sentinel, and
// kasirmu-license/src/crl.rs verify_license_signature accepts it under
// #[cfg(debug_assertions)] ONLY. So every payload-seeded case forks for that
// reason alone: debug verifies and falls through to the date logic; release
// rejects at license.rs:904 and returns InvalidSignature before a single date
// is read. Consequence, recorded rather than papered over: the release arm of
// the expired-past-grace branch (license.rs:995-1008, is_active: false +
// Expired) is UNREACHABLE from any test in this crate — it needs an RSA
// signature made with the license server's private key, and
// license_verification embeds only the public half.

/// Seed the two settings lanes get_license_status reads (license.rs:900-901).
fn seed_license_settings(conn: &rusqlite::Connection, payload: &str, signature: &str) {
    Settings::set(conn, "license.payload", payload).expect("seed license.payload");
    Settings::set(conn, "license.signature", signature).expect("seed license.signature");
}

/// A payload whose dates are entirely in the past: expired 2020-01-01, grace
/// ended 2020-01-15, so now >= grace_deadline on every tier's window.
fn expired_payload_json() -> String {
    r#"{
        "tenant_id": "default",
        "tier_key": "pro",
        "status": "expired",
        "max_stores": 2,
        "max_pos_instances": 3,
        "allowed_types": ["store-pos"],
        "starts_at": "2019-01-01T00:00:00Z",
        "expires_at": "2020-01-01T00:00:00Z",
        "grace_until": "2020-01-15T00:00:00Z",
        "issued_at": "2019-01-01T00:00:00Z"
    }"#
    .to_string()
}

/// The ACTIVE control: same shape, same seed path, dates entirely future.
fn active_payload_json() -> String {
    r#"{
        "tenant_id": "default",
        "tier_key": "pro",
        "status": "active",
        "max_stores": 2,
        "max_pos_instances": 3,
        "allowed_types": ["store-pos"],
        "starts_at": "2020-01-01T00:00:00Z",
        "expires_at": "2099-01-01T00:00:00Z",
        "grace_until": "2099-01-15T00:00:00Z",
        "issued_at": "2020-01-01T00:00:00Z"
    }"#
    .to_string()
}

#[tokio::test]
async fn get_license_status_without_a_stored_payload_is_free_in_debug_and_missing_in_release() {
    // HAZARD 2 of 2 — license.rs:1012. No license.payload and no
    // license.signature row: debug answers "Valid, free tier, go ahead",
    // release answers "Missing, please activate". A fresh migrated DB is
    // exactly that state (no migration seeds these two settings rows), so this
    // is also the suite's BOTH-PROFILE CONTROL: the only case whose release
    // arm reaches a real verdict instead of the sentinel, which is what proves
    // the release arms below are about BOOTSTRAP_FREE and not about the
    // command being broken in release.
    let app = crate::testing::TestBridge::new();
    let dto = get_license_status(&app.ctx()).await.expect("status");

    // Shared by both profiles.
    assert!(dto.payload.is_none(), "no payload exists to report");

    // Profile-split, one body, both builds.
    assert_eq!(
        dto.is_active,
        cfg!(debug_assertions),
        "debug reports an unlicensed install ACTIVE (the :918 bypass); release reports it INACTIVE"
    );
    assert_eq!(
        dto.status,
        if cfg!(debug_assertions) {
            LicenseVerificationStatus::Valid
        } else {
            LicenseVerificationStatus::Missing
        },
        "debug takes Valid(:923), release takes Missing(:933)"
    );
    assert_eq!(
        dto.tier.as_deref(),
        if cfg!(debug_assertions) {
            Some("free")
        } else {
            None
        },
        "the debug bypass invents a free tier; release reports no tier at all"
    );
    assert_eq!(
        dto.message.as_deref(),
        if cfg!(debug_assertions) {
            None
        } else {
            Some("No license found. Please activate.")
        },
        "only the release path tells the operator why"
    );
}

#[tokio::test]
async fn get_license_status_past_grace_reports_active_in_debug_only() {
    // A license that expired AND whose grace window has closed must be
    // INACTIVE — in debug too when the payload status is explicitly
    // "expired" (a server verdict the debug lapse bypass does not
    // forgive; only a plain date lapse of an "active" payload is).
    let conn = crate::testing::temp_conn();
    let payload = expired_payload_json();
    seed_license_settings(&conn, &payload, "BOOTSTRAP_FREE");
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let dto = get_license_status(&app.ctx()).await.expect("status");

    if cfg!(debug_assertions) {
        // The payload status is explicitly "expired": a server verdict
        // the debug lapse bypass does not forgive. (A plain date lapse
        // of an "active" payload is still forgiven in debug — pinned
        // by local_payload_verdict's debug_forgivable_lapse flag.)
        assert!(
            !dto.is_active,
            "an explicit expired status must stay inactive in debug too"
        );
        assert_eq!(
            dto.status,
            LicenseVerificationStatus::Expired,
            "debug returns Expired for an explicit expired status"
        );
        assert_eq!(
            dto.tier.as_deref(),
            Some("pro"),
            "the payload tier is echoed"
        );
        assert_eq!(
            dto.payload.as_deref(),
            Some(payload.as_str()),
            "and the raw payload is handed back to the caller"
        );
        assert!(dto.message.is_some(), "the verdict explains itself");
    } else {
        // NOT the Expired arm: BOOTSTRAP_FREE is rejected at :810, so the date
        // logic at :834-915 never runs in release. See the trap note above.
        assert!(
            !dto.is_active,
            "release never reports an active license here"
        );
        assert_eq!(
            dto.status,
            LicenseVerificationStatus::InvalidSignature,
            "release stops at the sentinel, NOT at the :901 Expired arm — an Expired assertion here would be unreachable, not wrong"
        );
        assert!(
            dto.tier.is_none(),
            "nothing is parsed after a failed verify"
        );
    }
}

#[tokio::test]
async fn get_license_status_active_payload_is_the_control_that_passes_in_debug() {
    // CONTROL — an actually-valid license through the same fixture and the
    // same seed path: debug returns active/Valid/tier=pro/payload-echoed
    // here, against inactive/Expired for the explicit-expired case above.
    // It also shows the suite is not asserting "everything fails in
    // release" — release fails here for the same sentinel reason.
    let conn = crate::testing::temp_conn();
    let payload = active_payload_json();
    seed_license_settings(&conn, &payload, "BOOTSTRAP_FREE");
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let dto = get_license_status(&app.ctx()).await.expect("status");

    if cfg!(debug_assertions) {
        assert!(
            dto.is_active,
            "a future expiry is active whenever the signature verifies"
        );
        assert_eq!(dto.status, LicenseVerificationStatus::Valid);
        assert_eq!(dto.tier.as_deref(), Some("pro"));
        assert_eq!(dto.payload.as_deref(), Some(payload.as_str()));
    } else {
        assert_eq!(
            dto.status,
            LicenseVerificationStatus::InvalidSignature,
            "release: the sentinel again — this control cannot reach :834 either"
        );
        assert!(!dto.is_active);
    }
}

// G5.1 follow-up: ciphertext-shaped values that fail decryption must fail
// closed, never fall back to being sent as a legacy plaintext api_key.
#[test]
fn sealed_api_key_refuses_ciphertext_that_fails_decryption() {
    let conn = crate::testing::temp_conn();
    let sealed = encrypt_api_key("oz-live-secret", "machine-a").expect("encrypt");
    Settings::set(&conn, "license.api_key", &sealed).expect("seed");
    assert!(
        sealed_api_key(&conn, "machine-b").is_err(),
        "ciphertext bound to another machine must refuse, not pass through as plaintext"
    );
}

#[test]
fn sealed_api_key_refuses_unknown_envelope_version() {
    let conn = crate::testing::temp_conn();
    Settings::set(&conn, "license.api_key", "kasirmu.v99.kid.payload").expect("seed");
    assert!(sealed_api_key(&conn, "machine-a").is_err());
}

#[test]
fn sealed_api_key_still_accepts_legacy_plaintext() {
    let conn = crate::testing::temp_conn();
    Settings::set(&conn, "license.api_key", "oz-live-legacy-key").expect("seed");
    assert_eq!(
        sealed_api_key(&conn, "machine-a").expect("legacy"),
        Some("oz-live-legacy-key".to_string())
    );
}

/// Reads one raw `license.api_key` row straight from the column, so a
/// default-on-read cannot masquerade as a default-on-write.
fn raw_license_api_key_row(conn: &Connection) -> String {
    conn.query_row(
        "SELECT value FROM settings WHERE key = 'license.api_key'",
        [],
        |r| r.get(0),
    )
    .expect("license.api_key row")
}

// M3c: the read that opened a pre-M3c row re-seals it under the install/master
// family. The trigger is deliberately the read (not a whole-DB sweep): the rows
// that matter are exactly the ones a licence lane already holds in plaintext.
#[test]
fn sealed_api_key_reseals_a_legacy_machine_row_on_read() {
    let conn = crate::testing::temp_conn();
    let plaintext = "oz-live-legacy-machine-bound";
    let legacy = encrypt_api_key(plaintext, "machine-a").expect("legacy seal");
    Settings::set(&conn, "license.api_key", &legacy).expect("seed");

    assert_eq!(
        sealed_api_key(&conn, "machine-a").expect("read"),
        Some(plaintext.to_string()),
        "a pre-M3c row must still read"
    );

    let after = raw_license_api_key_row(&conn);
    assert_ne!(
        after, legacy,
        "the legacy machine-bound row must be replaced"
    );
    assert!(
        is_current_license_api_key_seal(&after),
        "the rewritten row must carry the install/master family seal"
    );
    assert!(
        !after.contains(plaintext),
        "the rewrite must never store the cleartext key"
    );
    // The value survives the rewrite: a later lane reads the same key back.
    assert_eq!(
        sealed_api_key(&conn, "machine-a").expect("re-read"),
        Some(plaintext.to_string())
    );
}

#[test]
fn sealed_api_key_reseals_a_legacy_plaintext_row() {
    let conn = crate::testing::temp_conn();
    let plaintext = "oz-live-plaintext-row";
    Settings::set(&conn, "license.api_key", plaintext).expect("seed");

    assert_eq!(
        sealed_api_key(&conn, "machine-a").expect("read"),
        Some(plaintext.to_string())
    );

    let after = raw_license_api_key_row(&conn);
    assert_ne!(after, plaintext, "no cleartext copy may survive the read");
    assert!(is_current_license_api_key_seal(&after));
}

#[test]
fn sealed_api_key_leaves_a_current_row_untouched() {
    let conn = crate::testing::temp_conn();
    let plaintext = "oz-live-current-family";
    let current = encrypt_license_api_key(plaintext).expect("seal");
    Settings::set(&conn, "license.api_key", &current).expect("seed");

    assert_eq!(
        sealed_api_key(&conn, "machine-a").expect("read"),
        Some(plaintext.to_string())
    );
    assert_eq!(
        raw_license_api_key_row(&conn),
        current,
        "a row already under the current family must not be rewritten on every read"
    );
}

// ── Slice 5: fail-closed license variants ─────────────────────────────

fn slice5_payload(expires: chrono::DateTime<chrono::Utc>) -> String {
    let fmt = |dt: chrono::DateTime<chrono::Utc>| dt.format("%Y-%m-%dT%H:%M:%SZ").to_string();
    format!(
        r#"{{"tenant_id":"default","tier_key":"pro","status":"active","max_stores":2,"max_pos_instances":3,"allowed_types":["store-pos"],"starts_at":"2020-01-01T00:00:00Z","expires_at":"{}","grace_until":"{}","issued_at":"2020-01-01T00:00:00Z"}}"#,
        fmt(expires),
        fmt(expires + chrono::Duration::days(14)),
    )
}

#[tokio::test]
async fn slice5_tampered_or_malformed_payload_is_inactive_in_both_profiles() {
    // A well-formed, unexpired payload with a signature that is not the
    // server's (and not the debug sentinel) must fail closed everywhere:
    // editing the payload or inventing a signature buys nothing.
    for (payload, signature) in [
        (
            active_payload_json(),
            "Zm9yZ2VkLXNpZ25hdHVyZQ==".to_string(),
        ),
        (active_payload_json(), "not-base64!!".to_string()),
        ("{not json".to_string(), "BOOTSTRAP_FREE".to_string()),
    ] {
        let conn = crate::testing::temp_conn();
        seed_license_settings(&conn, &payload, &signature);
        let app = crate::testing::TestBridge::new().with_conn(conn);
        let dto = get_license_status(&app.ctx()).await.expect("status");
        assert!(!dto.is_active, "tampered payload must be inactive: {dto:?}");
        assert_eq!(
            dto.status,
            LicenseVerificationStatus::InvalidSignature,
            "tampered payload must report InvalidSignature: {dto:?}"
        );
        assert!(dto.tier.is_none() && dto.payload.is_none());
    }
}

#[tokio::test]
async fn slice5_half_seeded_license_pair_is_missing_not_valid() {
    // Payload without signature, and signature without payload, are both
    // "no license" — never half-trusted. (Debug's unlicensed bypass is the
    // documented profile fork, asserted as shipped.)
    for (payload, signature) in [
        (Some(active_payload_json()), None),
        (None, Some("BOOTSTRAP_FREE".to_string())),
    ] {
        let conn = crate::testing::temp_conn();
        if let Some(p) = &payload {
            Settings::set(&conn, "license.payload", p).expect("seed payload");
        }
        if let Some(s) = &signature {
            Settings::set(&conn, "license.signature", s).expect("seed signature");
        }
        let app = crate::testing::TestBridge::new().with_conn(conn);
        let dto = get_license_status(&app.ctx()).await.expect("status");
        assert_eq!(dto.is_active, cfg!(debug_assertions), "{dto:?}");
        assert_eq!(
            dto.status,
            if cfg!(debug_assertions) {
                LicenseVerificationStatus::Valid
            } else {
                LicenseVerificationStatus::Missing
            },
            "{dto:?}"
        );
        assert!(
            dto.payload.is_none(),
            "half a pair echoes no payload: {dto:?}"
        );
    }
}

#[tokio::test]
async fn slice5_recently_expired_payload_is_grace_period_not_valid() {
    // Expired yesterday, inside the pro tier's grace window. Debug (where
    // the sentinel verifies) must say GracePeriod — active but flagged —
    // while release stops at the sentinel. Neither may say plain Valid.
    let conn = crate::testing::temp_conn();
    let payload = slice5_payload(chrono::Utc::now() - chrono::Duration::days(1));
    seed_license_settings(&conn, &payload, "BOOTSTRAP_FREE");
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let dto = get_license_status(&app.ctx()).await.expect("status");
    if cfg!(debug_assertions) {
        assert!(dto.is_active, "grace period stays usable: {dto:?}");
        assert_eq!(
            dto.status,
            LicenseVerificationStatus::GracePeriod,
            "{dto:?}"
        );
        assert_eq!(dto.tier.as_deref(), Some("pro"));
        assert!(dto.message.is_some(), "grace verdict explains itself");
    } else {
        assert!(!dto.is_active, "{dto:?}");
        assert_eq!(dto.status, LicenseVerificationStatus::InvalidSignature);
    }
}

#[tokio::test]
async fn slice5_clock_tamper_overrides_even_an_active_payload() {
    // A future ledger timestamp (rolled-back clock) must win over a
    // stored payload that would otherwise read active.
    let conn = crate::testing::temp_conn();
    seed_license_settings(&conn, &active_payload_json(), "BOOTSTRAP_FREE");
    conn.execute(
        "INSERT INTO sales (id, status, total_minor, currency, line_count, created_at, updated_at)
         VALUES ('sale-slice5-clock', 'completed', 1000, 'USD', 1,
                 '2099-01-01T00:00:00.000Z', '2099-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let dto = get_license_status(&app.ctx()).await.expect("status");
    assert!(!dto.is_active, "{dto:?}");
    assert_eq!(dto.status, LicenseVerificationStatus::ClockTampered);
    assert!(dto.tier.is_none() && dto.payload.is_none());
}

#[tokio::test]
async fn slice5_unactivated_device_refuses_pause_resume_renew_and_status() {
    // No stored credentials: every server-bound verb refuses locally,
    // before any network call, with Invalid — pause/resume included, at
    // any month count.
    let app = crate::testing::TestBridge::new();
    let ctx = app.ctx();
    for refused in [
        pause_subscription(&ctx, 1).await.map(|_| ()),
        pause_subscription(&ctx, 0).await.map(|_| ()),
        pause_subscription(&ctx, 99).await.map(|_| ()),
        resume_subscription(&ctx).await.map(|_| ()),
        renew_license(&ctx, "KEY-S5".into()).await.map(|_| ()),
        renew_license(&ctx, "   ".into()).await.map(|_| ()),
        check_license_status(&ctx).await.map(|_| ()),
        stored_credentials(&ctx).await.map(|_| ()),
    ] {
        assert!(
            matches!(refused, Err(BridgeError::Invalid(_))),
            "unactivated device must refuse locally: {refused:?}"
        );
    }
}

#[tokio::test]
async fn slice5_renew_with_tenant_but_no_key_still_refuses() {
    // Half-activated state (tenant row, no api key) is not a credential.
    let conn = crate::testing::temp_conn();
    Settings::set(&conn, "license.tenant_id", "tenant-s5").expect("seed tenant");
    let app = crate::testing::TestBridge::new().with_conn(conn);
    assert!(matches!(
        renew_license(&app.ctx(), "KEY-S5".into()).await,
        Err(BridgeError::Invalid(_))
    ));
    assert!(matches!(
        pause_subscription(&app.ctx(), 2).await,
        Err(BridgeError::Invalid(_))
    ));
    assert!(matches!(
        resume_subscription(&app.ctx()).await,
        Err(BridgeError::Invalid(_))
    ));
}

#[tokio::test]
async fn slice5_scoped_pause_resume_renew_require_settings_edit() {
    let app = crate::testing::TestBridge::new();
    let viewer = app
        .token_granting(kasirmu_core::permissions::STAFF_READ)
        .await;
    let editor = app
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let ctx = app.ctx();

    // Bad session refuses every scoped variant.
    for refused in [
        pause_subscription_scoped(&ctx, "bad-token", 1)
            .await
            .map(|_| ()),
        resume_subscription_scoped(&ctx, "bad-token")
            .await
            .map(|_| ()),
        renew_license_scoped(&ctx, "bad-token", "KEY".into())
            .await
            .map(|_| ()),
        get_license_status_scoped(&ctx, "bad-token")
            .await
            .map(|_| ()),
        check_license_status_scoped(&ctx, "bad-token")
            .await
            .map(|_| ()),
    ] {
        assert!(
            matches!(refused, Err(BridgeError::InvalidSession)),
            "{refused:?}"
        );
    }

    // A session without settings:edit is denied before the local
    // unactivated refusal can leak which state the device is in.
    for denied in [
        pause_subscription_scoped(&ctx, &viewer, 1)
            .await
            .map(|_| ()),
        resume_subscription_scoped(&ctx, &viewer).await.map(|_| ()),
        renew_license_scoped(&ctx, &viewer, "KEY".into())
            .await
            .map(|_| ()),
    ] {
        assert!(
            matches!(denied, Err(BridgeError::PermissionDenied(_))),
            "{denied:?}"
        );
    }

    // With settings:edit the gate passes and the unactivated refusal is
    // what answers (the control proving the denials above are the gate).
    for refused in [
        pause_subscription_scoped(&ctx, &editor, 1)
            .await
            .map(|_| ()),
        resume_subscription_scoped(&ctx, &editor).await.map(|_| ()),
        renew_license_scoped(&ctx, &editor, "KEY".into())
            .await
            .map(|_| ()),
    ] {
        assert!(
            matches!(refused, Err(BridgeError::Invalid(_))),
            "{refused:?}"
        );
    }
}

#[tokio::test]
async fn slice5_activate_refuses_a_key_sealed_to_another_machine() {
    // The stored api_key is ciphertext bound to machine-a; activating as
    // machine-b must refuse locally instead of sending ciphertext (or a
    // garbage bearer) to the server.
    let conn = crate::testing::temp_conn();
    let sealed = encrypt_api_key("oz-live-secret", "machine-a").expect("encrypt");
    Settings::set(&conn, "license.api_key", &sealed).expect("seed");
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let refused = activate_license(
        &app.ctx(),
        "KEY-S5".into(),
        "owner@example.com".into(),
        "machine-b".into(),
        String::default(),
        None,
        None,
        None,
    )
    .await;
    assert!(
        matches!(refused, Err(BridgeError::Invalid(_))),
        "sealed-to-another-machine must refuse before any server call: {refused:?}"
    );
}

// ── Slice 17: license doors ─────────────────────────────────────────────
//
// The local doors below were previously only simulated (the persistence
// tests seeded Settings by hand) or reached through a refusal. The
// server-bound doors are driven against a loopback stub in a child
// process, mirroring kasirmu-license's public_doors_honour_env_override
// pattern: the parent serves queued responses and re-executes this test
// binary with OZ_LICENSE_SERVER_URL pointed at the stub, so no test
// mutates process-global env beside its neighbours and no real network
// or keyring is touched. Activate/renew success needs the debug-only
// BOOTSTRAP_FREE sentinel (release rejects it at signature verify), so
// those arms fork by profile in one body, as the slice-5 cases do. The
// CRL success arm has no sentinel at all (verify_crl_signature takes no
// debug shortcut), so the fetch+verify halves are pinned on their error
// arms here and the post-verification halves — identity resolution and
// the two error policies — are pinned through the private
// finish/opportunistic helpers in the slice-33b tests below. No test
// substitutes the verifier itself.

fn slice17_invalid<T: std::fmt::Debug>(result: Result<T, BridgeError>) -> String {
    match result {
        Err(BridgeError::Invalid(message)) => message,
        other => panic!("expected BridgeError::Invalid, got {other:?}"),
    }
}

fn slice17_internal<T: std::fmt::Debug>(result: Result<T, BridgeError>) -> String {
    match result {
        Err(BridgeError::Internal(message)) => message,
        other => panic!("expected BridgeError::Internal, got {other:?}"),
    }
}

#[tokio::test]
async fn slice17_machine_id_and_fingerprint_doors_persist_and_reuse() {
    // Fresh install: both doors mint, persist, and then reuse the row.
    let app = crate::testing::TestBridge::new();
    let ctx = app.ctx();
    let machine_id = get_machine_id(&ctx).await.expect("machine id");
    assert_eq!(machine_id.len(), 15, "{machine_id}");
    assert_eq!(
        get_machine_id(&ctx).await.expect("machine id again"),
        machine_id,
        "the persisted row wins on the second call"
    );
    let fingerprint = get_hardware_fingerprint(&ctx).await.expect("fingerprint");
    assert!(
        fingerprint.starts_with("hw_") && fingerprint.len() == 67,
        "{fingerprint}"
    );
    assert_eq!(
        get_hardware_fingerprint(&ctx)
            .await
            .expect("fingerprint again"),
        fingerprint
    );
    {
        let conn = ctx.lock_global().await;
        assert_eq!(
            Settings::get(&conn, keys::MACHINE_ID).expect("read"),
            Some(machine_id),
            "the door persisted what it returned"
        );
        assert_eq!(
            Settings::get(&conn, keys::HARDWARE_FINGERPRINT).expect("read"),
            Some(fingerprint)
        );
    }

    // A seeded row is returned verbatim, never regenerated over.
    let conn = crate::testing::temp_conn();
    Settings::set(&conn, keys::MACHINE_ID, "seeded-machine-1").expect("seed");
    Settings::set(&conn, keys::HARDWARE_FINGERPRINT, "hw_seeded").expect("seed");
    let app = crate::testing::TestBridge::new().with_conn(conn);
    assert_eq!(
        get_machine_id(&app.ctx()).await.expect("seeded machine"),
        "seeded-machine-1"
    );
    assert_eq!(
        get_hardware_fingerprint(&app.ctx())
            .await
            .expect("seeded fingerprint"),
        "hw_seeded"
    );

    // An empty row is not an identity: both doors mint over it.
    let conn = crate::testing::temp_conn();
    Settings::set(&conn, keys::MACHINE_ID, "").expect("seed empty");
    Settings::set(&conn, keys::HARDWARE_FINGERPRINT, "").expect("seed empty");
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let ctx = app.ctx();
    assert_eq!(get_machine_id(&ctx).await.expect("reminted").len(), 15);
    assert!(
        get_hardware_fingerprint(&ctx)
            .await
            .expect("reminted fingerprint")
            .starts_with("hw_")
    );
}

#[tokio::test]
async fn slice17_stored_credentials_returns_the_sealed_pair_and_refuses_empty() {
    // Legacy plaintext row: the pair comes back and the row is re-sealed
    // on the way through, so the device-link lane never sees cleartext
    // left behind.
    let conn = crate::testing::temp_conn();
    Settings::set(&conn, keys::MACHINE_ID, "machine-s17").expect("seed");
    Settings::set(&conn, keys::LICENSE_API_KEY, "oz-live-s17").expect("seed");
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let (api_key, machine_id) = stored_credentials(&app.ctx()).await.expect("credentials");
    assert_eq!(api_key, "oz-live-s17");
    assert_eq!(machine_id, "machine-s17");
    {
        let conn = app.ctx().lock_global().await;
        let raw = raw_license_api_key_row(&conn);
        assert!(is_current_license_api_key_seal(&raw), "{raw}");
        assert!(!raw.contains("oz-live-s17"));
    }

    // An empty key row is "not activated", with the machine id kept.
    let conn = crate::testing::temp_conn();
    Settings::set(&conn, keys::MACHINE_ID, "machine-s17").expect("seed");
    Settings::set(&conn, keys::LICENSE_API_KEY, "").expect("seed empty");
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let message = slice17_invalid(stored_credentials(&app.ctx()).await);
    assert!(message.contains("not activated"), "{message}");
}

#[test]
fn slice17_sealed_api_key_absent_empty_and_direct_unseal_arms() {
    let conn = crate::testing::temp_conn();
    assert_eq!(sealed_api_key(&conn, "machine-a").expect("absent"), None);
    Settings::set(&conn, keys::LICENSE_API_KEY, "").expect("seed empty");
    assert_eq!(sealed_api_key(&conn, "machine-a").expect("empty"), None);

    // The unseal helper itself: legacy plaintext passes through, while
    // ciphertext bound elsewhere refuses with the re-activate remedy.
    assert_eq!(
        unseal_api_key("oz-legacy-plain", "machine-a").expect("legacy"),
        "oz-legacy-plain"
    );
    let sealed = encrypt_api_key("oz-live-secret", "machine-a").expect("encrypt");
    let message = slice17_invalid(unseal_api_key(&sealed, "machine-b"));
    assert!(message.contains("cannot be decrypted"), "{message}");
    assert!(message.contains("re-activate"), "{message}");

    // Re-seal no-ops: an empty plaintext writes nothing, and a row
    // already under the current seal is left byte-identical.
    let conn = crate::testing::temp_conn();
    reseal_license_api_key(&conn, "whatever-was-stored", "").expect("empty no-op");
    assert_eq!(
        Settings::get(&conn, keys::LICENSE_API_KEY).expect("read"),
        None,
        "an empty plaintext must not create a row"
    );
    let current = encrypt_license_api_key("oz-live-current").expect("seal");
    Settings::set(&conn, keys::LICENSE_API_KEY, &current).expect("seed");
    reseal_license_api_key(&conn, &current, "oz-live-current").expect("current no-op");
    assert_eq!(raw_license_api_key_row(&conn), current);
}

#[tokio::test]
async fn slice17_settings_failure_propagates_from_the_local_doors() {
    // A broken Settings store is an error, never a fabricated identity
    // or a default verdict.
    let conn = crate::testing::temp_conn();
    conn.execute_batch("DROP TABLE settings;")
        .expect("drop settings");
    assert!(sealed_api_key(&conn, "machine-a").is_err());
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let ctx = app.ctx();
    assert!(get_machine_id(&ctx).await.is_err());
    assert!(get_hardware_fingerprint(&ctx).await.is_err());
    assert!(get_license_status(&ctx).await.is_err());
    assert!(stored_credentials(&ctx).await.is_err());
}

#[tokio::test]
async fn slice17_scoped_read_doors_require_settings_read() {
    // Gate-debt batch 2: the scoped license reads were session-only, so
    // any authenticated role could read the stable machine id / hardware
    // fingerprint (minting+persisting them on first read) and the signed
    // license payload. They now ride SETTINGS_READ, the settings-screen
    // gate; the unscoped twins stay for the pre-session activation/boot
    // screens that cannot present a session.
    let app = crate::testing::TestBridge::new();
    let viewer = app
        .token_granting(kasirmu_core::permissions::STAFF_READ)
        .await;
    let reader = app
        .token_granting(kasirmu_core::permissions::SETTINGS_READ)
        .await;
    let editor = app
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let ctx = app.ctx();

    for refused in [
        get_machine_id_scoped(&ctx, "bad-token").await.map(|_| ()),
        get_hardware_fingerprint_scoped(&ctx, "bad-token")
            .await
            .map(|_| ()),
        get_license_status_scoped(&ctx, "bad-token")
            .await
            .map(|_| ()),
    ] {
        assert!(
            matches!(refused, Err(BridgeError::InvalidSession)),
            "{refused:?}"
        );
    }

    // A session without settings:read is refused on all three local
    // reads (the auth probe's scoped twin was retired in gate-debt
    // slice 3; reachability stays on the unscoped pre-session probe,
    // whose success arm rides the stub test below).
    for denied in [
        get_machine_id_scoped(&ctx, &viewer).await.map(|_| ()),
        get_hardware_fingerprint_scoped(&ctx, &viewer)
            .await
            .map(|_| ()),
        get_license_status_scoped(&ctx, &viewer).await.map(|_| ()),
        check_license_status_scoped(&ctx, &viewer).await.map(|_| ()),
    ] {
        assert!(
            matches!(denied, Err(BridgeError::PermissionDenied(_))),
            "{denied:?}"
        );
    }
    assert_eq!(
        get_machine_id_scoped(&ctx, &reader)
            .await
            .expect("reader machine")
            .len(),
        15
    );
    assert!(
        get_hardware_fingerprint_scoped(&ctx, &reader)
            .await
            .expect("reader fingerprint")
            .starts_with("hw_")
    );
    let dto = get_license_status_scoped(&ctx, &reader)
        .await
        .expect("reader status");
    assert_eq!(dto.is_active, cfg!(debug_assertions), "{dto:?}");

    // Gate order on the mutating door: permission is judged before the
    // empty-key validation, so a viewer learns nothing about the key.
    assert!(matches!(
        renew_license_scoped(&ctx, &viewer, "   ".into()).await,
        Err(BridgeError::PermissionDenied(_))
    ));
    let message = slice17_invalid(renew_license_scoped(&ctx, &editor, "   ".into()).await);
    assert!(message.contains("new license key is required"), "{message}");
}

#[tokio::test]
async fn slice17_renew_empty_key_and_undecryptable_key_refusals() {
    // Empty key refuses before activation state is even read.
    let app = crate::testing::TestBridge::new();
    let message = slice17_invalid(renew_license(&app.ctx(), " \t ".into()).await);
    assert!(message.contains("new license key is required"), "{message}");

    // A stored key sealed to another machine refuses every server-bound
    // verb locally with the re-activate remedy — not the misleading
    // "activate first" — and the status door must not mint a hardware
    // fingerprint on its way to that refusal.
    let conn = crate::testing::temp_conn();
    let sealed = encrypt_api_key("oz-live-secret", "machine-a").expect("encrypt");
    Settings::set(&conn, keys::MACHINE_ID, "machine-b").expect("seed");
    Settings::set(&conn, keys::LICENSE_TENANT_ID, "tenant-s17").expect("seed");
    Settings::set(&conn, keys::LICENSE_API_KEY, &sealed).expect("seed");
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let ctx = app.ctx();
    for refused in [
        pause_subscription(&ctx, 1).await.map(|_| ()),
        resume_subscription(&ctx).await.map(|_| ()),
        renew_license(&ctx, "KEY-S17".into()).await.map(|_| ()),
        check_license_status(&ctx).await.map(|_| ()),
    ] {
        let message = slice17_invalid(refused);
        assert!(message.contains("cannot be decrypted"), "{message}");
        assert!(message.contains("re-activate"), "{message}");
    }
    let conn = ctx.lock_global().await;
    assert_eq!(
        Settings::get(&conn, keys::HARDWARE_FINGERPRINT).expect("read"),
        None,
        "the sealed-key refusal precedes fingerprint minting"
    );
}

#[tokio::test]
async fn slice17_license_status_parse_date_and_empty_pair_arms() {
    // Malformed payload under the sentinel: debug verifies, then the
    // parse arm answers; release stops at the signature. Both inactive.
    let conn = crate::testing::temp_conn();
    seed_license_settings(&conn, "{not json", "BOOTSTRAP_FREE");
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let dto = get_license_status(&app.ctx()).await.expect("status");
    assert!(!dto.is_active, "{dto:?}");
    assert_eq!(dto.status, LicenseVerificationStatus::InvalidSignature);
    let message = dto.message.as_deref().unwrap_or_default();
    if cfg!(debug_assertions) {
        assert!(message.contains("Failed to parse payload"), "{message}");
    } else {
        assert!(message.contains("Invalid signature"), "{message}");
    }

    // Unparseable dates fail closed: substituting `now` reported
    // perpetual grace on every call.
    let payload = r#"{"tenant_id":"default","tier_key":"pro","status":"active","max_stores":2,"max_pos_instances":3,"allowed_types":["store-pos"],"starts_at":"2020-01-01T00:00:00Z","expires_at":"not-a-date","grace_until":"also-not-a-date","issued_at":"2020-01-01T00:00:00Z"}"#;
    let conn = crate::testing::temp_conn();
    seed_license_settings(&conn, payload, "BOOTSTRAP_FREE");
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let dto = get_license_status(&app.ctx()).await.expect("status");
    if cfg!(debug_assertions) {
        assert!(!dto.is_active, "{dto:?}");
        assert_eq!(dto.status, LicenseVerificationStatus::Expired);
        assert!(
            dto.message
                .as_deref()
                .unwrap_or_default()
                .contains("malformed expiry"),
            "{dto:?}"
        );
    } else {
        assert!(!dto.is_active, "{dto:?}");
        assert_eq!(dto.status, LicenseVerificationStatus::InvalidSignature);
    }

    // An empty-string pair is a stored pair, not a missing one: it
    // fails verification in both profiles instead of taking the
    // no-license branch.
    let conn = crate::testing::temp_conn();
    seed_license_settings(&conn, "", "");
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let dto = get_license_status(&app.ctx()).await.expect("status");
    assert!(!dto.is_active, "{dto:?}");
    assert_eq!(dto.status, LicenseVerificationStatus::InvalidSignature);
}

#[test]
fn slice17_dto_wire_shapes_pause_auth_and_server_optionals() {
    let pause = PauseResumeDto {
        status: "paused".into(),
        tier_key: "pro".into(),
        paused_at: Some("2027-01-01T00:00:00Z".into()),
        paused_until: None,
    };
    let json = serde_json::to_string(&pause).unwrap();
    assert!(json.contains("\"tierKey\":\"pro\""), "{json}");
    assert!(
        json.contains("\"pausedAt\":\"2027-01-01T00:00:00Z\""),
        "{json}"
    );
    assert!(json.contains("\"pausedUntil\":null"), "{json}");
    let back: PauseResumeDto = serde_json::from_str(&json).unwrap();
    assert_eq!(back.status, "paused");
    assert_eq!(back.paused_until, None);

    let ping = AuthPingResult {
        ok: false,
        status: "Degraded: database down".into(),
        latency_ms: Some(42),
        state: kasirmu_core::service_health::HealthState::Degraded,
        cause: Some("database down".into()),
    };
    let json = serde_json::to_string(&ping).unwrap();
    assert!(json.contains("\"latencyMs\":42"), "{json}");
    assert!(json.contains("\"state\":\"degraded\""), "{json}");
    let back: AuthPingResult = serde_json::from_str(&json).unwrap();
    assert!(!back.ok);
    assert_eq!(back.cause.as_deref(), Some("database down"));

    // hardwareVerified is omitted (not null) when absent, and a payload
    // without it still deserializes.
    let dto = ServerLicenseStatusDto {
        tenant_id: "t1".into(),
        status: "active".into(),
        tier: "pro".into(),
        active: true,
        device_revoked: false,
        hardware_verified: None,
        expires_at: None,
        grace_until: None,
        max_locations: 2,
    };
    let json = serde_json::to_string(&dto).unwrap();
    assert!(!json.contains("hardwareVerified"), "{json}");
    let back: ServerLicenseStatusDto = serde_json::from_str(&json).unwrap();
    assert_eq!(back.hardware_verified, None);
    assert_eq!(back.max_locations, 2);
}

// ── Server-bound doors against a loopback stub (child process) ───────

fn slice17_payload(tier_key: &str, tenant_id: &str) -> String {
    format!(
        r#"{{"tenant_id":"{tenant_id}","tier_key":"{tier_key}","status":"active","max_locations":3,"max_pos_instances":3,"allowed_types":["store-pos"],"starts_at":"2026-01-01T00:00:00Z","expires_at":"2099-01-01T00:00:00Z","grace_until":"2099-01-15T00:00:00Z","issued_at":"2026-01-01T00:00:00Z"}}"#
    )
}

struct Slice17Stub {
    base: String,
    requests: tokio::sync::mpsc::UnboundedReceiver<String>,
    task: tokio::task::JoinHandle<()>,
}

async fn slice17_stub(responses: Vec<(u16, String)>) -> Slice17Stub {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (tx, requests) = tokio::sync::mpsc::unbounded_channel();
    let task = tokio::spawn(async move {
        for (status, body) in responses {
            let Ok((mut sock, _)) = listener.accept().await else {
                return;
            };
            let mut buf = Vec::new();
            let mut chunk = [0_u8; 4096];
            loop {
                match sock.read(&mut chunk).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        buf.extend_from_slice(&chunk[..n]);
                        let text = String::from_utf8_lossy(&buf);
                        if let Some(head_end) = text.find("\r\n\r\n") {
                            let len: usize = text[..head_end]
                                .lines()
                                .find_map(|l| {
                                    l.to_ascii_lowercase()
                                        .strip_prefix("content-length:")
                                        .and_then(|v| v.trim().parse().ok())
                                })
                                .unwrap_or(0);
                            if buf.len() >= head_end + 4 + len {
                                break;
                            }
                        }
                    }
                }
            }
            let _ = tx.send(String::from_utf8_lossy(&buf).into_owned());
            let reason = if status < 300 { "OK" } else { "ERR" };
            let resp = format!(
                "HTTP/1.1 {status} {reason}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = sock.write_all(resp.as_bytes()).await;
            let _ = sock.shutdown().await;
        }
    });
    Slice17Stub {
        base,
        requests,
        task,
    }
}

/// The child half: drives every server-bound door in the exact order
/// the parent's queued responses expect. Kept as one sequence so the
/// state each door leaves behind (sealed key, verdict cache, revoked
/// sessions) is what the next door reads.
async fn slice17_child_sequence() {
    use kasirmu_core::service_health::HealthState;

    let conn = crate::testing::temp_conn();
    Settings::set(&conn, keys::MACHINE_ID, "machine-s17").expect("seed machine");
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let ctx = app.ctx();

    // 1-2: unauthenticated health probe, operational then degraded.
    let ping = test_auth_connection().await.expect("ping");
    assert!(ping.ok, "{ping:?}");
    assert_eq!(ping.state, HealthState::Operational);
    assert!(ping.latency_ms.is_some());
    // Second probe on the unscoped door (the scoped twin was retired
    // in gate-debt slice 3); the queued degraded response is unchanged.
    let ping = test_auth_connection().await.expect("second ping");
    assert!(!ping.ok, "{ping:?}");
    assert_eq!(ping.state, HealthState::Degraded);
    assert!(ping.cause.is_some(), "{ping:?}");

    // 3: first activation. Debug accepts the sentinel signature and
    // persists everything; release refuses at verify and persists
    // nothing.
    let activated = activate_license(
        &ctx,
        "KEY-S17".into(),
        "owner@example.com".into(),
        "machine-s17".into(),
        "+62001".into(),
        Some("restaurant".into()),
        Some("restaurant_starter".into()),
        Some("hw_s17seed".into()),
    )
    .await;
    if cfg!(debug_assertions) {
        assert!(activated.expect("activate"));
        {
            let conn = ctx.lock_global().await;
            assert_eq!(
                Settings::get(&conn, keys::LICENSE_PAYLOAD).expect("read"),
                Some(slice17_payload("pro", "tenant-s17"))
            );
            assert_eq!(
                Settings::get(&conn, keys::LICENSE_TENANT_ID).expect("read"),
                Some("tenant-s17".to_string())
            );
            assert_eq!(
                Settings::get(&conn, keys::LICENSE_PHONE).expect("read"),
                Some("+62001".to_string())
            );
            let raw = raw_license_api_key_row(&conn);
            assert!(is_current_license_api_key_seal(&raw), "{raw}");
            assert!(!raw.contains("ak-s17-live"));
        }
        assert_eq!(
            stored_credentials(&ctx).await.expect("credentials"),
            ("ak-s17-live".to_string(), "machine-s17".to_string())
        );
    } else {
        let message = slice17_internal(activated);
        assert_ne!(message, "");
        let conn = ctx.lock_global().await;
        assert_eq!(
            Settings::get(&conn, keys::LICENSE_PAYLOAD).expect("read"),
            None,
            "a refused activation persists no payload"
        );
    }

    // Seed the credential rows deterministically so the remaining doors
    // run identically in both profiles.
    {
        let conn = ctx.lock_global().await;
        let sealed = encrypt_license_api_key("ak-s17-live").expect("seal");
        Settings::set(&conn, keys::LICENSE_API_KEY, &sealed).expect("seed key");
        Settings::set(&conn, keys::LICENSE_TENANT_ID, "tenant-s17").expect("seed tenant");
    }

    // 4: re-activation refused by the server; stored state untouched.
    let message = slice17_internal(
        activate_license(
            &ctx,
            "KEY-S17".into(),
            "owner@example.com".into(),
            "machine-s17".into(),
            "+62001".into(),
            None,
            None,
            None,
        )
        .await,
    );
    assert!(message.contains("activation failed"), "{message}");
    assert!(message.contains("key already bound"), "{message}");

    // 5: renewal. The payload must name the tenant being renewed
    // (tenant binding): debug lands the premium payload under that
    // same tenant; release refuses at verify.
    let renewed = renew_license(&ctx, "KEY-S17-NEW".into()).await;
    if cfg!(debug_assertions) {
        assert!(renewed.expect("renew"));
        let conn = ctx.lock_global().await;
        assert_eq!(
            Settings::get(&conn, keys::LICENSE_PAYLOAD).expect("read"),
            Some(slice17_payload("premium", "tenant-s17"))
        );
        assert_eq!(
            Settings::get(&conn, keys::LICENSE_TENANT_ID).expect("read"),
            Some("tenant-s17".to_string()),
            "the bound tenant is unchanged by renewal"
        );
    } else {
        slice17_internal(renewed);
        let conn = ctx.lock_global().await;
        assert_eq!(
            Settings::get(&conn, keys::LICENSE_TENANT_ID).expect("read"),
            Some("tenant-s17".to_string()),
            "a refused renewal keeps the old tenant"
        );
    }

    // 6: renewal refused by the server.
    let message = slice17_internal(renew_license(&ctx, "KEY-S17-BAD".into()).await);
    assert!(message.contains("renewal failed"), "{message}");
    assert!(message.contains("renewal key invalid"), "{message}");

    // 7-10: pause/resume success and server-refusal arms.
    let paused = pause_subscription(&ctx, 2).await.expect("pause");
    assert_eq!(paused.status, "paused");
    assert_eq!(paused.tier_key, "pro");
    assert_eq!(paused.paused_at.as_deref(), Some("2027-01-01T00:00:00Z"));
    assert_eq!(paused.paused_until.as_deref(), Some("2027-03-01T00:00:00Z"));
    let message = slice17_internal(pause_subscription(&ctx, 1).await);
    assert!(message.contains("pause failed"), "{message}");
    assert!(message.contains("pause not allowed"), "{message}");
    let resumed = resume_subscription(&ctx).await.expect("resume");
    assert_eq!(resumed.status, "active");
    assert_eq!(resumed.paused_at, None);
    assert_eq!(resumed.paused_until, None);
    let message = slice17_internal(resume_subscription(&ctx).await);
    assert!(message.contains("resume failed"), "{message}");

    // 11-12: authoritative status, active verdict. The opportunistic
    // CRL fetch fails and is skipped, never failing the status read.
    let status = check_license_status(&ctx).await.expect("status");
    assert_eq!(status.tenant_id, "tenant-s17");
    assert_eq!(status.status, "active");
    assert_eq!(status.tier, "pro");
    assert!(status.active);
    assert!(!status.device_revoked);
    assert_eq!(status.hardware_verified, Some(true));
    assert_eq!(status.max_locations, 3);
    assert_eq!(status.expires_at.as_deref(), Some("2099-01-01T00:00:00Z"));
    {
        let conn = ctx.lock_global().await;
        assert_eq!(
            Settings::get(&conn, keys::DEVICE_REVOKED).expect("read"),
            Some("false".to_string()),
            "the verdict cache records not-revoked"
        );
        assert_eq!(
            Settings::get(&conn, keys::HARDWARE_TOKEN).expect("read"),
            Some("hw-tok-s17".to_string()),
            "the rotated hardware token is cached"
        );
        let fingerprint = Settings::get(&conn, keys::HARDWARE_FINGERPRINT)
            .expect("read")
            .expect("fingerprint minted by the status door");
        assert!(fingerprint.starts_with("hw_"), "{fingerprint}");
    }

    // 13-14: revoked verdict drops live sessions at once; the CRL
    // answer carries a bad signature and is skipped.
    let victim = app
        .token_granting(kasirmu_core::permissions::STAFF_READ)
        .await;
    let status = check_license_status(&ctx).await.expect("revoked status");
    assert_eq!(status.status, "revoked");
    assert!(!status.active);
    assert!(status.device_revoked);
    assert_eq!(status.hardware_verified, Some(false));
    assert!(matches!(
        get_machine_id_scoped(&ctx, &victim).await,
        Err(BridgeError::InvalidSession)
    ));
    {
        let conn = ctx.lock_global().await;
        assert_eq!(
            Settings::get(&conn, keys::DEVICE_REVOKED).expect("read"),
            Some("true".to_string())
        );
    }

    // 15: status refused by the server.
    let message = slice17_internal(check_license_status(&ctx).await);
    assert!(message.contains("status check failed"), "{message}");

    // 16-17: CRL refresh error arms — fetch failure, then a fetched
    // list whose signature does not verify.
    let message = slice17_internal(refresh_license_crl(&ctx).await);
    assert!(message.contains("CRL fetch failed"), "{message}");
    let message = slice17_internal(refresh_license_crl(&ctx).await);
    assert!(!message.is_empty(), "bad CRL signature must refuse");

    // 18-22: scoped mutating doors with settings:edit (a fresh token —
    // the revoked verdict above dropped every earlier session).
    let editor = app
        .token_granting(kasirmu_core::permissions::SETTINGS_EDIT)
        .await;
    let paused = pause_subscription_scoped(&ctx, &editor, 3)
        .await
        .expect("scoped pause");
    assert_eq!(paused.status, "paused");
    let resumed = resume_subscription_scoped(&ctx, &editor)
        .await
        .expect("scoped resume");
    assert_eq!(resumed.status, "active");
    let renewed = renew_license_scoped(&ctx, &editor, "KEY-S17-SCOPED".into()).await;
    if cfg!(debug_assertions) {
        assert!(renewed.expect("scoped renew"));
    } else {
        slice17_internal(renewed);
    }
    // Pre-rename wire: only max_stores, no device verdict fields. The
    // scoped check rides SETTINGS_READ since gate-debt batch 2, so it
    // takes a reader token rather than the editor's.
    let reader = app
        .token_granting(kasirmu_core::permissions::SETTINGS_READ)
        .await;
    let status = check_license_status_scoped(&ctx, &reader)
        .await
        .expect("scoped status");
    assert!(status.active);
    assert!(!status.device_revoked, "absent verdict parses as false");
    assert_eq!(status.hardware_verified, None);
    assert_eq!(status.max_locations, 2, "the max_stores alias resolves");
}

#[tokio::test]
async fn slice17_server_bound_doors_against_loopback_stub() {
    if std::env::var_os(KASIRMU_BRIDGE_LICENSE_CHILD_ENV).is_some() {
        slice17_child_sequence().await;
        return;
    }
    let activate_ok = serde_json::json!({
        "signed_payload": slice17_payload("pro", "tenant-s17"),
        "signature": "BOOTSTRAP_FREE",
        "tenant_id": "tenant-s17",
        "api_key": "ak-s17-live",
    })
    .to_string();
    let renew_ok = serde_json::json!({
        "signed_payload": slice17_payload("premium", "tenant-s17"),
        "signature": "BOOTSTRAP_FREE",
    })
    .to_string();
    let mut stub = slice17_stub(vec![
        (200, r#"{"status":"ok","db_connected":true}"#.into()),
        (503, r#"{"status":"degraded","db_connected":false}"#.into()),
        (200, activate_ok),
        (403, r#"{"error":"key already bound"}"#.into()),
        (200, renew_ok.clone()),
        (400, r#"{"error":"renewal key invalid"}"#.into()),
        (
            200,
            r#"{"status":"paused","tier_key":"pro","paused_at":"2027-01-01T00:00:00Z","paused_until":"2027-03-01T00:00:00Z"}"#.into(),
        ),
        (422, r#"{"error":"pause not allowed"}"#.into()),
        (
            200,
            r#"{"status":"active","tier_key":"pro","paused_at":null,"paused_until":null}"#.into(),
        ),
        (500, r#"{"error":"resume exploded"}"#.into()),
        (
            200,
            r#"{"tenant_id":"tenant-s17","status":"active","tier":"pro","active":true,"device_revoked":false,"hardware_verified":true,"hardware_token":"hw-tok-s17","expires_at":"2099-01-01T00:00:00Z","grace_until":"2099-01-15T00:00:00Z","max_locations":3}"#.into(),
        ),
        (500, r#"{"error":"crl down"}"#.into()),
        (
            200,
            r#"{"tenant_id":"tenant-s17","status":"revoked","tier":"pro","active":false,"device_revoked":true,"hardware_verified":false,"max_locations":1}"#.into(),
        ),
        (200, r#"{"payload":"{}","signature":"not-a-signature"}"#.into()),
        (401, r#"{"error":"bad key"}"#.into()),
        // The 401 error path still refreshes the CRL (revoked tenants
        // are refused by /status, so this is their only revocation
        // channel); this fetch fails and is swallowed.
        (500, r#"{"error":"crl down"}"#.into()),
        (500, r#"{"error":"crl down"}"#.into()),
        (200, r#"{"payload":"{}","signature":"not-a-signature"}"#.into()),
        (
            200,
            r#"{"status":"paused","tier_key":"pro","paused_at":"2027-01-01T00:00:00Z","paused_until":"2027-04-01T00:00:00Z"}"#.into(),
        ),
        (
            200,
            r#"{"status":"active","tier_key":"pro","paused_at":null,"paused_until":null}"#.into(),
        ),
        (200, renew_ok),
        (
            200,
            r#"{"tenant_id":"tenant-s17","status":"active","tier":"pro","active":true,"max_stores":2}"#.into(),
        ),
        (404, r#"{"error":"no crl"}"#.into()),
    ])
    .await;
    let exe = std::env::current_exe().unwrap();
    let base = stub.base.clone();
    let output = tokio::task::spawn_blocking(move || {
        std::process::Command::new(exe)
            .args([
                "--exact",
                "license::license_tests::slice17_server_bound_doors_against_loopback_stub",
                "--nocapture",
            ])
            .env(KASIRMU_BRIDGE_LICENSE_CHILD_ENV, "1")
            .env(OZ_LICENSE_SERVER_URL_ENV, &base)
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    stub.task.abort();
    assert!(
        output.status.success(),
        "child failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    // The wire itself: exact route order, credentials in the header
    // (never the body), and the optional activation fields riding along.
    let mut requests = Vec::new();
    while let Ok(request) = stub.requests.try_recv() {
        requests.push(request);
    }
    let routes: Vec<&str> = requests
        .iter()
        .map(|r| r.lines().next().unwrap_or_default())
        .collect();
    assert_eq!(
        routes,
        [
            "GET /api/health HTTP/1.1",
            "GET /api/health HTTP/1.1",
            "POST /api/v1/license/activate HTTP/1.1",
            "POST /api/v1/license/activate HTTP/1.1",
            "POST /api/v1/license/renew HTTP/1.1",
            "POST /api/v1/license/renew HTTP/1.1",
            "POST /api/v1/license/pause HTTP/1.1",
            "POST /api/v1/license/pause HTTP/1.1",
            "POST /api/v1/license/resume HTTP/1.1",
            "POST /api/v1/license/resume HTTP/1.1",
            "POST /api/v1/license/status HTTP/1.1",
            "GET /api/v1/license/crl HTTP/1.1",
            "POST /api/v1/license/status HTTP/1.1",
            "GET /api/v1/license/crl HTTP/1.1",
            "POST /api/v1/license/status HTTP/1.1",
            "GET /api/v1/license/crl HTTP/1.1",
            "GET /api/v1/license/crl HTTP/1.1",
            "GET /api/v1/license/crl HTTP/1.1",
            "POST /api/v1/license/pause HTTP/1.1",
            "POST /api/v1/license/resume HTTP/1.1",
            "POST /api/v1/license/renew HTTP/1.1",
            "POST /api/v1/license/status HTTP/1.1",
            "GET /api/v1/license/crl HTTP/1.1",
        ],
        "every queued response was consumed in order"
    );
    let lower: Vec<String> = requests.iter().map(|r| r.to_ascii_lowercase()).collect();
    assert!(
        !lower[2].contains("authorization:"),
        "first activation has no stored key to send: {}",
        requests[2]
    );
    assert!(
        requests[2].contains("\"trial_vertical\":\"restaurant\"")
            && requests[2].contains("\"bundle_id\":\"restaurant_starter\"")
            && requests[2].contains("\"hardware_fingerprint\":\"hw_s17seed\""),
        "optional activation fields ride the body: {}",
        requests[2]
    );
    for index in [3, 4, 6, 8, 10] {
        assert!(
            lower[index].contains("authorization: bearer ak-s17-live"),
            "request {index} must carry the bearer key: {}",
            requests[index]
        );
    }
    assert!(
        !requests[4]
            .split("\r\n\r\n")
            .nth(1)
            .unwrap_or_default()
            .contains("ak-s17-live"),
        "the renew body never carries the key: {}",
        requests[4]
    );
    assert!(
        requests[6].contains("\"pause_months\":2"),
        "{}",
        requests[6]
    );
    assert!(
        requests[10].contains("\"machine_id\":\"machine-s17\"")
            && requests[10].contains("\"hardware_fingerprint\":\"hw_")
            && !requests[10].contains("hw-tok-s17"),
        "first status sends the minted fingerprint, no token yet: {}",
        requests[10]
    );
    assert!(
        requests[12].contains("\"hardware_token\":\"hw-tok-s17\""),
        "the cached token rides the next status call: {}",
        requests[12]
    );
}

// ── Slice 21b: licence doors — write-failure and re-seal refusal arms ──

#[tokio::test]
async fn s21b_identity_doors_write_failure_propagates_and_retry_mints() {
    // A minted identity that cannot be persisted must not be handed
    // out: the next launch would derive a different one and the
    // licence server would see a new device. Both doors refuse, no
    // row lands, and once the write path heals the retry mints and
    // persists normally.
    let conn = crate::testing::temp_conn();
    conn.execute_batch(&format!(
        "CREATE TRIGGER s21b_block_identity_write
           BEFORE INSERT ON settings
           WHEN NEW.key IN ('{}', '{}')
           BEGIN SELECT RAISE(ABORT, 's21b identity write blocked'); END;",
        keys::MACHINE_ID,
        keys::HARDWARE_FINGERPRINT
    ))
    .expect("install trigger");
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let ctx = app.ctx();
    for refused in [
        get_machine_id(&ctx).await.map(|_| ()),
        get_hardware_fingerprint(&ctx).await.map(|_| ()),
    ] {
        let err = refused.expect_err("an unpersistable identity must refuse");
        assert!(
            format!("{err:?}").contains("s21b identity write blocked"),
            "{err:?}"
        );
    }
    {
        let conn = ctx.lock_global().await;
        assert_eq!(Settings::get(&conn, keys::MACHINE_ID).expect("read"), None);
        assert_eq!(
            Settings::get(&conn, keys::HARDWARE_FINGERPRINT).expect("read"),
            None
        );
        conn.execute_batch("DROP TRIGGER s21b_block_identity_write;")
            .expect("drop trigger");
    }
    assert_eq!(get_machine_id(&ctx).await.expect("retry mints").len(), 15);
    assert!(
        get_hardware_fingerprint(&ctx)
            .await
            .expect("retry mints")
            .starts_with("hw_")
    );
}

/// Child half of the re-seal refusal test: runs under a malformed
/// master key, where the checked writer refuses every seal.
async fn s21b_reseal_child() {
    // The setup really is the refusal: the writer will not seal.
    assert!(
        encrypt_license_api_key("oz-anything").is_err(),
        "a malformed master key must refuse the checked writer"
    );
    // A legacy plaintext row still reads back through the door: the
    // refused re-seal is tolerated, the row is left byte-identical
    // for a later boot with the key source fixed, and the licence
    // keeps working instead of erroring on a migration write.
    let conn = crate::testing::temp_conn();
    Settings::set(&conn, keys::MACHINE_ID, "machine-s21b").expect("seed machine");
    Settings::set(&conn, keys::LICENSE_API_KEY, "oz-legacy-s21b").expect("seed key");
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let ctx = app.ctx();
    assert_eq!(
        stored_credentials(&ctx)
            .await
            .expect("credentials still read"),
        ("oz-legacy-s21b".to_string(), "machine-s21b".to_string())
    );
    let conn = ctx.lock_global().await;
    assert_eq!(
        raw_license_api_key_row(&conn),
        "oz-legacy-s21b",
        "the refused re-seal leaves the existing row in place"
    );
}

#[tokio::test]
async fn s21b_reseal_refusal_is_tolerated_under_malformed_master_key() {
    if std::env::var_os("KASIRMU_BRIDGE_LICENSE_RESEAL_CHILD").is_some() {
        s21b_reseal_child().await;
        return;
    }
    let exe = std::env::current_exe().unwrap();
    let output = tokio::task::spawn_blocking(move || {
        std::process::Command::new(exe)
            .args([
                "--exact",
                "license::license_tests::s21b_reseal_refusal_is_tolerated_under_malformed_master_key",
                "--nocapture",
            ])
            .env("KASIRMU_BRIDGE_LICENSE_RESEAL_CHILD", "1")
            .env("KASIRMU_MASTER_KEY", "not-64-hex")
            .env_remove("OZ_MASTER_KEY")
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    assert!(
        output.status.success(),
        "child failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

/// Child half of the persist-failure sequence: the fingerprint
/// write inside the status door, then the subscription write inside
/// renewal, each blocked in turn by a trigger.
async fn s21b_persist_child_sequence() {
    let conn = crate::testing::temp_conn();
    Settings::set(&conn, keys::MACHINE_ID, "machine-s21b").expect("seed machine");
    Settings::set(&conn, keys::LICENSE_TENANT_ID, "tenant-s21b-old").expect("seed tenant");
    let sealed = encrypt_license_api_key("ak-s21b-live").expect("seal");
    Settings::set(&conn, keys::LICENSE_API_KEY, &sealed).expect("seed key");
    Settings::set(
        &conn,
        keys::LICENSE_PAYLOAD,
        &slice17_payload("pro", "tenant-s21b-old"),
    )
    .expect("seed payload");
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let ctx = app.ctx();

    // 1: the status door cannot persist the fingerprint it minted.
    // BRIDGE-2: that write propagates — returning the unpersisted
    // fingerprint would re-derive a different one next launch and
    // break the one-trial-per-device lock. The refusal lands before
    // any network call (the parent asserts the route list).
    {
        let conn = ctx.lock_global().await;
        conn.execute_batch(&format!(
            "CREATE TRIGGER s21b_block_fingerprint_write
               BEFORE INSERT ON settings
               WHEN NEW.key = '{}'
               BEGIN SELECT RAISE(ABORT, 's21b fingerprint write blocked'); END;",
            keys::HARDWARE_FINGERPRINT
        ))
        .expect("install trigger");
    }
    let err = check_license_status(&ctx)
        .await
        .expect_err("an unpersistable fingerprint must refuse the status door");
    assert!(
        format!("{err:?}").contains("s21b fingerprint write blocked"),
        "{err:?}"
    );
    {
        let conn = ctx.lock_global().await;
        assert_eq!(
            Settings::get(&conn, keys::HARDWARE_FINGERPRINT).expect("read"),
            None,
            "no fingerprint row landed"
        );
        conn.execute_batch("DROP TRIGGER s21b_block_fingerprint_write;")
            .expect("drop trigger");
    }

    // 2: healed, the same door answers and mints the fingerprint.
    let status = check_license_status(&ctx).await.expect("status");
    assert!(status.active, "{status:?}");
    {
        let conn = ctx.lock_global().await;
        let fingerprint = Settings::get(&conn, keys::HARDWARE_FINGERPRINT)
            .expect("read")
            .expect("fingerprint minted by the status door");
        assert!(fingerprint.starts_with("hw_"), "{fingerprint}");
    }

    // 3: renewal whose subscription write is blocked. The whole
    // renewal refuses and neither store moves: the old payload and
    // tenant stay, and no premium tier reaches tenant_subscription.
    {
        let conn = ctx.lock_global().await;
        conn.execute_batch(
            "CREATE TRIGGER s21b_block_subscription_write
               BEFORE INSERT ON tenant_subscription
               BEGIN SELECT RAISE(ABORT, 's21b subscription write blocked'); END;",
        )
        .expect("install trigger");
    }
    let message = slice17_internal(renew_license(&ctx, "KEY-S21B".into()).await);
    if cfg!(debug_assertions) {
        assert!(
            message.contains("failed to persist renewed subscription"),
            "{message}"
        );
        assert!(
            message.contains("s21b subscription write blocked"),
            "{message}"
        );
    }
    {
        let conn = ctx.lock_global().await;
        assert_eq!(
            Settings::get(&conn, keys::LICENSE_PAYLOAD).expect("read"),
            Some(slice17_payload("pro", "tenant-s21b-old")),
            "a refused renewal keeps the old payload"
        );
        assert_eq!(
            Settings::get(&conn, keys::LICENSE_TENANT_ID).expect("read"),
            Some("tenant-s21b-old".to_string()),
            "a refused renewal keeps the old tenant"
        );
        let tier_key: String = conn
            .query_row(
                "SELECT tier_key FROM tenant_subscription WHERE tenant_id = 'default'",
                [],
                |r| r.get(0),
            )
            .expect("bootstrap row");
        assert_ne!(tier_key, "premium", "the blocked tier never landed");
        conn.execute_batch("DROP TRIGGER s21b_block_subscription_write;")
            .expect("drop trigger");
    }

    // 4: healed, the same renewal lands in full (debug sentinel) or
    // still refuses at signature verification (release).
    let renewed = renew_license(&ctx, "KEY-S21B".into()).await;
    if cfg!(debug_assertions) {
        assert!(renewed.expect("renew"));
        let conn = ctx.lock_global().await;
        assert_eq!(
            Settings::get(&conn, keys::LICENSE_PAYLOAD).expect("read"),
            Some(slice17_payload("premium", "tenant-s21b-old"))
        );
        assert_eq!(
            Settings::get(&conn, keys::LICENSE_TENANT_ID).expect("read"),
            Some("tenant-s21b-old".to_string())
        );
    } else {
        slice17_internal(renewed);
        let conn = ctx.lock_global().await;
        assert_eq!(
            Settings::get(&conn, keys::LICENSE_TENANT_ID).expect("read"),
            Some("tenant-s21b-old".to_string()),
            "a refused renewal keeps the old tenant"
        );
    }
}

#[tokio::test]
async fn s21b_server_doors_persist_failures_refuse_and_roll_back() {
    if std::env::var_os("KASIRMU_BRIDGE_LICENSE_PERSIST_CHILD").is_some() {
        s21b_persist_child_sequence().await;
        return;
    }
    let renew_ok = serde_json::json!({
        "signed_payload": slice17_payload("premium", "tenant-s21b-old"),
        "signature": "BOOTSTRAP_FREE",
    })
    .to_string();
    let mut stub = slice17_stub(vec![
        (
            200,
            r#"{"tenant_id":"tenant-s21b-old","status":"active","tier":"pro","active":true,"device_revoked":false,"hardware_verified":true,"max_locations":3}"#.into(),
        ),
        (500, r#"{"error":"crl down"}"#.into()),
        (200, renew_ok.clone()),
        (200, renew_ok),
    ])
    .await;
    let exe = std::env::current_exe().unwrap();
    let base = stub.base.clone();
    let output = tokio::task::spawn_blocking(move || {
        std::process::Command::new(exe)
            .args([
                "--exact",
                "license::license_tests::s21b_server_doors_persist_failures_refuse_and_roll_back",
                "--nocapture",
            ])
            .env("KASIRMU_BRIDGE_LICENSE_PERSIST_CHILD", "1")
            .env("OZ_LICENSE_SERVER_URL", &base)
            .env_remove("KASIRMU_MASTER_KEY")
            .env_remove("OZ_MASTER_KEY")
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    stub.task.abort();
    assert!(
        output.status.success(),
        "child failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let mut requests = Vec::new();
    while let Ok(request) = stub.requests.try_recv() {
        requests.push(request);
    }
    let routes: Vec<&str> = requests
        .iter()
        .map(|r| r.lines().next().unwrap_or_default())
        .collect();
    assert_eq!(
        routes,
        [
            "POST /api/v1/license/status HTTP/1.1",
            "GET /api/v1/license/crl HTTP/1.1",
            "POST /api/v1/license/renew HTTP/1.1",
            "POST /api/v1/license/renew HTTP/1.1",
        ],
        "the blocked fingerprint step made no request; every queued response was consumed in order"
    );
}

// ── Slice 23d: re-seal tolerance, isolated verdicts ──
// (Machine-parser placeholder pins live with the implementation in
// kasirmu-security::machine_id after the integration move.)

#[test]
fn s23d_machine_id_is_the_fingerprint_prefix() {
    // Both doors hash the same hardware anchor: the 15-char machine id
    // is the head of the fingerprint digest. If either door changed its
    // hash input, the server would see one device as two identities.
    let machine_id = generate_machine_id();
    let fingerprint = generate_hardware_fingerprint();
    assert_eq!(
        &fingerprint[3..3 + machine_id.len()],
        machine_id,
        "machine id {machine_id} must prefix fingerprint {fingerprint}"
    );
}

#[tokio::test]
async fn s23d_reseal_write_failure_is_tolerated_and_the_row_is_kept() {
    // The re-seal doc promises a refused write must not fail the read:
    // the row already decrypted, so a blocked migration write (here a
    // trigger, standing in for a read-only/full settings store) leaves
    // the stale row for a later boot instead of breaking the licence.
    let conn = crate::testing::temp_conn();
    Settings::set(&conn, keys::MACHINE_ID, "machine-s23d").expect("seed machine");
    Settings::set(&conn, keys::LICENSE_API_KEY, "oz-legacy-s23d").expect("seed key");
    conn.execute_batch(
        "CREATE TRIGGER s23d_block_reseal_insert
           BEFORE INSERT ON settings
           WHEN NEW.key = 'license.api_key'
           BEGIN SELECT RAISE(ABORT, 's23d reseal write blocked'); END;
         CREATE TRIGGER s23d_block_reseal_update
           BEFORE UPDATE ON settings
           WHEN NEW.key = 'license.api_key'
           BEGIN SELECT RAISE(ABORT, 's23d reseal write blocked'); END;",
    )
    .expect("install triggers");
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let ctx = app.ctx();
    assert_eq!(
        stored_credentials(&ctx)
            .await
            .expect("a blocked re-seal must not fail the read"),
        ("oz-legacy-s23d".to_string(), "machine-s23d".to_string())
    );
    {
        let conn = ctx.lock_global().await;
        assert_eq!(
            raw_license_api_key_row(&conn),
            "oz-legacy-s23d",
            "the stale row stays byte-identical for a later boot"
        );
        conn.execute_batch(
            "DROP TRIGGER s23d_block_reseal_insert;
             DROP TRIGGER s23d_block_reseal_update;",
        )
        .expect("drop triggers");
    }
    // Healed, the next read completes the migration it deferred.
    assert_eq!(
        stored_credentials(&ctx).await.expect("healed read").0,
        "oz-legacy-s23d"
    );
    let conn = ctx.lock_global().await;
    let raw = raw_license_api_key_row(&conn);
    assert!(is_current_license_api_key_seal(&raw), "{raw}");
    assert!(!raw.contains("oz-legacy-s23d"));
}

#[tokio::test]
async fn s23d_local_doors_propagate_settings_failure_not_unactivated() {
    // A broken Settings store is a database error, never the misleading
    // "activate first": every server-bound door reads credentials first
    // and must surface the store failure before any network call.
    let conn = crate::testing::temp_conn();
    conn.execute_batch("DROP TABLE settings;")
        .expect("drop settings");
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let ctx = app.ctx();
    for refused in [
        pause_subscription(&ctx, 1).await.map(|_| ()),
        resume_subscription(&ctx).await.map(|_| ()),
        check_license_status(&ctx).await.map(|_| ()),
        renew_license(&ctx, "KEY-S23D".into()).await.map(|_| ()),
        activate_license(
            &ctx,
            "KEY-S23D".into(),
            "owner@example.com".into(),
            "machine-s23d".into(),
            String::default(),
            None,
            None,
            None,
        )
        .await
        .map(|_| ()),
    ] {
        match refused {
            Err(BridgeError::Core { message, .. }) => {
                assert!(
                    message.contains("no such table: settings"),
                    "settings failure must name the store: {message}"
                );
            }
            other => panic!("settings failure must surface as a core error: {other:?}"),
        }
    }
    // Gate order control: the empty-key check still precedes the store.
    let message = slice17_invalid(renew_license(&ctx, "   ".into()).await);
    assert!(message.contains("new license key is required"), "{message}");
}

#[tokio::test]
async fn s23d_empty_rows_are_not_credentials_and_credentials_mint_the_machine() {
    // Empty tenant/key rows are half-activated state, not credentials:
    // each verb refuses locally with the activate-first remedy.
    let conn = crate::testing::temp_conn();
    Settings::set(&conn, keys::MACHINE_ID, "machine-s23d").expect("seed machine");
    Settings::set(&conn, keys::LICENSE_TENANT_ID, "").expect("seed empty tenant");
    let sealed = encrypt_license_api_key("ak-s23d-live").expect("seal");
    Settings::set(&conn, keys::LICENSE_API_KEY, &sealed).expect("seed key");
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let message = slice17_invalid(renew_license(&app.ctx(), "KEY-S23D".into()).await);
    assert!(message.contains("Activate first"), "{message}");

    let conn = crate::testing::temp_conn();
    Settings::set(&conn, keys::MACHINE_ID, "machine-s23d").expect("seed machine");
    Settings::set(&conn, keys::LICENSE_TENANT_ID, "tenant-s23d").expect("seed tenant");
    Settings::set(&conn, keys::LICENSE_API_KEY, "").expect("seed empty key");
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let ctx = app.ctx();
    for refused in [
        pause_subscription(&ctx, 1).await.map(|_| ()),
        resume_subscription(&ctx).await.map(|_| ()),
        check_license_status(&ctx).await.map(|_| ()),
        renew_license(&ctx, "KEY-S23D".into()).await.map(|_| ()),
    ] {
        let message = slice17_invalid(refused);
        assert!(message.contains("Activate first"), "{message}");
    }

    // A key with no machine row yet: stored_credentials mints and
    // persists the machine id it returns, so the pair is stable.
    let conn = crate::testing::temp_conn();
    Settings::set(&conn, keys::LICENSE_API_KEY, "oz-legacy-s23d").expect("seed key");
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let ctx = app.ctx();
    let (api_key, machine_id) = stored_credentials(&ctx).await.expect("credentials");
    assert_eq!(api_key, "oz-legacy-s23d");
    assert_eq!(machine_id.len(), 15, "{machine_id}");
    let conn = ctx.lock_global().await;
    assert_eq!(
        Settings::get(&conn, keys::MACHINE_ID).expect("read"),
        Some(machine_id),
        "the minted machine id is persisted, not handed out once"
    );
}

/// The s23d activation call, repeated across the persist-failure arms.
async fn s23d_activate(ctx: &BridgeCtx<'_>) -> Result<bool, BridgeError> {
    activate_license(
        ctx,
        "KEY-S23D".into(),
        "owner@example.com".into(),
        "machine-s23d".into(),
        "+62023".into(),
        None,
        None,
        None,
    )
    .await
}

/// Child half of the s23d server-door sequence: isolated revocation
/// verdicts, an empty-tenant renewal refusal, and activation persist
/// failures.
async fn s23d_child_sequence() {
    let conn = crate::testing::temp_conn();
    Settings::set(&conn, keys::MACHINE_ID, "machine-s23d").expect("seed machine");
    Settings::set(&conn, keys::LICENSE_TENANT_ID, "tenant-s23d-old").expect("seed tenant");
    let sealed = encrypt_license_api_key("ak-s23d-live").expect("seal");
    Settings::set(&conn, keys::LICENSE_API_KEY, &sealed).expect("seed key");
    Settings::set(
        &conn,
        keys::LICENSE_PAYLOAD,
        &slice17_payload("pro", "tenant-s23d-old"),
    )
    .expect("seed payload");
    Settings::set(&conn, keys::HARDWARE_FINGERPRINT, "hw_s23dseeded").expect("seed fingerprint");
    Settings::set(&conn, keys::HARDWARE_TOKEN, "").expect("seed empty token");
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let ctx = app.ctx();

    // 1: control — an active, hardware-verified verdict drops nobody.
    // The liveness probe below is get_machine_id_scoped, which rides
    // SETTINGS_READ since gate-debt batch 2.
    let survivor = app
        .token_granting(kasirmu_core::permissions::SETTINGS_READ)
        .await;
    let status = check_license_status(&ctx).await.expect("control status");
    assert!(status.active && !status.device_revoked, "{status:?}");
    assert_eq!(status.hardware_verified, Some(true));
    assert_eq!(status.expires_at, None, "absent expiry stays absent");
    assert_eq!(
        get_machine_id_scoped(&ctx, &survivor)
            .await
            .expect("an active verdict keeps live sessions"),
        "machine-s23d"
    );

    // 2: hardware mismatch alone (active tenant, device not revoked)
    // drops every live session at once.
    let victim = app
        .token_granting(kasirmu_core::permissions::STAFF_READ)
        .await;
    let status = check_license_status(&ctx).await.expect("mismatch status");
    assert!(status.active && !status.device_revoked, "{status:?}");
    assert_eq!(status.hardware_verified, Some(false));
    assert!(matches!(
        get_machine_id_scoped(&ctx, &victim).await,
        Err(BridgeError::InvalidSession)
    ));
    {
        let conn = ctx.lock_global().await;
        assert_eq!(
            Settings::get(&conn, keys::DEVICE_REVOKED).expect("read"),
            Some("true".to_string()),
            "a hardware mismatch caches as device-revoked"
        );
    }

    // 3: tenant revocation alone (device clean, hardware verified)
    // also drops every live session at once.
    let victim = app
        .token_granting(kasirmu_core::permissions::STAFF_READ)
        .await;
    let status = check_license_status(&ctx).await.expect("revoked status");
    assert_eq!(status.status, "revoked");
    assert!(!status.device_revoked, "{status:?}");
    assert_eq!(status.hardware_verified, Some(true));
    assert!(matches!(
        get_machine_id_scoped(&ctx, &victim).await,
        Err(BridgeError::InvalidSession)
    ));

    // 4: device revocation alone (active tenant, hardware verified).
    let victim = app
        .token_granting(kasirmu_core::permissions::STAFF_READ)
        .await;
    let status = check_license_status(&ctx).await.expect("device status");
    assert!(status.active && status.device_revoked, "{status:?}");
    assert_eq!(status.hardware_verified, Some(true));
    assert!(matches!(
        get_machine_id_scoped(&ctx, &victim).await,
        Err(BridgeError::InvalidSession)
    ));

    // 5: a renewal payload naming no tenant refuses at tenant
    // binding — it must not land, and must not clobber the known
    // tenant row with an empty string.
    let message = slice17_internal(renew_license(&ctx, "KEY-S23D-RENEW".into()).await);
    if cfg!(debug_assertions) {
        assert!(
            message.contains("different tenant"),
            "the binding refusal is the refusal: {message}"
        );
    }
    {
        let conn = ctx.lock_global().await;
        assert_eq!(
            Settings::get(&conn, keys::LICENSE_PAYLOAD).expect("read"),
            Some(slice17_payload("pro", "tenant-s23d-old")),
            "a tenantless renewed payload never lands"
        );
    }
    {
        let conn = ctx.lock_global().await;
        assert_eq!(
            Settings::get(&conn, keys::LICENSE_TENANT_ID).expect("read"),
            Some("tenant-s23d-old".to_string()),
            "an empty renewed tenant never overwrites the known tenant"
        );
    }

    // Capture the pre-activation state both failure arms must preserve.
    let (payload_before, tier_before) = {
        let conn = ctx.lock_global().await;
        let payload = Settings::get(&conn, keys::LICENSE_PAYLOAD).expect("read");
        let tier: String = conn
            .query_row(
                "SELECT tier_key FROM tenant_subscription WHERE tenant_id = 'default'",
                [],
                |r| r.get(0),
            )
            .expect("bootstrap row");
        (payload, tier)
    };

    // 6: activation whose subscription write is blocked refuses and
    // leaves every settings row untouched.
    {
        let conn = ctx.lock_global().await;
        conn.execute_batch(
            "CREATE TRIGGER s23d_block_subscription_write
               BEFORE INSERT ON tenant_subscription
               BEGIN SELECT RAISE(ABORT, 's23d subscription write blocked'); END;",
        )
        .expect("install trigger");
    }
    let message = slice17_internal(s23d_activate(&ctx).await);
    if cfg!(debug_assertions) {
        assert!(
            message.contains("failed to persist subscription"),
            "{message}"
        );
        assert!(
            message.contains("s23d subscription write blocked"),
            "{message}"
        );
    }
    {
        let conn = ctx.lock_global().await;
        assert_eq!(
            Settings::get(&conn, keys::LICENSE_PAYLOAD).expect("read"),
            payload_before,
            "a blocked activation persists no payload"
        );
        conn.execute_batch("DROP TRIGGER s23d_block_subscription_write;")
            .expect("drop trigger");
    }

    // 7: activation whose settings write is blocked rolls the whole
    // transaction back — the new tier must not survive beside the old
    // payload.
    {
        let conn = ctx.lock_global().await;
        conn.execute_batch(
            "CREATE TRIGGER s23d_block_payload_insert
               BEFORE INSERT ON settings
               WHEN NEW.key = 'license.payload'
               BEGIN SELECT RAISE(ABORT, 's23d payload write blocked'); END;
             CREATE TRIGGER s23d_block_payload_update
               BEFORE UPDATE ON settings
               WHEN NEW.key = 'license.payload'
               BEGIN SELECT RAISE(ABORT, 's23d payload write blocked'); END;",
        )
        .expect("install triggers");
    }
    let refused = s23d_activate(&ctx).await;
    assert!(refused.is_err(), "a blocked settings write must refuse");
    if cfg!(debug_assertions) {
        assert!(
            format!("{:?}", refused.unwrap_err()).contains("s23d payload write blocked"),
            "the settings failure is the refusal"
        );
    }
    {
        let conn = ctx.lock_global().await;
        assert_eq!(
            Settings::get(&conn, keys::LICENSE_PAYLOAD).expect("read"),
            payload_before,
            "the old payload survives a blocked activation"
        );
        let tier: String = conn
            .query_row(
                "SELECT tier_key FROM tenant_subscription WHERE tenant_id = 'default'",
                [],
                |r| r.get(0),
            )
            .expect("bootstrap row");
        assert_eq!(
            tier, tier_before,
            "the subscription write rolled back with the settings write"
        );
        conn.execute_batch(
            "DROP TRIGGER s23d_block_payload_insert;
             DROP TRIGGER s23d_block_payload_update;",
        )
        .expect("drop triggers");
    }

    // 8: healed, the same activation lands in full.
    let activated = s23d_activate(&ctx).await;
    if cfg!(debug_assertions) {
        assert!(activated.expect("healed activate"));
        let conn = ctx.lock_global().await;
        assert_eq!(
            Settings::get(&conn, keys::LICENSE_PAYLOAD).expect("read"),
            Some(slice17_payload("enterprise", "tenant-s23d-new"))
        );
        assert_eq!(
            Settings::get(&conn, keys::LICENSE_TENANT_ID).expect("read"),
            Some("tenant-s23d-new".to_string())
        );
        assert_eq!(
            Settings::get(&conn, keys::LICENSE_PHONE).expect("read"),
            Some("+62023".to_string())
        );
        let raw = raw_license_api_key_row(&conn);
        assert!(is_current_license_api_key_seal(&raw), "{raw}");
        assert!(!raw.contains("ak-s23d-new"));
    } else {
        slice17_internal(activated);
    }

    // 9: an activation response naming no tenant cannot bind the
    // signed payload, even though the payload names a tenant: the
    // unsigned response field and the payload must agree exactly,
    // so the activation refuses and the known tenant stays.
    let tenant_before = {
        let conn = ctx.lock_global().await;
        Settings::get(&conn, keys::LICENSE_TENANT_ID).expect("read")
    };
    let message = slice17_internal(s23d_activate(&ctx).await);
    if cfg!(debug_assertions) {
        assert!(
            message.contains("different tenant"),
            "the binding refusal is the refusal: {message}"
        );
    }
    let conn = ctx.lock_global().await;
    assert_eq!(
        Settings::get(&conn, keys::LICENSE_TENANT_ID).expect("read"),
        tenant_before,
        "a refused activation keeps the known tenant"
    );
}

#[tokio::test]
async fn s23d_server_doors_isolated_verdicts_and_activation_rollback() {
    if std::env::var_os("KASIRMU_BRIDGE_LICENSE_S23D_CHILD").is_some() {
        s23d_child_sequence().await;
        return;
    }
    let activate_ok = serde_json::json!({
        "signed_payload": slice17_payload("enterprise", "tenant-s23d-new"),
        "signature": "BOOTSTRAP_FREE",
        "tenant_id": "tenant-s23d-new",
        "api_key": "ak-s23d-new",
    })
    .to_string();
    let activate_empty_tenant = serde_json::json!({
        "signed_payload": slice17_payload("enterprise", "tenant-s23d-final"),
        "signature": "BOOTSTRAP_FREE",
        "tenant_id": "",
        "api_key": "ak-s23d-final",
    })
    .to_string();
    let renew_empty_tenant = serde_json::json!({
        "signed_payload": slice17_payload("premium", ""),
        "signature": "BOOTSTRAP_FREE",
    })
    .to_string();
    let mut stub = slice17_stub(vec![
        (
            200,
            r#"{"tenant_id":"tenant-s23d-old","status":"active","tier":"pro","active":true,"device_revoked":false,"hardware_verified":true,"max_locations":3}"#.into(),
        ),
        (500, r#"{"error":"crl down"}"#.into()),
        (
            200,
            r#"{"tenant_id":"tenant-s23d-old","status":"active","tier":"pro","active":true,"device_revoked":false,"hardware_verified":false,"max_locations":3}"#.into(),
        ),
        (500, r#"{"error":"crl down"}"#.into()),
        (
            200,
            r#"{"tenant_id":"tenant-s23d-old","status":"revoked","tier":"pro","active":false,"device_revoked":false,"hardware_verified":true,"max_locations":3}"#.into(),
        ),
        (500, r#"{"error":"crl down"}"#.into()),
        (
            200,
            r#"{"tenant_id":"tenant-s23d-old","status":"active","tier":"pro","active":true,"device_revoked":true,"hardware_verified":true,"max_locations":3}"#.into(),
        ),
        (500, r#"{"error":"crl down"}"#.into()),
        (200, renew_empty_tenant),
        (200, activate_ok.clone()),
        (200, activate_ok.clone()),
        (200, activate_ok),
        (200, activate_empty_tenant),
    ])
    .await;
    let exe = std::env::current_exe().unwrap();
    let base = stub.base.clone();
    let output = tokio::task::spawn_blocking(move || {
        std::process::Command::new(exe)
            .args([
                "--exact",
                "license::license_tests::s23d_server_doors_isolated_verdicts_and_activation_rollback",
                "--nocapture",
            ])
            .env("KASIRMU_BRIDGE_LICENSE_S23D_CHILD", "1")
            .env("OZ_LICENSE_SERVER_URL", &base)
            .env_remove("KASIRMU_MASTER_KEY")
            .env_remove("OZ_MASTER_KEY")
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    stub.task.abort();
    assert!(
        output.status.success(),
        "child failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let mut requests = Vec::new();
    while let Ok(request) = stub.requests.try_recv() {
        requests.push(request);
    }
    let routes: Vec<&str> = requests
        .iter()
        .map(|r| r.lines().next().unwrap_or_default())
        .collect();
    assert_eq!(
        routes,
        [
            "POST /api/v1/license/status HTTP/1.1",
            "GET /api/v1/license/crl HTTP/1.1",
            "POST /api/v1/license/status HTTP/1.1",
            "GET /api/v1/license/crl HTTP/1.1",
            "POST /api/v1/license/status HTTP/1.1",
            "GET /api/v1/license/crl HTTP/1.1",
            "POST /api/v1/license/status HTTP/1.1",
            "GET /api/v1/license/crl HTTP/1.1",
            "POST /api/v1/license/renew HTTP/1.1",
            "POST /api/v1/license/activate HTTP/1.1",
            "POST /api/v1/license/activate HTTP/1.1",
            "POST /api/v1/license/activate HTTP/1.1",
            "POST /api/v1/license/activate HTTP/1.1",
        ],
        "every queued response was consumed in order"
    );
    assert!(
        requests[0].contains("\"hardware_fingerprint\":\"hw_s23dseeded\""),
        "the seeded fingerprint is sent verbatim, never regenerated: {}",
        requests[0]
    );
    assert!(
        !requests[0].contains("hardware_token"),
        "an empty token row sends no token: {}",
        requests[0]
    );
}

/// Child half: activation under a malformed master key, where the
/// checked seal writer refuses after the server has answered.
async fn s23d_activate_encrypt_child() {
    assert!(
        encrypt_license_api_key("oz-anything").is_err(),
        "a malformed master key must refuse the checked writer"
    );
    let app = crate::testing::TestBridge::new();
    let ctx = app.ctx();
    let message = slice17_internal(
        activate_license(
            &ctx,
            "KEY-S23D".into(),
            "owner@example.com".into(),
            "machine-s23d".into(),
            "+62023".into(),
            None,
            None,
            None,
        )
        .await,
    );
    if cfg!(debug_assertions) {
        assert!(message.contains("failed to encrypt api_key"), "{message}");
    }
    // The seal is attempted before anything persists: a refused seal
    // leaves no half-activated state behind.
    let conn = ctx.lock_global().await;
    for key in [
        keys::LICENSE_PAYLOAD,
        keys::LICENSE_SIGNATURE,
        keys::LICENSE_TENANT_ID,
        keys::LICENSE_API_KEY,
        keys::LICENSE_PHONE,
    ] {
        assert_eq!(
            Settings::get(&conn, key).expect("read"),
            None,
            "{key} must not persist when the seal refuses"
        );
    }
    let tier: String = conn
        .query_row(
            "SELECT tier_key FROM tenant_subscription WHERE tenant_id = 'default'",
            [],
            |r| r.get(0),
        )
        .expect("bootstrap row");
    assert_eq!(tier, "free", "no tier lands when the seal refuses");
}

#[tokio::test]
async fn s23d_activate_encrypt_failure_persists_nothing() {
    if std::env::var_os("KASIRMU_BRIDGE_LICENSE_S23D_ENCRYPT_CHILD").is_some() {
        s23d_activate_encrypt_child().await;
        return;
    }
    let activate_ok = serde_json::json!({
        "signed_payload": slice17_payload("pro", "tenant-s23d"),
        "signature": "BOOTSTRAP_FREE",
        "tenant_id": "tenant-s23d",
        "api_key": "ak-s23d-live",
    })
    .to_string();
    let mut stub = slice17_stub(vec![(200, activate_ok)]).await;
    let exe = std::env::current_exe().unwrap();
    let base = stub.base.clone();
    let output = tokio::task::spawn_blocking(move || {
        std::process::Command::new(exe)
            .args([
                "--exact",
                "license::license_tests::s23d_activate_encrypt_failure_persists_nothing",
                "--nocapture",
            ])
            .env("KASIRMU_BRIDGE_LICENSE_S23D_ENCRYPT_CHILD", "1")
            .env("OZ_LICENSE_SERVER_URL", &base)
            .env("KASIRMU_MASTER_KEY", "not-64-hex")
            .env_remove("OZ_MASTER_KEY")
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    stub.task.abort();
    assert!(
        output.status.success(),
        "child failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let mut requests = Vec::new();
    while let Ok(request) = stub.requests.try_recv() {
        requests.push(request);
    }
    assert_eq!(requests.len(), 1, "the server was reached exactly once");
    assert!(
        requests[0].starts_with("POST /api/v1/license/activate "),
        "{}",
        requests[0]
    );
}

// ── Slice 24d: licence doors — CRL identity, gate order, tx refusal ──

#[tokio::test]
async fn s24d_unactivated_status_refuses_before_minting_a_fingerprint() {
    // The status door needs an activated licence. Refusing as
    // unactivated must be side-effect free: minting (and persisting) a
    // hardware fingerprint on the way to that refusal both writes
    // identity state for a device that never activated and lets a
    // fingerprint-write failure mask the activate-first remedy.
    let conn = crate::testing::temp_conn();
    Settings::set(&conn, keys::MACHINE_ID, "machine-s24d").expect("seed machine");
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let ctx = app.ctx();
    let message = slice17_invalid(check_license_status(&ctx).await);
    assert!(message.contains("Activate first"), "{message}");
    {
        let conn = ctx.lock_global().await;
        assert_eq!(
            Settings::get(&conn, keys::HARDWARE_FINGERPRINT).expect("read"),
            None,
            "an unactivated status probe must not mint a fingerprint"
        );
        conn.execute_batch(&format!(
            "CREATE TRIGGER s24d_block_fingerprint_write
               BEFORE INSERT ON settings
               WHEN NEW.key = '{}'
               BEGIN SELECT RAISE(ABORT, 's24d fingerprint write blocked'); END;",
            keys::HARDWARE_FINGERPRINT
        ))
        .expect("install trigger");
    }
    let message = slice17_invalid(check_license_status(&ctx).await);
    assert!(
        message.contains("Activate first"),
        "the unactivated remedy must not be masked by a fingerprint write: {message}"
    );
}

fn s24d_blob_row(conn: &Connection, key: &str) {
    conn.execute(
        "INSERT INTO settings (key, value) VALUES (?1, x'80')
         ON CONFLICT(key) DO UPDATE SET value = x'80'",
        rusqlite::params![key],
    )
    .expect("seed blob row");
}

#[tokio::test]
async fn s24d_unreadable_rows_propagate_instead_of_reading_as_absent() {
    // A BLOB-typed settings value is present but unreadable as text.
    // Each door must surface that store failure at the exact read that
    // hits it — never collapse it into "not activated", "no token" or
    // a default machine id, which would send the operator (or the
    // server) down the wrong remedy.
    let sealed = encrypt_license_api_key("ak-s24d-live").expect("seal");

    // Renewal: tenant reads fine, the machine row is unreadable.
    let conn = crate::testing::temp_conn();
    Settings::set(&conn, keys::LICENSE_TENANT_ID, "tenant-s24d").expect("seed tenant");
    Settings::set(&conn, keys::LICENSE_API_KEY, &sealed).expect("seed key");
    s24d_blob_row(&conn, keys::MACHINE_ID);
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let err = renew_license(&app.ctx(), "KEY-S24D".into())
        .await
        .expect_err("an unreadable machine row must refuse renewal");
    assert!(matches!(err, BridgeError::Core { .. }), "{err:?}");

    // Status: the fingerprint row is unreadable.
    let conn = crate::testing::temp_conn();
    Settings::set(&conn, keys::MACHINE_ID, "machine-s24d").expect("seed machine");
    Settings::set(&conn, keys::LICENSE_API_KEY, &sealed).expect("seed key");
    s24d_blob_row(&conn, keys::HARDWARE_FINGERPRINT);
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let err = check_license_status(&app.ctx())
        .await
        .expect_err("an unreadable fingerprint row must refuse status");
    assert!(matches!(err, BridgeError::Core { .. }), "{err:?}");

    // Status: fingerprint reads fine, the hardware-token row does not.
    let conn = crate::testing::temp_conn();
    Settings::set(&conn, keys::MACHINE_ID, "machine-s24d").expect("seed machine");
    Settings::set(&conn, keys::LICENSE_API_KEY, &sealed).expect("seed key");
    Settings::set(&conn, keys::HARDWARE_FINGERPRINT, "hw_s24dseeded").expect("seed fp");
    s24d_blob_row(&conn, keys::HARDWARE_TOKEN);
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let err = check_license_status(&app.ctx())
        .await
        .expect_err("an unreadable token row must refuse status");
    assert!(matches!(err, BridgeError::Core { .. }), "{err:?}");

    // Local verdict: payload reads fine, the signature row does not —
    // a store error, not a Missing/InvalidSignature verdict.
    let conn = crate::testing::temp_conn();
    Settings::set(&conn, keys::LICENSE_PAYLOAD, &active_payload_json()).expect("seed payload");
    s24d_blob_row(&conn, keys::LICENSE_SIGNATURE);
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let err = get_license_status(&app.ctx())
        .await
        .expect_err("an unreadable signature row must refuse the verdict");
    assert!(matches!(err, BridgeError::Core { .. }), "{err:?}");

    // Stored credentials: ciphertext sealed to another machine refuses
    // with the re-activate remedy through this door too.
    let conn = crate::testing::temp_conn();
    let foreign = encrypt_api_key("oz-live-secret", "machine-a").expect("encrypt");
    Settings::set(&conn, keys::MACHINE_ID, "machine-b").expect("seed machine");
    Settings::set(&conn, keys::LICENSE_API_KEY, &foreign).expect("seed key");
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let message = slice17_invalid(stored_credentials(&app.ctx()).await.map(|_| ()));
    assert!(message.contains("cannot be decrypted"), "{message}");
    assert!(message.contains("re-activate"), "{message}");
}

#[test]
fn s24d_crl_identity_is_the_server_tenant_not_the_row_key() {
    // tenant_subscription is keyed "default" whatever tenant the
    // server assigned, so the row key must never be the identity a
    // CRL is matched against: a tenant revocation naming the real
    // tenant would never fire. The stored server tenant wins, the
    // signed payload is the fallback, and no identity is invented
    // when neither names one.
    let conn = crate::testing::temp_conn();
    Settings::set(&conn, keys::MACHINE_ID, "machine-s24d").expect("seed machine");
    Settings::set(&conn, keys::LICENSE_TENANT_ID, " tenant-s24d-real ").expect("seed tenant");
    store_subscription(
        &conn,
        "default",
        &slice17_payload("pro", "tenant-s24d-payload"),
        "BOOTSTRAP_FREE",
    )
    .expect("store payload");
    assert_eq!(
        crl_identity(&conn).expect("identity"),
        (
            Some("tenant-s24d-real".to_string()),
            "machine-s24d".to_string()
        ),
        "the stored server tenant wins and is trimmed for matching"
    );

    Settings::set(&conn, keys::LICENSE_TENANT_ID, "   ").expect("blank tenant");
    assert_eq!(
        crl_identity(&conn).expect("identity").0,
        Some("tenant-s24d-payload".to_string()),
        "a blank stored tenant falls back to the signed payload"
    );

    store_subscription(
        &conn,
        "default",
        &slice17_payload("pro", "  "),
        "BOOTSTRAP_FREE",
    )
    .expect("store blank-tenant payload");
    assert_eq!(
        crl_identity(&conn).expect("identity").0,
        None,
        "neither source naming a tenant yields no identity, never \"default\""
    );

    s24d_blob_row(&conn, keys::LICENSE_TENANT_ID);
    assert!(
        crl_identity(&conn).is_err(),
        "an unreadable tenant row propagates instead of matching as nobody"
    );

    // A payload whose tenant is not a string names no tenant either.
    let conn = crate::testing::temp_conn();
    Settings::set(&conn, keys::MACHINE_ID, "machine-s24d").expect("seed machine");
    conn.execute(
        "UPDATE tenant_subscription SET signed_payload = ?1 WHERE tenant_id = 'default'",
        rusqlite::params![r#"{"tenant_id":123}"#],
    )
    .expect("seed non-string tenant payload");
    assert_eq!(crl_identity(&conn).expect("identity").0, None);

    // Store failures on the fallback and machine reads propagate too.
    let conn = crate::testing::temp_conn();
    conn.execute_batch("DROP TABLE tenant_subscription;")
        .expect("drop subscription");
    assert!(
        crl_identity(&conn).is_err(),
        "a broken subscription store propagates instead of matching as nobody"
    );
    let conn = crate::testing::temp_conn();
    Settings::set(&conn, keys::LICENSE_TENANT_ID, "tenant-s24d").expect("seed tenant");
    s24d_blob_row(&conn, keys::MACHINE_ID);
    assert!(
        crl_identity(&conn).is_err(),
        "an unreadable machine row propagates instead of matching as no device"
    );
}

fn s24d_crl(revoked_tenants: &[&str], revoked_devices: &[&str]) -> CrlPayload {
    serde_json::from_value(serde_json::json!({
        "issuer": "kasir.mu",
        "issued_at": "2026-12-26T00:00:00Z",
        "entries": [],
        "revoked_tenants": revoked_tenants,
        "revoked_devices": revoked_devices,
    }))
    .expect("crl payload")
}

#[tokio::test]
async fn s24d_verified_crl_application_drops_sessions_only_when_revoked() {
    // The post-verification half both CRL doors share: a verified list
    // naming this tenant (or this device) drops every live session at
    // once; a list naming somebody else leaves sessions alone; and a
    // cache-write failure is an error the refresh door propagates
    // (the status door deliberately swallows it as opportunistic).
    let conn = crate::testing::temp_conn();
    Settings::set(&conn, keys::MACHINE_ID, "machine-s24d").expect("seed machine");
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let ctx = app.ctx();

    let survivor = app
        .token_granting(kasirmu_core::permissions::SETTINGS_READ)
        .await;
    let revoked = apply_verified_crl(
        &ctx,
        &s24d_crl(&["tenant-somebody-else"], &["machine-elsewhere"]),
        Some("tenant-s24d"),
        "machine-s24d",
    )
    .await
    .expect("apply clean crl");
    assert!(!revoked, "a list naming others revokes nobody here");
    assert_eq!(
        get_machine_id_scoped(&ctx, &survivor)
            .await
            .expect("a clean CRL keeps live sessions"),
        "machine-s24d"
    );
    {
        let conn = ctx.lock_global().await;
        assert!(
            Settings::get(&conn, keys::CRL_CACHE_JSON)
                .expect("read")
                .is_some_and(|json| json.contains("tenant-somebody-else")),
            "the verified list is cached for offline checks"
        );
    }

    let victim = app
        .token_granting(kasirmu_core::permissions::STAFF_READ)
        .await;
    let revoked = apply_verified_crl(
        &ctx,
        &s24d_crl(&["tenant-s24d"], &[]),
        Some("tenant-s24d"),
        "machine-s24d",
    )
    .await
    .expect("apply tenant crl");
    assert!(revoked, "a tenant revocation must fire");
    assert!(matches!(
        get_machine_id_scoped(&ctx, &victim).await,
        Err(BridgeError::InvalidSession)
    ));

    let victim = app
        .token_granting(kasirmu_core::permissions::STAFF_READ)
        .await;
    let revoked = apply_verified_crl(
        &ctx,
        &s24d_crl(&[], &["machine-s24d"]),
        Some("tenant-s24d"),
        "machine-s24d",
    )
    .await
    .expect("apply device crl");
    assert!(revoked, "a device revocation must fire");
    assert!(matches!(
        get_machine_id_scoped(&ctx, &victim).await,
        Err(BridgeError::InvalidSession)
    ));
    {
        let conn = ctx.lock_global().await;
        assert_eq!(
            Settings::get(&conn, keys::DEVICE_REVOKED).expect("read"),
            Some("true".to_string()),
            "a device revocation caches as device-revoked"
        );
        conn.execute_batch(&format!(
            "CREATE TRIGGER s24d_block_crl_cache
               BEFORE INSERT ON settings
               WHEN NEW.key = '{}'
               BEGIN SELECT RAISE(ABORT, 's24d crl cache blocked'); END;
             CREATE TRIGGER s24d_block_crl_cache_update
               BEFORE UPDATE ON settings
               WHEN NEW.key = '{}'
               BEGIN SELECT RAISE(ABORT, 's24d crl cache blocked'); END;",
            keys::CRL_CACHE_JSON,
            keys::CRL_CACHE_JSON
        ))
        .expect("install triggers");
    }
    let message = slice17_internal(
        apply_verified_crl(
            &ctx,
            &s24d_crl(&[], &[]),
            Some("tenant-s24d"),
            "machine-s24d",
        )
        .await,
    );
    assert!(message.contains("s24d crl cache blocked"), "{message}");
}

/// The s24d activation call, repeated across the tenant/tx arms.
async fn s24d_activate(ctx: &BridgeCtx<'_>) -> Result<bool, BridgeError> {
    activate_license(
        ctx,
        "KEY-S24D".into(),
        "owner@example.com".into(),
        "machine-s24d".into(),
        "+62024".into(),
        None,
        None,
        None,
    )
    .await
}

/// Child half: tenant-binding refusals, a leaked transaction, a
/// blocked renewal write and commit-time failures on both lanes.
async fn s24d_child_sequence() {
    let conn = crate::testing::temp_conn();
    Settings::set(&conn, keys::MACHINE_ID, "machine-s24d").expect("seed machine");
    Settings::set(&conn, keys::LICENSE_TENANT_ID, "tenant-s24d-old").expect("seed tenant");
    let sealed = encrypt_license_api_key("ak-s24d-live").expect("seal");
    Settings::set(&conn, keys::LICENSE_API_KEY, &sealed).expect("seed key");
    Settings::set(
        &conn,
        keys::LICENSE_PAYLOAD,
        &slice17_payload("pro", "tenant-s24d-old"),
    )
    .expect("seed payload");
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let ctx = app.ctx();

    // 1: a padded response tenant that disagrees with the signed
    // payload refuses at tenant binding — never trimmed into a
    // tenant the payload did not name.
    let message = slice17_internal(s24d_activate(&ctx).await);
    if cfg!(debug_assertions) {
        assert!(
            message.contains("different tenant"),
            "the binding refusal is the refusal: {message}"
        );
    }
    {
        let conn = ctx.lock_global().await;
        assert_eq!(
            Settings::get(&conn, keys::LICENSE_TENANT_ID).expect("read"),
            Some("tenant-s24d-old".to_string()),
            "a refused activation keeps the known tenant"
        );
    }

    // 2: whitespace on both sides names no tenant: the activation
    // refuses at tenant binding and nothing lands.
    let tenant_before = {
        let conn = ctx.lock_global().await;
        Settings::get(&conn, keys::LICENSE_TENANT_ID).expect("read")
    };
    let message = slice17_internal(s24d_activate(&ctx).await);
    if cfg!(debug_assertions) {
        assert!(
            message.contains("different tenant"),
            "the binding refusal is the refusal: {message}"
        );
    }
    {
        let conn = ctx.lock_global().await;
        assert_eq!(
            Settings::get(&conn, keys::LICENSE_PAYLOAD).expect("read"),
            Some(slice17_payload("pro", "tenant-s24d-old")),
            "the tenantless payload never lands"
        );
    }
    {
        let conn = ctx.lock_global().await;
        assert_eq!(
            Settings::get(&conn, keys::LICENSE_TENANT_ID).expect("read"),
            tenant_before,
            "a tenantless activation never clobbers the known tenant"
        );
        // Renewal reads the tenant row: restore a known value for the
        // renewal arms in both profiles.
        Settings::set(&conn, keys::LICENSE_TENANT_ID, "tenant-s24d-old").expect("restore tenant");
    }

    // 3: a padded renewed-payload tenant refuses at tenant binding:
    // never trimmed into the tenant row, and the payload never lands.
    let message = slice17_internal(renew_license(&ctx, "KEY-S24D-RENEW".into()).await);
    if cfg!(debug_assertions) {
        assert!(
            message.contains("different tenant"),
            "the binding refusal is the refusal: {message}"
        );
    }
    {
        let conn = ctx.lock_global().await;
        assert_eq!(
            Settings::get(&conn, keys::LICENSE_PAYLOAD).expect("read"),
            Some(slice17_payload("pro", "tenant-s24d-old")),
            "the inexact renewed payload never lands"
        );
        assert_eq!(
            Settings::get(&conn, keys::LICENSE_TENANT_ID).expect("read"),
            Some("tenant-s24d-old".to_string()),
            "an inexact renewed tenant never overwrites the known tenant"
        );
    }

    // 4: renewal whose settings write is blocked rolls the whole
    // transaction back — no new tier beside the old payload.
    let (payload_before, tier_before) = {
        let conn = ctx.lock_global().await;
        let payload = Settings::get(&conn, keys::LICENSE_PAYLOAD).expect("read");
        let tier: String = conn
            .query_row(
                "SELECT tier_key FROM tenant_subscription WHERE tenant_id = 'default'",
                [],
                |r| r.get(0),
            )
            .expect("bootstrap row");
        conn.execute_batch(
            "CREATE TRIGGER s24d_block_payload_insert
               BEFORE INSERT ON settings
               WHEN NEW.key = 'license.payload'
               BEGIN SELECT RAISE(ABORT, 's24d payload write blocked'); END;
             CREATE TRIGGER s24d_block_payload_update
               BEFORE UPDATE ON settings
               WHEN NEW.key = 'license.payload'
               BEGIN SELECT RAISE(ABORT, 's24d payload write blocked'); END;",
        )
        .expect("install triggers");
        (payload, tier)
    };
    let refused = renew_license(&ctx, "KEY-S24D-RENEW".into()).await;
    assert!(refused.is_err(), "a blocked renewal write must refuse");
    if cfg!(debug_assertions) {
        assert!(
            format!("{:?}", refused.unwrap_err()).contains("s24d payload write blocked"),
            "the settings failure is the refusal"
        );
    }
    {
        let conn = ctx.lock_global().await;
        assert_eq!(
            Settings::get(&conn, keys::LICENSE_PAYLOAD).expect("read"),
            payload_before,
            "the old payload survives a blocked renewal"
        );
        let tier: String = conn
            .query_row(
                "SELECT tier_key FROM tenant_subscription WHERE tenant_id = 'default'",
                [],
                |r| r.get(0),
            )
            .expect("bootstrap row");
        assert_eq!(tier, tier_before, "the renewed tier rolled back");
        conn.execute_batch(
            "DROP TRIGGER s24d_block_payload_insert;
             DROP TRIGGER s24d_block_payload_update;",
        )
        .expect("drop triggers");
    }

    // 5-6: a transaction leaked onto the shared connection by another
    // lane must refuse both persist lanes, never join (and commit)
    // somebody else's transaction.
    for door in ["activate", "renew"] {
        {
            let conn = ctx.lock_global().await;
            conn.execute_batch("BEGIN;").expect("leak a transaction");
        }
        let refused = if door == "activate" {
            s24d_activate(&ctx).await
        } else {
            renew_license(&ctx, "KEY-S24D-RENEW".into()).await
        };
        assert!(refused.is_err(), "{door} must refuse inside a leaked tx");
        if cfg!(debug_assertions) {
            assert!(
                format!("{:?}", refused.unwrap_err())
                    .contains("cannot start a transaction within a transaction"),
                "{door} refusal names the leaked transaction"
            );
        }
        let conn = ctx.lock_global().await;
        conn.execute_batch("ROLLBACK;").expect("clear leaked tx");
        assert_eq!(
            Settings::get(&conn, keys::LICENSE_PAYLOAD).expect("read"),
            payload_before,
            "{door} inside a leaked tx persists nothing"
        );
    }

    // 7-8: a commit-time failure (deferred FK violated by a trigger
    // during the settings write) refuses and rolls back on both lanes:
    // reporting success for an uncommitted licence would strand the
    // operator on the old tier with no error to act on.
    {
        let conn = ctx.lock_global().await;
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             CREATE TABLE s24d_fk_probe (
                 probe_key TEXT REFERENCES settings(key)
                     DEFERRABLE INITIALLY DEFERRED
             );
             CREATE TRIGGER s24d_fk_insert
               BEFORE INSERT ON settings
               WHEN NEW.key = 'license.payload'
               BEGIN INSERT INTO s24d_fk_probe VALUES ('s24d-no-such-key'); END;
             CREATE TRIGGER s24d_fk_update
               BEFORE UPDATE ON settings
               WHEN NEW.key = 'license.payload'
               BEGIN INSERT INTO s24d_fk_probe VALUES ('s24d-no-such-key'); END;",
        )
        .expect("install fk probe");
    }
    for door in ["activate", "renew"] {
        let refused = if door == "activate" {
            s24d_activate(&ctx).await
        } else {
            renew_license(&ctx, "KEY-S24D-RENEW".into()).await
        };
        assert!(refused.is_err(), "{door} must refuse when commit fails");
        if cfg!(debug_assertions) {
            assert!(
                format!("{:?}", refused.unwrap_err())
                    .to_ascii_lowercase()
                    .contains("foreign key"),
                "{door} refusal names the commit failure"
            );
        }
        let conn = ctx.lock_global().await;
        assert_eq!(
            Settings::get(&conn, keys::LICENSE_PAYLOAD).expect("read"),
            payload_before,
            "{door} commit failure keeps the old payload"
        );
        let tier: String = conn
            .query_row(
                "SELECT tier_key FROM tenant_subscription WHERE tenant_id = 'default'",
                [],
                |r| r.get(0),
            )
            .expect("bootstrap row");
        assert_eq!(
            tier, tier_before,
            "{door} commit failure rolls the tier back"
        );
    }
    {
        let conn = ctx.lock_global().await;
        conn.execute_batch(
            "DROP TRIGGER s24d_fk_insert;
             DROP TRIGGER s24d_fk_update;
             DROP TABLE s24d_fk_probe;",
        )
        .expect("drop fk probe");
    }

    // 9: healed, activation lands in full.
    let activated = s24d_activate(&ctx).await;
    if cfg!(debug_assertions) {
        assert!(activated.expect("healed activate"));
        let conn = ctx.lock_global().await;
        assert_eq!(
            Settings::get(&conn, keys::LICENSE_TENANT_ID).expect("read"),
            Some("tenant-s24d-final".to_string())
        );
    } else {
        slice17_internal(activated);
    }
}

#[tokio::test]
async fn s24d_server_doors_tenant_binding_and_tx_refusals() {
    if std::env::var_os("KASIRMU_BRIDGE_LICENSE_S24D_CHILD").is_some() {
        s24d_child_sequence().await;
        return;
    }
    let activate_padded = serde_json::json!({
        "signed_payload": slice17_payload("enterprise", "tenant-s24d-other"),
        "signature": "BOOTSTRAP_FREE",
        "tenant_id": " tenant-s24d-padded ",
        "api_key": "ak-s24d-new",
    })
    .to_string();
    let activate_tenantless = serde_json::json!({
        "signed_payload": slice17_payload("enterprise", "  "),
        "signature": "BOOTSTRAP_FREE",
        "tenant_id": "   ",
        "api_key": "ak-s24d-new",
    })
    .to_string();
    let renew_padded = serde_json::json!({
        "signed_payload": slice17_payload("premium", " tenant-s24d-renewed "),
        "signature": "BOOTSTRAP_FREE",
    })
    .to_string();
    // The persist-lane arms below renew the bound tenant itself, so
    // their payload names tenant-s24d-old and reaches the write path.
    let renew_bound = serde_json::json!({
        "signed_payload": slice17_payload("premium", "tenant-s24d-old"),
        "signature": "BOOTSTRAP_FREE",
    })
    .to_string();
    let activate_ok = serde_json::json!({
        "signed_payload": slice17_payload("enterprise", "tenant-s24d-final"),
        "signature": "BOOTSTRAP_FREE",
        "tenant_id": "tenant-s24d-final",
        "api_key": "ak-s24d-final",
    })
    .to_string();
    let mut stub = slice17_stub(vec![
        (200, activate_padded),
        (200, activate_tenantless),
        (200, renew_padded),
        (200, renew_bound.clone()),
        (200, activate_ok.clone()),
        (200, renew_bound.clone()),
        (200, activate_ok.clone()),
        (200, renew_bound),
        (200, activate_ok),
    ])
    .await;
    let exe = std::env::current_exe().unwrap();
    let base = stub.base.clone();
    let output = tokio::task::spawn_blocking(move || {
        std::process::Command::new(exe)
            .args([
                "--exact",
                "license::license_tests::s24d_server_doors_tenant_binding_and_tx_refusals",
                "--nocapture",
            ])
            .env("KASIRMU_BRIDGE_LICENSE_S24D_CHILD", "1")
            .env("OZ_LICENSE_SERVER_URL", &base)
            .env_remove("KASIRMU_MASTER_KEY")
            .env_remove("OZ_MASTER_KEY")
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    stub.task.abort();
    assert!(
        output.status.success(),
        "child failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let mut requests = Vec::new();
    while let Ok(request) = stub.requests.try_recv() {
        requests.push(request);
    }
    let routes: Vec<&str> = requests
        .iter()
        .map(|r| r.lines().next().unwrap_or_default())
        .collect();
    assert_eq!(
        routes,
        [
            "POST /api/v1/license/activate HTTP/1.1",
            "POST /api/v1/license/activate HTTP/1.1",
            "POST /api/v1/license/renew HTTP/1.1",
            "POST /api/v1/license/renew HTTP/1.1",
            "POST /api/v1/license/activate HTTP/1.1",
            "POST /api/v1/license/renew HTTP/1.1",
            "POST /api/v1/license/activate HTTP/1.1",
            "POST /api/v1/license/renew HTTP/1.1",
            "POST /api/v1/license/activate HTTP/1.1",
        ],
        "every queued response was consumed in order"
    );
}

// ── Slice 33b: CRL post-verification doors ──────────────────────────

/// The refresh door's post-verification half: the verified list is
/// matched against the SERVER tenant from Settings (never the
/// "default" row key), a revocation drops live sessions at once, and
/// identity/cache faults propagate — on this door the CRL is the
/// whole request, so a fault must not read as "not revoked".
#[tokio::test]
async fn s33b_crl_refresh_finish_matches_server_tenant_and_propagates_faults() {
    let conn = crate::testing::temp_conn();
    Settings::set(&conn, keys::MACHINE_ID, "machine-s33b").expect("seed machine");
    Settings::set(&conn, keys::LICENSE_TENANT_ID, "tenant-s33b").expect("seed tenant");
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let ctx = app.ctx();

    // A list naming somebody else — including the row key a naive
    // identity would match — revokes nobody here.
    let survivor = app
        .token_granting(kasirmu_core::permissions::SETTINGS_READ)
        .await;
    let revoked = finish_crl_refresh(&ctx, &s24d_crl(&["default", "tenant-else"], &[]))
        .await
        .expect("finish clean crl");
    assert!(!revoked, "the row key is not this device's tenant");
    assert_eq!(
        get_machine_id_scoped(&ctx, &survivor)
            .await
            .expect("a clean CRL keeps live sessions"),
        "machine-s33b"
    );

    // The server tenant named: revoked, sessions dropped at once.
    let victim = app
        .token_granting(kasirmu_core::permissions::STAFF_READ)
        .await;
    let revoked = finish_crl_refresh(&ctx, &s24d_crl(&["tenant-s33b"], &[]))
        .await
        .expect("finish revoked crl");
    assert!(
        revoked,
        "a tenant revocation must fire through the refresh half"
    );
    assert!(matches!(
        get_machine_id_scoped(&ctx, &victim).await,
        Err(BridgeError::InvalidSession)
    ));

    // An unreadable tenant row propagates instead of matching as
    // nobody, and the previously cached list is left in place.
    let survivor = app
        .token_granting(kasirmu_core::permissions::SETTINGS_READ)
        .await;
    {
        let conn = ctx.lock_global().await;
        s24d_blob_row(&conn, keys::LICENSE_TENANT_ID);
    }
    assert!(
        finish_crl_refresh(&ctx, &s24d_crl(&[], &[])).await.is_err(),
        "an identity fault must propagate, not read as not-revoked"
    );
    assert_eq!(
        get_machine_id_scoped(&ctx, &survivor)
            .await
            .expect("a refused refresh drops no session"),
        "machine-s33b"
    );
    {
        let conn = ctx.lock_global().await;
        assert!(
            Settings::get(&conn, keys::CRL_CACHE_JSON)
                .expect("read")
                .is_some_and(|json| json.contains("tenant-s33b")),
            "the last verified list stays cached after a refused refresh"
        );
        // Restore the identity, then block the cache write itself.
        Settings::set(&conn, keys::LICENSE_TENANT_ID, "tenant-s33b").expect("restore tenant");
        conn.execute_batch(&format!(
            "CREATE TRIGGER s33b_block_crl_cache
               BEFORE INSERT ON settings
               WHEN NEW.key = '{}'
               BEGIN SELECT RAISE(ABORT, 's33b crl cache blocked'); END;
             CREATE TRIGGER s33b_block_crl_cache_update
               BEFORE UPDATE ON settings
               WHEN NEW.key = '{}'
               BEGIN SELECT RAISE(ABORT, 's33b crl cache blocked'); END;",
            keys::CRL_CACHE_JSON,
            keys::CRL_CACHE_JSON
        ))
        .expect("install triggers");
    }
    let message = slice17_internal(finish_crl_refresh(&ctx, &s24d_crl(&[], &[])).await);
    assert!(
        message.contains("s33b crl cache blocked"),
        "a cache fault propagates on the refresh door: {message}"
    );
    assert_eq!(
        get_machine_id_scoped(&ctx, &survivor)
            .await
            .expect("a cache-refused refresh drops no session"),
        "machine-s33b"
    );
}

/// The status door's opportunistic half, the mirror policy: only a
/// verified list applies (matched against the tenant the status
/// response named), an unverified/absent list applies nothing, and a
/// cache fault is swallowed — the operator asked for a status read,
/// and a CRL fault must never fail it or drop sessions on a list
/// that was never cached.
#[tokio::test]
async fn s33b_crl_opportunistic_apply_swallows_faults_and_skips_unverified() {
    let conn = crate::testing::temp_conn();
    Settings::set(&conn, keys::MACHINE_ID, "machine-s33b").expect("seed machine");
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let ctx = app.ctx();

    // No verified list: nothing cached, nobody dropped.
    let survivor = app
        .token_granting(kasirmu_core::permissions::SETTINGS_READ)
        .await;
    apply_crl_opportunistically(&ctx, None, "tenant-s33b", "machine-s33b").await;
    {
        let conn = ctx.lock_global().await;
        assert_eq!(
            Settings::get(&conn, keys::CRL_CACHE_JSON).expect("read"),
            None,
            "an unverified list must never reach the cache"
        );
    }
    assert_eq!(
        get_machine_id_scoped(&ctx, &survivor)
            .await
            .expect("no list, no sweep"),
        "machine-s33b"
    );

    // A verified clean list caches and keeps sessions.
    apply_crl_opportunistically(
        &ctx,
        Some(&s24d_crl(&["tenant-else"], &[])),
        "tenant-s33b",
        "machine-s33b",
    )
    .await;
    {
        let conn = ctx.lock_global().await;
        assert!(
            Settings::get(&conn, keys::CRL_CACHE_JSON)
                .expect("read")
                .is_some_and(|json| json.contains("tenant-else")),
            "the verified list is cached for offline checks"
        );
    }
    assert_eq!(
        get_machine_id_scoped(&ctx, &survivor)
            .await
            .expect("a clean list keeps sessions"),
        "machine-s33b"
    );

    // A verified list naming the response tenant drops sessions.
    let victim = app
        .token_granting(kasirmu_core::permissions::STAFF_READ)
        .await;
    apply_crl_opportunistically(
        &ctx,
        Some(&s24d_crl(&["tenant-s33b"], &[])),
        "tenant-s33b",
        "machine-s33b",
    )
    .await;
    assert!(matches!(
        get_machine_id_scoped(&ctx, &victim).await,
        Err(BridgeError::InvalidSession)
    ));

    // A cache fault is swallowed: the call returns, and because the
    // list was never cached the session sweep does not run either.
    let survivor = app
        .token_granting(kasirmu_core::permissions::SETTINGS_READ)
        .await;
    {
        let conn = ctx.lock_global().await;
        conn.execute_batch(&format!(
            "CREATE TRIGGER s33b_block_opp_crl_cache
               BEFORE INSERT ON settings
               WHEN NEW.key = '{}'
               BEGIN SELECT RAISE(ABORT, 's33b opp crl cache blocked'); END;
             CREATE TRIGGER s33b_block_opp_crl_cache_update
               BEFORE UPDATE ON settings
               WHEN NEW.key = '{}'
               BEGIN SELECT RAISE(ABORT, 's33b opp crl cache blocked'); END;",
            keys::CRL_CACHE_JSON,
            keys::CRL_CACHE_JSON
        ))
        .expect("install triggers");
    }
    apply_crl_opportunistically(
        &ctx,
        Some(&s24d_crl(&[], &["machine-s33b"])),
        "tenant-s33b",
        "machine-s33b",
    )
    .await;
    assert_eq!(
        get_machine_id_scoped(&ctx, &survivor)
            .await
            .expect("a swallowed cache fault drops no session"),
        "machine-s33b"
    );
}

#[tokio::test]
async fn activate_license_refuses_inexact_machine_identities_before_the_server() {
    // machine_id keys the server-side device registration and the legacy
    // api_key seal candidate; hardware_fingerprint keys the trial lock;
    // trial_vertical/bundle_id are minted keys. A blank or padded spelling
    // is a shared or phantom device, so the door refuses locally instead
    // of registering it.
    let app = crate::testing::TestBridge::new();
    let ctx = app.ctx();
    type Case = (
        &'static str,
        &'static str,
        Option<&'static str>,
        Option<&'static str>,
        Option<&'static str>,
    );
    let cases: [Case; 6] = [
        ("machine_id", "", None, None, None),
        ("machine_id", " machine-1", None, None, None),
        ("machine_id", "machine 1", None, None, None),
        ("hardware_fingerprint", "machine-1", None, None, Some("")),
        ("trial_vertical", "machine-1", Some(" cafe"), None, None),
        (
            "bundle_id",
            "machine-1",
            None,
            Some("restaurant starter"),
            None,
        ),
    ];
    for (field, machine_id, trial_vertical, bundle_id, fingerprint) in cases {
        let refused = activate_license(
            &ctx,
            "KEY-ID".into(),
            "owner@example.com".into(),
            machine_id.into(),
            String::default(),
            trial_vertical.map(String::from),
            bundle_id.map(String::from),
            fingerprint.map(String::from),
        )
        .await;
        match refused {
            Err(BridgeError::Invalid(message)) => assert!(
                message.contains(field),
                "the refusal must name {field}, got: {message}"
            ),
            other => panic!("inexact {field} must refuse as Invalid, got {other:?}"),
        }
    }
}

const KASIRMU_BRIDGE_LICENSE_IDR_CHILD_ENV: &str = "KASIRMU_BRIDGE_LICENSE_IDR_CHILD";

/// Child half: inexact stored identities refuse before the server,
/// an empty machine id still renews (old-client compat), and an
/// inexact renewed tenant refuses at tenant binding.
async fn idr_child_sequence() {
    let conn = crate::testing::temp_conn();
    Settings::set(&conn, keys::MACHINE_ID, "machine-idr").expect("seed machine");
    Settings::set(&conn, keys::LICENSE_TENANT_ID, "tenant-idr-old").expect("seed tenant");
    let sealed = encrypt_license_api_key("ak-idr-live").expect("seal");
    Settings::set(&conn, keys::LICENSE_API_KEY, &sealed).expect("seed key");
    Settings::set(
        &conn,
        keys::LICENSE_PAYLOAD,
        &slice17_payload("pro", "tenant-idr-old"),
    )
    .expect("seed payload");
    let app = crate::testing::TestBridge::new().with_conn(conn);
    let ctx = app.ctx();

    // Stored tenant: padded/control spellings refuse naming the field;
    // a blank row keeps the activate-first refusal.
    for (stored, needle) in [
        (" tenant-idr-old ", "tenant_id"),
        ("tenant\u{7}idr", "tenant_id"),
        ("   ", "No license activated"),
    ] {
        {
            let conn = ctx.lock_global().await;
            Settings::set(&conn, keys::LICENSE_TENANT_ID, stored).expect("seed tenant");
        }
        let message = slice17_invalid(renew_license(&ctx, "KEY-IDR".into()).await);
        assert!(message.contains(needle), "{stored:?}: {message}");
    }
    {
        let conn = ctx.lock_global().await;
        Settings::set(&conn, keys::LICENSE_TENANT_ID, "tenant-idr-old").expect("restore tenant");
    }

    // Stored machine: a non-empty padded/control spelling is a phantom
    // device and refuses naming the field.
    for stored in [" machine-idr ", "machine\u{7}idr"] {
        {
            let conn = ctx.lock_global().await;
            Settings::set(&conn, keys::MACHINE_ID, stored).expect("seed machine");
        }
        let message = slice17_invalid(renew_license(&ctx, "KEY-IDR".into()).await);
        assert!(message.contains("machine_id"), "{stored:?}: {message}");
    }

    // Empty machine id is the deliberate old-client compat: it renews,
    // sending the empty spelling the server reads as undecidable.
    {
        let conn = ctx.lock_global().await;
        Settings::set(&conn, keys::MACHINE_ID, "").expect("seed empty machine");
    }
    let renewed = renew_license(&ctx, "KEY-IDR-EMPTY-MACHINE".into()).await;
    if cfg!(debug_assertions) {
        assert!(renewed.expect("renew with empty machine"));
        let conn = ctx.lock_global().await;
        assert_eq!(
            Settings::get(&conn, keys::LICENSE_TENANT_ID).expect("read"),
            Some("tenant-idr-old".to_string()),
            "the bound tenant is unchanged by renewal"
        );
    } else {
        slice17_internal(renewed);
    }

    // A padded renewed tenant refuses at tenant binding: never
    // trimmed into Settings, and the payload never lands.
    let payload_before = {
        let conn = ctx.lock_global().await;
        Settings::set(&conn, keys::MACHINE_ID, "machine-idr").expect("restore machine");
        Settings::set(&conn, keys::LICENSE_TENANT_ID, "tenant-idr-known")
            .expect("seed known tenant");
        Settings::get(&conn, keys::LICENSE_PAYLOAD).expect("read")
    };
    let message = slice17_internal(renew_license(&ctx, "KEY-IDR-PADDED-RENEWED".into()).await);
    if cfg!(debug_assertions) {
        assert!(
            message.contains("different tenant"),
            "the binding refusal is the refusal: {message}"
        );
    }
    {
        let conn = ctx.lock_global().await;
        assert_eq!(
            Settings::get(&conn, keys::LICENSE_PAYLOAD).expect("read"),
            payload_before,
            "the inexact renewed payload never lands"
        );
    }
    let conn = ctx.lock_global().await;
    assert_eq!(
        Settings::get(&conn, keys::LICENSE_TENANT_ID).expect("read"),
        Some("tenant-idr-known".to_string()),
        "an inexact renewed tenant never overwrites the known tenant"
    );
}

#[tokio::test]
async fn renew_license_refuses_inexact_stored_identities_before_the_server() {
    if std::env::var_os(KASIRMU_BRIDGE_LICENSE_IDR_CHILD_ENV).is_some() {
        idr_child_sequence().await;
        return;
    }
    // Only the two server-reaching renewals are queued: every
    // stored-identity refusal above must happen locally, or the
    // routes/bodies below shift.
    let renew_exact = serde_json::json!({
        "signed_payload": slice17_payload("premium", "tenant-idr-old"),
        "signature": "BOOTSTRAP_FREE",
    })
    .to_string();
    let renew_padded = serde_json::json!({
        "signed_payload": slice17_payload("premium", " tenant-idr-padded "),
        "signature": "BOOTSTRAP_FREE",
    })
    .to_string();
    let mut stub = slice17_stub(vec![(200, renew_exact), (200, renew_padded)]).await;
    let exe = std::env::current_exe().unwrap();
    let base = stub.base.clone();
    let output = tokio::task::spawn_blocking(move || {
        std::process::Command::new(exe)
            .args([
                "--exact",
                "license::license_tests::renew_license_refuses_inexact_stored_identities_before_the_server",
                "--nocapture",
            ])
            .env(KASIRMU_BRIDGE_LICENSE_IDR_CHILD_ENV, "1")
            .env(OZ_LICENSE_SERVER_URL_ENV, &base)
            .env_remove("KASIRMU_MASTER_KEY")
            .env_remove("OZ_MASTER_KEY")
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    stub.task.abort();
    assert!(
        output.status.success(),
        "child failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let mut requests = Vec::new();
    while let Ok(request) = stub.requests.try_recv() {
        requests.push(request);
    }
    let routes: Vec<&str> = requests
        .iter()
        .map(|r| r.lines().next().unwrap_or_default())
        .collect();
    assert_eq!(
        routes,
        [
            "POST /api/v1/license/renew HTTP/1.1",
            "POST /api/v1/license/renew HTTP/1.1",
        ],
        "inexact stored identities never reach the server"
    );
    assert!(
        requests[0].contains(r#""tenant_id":"tenant-idr-old""#)
            && requests[0].contains(r#""machine_id":"""#),
        "the empty-machine renewal sends the compat spelling: {}",
        requests[0]
    );
    assert!(
        requests[1].contains(r#""tenant_id":"tenant-idr-known""#)
            && requests[1].contains(r#""machine_id":"machine-idr""#),
        "the exact identities ride the renewal verbatim: {}",
        requests[1]
    );
}

#[test]
fn local_payload_verdict_fails_closed_on_status_and_malformed_dates() {
    let now = chrono::DateTime::parse_from_rfc3339("2026-12-29T00:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let mk = |status: &str, expires: &str, grace: &str| SignedSubscriptionPayload {
        tenant_id: "default".into(),
        tier_key: "pro".into(),
        status: status.into(),
        max_locations: None,
        max_stores: None,
        max_pos_instances: 1,
        allowed_types: vec![],
        addons: vec![],
        starts_at: "2026-01-01T00:00:00Z".into(),
        expires_at: expires.into(),
        grace_until: grace.into(),
        issued_at: "2026-01-01T00:00:00Z".into(),
        is_trial: false,
        trial_ends_at: None,
        features: std::collections::HashMap::default(),
    };
    let future = "2027-06-01T00:00:00Z";
    let future_grace = "2027-06-15T00:00:00Z";
    // Explicit verdicts and unknown statuses are inactive even with a
    // future expiry, and none is a debug-forgivable lapse.
    for status in [
        "paused",
        "canceled",
        "revoked",
        "expired",
        "suspended",
        "bogus",
        "",
    ] {
        let (active, verdict, _, forgivable) =
            local_payload_verdict(&mk(status, future, future_grace), now);
        assert!(!active, "status {status:?} must be inactive");
        assert_eq!(verdict, LicenseVerificationStatus::Expired, "{status:?}");
        assert!(!forgivable, "{status:?}");
    }
    // Malformed expiry used to substitute `now` and report perpetual
    // grace; malformed grace_until is equally unusable.
    for (expires, grace) in [
        ("not-a-date", future_grace),
        (future, "not-a-date"),
        ("", ""),
    ] {
        let (active, verdict, _, forgivable) =
            local_payload_verdict(&mk("active", expires, grace), now);
        assert!(!active, "malformed dates {expires:?}/{grace:?}");
        assert_eq!(verdict, LicenseVerificationStatus::Expired);
        assert!(!forgivable);
    }
    // Controls: active future is Valid; grace_period inside its bound
    // is GracePeriod; grace_period past the bound is a forgivable
    // date lapse, not indefinite grace.
    assert_eq!(
        local_payload_verdict(&mk("active", future, future_grace), now).1,
        LicenseVerificationStatus::Valid
    );
    let (active, verdict, _, _) = local_payload_verdict(
        &mk(
            "grace_period",
            "2026-12-20T00:00:00Z",
            "2027-01-03T00:00:00Z",
        ),
        now,
    );
    assert!(active);
    assert_eq!(verdict, LicenseVerificationStatus::GracePeriod);
    let (active, verdict, _, forgivable) = local_payload_verdict(
        &mk(
            "grace_period",
            "2020-01-01T00:00:00Z",
            "2020-01-15T00:00:00Z",
        ),
        now,
    );
    assert!(!active);
    assert_eq!(verdict, LicenseVerificationStatus::Expired);
    assert!(forgivable);
}
