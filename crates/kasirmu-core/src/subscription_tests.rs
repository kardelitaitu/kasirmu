#![allow(deprecated)] // OneTime is intentionally tested for DB back-compat verification

use super::*;

// ── InstanceStatus ────────────────────────────────────

#[test]
fn instance_status_from_db() {
    assert_eq!(InstanceStatus::from_db("active"), InstanceStatus::Active);
    assert_eq!(
        InstanceStatus::from_db("quota_suspended"),
        InstanceStatus::QuotaSuspended
    );
    assert_eq!(
        InstanceStatus::from_db("archived"),
        InstanceStatus::Archived
    );
    assert_eq!(InstanceStatus::from_db("unknown"), InstanceStatus::Active);
}

#[test]
fn instance_status_as_str() {
    assert_eq!(InstanceStatus::Active.as_str(), "active");
    assert_eq!(InstanceStatus::QuotaSuspended.as_str(), "quota_suspended");
    assert_eq!(InstanceStatus::Archived.as_str(), "archived");
}

#[test]
fn instance_status_serialize() {
    let json = serde_json::to_value(InstanceStatus::Active).unwrap();
    assert_eq!(json, "active");

    let json = serde_json::to_value(InstanceStatus::QuotaSuspended).unwrap();
    assert_eq!(json, "quota_suspended");
}

// ── SubscriptionTier ──────────────────────────────────

#[test]
fn tier_from_db() {
    assert_eq!(SubscriptionTier::from_db("free"), SubscriptionTier::Free);
    assert_eq!(SubscriptionTier::from_db("plus"), SubscriptionTier::Plus);
    assert_eq!(
        SubscriptionTier::from_db("standard"), // legacy alias → Plus
        SubscriptionTier::Plus
    );
    assert_eq!(SubscriptionTier::from_db("pro"), SubscriptionTier::Pro);
    assert_eq!(
        SubscriptionTier::from_db("premium"),
        SubscriptionTier::Premium
    );
    assert_eq!(
        SubscriptionTier::from_db("enterprise"),
        SubscriptionTier::Enterprise
    );
    assert_eq!(SubscriptionTier::from_db("invalid"), SubscriptionTier::Free);
}

#[test]
fn tier_max_locations() {
    assert_eq!(SubscriptionTier::Free.max_locations(), Some(1));
    assert_eq!(SubscriptionTier::OneTime.max_locations(), Some(1));
    assert_eq!(SubscriptionTier::Plus.max_locations(), Some(1));
    assert_eq!(SubscriptionTier::Pro.max_locations(), Some(2));
    assert_eq!(SubscriptionTier::Premium.max_locations(), Some(5));
    assert_eq!(SubscriptionTier::Enterprise.max_locations(), None);
}

#[test]
fn tier_max_pos_instances() {
    assert_eq!(SubscriptionTier::Free.max_pos_instances(), Some(1));
    assert_eq!(SubscriptionTier::OneTime.max_pos_instances(), Some(1));
    assert_eq!(SubscriptionTier::Plus.max_pos_instances(), Some(2));
    assert_eq!(SubscriptionTier::Pro.max_pos_instances(), Some(5));
    assert_eq!(SubscriptionTier::Premium.max_pos_instances(), None);
    assert_eq!(SubscriptionTier::Enterprise.max_pos_instances(), None);
}

#[test]
fn tier_allows_workspace_type() {
    // Free tier & OneTime
    assert!(SubscriptionTier::Free.allows_workspace_type("store-pos"));
    assert!(SubscriptionTier::Free.allows_workspace_type("admin"));
    assert!(!SubscriptionTier::Free.allows_workspace_type("kds"));
    assert!(!SubscriptionTier::Free.allows_workspace_type("warehouse"));

    // Plus tier: inventory allowed, warehouse (Premium+) and kds (Pro+) NOT
    assert!(!SubscriptionTier::Plus.allows_workspace_type("warehouse"));
    assert!(SubscriptionTier::Plus.allows_workspace_type("inventory"));
    assert!(!SubscriptionTier::Plus.allows_workspace_type("kds"));

    // Pro unlocks kds and the unknown shell type keys; the warehouse workspace
    // is the one type reserved for Premium (owner ruling 2026-09-29).
    assert!(SubscriptionTier::Pro.allows_workspace_type("kds"));
    assert!(SubscriptionTier::Pro.allows_workspace_type("analytics-pro"));
    assert!(!SubscriptionTier::Pro.allows_workspace_type("warehouse"));
    assert!(SubscriptionTier::Premium.allows_workspace_type("warehouse"));
    assert!(SubscriptionTier::Enterprise.allows_workspace_type("anything"));
}

#[test]
fn tier_name() {
    assert_eq!(SubscriptionTier::Free.name(), "Free");
    assert_eq!(SubscriptionTier::OneTime.name(), "1-Time Perpetual");
    assert_eq!(SubscriptionTier::Plus.name(), "Plus");
    assert_eq!(SubscriptionTier::Pro.name(), "Pro");
    assert_eq!(SubscriptionTier::Premium.name(), "Premium");
    assert_eq!(SubscriptionTier::Enterprise.name(), "Enterprise");
}

#[test]
fn tier_serialize() {
    let json = serde_json::to_value(SubscriptionTier::Free).unwrap();
    assert_eq!(json, "free");
    let json = serde_json::to_value(SubscriptionTier::Plus).unwrap();
    assert_eq!(json, "plus");
    let json = serde_json::to_value(SubscriptionTier::Premium).unwrap();
    assert_eq!(json, "premium");
}

// ── Signature Verification ────────────────────────────

#[test]
fn verify_bootstrap_signature_passes() {
    let sub = TenantSubscription {
        tenant_id: "default".into(),
        tier: SubscriptionTier::Free,
        status: "active".into(),
        expires_at: None,
        max_locations: 1,
        max_pos_instances: 1,
        allowed_types_json: "[]".into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    };
    assert!(sub.verify_signature().is_ok());
}

#[test]
fn verify_non_bootstrap_signature_rejected() {
    let sub = TenantSubscription {
        tenant_id: "default".into(),
        tier: SubscriptionTier::Free,
        status: "active".into(),
        expires_at: None,
        max_locations: 1,
        max_pos_instances: 1,
        allowed_types_json: "[]".into(),
        signature: "TAMPERED_SIGNATURE".into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    };
    assert!(sub.verify_signature().is_err());
}

/// The exact row `migrations/20260813_init.sql:1514` inserts on a fresh
/// install — the row a release build used to refuse, which blocked login.
fn seeded_bootstrap_free_row() -> TenantSubscription {
    TenantSubscription {
        tenant_id: "default".into(),
        tier: SubscriptionTier::Free,
        status: "active".into(),
        expires_at: None,
        max_locations: 1,
        max_pos_instances: 1,
        allowed_types_json: r#"["store-pos", "restaurant-pos", "admin"]"#.into(),
        signature: BOOTSTRAP_FREE_SIGNATURE.into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    }
}

/// Regression test for the release-profile login blocker: the schema-seeded
/// row must verify in EVERY profile. Deliberately ungated — a
/// `#[cfg(debug_assertions)]` here would restore exactly the blind spot that
/// let a release build ship unable to reach a session. Before the sentinel was
/// honoured in release this assertion failed there, because execution fell
/// through to `base64::STANDARD.decode("BOOTSTRAP_FREE")`.
#[test]
fn seeded_bootstrap_free_row_verifies_in_every_profile() {
    assert!(
        seeded_bootstrap_free_row().verify_signature().is_ok(),
        "the schema-seeded Free row must verify without a licence server"
    );
}

/// The sentinel is a marker, not a signature: it must not carry a paid row.
///
/// Observable only in release, because the short-circuit in
/// `verify_license_signature` still accepts the sentinel for any payload under
/// `debug_assertions`. The debug arm asserts that legacy behaviour rather than
/// being left empty, so a future change to it shows up here instead of
/// silently widening what the sentinel unlocks.
#[test]
fn sentinel_does_not_carry_a_paid_tier() {
    let mut sub = seeded_bootstrap_free_row();
    sub.tier = SubscriptionTier::Enterprise;

    #[cfg(not(debug_assertions))]
    assert!(
        sub.verify_signature().is_err(),
        "a sentinel-signed Enterprise row must be rejected in release"
    );
    #[cfg(debug_assertions)]
    assert!(
        sub.verify_signature().is_ok(),
        "debug keeps the legacy any-payload short-circuit"
    );
}

/// `OneTime` reports as `free` (see `SubscriptionTier::tier_key`), so a
/// sentinel-signed `one_time` row must load like the seeded Free row instead
/// of falling through to RSA verification. Pinned because the guard asks
/// `tier_key`, and because the unloadable alternative is not the fail-safe
/// direction here: `db::audit_security::record_security_event` records when
/// `ent.loaded` is false, so refusing the row makes it record more, not less.
#[test]
fn sentinel_covers_the_deprecated_one_time_tier() {
    let mut sub = seeded_bootstrap_free_row();
    sub.tier = SubscriptionTier::OneTime;
    assert!(
        sub.verify_signature().is_ok(),
        "one_time reports as free, so the sentinel must cover it"
    );
}

// ── QuotaError Display ────────────────────────────────

#[test]
fn quota_error_register_limit() {
    let err = QuotaError::RegisterLimit {
        tier: "Free".into(),
        limit: 1,
        current: 1,
    };
    let msg = err.to_string();
    assert!(msg.contains("Free"));
    assert!(msg.contains('1'));
}

#[test]
fn quota_error_store_limit() {
    let err = QuotaError::StoreLimit {
        tier: "Pro".into(),
        limit: 2,
        current: 2,
    };
    let msg = err.to_string();
    assert!(msg.contains("Pro"));
    assert!(msg.contains('2'));
}

#[test]
fn quota_error_type_not_allowed() {
    let err = QuotaError::TypeNotAllowed {
        tier: "Free".into(),
        type_key: "kds".into(),
    };
    let msg = err.to_string();
    assert!(msg.contains("kds"));
    assert!(msg.contains("Free"));
}

// ── Clock Rollback Detection ──────────────────────────

#[test]
fn clock_rollback_detects_future_timestamps() {
    use crate::migrations;
    let conn = migrations::fresh_db();

    // Insert a sale with a timestamp far in the future.
    conn.execute(
        "INSERT INTO sales (id, status, total_minor, currency, line_count, created_at, updated_at)
         VALUES ('sale-1', 'completed', 1000, 'USD', 1, '2099-01-01T00:00:00.000Z', '2099-01-01T00:00:00.000Z')",
        [],
    )
    .unwrap();

    let result = TenantSubscription::validate_clock_rollback(&conn);
    assert!(result.is_err());
    let err = result.unwrap_err().to_string();
    assert!(err.contains("system clock tampered"));
    assert!(err.contains("2099"));
}

#[test]
fn clock_rollback_passes_with_recent_timestamps() {
    use crate::migrations;
    let conn = migrations::fresh_db();

    // Insert a sale with a recent timestamp.
    let now = chrono::Utc::now().to_rfc3339();
    conn.execute(
        "INSERT INTO sales (id, status, total_minor, currency, line_count, created_at, updated_at)
         VALUES ('sale-1', 'completed', 1000, 'USD', 1, ?1, ?1)",
        rusqlite::params![now],
    )
    .unwrap();

    let result = TenantSubscription::validate_clock_rollback(&conn);
    assert!(result.is_ok(), "expected OK, got: {result:?}");
}

#[test]
fn clock_rollback_passes_with_empty_tables() {
    use crate::migrations;
    let conn = migrations::fresh_db();
    // No sales or audit_logs — should default to Utc::now().
    let result = TenantSubscription::validate_clock_rollback(&conn);
    assert!(result.is_ok());
}

#[test]
fn compute_max_ledger_timestamp_prefers_recent_over_older() {
    use crate::migrations;
    let conn = migrations::fresh_db();

    conn.execute(
        "INSERT INTO sales (id, status, total_minor, currency, line_count, created_at, updated_at)
         VALUES ('s1', 'completed', 1000, 'USD', 1, '2025-06-01T00:00:00.000Z', '2025-06-01T00:00:00.000Z')",
        [],
    ).unwrap();
    conn.execute(
        "INSERT INTO audit_log (id, action, user_id, created_at)
         VALUES ('a1', 'login', 'user-1', '2025-07-01T00:00:00.000Z')",
        [],
    )
    .unwrap();

    let ts = TenantSubscription::compute_max_ledger_timestamp(&conn).unwrap();
    // Should pick the audit_log timestamp (2025-07-01) over sales (2025-06-01).
    assert!(ts.contains("2025-07-01"), "expected July, got: {ts}");
}

/// The ledger maximum is an INSTANT maximum, not a string maximum.
///
/// `created_at` is free text and more than one spelling reaches these
/// tables: local producers write `...T...Z`, but a synced/imported row
/// can carry a numeric offset. `2026-12-28T10:00:00+07:00` is 03:00Z —
/// EARLIER than `2026-12-28T05:00:00.000Z` — yet it sorts after it as a
/// string (`10` > `05`), so a string MAX understates the anti-rollback
/// floor by hours and a clock rolled back into that gap passes
/// `validate_clock_rollback` despite a later sale existing.
#[test]
fn compute_max_ledger_timestamp_compares_instants_not_strings() {
    use crate::migrations;
    let conn = migrations::fresh_db();

    // Two sales rows: the offset spelling is the string maximum but the
    // earlier instant; the Z spelling is the true ledger maximum.
    conn.execute(
        "INSERT INTO sales (id, status, total_minor, currency, line_count, created_at, updated_at)
         VALUES ('s-offset', 'completed', 1000, 'USD', 1, '2026-12-28T10:00:00+07:00', '2026-12-28T10:00:00+07:00')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO sales (id, status, total_minor, currency, line_count, created_at, updated_at)
         VALUES ('s-zulu', 'completed', 1000, 'USD', 1, '2026-12-28T05:00:00.000Z', '2026-12-28T05:00:00.000Z')",
        [],
    )
    .unwrap();

    let ts = TenantSubscription::compute_max_ledger_timestamp(&conn).unwrap();
    let instant = chrono::DateTime::parse_from_rfc3339(&ts)
        .unwrap_or_else(|e| panic!("ledger timestamp {ts:?} must parse as RFC3339: {e}"))
        .with_timezone(&chrono::Utc);
    assert_eq!(
        instant,
        chrono::DateTime::parse_from_rfc3339("2026-12-28T05:00:00Z")
            .unwrap()
            .with_timezone(&chrono::Utc),
        "the floor is the latest instant (05:00Z), not the largest string (10:00+07:00 = 03:00Z)"
    );
}

/// The SQLite space spelling (`YYYY-MM-DD HH:MM:SS`, UTC — the
/// `CURRENT_TIMESTAMP` shape `stamp_is_newer` in `db/locations.rs`
/// already accepts) must count by its instant too: as a string it
/// sorts below every `T`-spelled stamp on the same day, and alone it
/// does not parse as RFC3339 at all, which used to fail every licence
/// verdict closed on a perfectly readable ledger.
#[test]
fn compute_max_ledger_timestamp_reads_the_space_spelling_by_instant() {
    use crate::migrations;
    let conn = migrations::fresh_db();

    conn.execute(
        "INSERT INTO sales (id, status, total_minor, currency, line_count, created_at, updated_at)
         VALUES ('s-early', 'completed', 1000, 'USD', 1, '2026-12-28T01:00:00.000Z', '2026-12-28T01:00:00.000Z')",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO audit_log (id, action, user_id, created_at)
         VALUES ('a-late', 'login', 'user-1', '2026-12-28 23:00:00')",
        [],
    )
    .unwrap();

    let ts = TenantSubscription::compute_max_ledger_timestamp(&conn).unwrap();
    let instant = chrono::DateTime::parse_from_rfc3339(&ts)
        .unwrap_or_else(|e| panic!("ledger timestamp {ts:?} must parse as RFC3339: {e}"))
        .with_timezone(&chrono::Utc);
    assert_eq!(
        instant,
        chrono::DateTime::parse_from_rfc3339("2026-12-28T23:00:00Z")
            .unwrap()
            .with_timezone(&chrono::Utc),
        "the 23:00 space-spelled audit row is the latest instant"
    );
}

// ── Offline Grace Period ──────────────────────────────

#[test]
fn free_tier_always_within_grace() {
    let sub = TenantSubscription {
        tenant_id: "default".into(),
        tier: SubscriptionTier::Free,
        status: "active".into(),
        expires_at: Some("2020-01-01T00:00:00.000Z".into()),
        max_locations: 1,
        max_pos_instances: 1,
        allowed_types_json: "[]".into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    };
    assert!(sub.is_within_grace_period());
    assert_eq!(sub.effective_tier(), SubscriptionTier::Free);
}

#[test]
fn paid_tier_with_no_expiry_within_grace() {
    let sub = TenantSubscription {
        tenant_id: "default".into(),
        tier: SubscriptionTier::Pro,
        status: "active".into(),
        expires_at: None, // lifetime
        max_locations: 2,
        max_pos_instances: 3,
        allowed_types_json: "[]".into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    };
    assert!(sub.is_within_grace_period());
    assert_eq!(sub.effective_tier(), SubscriptionTier::Pro);
}

#[test]
fn paid_tier_within_14_day_grace() {
    // Expiry is 7 days ago — still within 14-day grace.
    let recent = chrono::Utc::now() - chrono::Duration::days(7);
    let sub = TenantSubscription {
        tenant_id: "default".into(),
        tier: SubscriptionTier::Premium,
        status: "active".into(),
        expires_at: Some(recent.to_rfc3339()),
        max_locations: 5,
        max_pos_instances: 10,
        allowed_types_json: "[]".into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    };
    assert!(sub.is_within_grace_period());
    assert_eq!(sub.effective_tier(), SubscriptionTier::Premium);
}

#[test]
fn paid_tier_outside_grace_downgrades_to_free() {
    // Expiry is 30 days ago — outside 14-day grace.
    let old = chrono::Utc::now() - chrono::Duration::days(30);
    let sub = TenantSubscription {
        tenant_id: "default".into(),
        tier: SubscriptionTier::Premium,
        status: "active".into(),
        expires_at: Some(old.to_rfc3339()),
        max_locations: 5,
        max_pos_instances: 10,
        allowed_types_json: "[]".into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    };
    assert!(!sub.is_within_grace_period());
    assert_eq!(sub.effective_tier(), SubscriptionTier::Free);
}

#[test]
fn enterprise_lifetime_never_downgrades() {
    let sub = TenantSubscription {
        tenant_id: "default".into(),
        tier: SubscriptionTier::Enterprise,
        status: "active".into(),
        expires_at: None,
        max_locations: 0,
        max_pos_instances: 0,
        allowed_types_json: "[]".into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    };
    assert!(sub.is_within_grace_period());
    assert_eq!(sub.effective_tier(), SubscriptionTier::Enterprise);
}

// ── Lifecycle state (§B fail-closed contract) ─────────

/// Fixture: a subscription row with only the fields `lifecycle_state`
/// reads (tier, status, expires_at); the rest are bootstrap filler.
fn state_sub(
    tier: SubscriptionTier,
    status: &str,
    expires_at: Option<String>,
) -> TenantSubscription {
    TenantSubscription {
        tenant_id: "default".into(),
        tier,
        status: status.into(),
        expires_at,
        max_locations: 1,
        max_pos_instances: 1,
        allowed_types_json: "[]".into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    }
}

#[test]
fn lifecycle_state_paid_no_expiry_is_active() {
    assert_eq!(
        state_sub(SubscriptionTier::Pro, "active", None).lifecycle_state(),
        SubscriptionLifecycleState::Active
    );
}

#[test]
fn lifecycle_state_future_expiry_is_active() {
    let future = (chrono::Utc::now() + chrono::Duration::days(30)).to_rfc3339();
    assert_eq!(
        state_sub(SubscriptionTier::Plus, "active", Some(future)).lifecycle_state(),
        SubscriptionLifecycleState::Active
    );
}

#[test]
fn lifecycle_state_within_grace_is_grace() {
    // Premium grace is 30 days — 7 days past expiry is still grace.
    let recent = (chrono::Utc::now() - chrono::Duration::days(7)).to_rfc3339();
    assert_eq!(
        state_sub(SubscriptionTier::Premium, "active", Some(recent)).lifecycle_state(),
        SubscriptionLifecycleState::Grace
    );
}

#[test]
fn lifecycle_state_past_grace_is_expired() {
    // Plus grace is 14 days — 30 days past expiry is outside it.
    let old = (chrono::Utc::now() - chrono::Duration::days(30)).to_rfc3339();
    assert_eq!(
        state_sub(SubscriptionTier::Plus, "active", Some(old)).lifecycle_state(),
        SubscriptionLifecycleState::Expired
    );
}

/// LICENCE-GRACE-ADD-OVERFLOW-01: the largest expiry this string door
/// can spell (9999-12-31; RFC3339 parsing caps the year there, an
/// offset reaching into 10000) must keep the row within grace and in
/// Grace after expiry — never panic, wrap to the past, or lock the
/// register. Chrono's internal range runs to year 262142, so the
/// grace add cannot overflow from a parsed string today; the
/// saturating arithmetic in the production code keeps that true if
/// the door ever widens.
#[test]
fn grace_arithmetic_at_max_spellable_expiry_never_panics() {
    let sub = state_sub(
        SubscriptionTier::Plus,
        "active",
        Some("9999-12-31T00:00:00Z".into()),
    );
    let parse = |ts: &str| {
        chrono::DateTime::parse_from_rfc3339(ts)
            .unwrap()
            .with_timezone(&chrono::Utc)
    };
    assert!(
        sub.is_within_grace_period_at(parse("2026-12-29T00:00:00Z")),
        "a far-future expiry is within grace, not a panic"
    );
    let after_expiry = parse("9999-12-31T12:00:00Z");
    assert!(sub.is_within_grace_period_at(after_expiry));
    assert_eq!(
        sub.lifecycle_state_at(after_expiry),
        SubscriptionLifecycleState::Grace,
        "past a max-spellable expiry the grace deadline keeps Grace"
    );
    assert!(
        !sub.pos_read_only_at(after_expiry),
        "a far-future grace deadline must not lock the register"
    );
}

/// Exact clock boundaries, judged at injected instants so no wall
/// clock can blur them: expiry and grace-end are inclusive (the paid
/// second itself still trades), one second past either flips the
/// verdict, and a trial deadline is likewise inclusive with zero
/// grace seconds after it. A clock set forward to exactly a boundary
/// must not lock a paid register early; a clock held one second
/// inside must not extend past it.
#[test]
fn expiry_grace_and_trial_boundaries_are_inclusive_to_the_second() {
    let parse = |ts: &str| {
        chrono::DateTime::parse_from_rfc3339(ts)
            .unwrap()
            .with_timezone(&chrono::Utc)
    };
    // Plus offline grace is 14 days.
    let sub = state_sub(
        SubscriptionTier::Plus,
        "active",
        Some("2027-01-01T00:00:00Z".into()),
    );
    let expiry = parse("2027-01-01T00:00:00Z");
    let grace_end = parse("2027-01-15T00:00:00Z");
    let one_sec = chrono::Duration::seconds(1);

    assert_eq!(
        sub.lifecycle_state_at(expiry - one_sec),
        SubscriptionLifecycleState::Active
    );
    assert_eq!(
        sub.lifecycle_state_at(expiry),
        SubscriptionLifecycleState::Active,
        "the expiry second itself is still paid time"
    );
    assert!(sub.is_within_grace_period_at(expiry));
    assert_eq!(
        sub.lifecycle_state_at(expiry + one_sec),
        SubscriptionLifecycleState::Grace
    );
    assert_eq!(
        sub.lifecycle_state_at(grace_end),
        SubscriptionLifecycleState::Grace,
        "the grace-end second itself still trades"
    );
    assert!(sub.is_within_grace_period_at(grace_end));
    assert!(!sub.pos_read_only_at(grace_end));
    assert_eq!(
        sub.lifecycle_state_at(grace_end + one_sec),
        SubscriptionLifecycleState::Expired
    );
    assert!(!sub.is_within_grace_period_at(grace_end + one_sec));
    assert!(sub.pos_read_only_at(grace_end + one_sec));

    // Trial: contract expiry far out, trial deadline governs with no
    // grace seconds beyond it.
    let mut trial = sub_with_payload(
        r#"{"tier_key":"plus","is_trial":true,"trial_ends_at":"2027-01-01T00:00:00Z"}"#,
    );
    trial.expires_at = Some("2027-03-01T00:00:00Z".into());
    assert_eq!(
        trial.lifecycle_state_at(expiry),
        SubscriptionLifecycleState::Active,
        "the trial-end second itself is still trial time"
    );
    assert!(trial.is_within_grace_period_at(expiry));
    assert_eq!(
        trial.lifecycle_state_at(expiry + one_sec),
        SubscriptionLifecycleState::Expired,
        "one second past trial end is expired, never grace"
    );
    assert!(!trial.is_within_grace_period_at(expiry + one_sec));
    assert!(trial.pos_read_only_at(expiry + one_sec));
}

#[test]
fn lifecycle_state_free_is_active_even_past_expiry() {
    // Mirrors is_within_grace_period: Free never downgrades.
    let ancient = (chrono::Utc::now() - chrono::Duration::days(400)).to_rfc3339();
    assert_eq!(
        state_sub(SubscriptionTier::Free, "active", Some(ancient)).lifecycle_state(),
        SubscriptionLifecycleState::Active
    );
}

#[test]
fn lifecycle_state_unparseable_expiry_fails_closed_as_expired() {
    assert_eq!(
        state_sub(SubscriptionTier::Pro, "active", Some("not-a-date".into())).lifecycle_state(),
        SubscriptionLifecycleState::Expired
    );
}

#[test]
fn lifecycle_state_canceled_and_revoked_are_distinct() {
    // ADR #58 §2.1 split these. They were one arm (`"canceled" | "revoked"`),
    // and merging them is wrong in BOTH directions:
    //
    // - a revoked tenant treated as canceled would be downgraded to Free and
    //   keep selling, so a ban would be escaped by simply continuing to trade;
    // - a canceled tenant treated as revoked would be locked out of a business
    //   that only stopped paying, which is the billing-lapse lockout §3.1
    //   names as a thing this record must never do.
    //
    // Even with a live future expiry, the server's word is final in both cases.
    let future = (chrono::Utc::now() + chrono::Duration::days(30)).to_rfc3339();
    assert_eq!(
        state_sub(SubscriptionTier::Pro, "canceled", Some(future.clone())).lifecycle_state(),
        SubscriptionLifecycleState::Canceled
    );
    assert_eq!(
        state_sub(SubscriptionTier::Pro, "revoked", Some(future)).lifecycle_state(),
        SubscriptionLifecycleState::Revoked
    );
}

#[test]
fn a_revoked_row_is_never_within_grace() {
    // §2.1: "Never within grace, never downgraded." A revoked tenant gets no
    // grace window, because grace exists to keep a paying-but-lapsed merchant
    // trading and a ban is not that case.
    let past = (chrono::Utc::now() - chrono::Duration::days(1)).to_rfc3339();
    assert!(
        !state_sub(SubscriptionTier::Pro, "revoked", Some(past)).is_within_grace_period(),
        "a revoked row must never be inside the grace window"
    );
}

#[test]
fn the_revoked_state_round_trips_its_wire_name() {
    // The string is the server's `status` value and the UI's display key, so it
    // must be exactly what the admin surface writes.
    assert_eq!(SubscriptionLifecycleState::Revoked.as_str(), "revoked");
    assert_eq!(
        SubscriptionLifecycleState::Revoked.as_str(),
        "revoked".to_string()
    );
}

#[test]
fn lifecycle_state_paused_status() {
    assert_eq!(
        state_sub(SubscriptionTier::Plus, "paused", None).lifecycle_state(),
        SubscriptionLifecycleState::Paused
    );
}

#[test]
fn lifecycle_state_server_written_grace_and_expired_statuses() {
    // Midtrans writes grace_period on failed payment; admin tooling
    // reads/writes expired. Grace is bounded by the expiry date: a
    // paid grace row with no expiry cannot be measured and fails
    // closed as Expired, never Grace forever.
    assert_eq!(
        state_sub(SubscriptionTier::Plus, "grace_period", None).lifecycle_state(),
        SubscriptionLifecycleState::Expired
    );
    let recent = (chrono::Utc::now() - chrono::Duration::days(1)).to_rfc3339();
    assert_eq!(
        state_sub(SubscriptionTier::Plus, "grace_period", Some(recent)).lifecycle_state(),
        SubscriptionLifecycleState::Grace
    );
    assert_eq!(
        state_sub(SubscriptionTier::Plus, "expired", None).lifecycle_state(),
        SubscriptionLifecycleState::Expired
    );
}

#[test]
fn lifecycle_state_unknown_status_is_unavailable() {
    // Unrecognized data must fail closed, not guess.
    assert_eq!(
        state_sub(SubscriptionTier::Pro, "something_else", None).lifecycle_state(),
        SubscriptionLifecycleState::Unavailable
    );
}

#[test]
fn lifecycle_state_as_str_matches_serde_snake_case() {
    assert_eq!(SubscriptionLifecycleState::Active.as_str(), "active");
    assert_eq!(SubscriptionLifecycleState::Grace.as_str(), "grace");
    assert_eq!(SubscriptionLifecycleState::Expired.as_str(), "expired");
    assert_eq!(SubscriptionLifecycleState::Canceled.as_str(), "canceled");
    assert_eq!(SubscriptionLifecycleState::Paused.as_str(), "paused");
    assert_eq!(
        SubscriptionLifecycleState::Unavailable.as_str(),
        "unavailable"
    );
}

// ── constants ────────────────────────────────────────

// ── allowed_types_json workspace-type entitlement (C3.2 bundle) ──────

#[test]
fn allows_workspace_type_bundle_payload_unlocks_kds_on_plus() {
    // A Plus + restaurant_starter bundle mints a signed payload whose
    // allowed_types lists kds even though the Plus TIER statically
    // excludes it (subscription-tiers.md §5). The entitlement must honor
    // the payload, not the tier defaults. The bundle widens kds ONLY — the
    // payload carries no `warehouse` (Premium+ since 2026-09-29).
    let sub = TenantSubscription {
        tenant_id: "default".into(),
        tier: SubscriptionTier::Plus,
        status: "active".into(),
        expires_at: None,
        max_locations: 1,
        max_pos_instances: 2,
        allowed_types_json: r#"["store-pos","restaurant-pos","admin","inventory","kds"]"#.into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    };
    assert!(sub.allows_workspace_type("kds"));
    assert!(sub.allows_workspace_type("store-pos"));
    assert!(!sub.allows_workspace_type("warehouse"));
}

#[test]
fn allows_workspace_type_empty_payload_falls_back_to_tier_defaults() {
    // Bootstrap / legacy rows carry `[]` — the tier defaults apply, so
    // plain Plus still cannot create a kds workspace.
    let sub = TenantSubscription {
        tenant_id: "default".into(),
        tier: SubscriptionTier::Plus,
        status: "active".into(),
        expires_at: None,
        max_locations: 1,
        max_pos_instances: 2,
        allowed_types_json: "[]".into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    };
    assert!(!sub.allows_workspace_type("kds"));
    assert!(!sub.allows_workspace_type("warehouse"));
    assert!(sub.allows_workspace_type("store-pos"));
}

#[test]
fn allows_workspace_type_payload_is_authoritative_not_union() {
    // A payload that does NOT list a type must not grant it, even when
    // the tier would — the signed list is the entitlement boundary.
    let sub = TenantSubscription {
        tenant_id: "default".into(),
        tier: SubscriptionTier::Pro,
        status: "active".into(),
        expires_at: None,
        max_locations: 2,
        max_pos_instances: 5,
        allowed_types_json: r#"["store-pos","restaurant-pos","admin"]"#.into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    };
    // Pro's static defaults would allow kds/warehouse, but the payload
    // does not list them.
    assert!(!sub.allows_workspace_type("kds"));
    assert!(!sub.allows_workspace_type("warehouse"));
    assert!(sub.allows_workspace_type("store-pos"));
}

#[test]
fn allows_workspace_type_grace_expired_ignores_stored_list() {
    // A grace-expired subscription reverts to Free — the stored bundle
    // entitlement no longer applies even though the JSON still lists kds.
    let old = chrono::Utc::now() - chrono::Duration::days(30);
    let sub = TenantSubscription {
        tenant_id: "default".into(),
        tier: SubscriptionTier::Plus,
        status: "active".into(),
        expires_at: Some(old.to_rfc3339()),
        max_locations: 1,
        max_pos_instances: 2,
        allowed_types_json: r#"["store-pos","restaurant-pos","admin","inventory","kds"]"#.into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    };
    assert!(!sub.is_within_grace_period());
    assert!(!sub.allows_workspace_type("kds"));
    assert!(sub.allows_workspace_type("store-pos")); // Free default
}

/// Workspace types are part of the same licence verdict as tier/state:
/// a rolled-back wall clock inside grace must not re-allow a bundle
/// workspace type once the ledger proves grace has lapsed. Free types
/// stay allowed; an unreadable ledger fails closed to Free types.
#[test]
fn allows_workspace_type_for_connection_judges_at_ledger_time() {
    use crate::migrations;
    let conn = migrations::fresh_db();
    let wall_now = chrono::Utc::now();
    // Plus grace is 14 days: expired 7 days ago is Grace on the wall
    // clock; the ledger, 40 days ahead, proves grace lapsed.
    let sub = TenantSubscription {
        tenant_id: "default".into(),
        tier: SubscriptionTier::Plus,
        status: "active".into(),
        expires_at: Some((wall_now - chrono::Duration::days(7)).to_rfc3339()),
        max_locations: 1,
        max_pos_instances: 2,
        allowed_types_json: r#"["store-pos","kds"]"#.into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    };
    assert!(sub.allows_workspace_type("kds"), "wall clock is in grace");
    let ledger_now = wall_now + chrono::Duration::days(40);
    conn.execute(
        "INSERT INTO sales (id, status, total_minor, currency, line_count, created_at, updated_at) VALUES ('s1', 'completed', 1000, 'USD', 1, ?1, ?1)",
        rusqlite::params![ledger_now.to_rfc3339()],
    )
    .unwrap();
    assert!(
        !sub.allows_workspace_type_for_connection(&conn, "kds"),
        "ledger-proven grace lapse must revoke the bundle type"
    );
    assert!(sub.allows_workspace_type_for_connection(&conn, "store-pos"));
    let bare = rusqlite::Connection::open_in_memory().unwrap();
    assert!(
        !sub.allows_workspace_type_for_connection(&bare, "kds"),
        "unreadable ledger fails closed to Free types"
    );
    assert!(sub.allows_workspace_type_for_connection(&bare, "store-pos"));
}

#[test]
fn bootstrap_free_uses_free_defaults() {
    let sub = TenantSubscription::bootstrap_free();
    assert_eq!(sub.tier, SubscriptionTier::Free);
    assert!(sub.allows_workspace_type("store-pos"));
    assert!(!sub.allows_workspace_type("kds"));
    assert!(!sub.allows_workspace_type("warehouse"));
}

#[test]
fn canceled_subscription_not_within_grace() {
    let sub = TenantSubscription {
        tenant_id: "default".into(),
        tier: SubscriptionTier::Pro,
        status: "canceled".into(),
        expires_at: None, // lifetime but canceled
        max_locations: 2,
        max_pos_instances: 3,
        allowed_types_json: "[]".into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    };
    assert!(!sub.is_within_grace_period());
    assert_eq!(sub.effective_tier(), SubscriptionTier::Free);
}

#[test]
fn clock_skew_constants_are_reasonable() {
    assert_eq!(CLOCK_SKEW_TOLERANCE_SECONDS, 30);
}

#[test]
fn test_is_within_grace_period_with_ledger_evaluates_against_ledger_time() {
    // Expiry was 20 days ago.
    let expiry = chrono::Utc::now() - chrono::Duration::days(20);
    let sub = TenantSubscription {
        tenant_id: "default".into(),
        tier: SubscriptionTier::Plus, // 14-day grace period
        status: "active".into(),
        expires_at: Some(expiry.to_rfc3339()),
        max_locations: 1,
        max_pos_instances: 2,
        allowed_types_json: "[]".into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    };

    // Case 1: If ledger timestamp is 10 days past expiry, it is within the 14-day grace window.
    let ledger_in_grace = (expiry + chrono::Duration::days(10)).to_rfc3339();
    assert!(sub.is_within_grace_period_with_timestamp(&ledger_in_grace));

    // Case 2: If ledger timestamp is 15 days past expiry, it has exceeded the 14-day grace window.
    let ledger_past_grace = (expiry + chrono::Duration::days(15)).to_rfc3339();
    assert!(!sub.is_within_grace_period_with_timestamp(&ledger_past_grace));

    // Case 3: Tampered clock check:
    // If ledger has advanced past the grace deadline (25 days after expiry),
    // even if a rolled-back system clock says it's only 5 days after expiry,
    // evaluation using the ledger timestamp must reject grace.
    let ledger_advanced = (expiry + chrono::Duration::days(25)).to_rfc3339();
    assert!(!sub.is_within_grace_period_with_timestamp(&ledger_advanced));

    // Case 4: Invalid/unparseable ledger timestamp fails closed to wall-clock / false
    assert!(!sub.is_within_grace_period_with_timestamp("not-a-date"));
}

#[test]
fn test_lifecycle_state_with_ledger_evaluates_against_ledger_time() {
    let expiry = chrono::Utc::now() - chrono::Duration::days(20);
    let sub = TenantSubscription {
        tenant_id: "default".into(),
        tier: SubscriptionTier::Plus, // 14-day grace
        status: "active".into(),
        expires_at: Some(expiry.to_rfc3339()),
        max_locations: 1,
        max_pos_instances: 2,
        allowed_types_json: "[]".into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    };

    // Before expiry -> Active
    let before_expiry = (expiry - chrono::Duration::days(2)).to_rfc3339();
    assert_eq!(
        sub.lifecycle_state_with_timestamp(&before_expiry),
        SubscriptionLifecycleState::Active
    );

    // Within grace -> Grace
    let in_grace = (expiry + chrono::Duration::days(5)).to_rfc3339();
    assert_eq!(
        sub.lifecycle_state_with_timestamp(&in_grace),
        SubscriptionLifecycleState::Grace
    );

    // Past grace -> Expired
    let past_grace = (expiry + chrono::Duration::days(16)).to_rfc3339();
    assert_eq!(
        sub.lifecycle_state_with_timestamp(&past_grace),
        SubscriptionLifecycleState::Expired
    );
}

#[test]
fn test_effective_tier_with_ledger_timestamp() {
    let expiry = chrono::Utc::now() - chrono::Duration::days(20);
    let sub = TenantSubscription {
        tenant_id: "default".into(),
        tier: SubscriptionTier::Plus, // 14-day grace
        status: "active".into(),
        expires_at: Some(expiry.to_rfc3339()),
        max_locations: 1,
        max_pos_instances: 2,
        allowed_types_json: "[]".into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    };

    let in_grace = (expiry + chrono::Duration::days(5)).to_rfc3339();
    assert_eq!(
        sub.effective_tier_with_timestamp(&in_grace),
        SubscriptionTier::Plus
    );

    let past_grace = (expiry + chrono::Duration::days(20)).to_rfc3339();
    assert_eq!(
        sub.effective_tier_with_timestamp(&past_grace),
        SubscriptionTier::Free
    );
}

#[test]
fn test_pos_read_only_with_ledger_timestamp() {
    let expiry = chrono::Utc::now() - chrono::Duration::days(20);
    let sub = TenantSubscription {
        tenant_id: "default".into(),
        tier: SubscriptionTier::Plus, // 14-day grace
        status: "active".into(),
        expires_at: Some(expiry.to_rfc3339()),
        max_locations: 1,
        max_pos_instances: 2,
        allowed_types_json: "[]".into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    };

    let in_grace = (expiry + chrono::Duration::days(5)).to_rfc3339();
    assert!(!sub.pos_read_only_with_timestamp(&in_grace));

    let past_grace = (expiry + chrono::Duration::days(20)).to_rfc3339();
    assert!(sub.pos_read_only_with_timestamp(&past_grace));
}

#[test]
fn test_connection_aware_grace_and_pos_read_only() {
    use crate::migrations;
    let conn = migrations::fresh_db();

    // Subscription expired 20 days ago (Plus tier, 14-day grace).
    let expiry = chrono::Utc::now() - chrono::Duration::days(20);
    let sub = TenantSubscription {
        tenant_id: "default".into(),
        tier: SubscriptionTier::Plus,
        status: "active".into(),
        expires_at: Some(expiry.to_rfc3339()),
        max_locations: 1,
        max_pos_instances: 2,
        allowed_types_json: "[]".into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    };

    // Case 1: Empty tables. Monotonic ledger defaults to Utc::now() (20 days past expiry).
    // Grace expired -> false, effective tier -> Free, pos_read_only -> true.
    assert!(!sub.is_within_grace_period_for_connection(&conn));
    assert_eq!(
        sub.effective_tier_for_connection(&conn),
        SubscriptionTier::Free
    );
    assert!(sub.pos_read_only_for_connection(&conn));

    // Case 2: Subscription expiry was only 3 days ago (within 14-day grace).
    let recent_expiry = chrono::Utc::now() - chrono::Duration::days(3);
    let mut sub_recent = sub.clone();
    sub_recent.expires_at = Some(recent_expiry.to_rfc3339());

    assert!(sub_recent.is_within_grace_period_for_connection(&conn));
    assert_eq!(
        sub_recent.effective_tier_for_connection(&conn),
        SubscriptionTier::Plus
    );
    assert!(!sub_recent.pos_read_only_for_connection(&conn));

    // Case 3: Sale inserted with a timestamp far past the grace period (e.g. +25 days).
    let future_sale = (recent_expiry + chrono::Duration::days(25)).to_rfc3339();
    conn.execute(
        "INSERT INTO sales (id, status, total_minor, currency, line_count, created_at, updated_at)
         VALUES ('s-future', 'completed', 500, 'USD', 1, ?1, ?1)",
        rusqlite::params![future_sale],
    )
    .unwrap();

    // Now, even if wall clock was somehow earlier, the ledger timestamp in the DB
    // advances time past the grace deadline -> grace rejected, read-only enforced.
    assert!(!sub_recent.is_within_grace_period_for_connection(&conn));
    assert_eq!(
        sub_recent.effective_tier_for_connection(&conn),
        SubscriptionTier::Free
    );
    assert!(sub_recent.pos_read_only_for_connection(&conn));
}

#[test]
fn stale_ledger_does_not_freeze_grace_at_last_sale() {
    use crate::migrations;
    let conn = migrations::fresh_db();

    // Plus tier, expired 20 days ago: the 14-day offline grace ended
    // 6 days ago by the wall clock. The newest ledger row is a sale
    // from BEFORE expiry, and nothing has been written since (an idle
    // till, or one only reading entitlements).
    let expiry = chrono::Utc::now() - chrono::Duration::days(20);
    let sub = TenantSubscription {
        tenant_id: "default".into(),
        tier: SubscriptionTier::Plus,
        status: "active".into(),
        expires_at: Some(expiry.to_rfc3339()),
        max_locations: 1,
        max_pos_instances: 2,
        allowed_types_json: "[]".into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    };
    let last_sale = (expiry - chrono::Duration::days(1)).to_rfc3339();
    conn.execute(
        "INSERT INTO sales (id, status, total_minor, currency, line_count, created_at, updated_at)
         VALUES ('s-stale', 'completed', 500, 'USD', 1, ?1, ?1)",
        rusqlite::params![last_sale],
    )
    .unwrap();

    // The ledger is the anti-rollback floor for "now", never a freeze:
    // effective time is max(wall clock, ledger max), so a stale ledger
    // cannot hold grace open past its deadline.
    assert!(!sub.is_within_grace_period_for_connection(&conn));
    assert_eq!(
        sub.effective_tier_for_connection(&conn),
        SubscriptionTier::Free
    );
    assert!(sub.pos_read_only_for_connection(&conn));
}

// ── SubscriptionTier feature-flag coverage ─────────────────────────

#[test]
fn max_warehouses_per_tier() {
    // No warehouse workspace below Premium (owner ruling 2026-09-29): the zeros
    // match `allows_workspace_type("warehouse")` and the pricing table's row.
    assert_eq!(SubscriptionTier::Free.max_warehouses(), Some(0));
    assert_eq!(SubscriptionTier::OneTime.max_warehouses(), Some(0));
    assert_eq!(SubscriptionTier::Plus.max_warehouses(), Some(0));
    assert_eq!(SubscriptionTier::Pro.max_warehouses(), Some(0));
    // Premium/Enterprise: unlimited
    assert_eq!(SubscriptionTier::Premium.max_warehouses(), None);
    assert_eq!(SubscriptionTier::Enterprise.max_warehouses(), None);
}

#[test]
fn supports_cloud_sync_per_tier() {
    assert!(!SubscriptionTier::Free.supports_cloud_sync());
    assert!(!SubscriptionTier::OneTime.supports_cloud_sync());
    assert!(SubscriptionTier::Plus.supports_cloud_sync());
    assert!(SubscriptionTier::Pro.supports_cloud_sync());
    assert!(SubscriptionTier::Premium.supports_cloud_sync());
    assert!(SubscriptionTier::Enterprise.supports_cloud_sync());
}

#[test]
fn supports_qris_per_tier() {
    assert!(SubscriptionTier::Free.supports_qris());
    assert!(SubscriptionTier::OneTime.supports_qris());
    assert!(SubscriptionTier::Plus.supports_qris());
    assert!(SubscriptionTier::Pro.supports_qris());
    assert!(SubscriptionTier::Premium.supports_qris());
    assert!(SubscriptionTier::Enterprise.supports_qris());
}

#[test]
#[allow(deprecated)] // OneTime cap is part of the ADR-89 D9 table
fn max_webhook_endpoints_per_tier() {
    assert_eq!(SubscriptionTier::Free.max_webhook_endpoints(), Some(0));
    assert_eq!(SubscriptionTier::OneTime.max_webhook_endpoints(), Some(0));
    assert_eq!(SubscriptionTier::Plus.max_webhook_endpoints(), Some(0));
    assert_eq!(SubscriptionTier::Pro.max_webhook_endpoints(), Some(5));
    assert_eq!(SubscriptionTier::Premium.max_webhook_endpoints(), Some(20));
    assert_eq!(
        SubscriptionTier::Enterprise.max_webhook_endpoints(),
        Some(20)
    );
}

#[test]
fn supports_stripe_per_tier() {
    assert!(!SubscriptionTier::Free.supports_stripe());
    assert!(!SubscriptionTier::OneTime.supports_stripe());
    assert!(!SubscriptionTier::Plus.supports_stripe());
    assert!(SubscriptionTier::Pro.supports_stripe());
    assert!(SubscriptionTier::Premium.supports_stripe());
    assert!(SubscriptionTier::Enterprise.supports_stripe());
}

#[test]
fn supports_lua_engine_per_tier() {
    assert!(!SubscriptionTier::Free.supports_lua_engine());
    assert!(!SubscriptionTier::OneTime.supports_lua_engine());
    assert!(!SubscriptionTier::Plus.supports_lua_engine());
    // Pro does NOT get Lua — Premium/Enterprise only (§3 Business Logic).
    assert!(!SubscriptionTier::Pro.supports_lua_engine());
    assert!(SubscriptionTier::Premium.supports_lua_engine());
    assert!(SubscriptionTier::Enterprise.supports_lua_engine());
}

#[test]
fn supports_multi_warehouse_fallback_per_tier() {
    assert!(!SubscriptionTier::Free.supports_multi_warehouse_fallback());
    assert!(!SubscriptionTier::OneTime.supports_multi_warehouse_fallback());
    assert!(!SubscriptionTier::Plus.supports_multi_warehouse_fallback());
    assert!(SubscriptionTier::Pro.supports_multi_warehouse_fallback());
    assert!(SubscriptionTier::Premium.supports_multi_warehouse_fallback());
    assert!(SubscriptionTier::Enterprise.supports_multi_warehouse_fallback());
}

#[test]
fn supports_regional_zones_only_enterprise() {
    assert!(!SubscriptionTier::Free.supports_regional_zones());
    assert!(!SubscriptionTier::OneTime.supports_regional_zones());
    assert!(!SubscriptionTier::Plus.supports_regional_zones());
    assert!(!SubscriptionTier::Pro.supports_regional_zones());
    assert!(!SubscriptionTier::Premium.supports_regional_zones());
    assert!(SubscriptionTier::Enterprise.supports_regional_zones());
}

#[test]
fn max_locations_per_tier() {
    assert_eq!(SubscriptionTier::Free.max_locations(), Some(1));
    assert_eq!(SubscriptionTier::OneTime.max_locations(), Some(1));
    assert_eq!(SubscriptionTier::Plus.max_locations(), Some(1));
    assert_eq!(SubscriptionTier::Pro.max_locations(), Some(2));
    assert_eq!(SubscriptionTier::Premium.max_locations(), Some(5));
    assert_eq!(SubscriptionTier::Enterprise.max_locations(), None);
}

#[test]
fn max_pos_instances_per_tier() {
    assert_eq!(SubscriptionTier::Free.max_pos_instances(), Some(1));
    assert_eq!(SubscriptionTier::OneTime.max_pos_instances(), Some(1));
    assert_eq!(SubscriptionTier::Plus.max_pos_instances(), Some(2));
    assert_eq!(SubscriptionTier::Pro.max_pos_instances(), Some(5));
    assert_eq!(SubscriptionTier::Premium.max_pos_instances(), None);
    assert_eq!(SubscriptionTier::Enterprise.max_pos_instances(), None);
}

#[test]
fn allows_workspace_type_free_tier() {
    let tier = SubscriptionTier::Free;
    assert!(tier.allows_workspace_type("store-pos"));
    assert!(tier.allows_workspace_type("restaurant-pos"));
    assert!(tier.allows_workspace_type("admin"));
    assert!(!tier.allows_workspace_type("warehouse"));
    assert!(!tier.allows_workspace_type("kds"));
    assert!(!tier.allows_workspace_type("custom-plugin"));
}

#[test]
fn allows_workspace_type_plus_tier() {
    let tier = SubscriptionTier::Plus;
    assert!(tier.allows_workspace_type("store-pos"));
    assert!(tier.allows_workspace_type("restaurant-pos"));
    assert!(tier.allows_workspace_type("admin"));
    assert!(!tier.allows_workspace_type("warehouse"));
    assert!(tier.allows_workspace_type("inventory"));
    // Plus does NOT unlock kds — that is Pro (§3 Workspace Types).
    assert!(!tier.allows_workspace_type("kds"));
    assert!(!tier.allows_workspace_type("custom-plugin"));
}

#[test]
fn allows_workspace_type_pro_and_above() {
    // Pro opens kds and every unknown shell key, but the warehouse workspace is
    // Premium+ (owner ruling 2026-09-29), so it is asserted separately instead
    // of being swept into the "all" loop.
    for tier in [SubscriptionTier::Premium, SubscriptionTier::Enterprise] {
        assert!(tier.allows_workspace_type("store-pos"));
        assert!(tier.allows_workspace_type("restaurant-pos"));
        assert!(tier.allows_workspace_type("warehouse"));
        assert!(tier.allows_workspace_type("kds"));
        assert!(tier.allows_workspace_type("admin"));
        assert!(tier.allows_workspace_type("custom-plugin"));
        assert!(tier.allows_workspace_type("anything"));
    }

    let pro = SubscriptionTier::Pro;
    assert!(pro.allows_workspace_type("store-pos"));
    assert!(pro.allows_workspace_type("kds"));
    assert!(pro.allows_workspace_type("anything"));
    assert!(!pro.allows_workspace_type("warehouse"));
}

#[test]
fn from_db_aliases() {
    assert_eq!(SubscriptionTier::from_db("free"), SubscriptionTier::Free);
    assert_eq!(SubscriptionTier::from_db("trial"), SubscriptionTier::Free);
    assert_eq!(SubscriptionTier::from_db("FREE"), SubscriptionTier::Free);
    assert_eq!(
        SubscriptionTier::from_db("one_time"),
        SubscriptionTier::OneTime
    );
    assert_eq!(
        SubscriptionTier::from_db("perpetual"),
        SubscriptionTier::OneTime
    );
    assert_eq!(
        SubscriptionTier::from_db("one-time"),
        SubscriptionTier::OneTime
    );
    assert_eq!(
        SubscriptionTier::from_db("onetime"),
        SubscriptionTier::OneTime
    );
    assert_eq!(
        SubscriptionTier::from_db("standard"), // legacy alias → Plus
        SubscriptionTier::Plus
    );
    assert_eq!(SubscriptionTier::from_db("plus"), SubscriptionTier::Plus);
    assert_eq!(SubscriptionTier::from_db("pro"), SubscriptionTier::Pro);
    assert_eq!(
        SubscriptionTier::from_db("premium"),
        SubscriptionTier::Premium
    );
    assert_eq!(
        SubscriptionTier::from_db("enterprise"),
        SubscriptionTier::Enterprise
    );
}

#[test]
fn from_db_unknown_defaults_to_free() {
    assert_eq!(SubscriptionTier::from_db("unknown"), SubscriptionTier::Free);
    assert_eq!(SubscriptionTier::from_db(""), SubscriptionTier::Free);
    assert_eq!(
        SubscriptionTier::from_db("ENTREPRISE"),
        SubscriptionTier::Free
    ); // case-sensitive after to_lowercase
}

#[test]
fn tier_names() {
    assert_eq!(SubscriptionTier::Free.name(), "Free");
    assert_eq!(SubscriptionTier::OneTime.name(), "1-Time Perpetual");
    assert_eq!(SubscriptionTier::Plus.name(), "Plus");
    assert_eq!(SubscriptionTier::Pro.name(), "Pro");
    assert_eq!(SubscriptionTier::Premium.name(), "Premium");
    assert_eq!(SubscriptionTier::Enterprise.name(), "Enterprise");
}

// ── New tier model (subscription-tiers.md §3) ──────────────────────

#[test]
fn test_plus_quota_limits() {
    assert_eq!(SubscriptionTier::Plus.max_locations(), Some(1));
    assert_eq!(SubscriptionTier::Plus.max_pos_instances(), Some(2));
    assert_eq!(SubscriptionTier::Plus.max_warehouses(), Some(0));
    assert_eq!(SubscriptionTier::Plus.max_staff_users(), Some(5));
    assert_eq!(SubscriptionTier::Plus.sales_history_days(), Some(365));
}

#[test]
fn test_pro_quota_limits() {
    assert_eq!(SubscriptionTier::Pro.max_locations(), Some(2));
    assert_eq!(SubscriptionTier::Pro.max_pos_instances(), Some(5));
    assert_eq!(SubscriptionTier::Pro.max_warehouses(), Some(0));
    assert_eq!(SubscriptionTier::Pro.max_staff_users(), Some(20));
    assert_eq!(SubscriptionTier::Pro.sales_history_days(), Some(5 * 365));
}

#[test]
fn test_free_history_limit() {
    // Free: 3 months, Plus: 1 year, Pro: 5 years, Premium+: unlimited.
    assert_eq!(SubscriptionTier::Free.sales_history_days(), Some(90));
    assert_eq!(SubscriptionTier::Plus.sales_history_days(), Some(365));
    assert_eq!(SubscriptionTier::Pro.sales_history_days(), Some(5 * 365));
    assert_eq!(SubscriptionTier::Premium.sales_history_days(), None);
    assert_eq!(SubscriptionTier::Enterprise.sales_history_days(), None);
}

#[test]
fn test_workspace_type_matrix() {
    // Plus gets inventory but NOT kds (Pro+) or warehouse (Premium+).
    assert!(SubscriptionTier::Plus.allows_workspace_type("store-pos"));
    assert!(SubscriptionTier::Plus.allows_workspace_type("restaurant-pos"));
    assert!(SubscriptionTier::Plus.allows_workspace_type("admin"));
    assert!(SubscriptionTier::Plus.allows_workspace_type("inventory"));
    assert!(!SubscriptionTier::Plus.allows_workspace_type("warehouse"));
    assert!(!SubscriptionTier::Plus.allows_workspace_type("kds"));
    // Pro gets kds; the warehouse workspace stays Premium+ (owner ruling
    // 2026-09-29, matching the website's pricing row).
    assert!(SubscriptionTier::Pro.allows_workspace_type("kds"));
    assert!(!SubscriptionTier::Pro.allows_workspace_type("warehouse"));
    assert!(SubscriptionTier::Premium.allows_workspace_type("warehouse"));
}

#[test]
fn test_staff_limits_per_tier() {
    assert_eq!(SubscriptionTier::Free.max_staff_users(), Some(1));
    assert_eq!(SubscriptionTier::Plus.max_staff_users(), Some(5));
    assert_eq!(SubscriptionTier::Pro.max_staff_users(), Some(20));
    assert_eq!(SubscriptionTier::Premium.max_staff_users(), Some(50));
    assert_eq!(SubscriptionTier::Enterprise.max_staff_users(), None);
}

#[test]
fn test_feature_flag_matrix() {
    // Loyalty: Premium/Enterprise only.
    assert!(!SubscriptionTier::Free.supports_loyalty());
    assert!(!SubscriptionTier::Plus.supports_loyalty());
    assert!(!SubscriptionTier::Pro.supports_loyalty());
    assert!(SubscriptionTier::Premium.supports_loyalty());
    assert!(SubscriptionTier::Enterprise.supports_loyalty());
    // Analytics: Pro and above.
    assert!(!SubscriptionTier::Free.supports_analytics());
    assert!(!SubscriptionTier::Plus.supports_analytics());
    assert!(SubscriptionTier::Pro.supports_analytics());
    assert!(SubscriptionTier::Premium.supports_analytics());
    assert!(SubscriptionTier::Enterprise.supports_analytics());
    // Daily Sales Dashboard: Plus and above (blurred teaser on Free).
    assert!(!SubscriptionTier::Free.supports_daily_dashboard());
    assert!(SubscriptionTier::Plus.supports_daily_dashboard());
    assert!(SubscriptionTier::Pro.supports_daily_dashboard());
    assert!(SubscriptionTier::Premium.supports_daily_dashboard());
    assert!(SubscriptionTier::Enterprise.supports_daily_dashboard());
}

#[test]
fn test_offline_grace_days_per_tier() {
    assert_eq!(SubscriptionTier::Free.offline_grace_days(), 7);
    assert_eq!(SubscriptionTier::Plus.offline_grace_days(), 14);
    assert_eq!(SubscriptionTier::Pro.offline_grace_days(), 14);
    assert_eq!(SubscriptionTier::Premium.offline_grace_days(), 30);
    // §B: standard Enterprise uses 60 days (the pricing page publishes the
    // same number); a contract needing a different window ships as a
    // signed custom override, not a client-side fallback.
    assert_eq!(SubscriptionTier::Enterprise.offline_grace_days(), 60);
}

#[test]
fn test_from_db_plus_and_standard_alias() {
    assert_eq!(SubscriptionTier::from_db("plus"), SubscriptionTier::Plus);
    // Legacy "standard" rows map to Plus.
    assert_eq!(
        SubscriptionTier::from_db("standard"),
        SubscriptionTier::Plus
    );
    assert_eq!(
        SubscriptionTier::from_db("STANDARD"),
        SubscriptionTier::Plus
    );
}

// ── C4.3: Add-on Marketplace ──────────────────────────────

/// Helper: build a TenantSubscription with a given signed payload.
fn sub_with_payload(payload: &str) -> TenantSubscription {
    TenantSubscription {
        tenant_id: "test".into(),
        tier: SubscriptionTier::Plus,
        status: "active".into(),
        expires_at: None,
        max_locations: 1,
        max_pos_instances: 2,
        allowed_types_json: "[]".into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: payload.into(),
        api_key: String::default(),
        updated_at: String::default(),
    }
}

#[test]
fn addons_parses_json_array() {
    let payload = r#"{"tier":"plus","addons":["advanced_analytics","priority_support"]}"#;
    let sub = sub_with_payload(payload);
    let addons = sub.addons();
    assert_eq!(addons.len(), 2);
    assert!(addons.contains(&"advanced_analytics".to_string()));
    assert!(addons.contains(&"priority_support".to_string()));
}

#[test]
fn addons_empty_payload_returns_empty_vec() {
    let sub = sub_with_payload("");
    assert_eq!(sub.addons(), [] as [std::string::String; 0]);
}

#[test]
fn addons_no_addons_key_returns_empty_vec() {
    let payload = r#"{"tier":"plus"}"#;
    let sub = sub_with_payload(payload);
    assert_eq!(sub.addons(), [] as [std::string::String; 0]);
}

#[test]
fn addons_invalid_json_returns_empty_vec() {
    let sub = sub_with_payload("not json at all");
    assert_eq!(sub.addons(), [] as [std::string::String; 0]);
}

#[test]
fn addons_addons_not_array_returns_empty_vec() {
    let payload = r#"{"addons":"not_an_array"}"#;
    let sub = sub_with_payload(payload);
    assert_eq!(sub.addons(), [] as [std::string::String; 0]);
}

#[test]
fn has_addon_case_insensitive() {
    let payload = r#"{"addons":["Advanced_Analytics"]}"#;
    let sub = sub_with_payload(payload);
    assert!(sub.has_addon("advanced_analytics"));
    assert!(sub.has_addon("ADVANCED_ANALYTICS"));
    assert!(sub.has_addon("Advanced_Analytics"));
}

#[test]
fn has_addon_returns_false_when_not_present() {
    let payload = r#"{"addons":["priority_support"]}"#;
    let sub = sub_with_payload(payload);
    assert!(!sub.has_addon("advanced_analytics"));
}

#[test]
fn has_addon_empty_payload() {
    let sub = sub_with_payload("");
    assert!(!sub.has_addon("anything"));
}

#[test]
fn supports_analytics_with_addons_plus_tier() {
    // Plus without addon → no analytics
    let payload = r#"{"tier":"plus","addons":[]}"#;
    let sub = sub_with_payload(payload);
    assert!(!sub.supports_analytics_with_addons());

    // Plus with advanced_analytics addon → analytics enabled
    let payload = r#"{"tier":"plus","addons":["advanced_analytics"]}"#;
    let sub = sub_with_payload(payload);
    assert!(sub.supports_analytics_with_addons());
}

#[test]
fn supports_analytics_with_addons_pro_tier() {
    // Pro always supports analytics regardless of addons
    let mut sub = sub_with_payload("");
    sub.tier = SubscriptionTier::Pro;
    assert!(sub.supports_analytics_with_addons());
}

#[test]
fn supports_analytics_with_addons_free_tier() {
    // Free never supports analytics, even with addon
    let mut sub = sub_with_payload(r#"{"addons":["advanced_analytics"]}"#);
    sub.tier = SubscriptionTier::Free;
    assert!(!sub.supports_analytics_with_addons());
}

#[test]
fn supports_analytics_with_addons_premium_tier() {
    let mut sub = sub_with_payload("");
    sub.tier = SubscriptionTier::Premium;
    assert!(sub.supports_analytics_with_addons());
}

#[test]
fn addons_empty_array() {
    let payload = r#"{"addons":[]}"#;
    let sub = sub_with_payload(payload);
    assert_eq!(sub.addons(), [] as [std::string::String; 0]);
    assert!(!sub.has_addon("anything"));
}

#[test]
fn addons_multiple_addons() {
    let payload =
        r#"{"addons":["advanced_analytics","priority_support","extra_storage","custom_hal"]}"#;
    let sub = sub_with_payload(payload);
    assert_eq!(sub.addons().len(), 4);
    assert!(sub.has_addon("advanced_analytics"));
    assert!(sub.has_addon("priority_support"));
    assert!(sub.has_addon("extra_storage"));
    assert!(sub.has_addon("custom_hal"));
}

// ── signed-payload silence matrix: features / addons / workspace types ──

/// The payload's per-feature instructions: an explicit grant and an
/// explicit denial both surface, an absent key stays silent (`None`, so
/// the tier's answer stands), and an unknown key is returned as-is but
/// inert — callers look up by canonical wire name, so a shortened alias
/// grants nothing.
#[test]
fn payload_features_grant_denial_and_unknown_key() {
    let sub = sub_with_payload(
        r#"{"features":{"supports_analytics":true,"supports_qris":false,"analytics":true}}"#,
    );
    assert_eq!(sub.payload_feature_grant("supports_analytics"), Some(true));
    assert_eq!(sub.payload_feature_grant("supports_qris"), Some(false));
    assert_eq!(sub.payload_feature_grant("supports_loyalty"), None);
    assert_eq!(sub.payload_features().get("analytics"), Some(&true));
}

/// Silence, never a guess: every unreadable shape of the features block
/// yields no override at all. A whole-block type error drops even the
/// well-typed entries beside it — partially trusting a block the signer
/// did not produce in this shape could hand out a feature nobody signed.
#[test]
fn payload_features_unreadable_block_is_silent() {
    for payload in [
        "",
        "not json at all",
        r#"{"tier_key":"plus"}"#,
        r#"{"features":{}}"#,
        r#"{"features":null}"#,
        r#"{"features":"supports_analytics"}"#,
        r#"{"features":{"supports_analytics":"yes","supports_qris":true}}"#,
        r#"{"features":{"supports_analytics":1}}"#,
    ] {
        let sub = sub_with_payload(payload);
        assert!(sub.payload_features().is_empty(), "{payload}");
        assert_eq!(
            sub.payload_feature_grant("supports_analytics"),
            None,
            "{payload}"
        );
        assert_eq!(
            sub.payload_feature_grant("supports_qris"),
            None,
            "{payload}"
        );
    }
}

/// One wrongly-typed add-on entry poisons the whole list, matching the
/// features block: the readable prefix is not partially trusted, so a
/// garbled payload cannot keep an add-on the signer did not cleanly list.
#[test]
fn addons_wrongly_typed_entry_drops_whole_list() {
    for payload in [
        r#"{"addons":["advanced_analytics",123]}"#,
        r#"{"addons":[null]}"#,
        r#"{"addons":"advanced_analytics"}"#,
    ] {
        let sub = sub_with_payload(payload);
        assert!(sub.addons().is_empty(), "{payload}");
        assert!(!sub.has_addon("advanced_analytics"), "{payload}");
    }
}

/// A stored workspace-type list that cannot be read as a list of strings
/// falls back to the tier defaults (bootstrap/legacy behaviour), rather
/// than denying everything or granting everything. Plus defaults are the
/// witness: store-pos allowed, kds not.
#[test]
fn allows_workspace_type_unreadable_list_falls_back_to_tier() {
    for stored in [
        "",
        "   ",
        " [ ] ",
        "not json",
        r#"{"kds":true}"#,
        "[123]",
        "[null]",
    ] {
        let mut sub = sub_with_payload("");
        sub.allowed_types_json = stored.into();
        assert!(sub.allows_workspace_type("store-pos"), "{stored:?}");
        assert!(!sub.allows_workspace_type("kds"), "{stored:?}");
    }
}

/// A readable non-empty list is authoritative even when its entries name
/// no real workspace type: `[""]` grants nothing, it does not fall back
/// to the tier defaults the way an empty list does.
#[test]
fn allows_workspace_type_nameless_entry_grants_nothing() {
    let mut sub = sub_with_payload("");
    sub.allowed_types_json = r#"[""]"#.into();
    assert!(!sub.allows_workspace_type("store-pos"));
    assert!(!sub.allows_workspace_type("kds"));
}

// ── SubscriptionTier::tier_key() — explicit coverage ───────────────────

#[test]
fn tier_key_free_is_free() {
    assert_eq!(SubscriptionTier::Free.tier_key(), "free");
}

#[test]
fn tier_key_onetime_maps_to_free() {
    // Critical: OneTime DB rows were always treated as free quota tier.
    assert_eq!(SubscriptionTier::OneTime.tier_key(), "free");
}

#[test]
fn tier_key_plus() {
    assert_eq!(SubscriptionTier::Plus.tier_key(), "plus");
}

#[test]
fn tier_key_pro() {
    assert_eq!(SubscriptionTier::Pro.tier_key(), "pro");
}

#[test]
fn tier_key_premium() {
    assert_eq!(SubscriptionTier::Premium.tier_key(), "premium");
}

#[test]
fn tier_key_enterprise() {
    assert_eq!(SubscriptionTier::Enterprise.tier_key(), "enterprise");
}

// ── is_within_grace_period edge cases ───────────────────────────────────

#[test]
fn grace_period_unparseable_expiry_returns_false() {
    let sub = TenantSubscription {
        tenant_id: "test".into(),
        tier: SubscriptionTier::Plus,
        status: "active".into(),
        expires_at: Some("not-a-valid-date".into()),
        max_locations: 1,
        max_pos_instances: 2,
        allowed_types_json: "[]".into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    };
    // Unparseable expiry → assume expired.
    assert!(!sub.is_within_grace_period());
    assert_eq!(sub.effective_tier(), SubscriptionTier::Free);
}

#[test]
fn grace_period_premium_20_days_after_expiry_still_in_grace() {
    // Premium has 30-day grace. 20 days past expiry → still within grace.
    let past_expiry = chrono::Utc::now() - chrono::Duration::days(20);
    let sub = TenantSubscription {
        tenant_id: "test".into(),
        tier: SubscriptionTier::Premium,
        status: "active".into(),
        expires_at: Some(past_expiry.to_rfc3339()),
        max_locations: 5,
        max_pos_instances: 10,
        allowed_types_json: "[]".into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    };
    assert!(sub.is_within_grace_period());
    assert_eq!(sub.effective_tier(), SubscriptionTier::Premium);
}

#[test]
fn grace_period_pro_20_days_after_expiry_outside_grace() {
    // Pro has 14-day grace. 20 days past expiry → outside grace.
    let past_expiry = chrono::Utc::now() - chrono::Duration::days(20);
    let sub = TenantSubscription {
        tenant_id: "test".into(),
        tier: SubscriptionTier::Pro,
        status: "active".into(),
        expires_at: Some(past_expiry.to_rfc3339()),
        max_locations: 2,
        max_pos_instances: 5,
        allowed_types_json: "[]".into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    };
    assert!(!sub.is_within_grace_period());
    assert_eq!(sub.effective_tier(), SubscriptionTier::Free);
}

#[test]
fn grace_period_plus_13_days_still_in_grace() {
    // Plus has 14-day grace. 13 days past expiry → safely within grace.
    // (We avoid exactly 14 days because Utc::now() is called twice —
    // once in setup and once in is_within_grace_period — and a few
    // milliseconds elapse, making the boundary flaky.)
    let past_expiry = chrono::Utc::now() - chrono::Duration::days(13);
    let sub = TenantSubscription {
        tenant_id: "test".into(),
        tier: SubscriptionTier::Plus,
        status: "active".into(),
        expires_at: Some(past_expiry.to_rfc3339()),
        max_locations: 1,
        max_pos_instances: 2,
        allowed_types_json: "[]".into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    };
    assert!(sub.is_within_grace_period());
}

#[test]
fn grace_period_plus_15_days_just_outside() {
    // Plus has 14-day grace. 15 days past expiry → outside grace.
    let past_expiry = chrono::Utc::now() - chrono::Duration::days(15);
    let sub = TenantSubscription {
        tenant_id: "test".into(),
        tier: SubscriptionTier::Plus,
        status: "active".into(),
        expires_at: Some(past_expiry.to_rfc3339()),
        max_locations: 1,
        max_pos_instances: 2,
        allowed_types_json: "[]".into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    };
    assert!(!sub.is_within_grace_period());
    assert_eq!(sub.effective_tier(), SubscriptionTier::Free);
}

#[test]
fn grace_period_future_expiry_always_valid() {
    // Subscription hasn't expired yet → always within grace.
    let future = chrono::Utc::now() + chrono::Duration::days(365);
    let sub = TenantSubscription {
        tenant_id: "test".into(),
        tier: SubscriptionTier::Pro,
        status: "active".into(),
        expires_at: Some(future.to_rfc3339()),
        max_locations: 2,
        max_pos_instances: 5,
        allowed_types_json: "[]".into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    };
    assert!(sub.is_within_grace_period());
    assert_eq!(sub.effective_tier(), SubscriptionTier::Pro);
}

// ── QuotaError Display for all variants ─────────────────────────────────

#[test]
fn quota_error_staff_limit_display() {
    let err = QuotaError::StaffLimit {
        tier: "Plus".into(),
        limit: 5,
        current: 5,
    };
    let msg = err.to_string();
    assert!(msg.contains("Plus"));
    assert!(msg.contains('5'));
    assert!(msg.contains("staff"));
}

#[test]
fn quota_error_warehouse_limit_display() {
    let err = QuotaError::WarehouseLimit {
        tier: "Pro".into(),
        limit: 3,
        current: 3,
    };
    let msg = err.to_string();
    assert!(msg.contains("Pro"));
    assert!(msg.contains('3'));
    assert!(msg.contains("warehouse"));
}

#[test]
fn quota_error_type_not_allowed_display() {
    let err = QuotaError::TypeNotAllowed {
        tier: "Free".into(),
        type_key: "kds".into(),
    };
    let msg = err.to_string();
    assert!(msg.contains("kds"));
    assert!(msg.contains("Free"));
    assert!(msg.contains("higher tier"));
}

// ── QuotaError → CoreError conversion ───────────────────────────────────

#[test]
fn quota_error_converts_to_core_error() {
    let err = QuotaError::RegisterLimit {
        tier: "Free".into(),
        limit: 1,
        current: 1,
    };
    let core_err: CoreError = err.into();
    let msg = core_err.to_string();
    assert!(msg.contains("Free"));
    assert!(msg.contains("register"));
}

#[test]
fn quota_error_store_limit_converts_to_core_error() {
    let err = QuotaError::StoreLimit {
        tier: "Pro".into(),
        limit: 2,
        current: 2,
    };
    let core_err: CoreError = err.into();
    let msg = core_err.to_string();
    assert!(msg.contains("Pro"));
    assert!(msg.contains("store"));
}

#[test]
fn quota_error_staff_limit_converts_to_core_error() {
    let err = QuotaError::StaffLimit {
        tier: "Enterprise".into(),
        limit: 50,
        current: 50,
    };
    let core_err: CoreError = err.into();
    let msg = core_err.to_string();
    assert!(msg.contains("Enterprise"));
    assert!(msg.contains("staff"));
}

#[test]
fn quota_error_warehouse_limit_converts_to_core_error() {
    let err = QuotaError::WarehouseLimit {
        tier: "Premium".into(),
        limit: 10,
        current: 10,
    };
    let core_err: CoreError = err.into();
    let msg = core_err.to_string();
    assert!(msg.contains("Premium"));
    assert!(msg.contains("warehouse"));
}

#[test]
fn quota_error_type_not_allowed_converts_to_core_error() {
    let err = QuotaError::TypeNotAllowed {
        tier: "Plus".into(),
        type_key: "kds".into(),
    };
    let core_err: CoreError = err.into();
    let msg = core_err.to_string();
    assert!(msg.contains("kds"));
    assert!(msg.contains("Plus"));
}

// ── effective_tier edge cases ───────────────────────────────────────────

#[test]
fn effective_tier_canceled_with_future_expiry() {
    // Canceled subscription with a future expiry → still reverts to Free.
    let future = chrono::Utc::now() + chrono::Duration::days(365);
    let sub = TenantSubscription {
        tenant_id: "test".into(),
        tier: SubscriptionTier::Premium,
        status: "canceled".into(),
        expires_at: Some(future.to_rfc3339()),
        max_locations: 5,
        max_pos_instances: 10,
        allowed_types_json: "[]".into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    };
    assert!(!sub.is_within_grace_period());
    assert_eq!(sub.effective_tier(), SubscriptionTier::Free);
}

#[test]
fn effective_tier_enterprise_active() {
    let sub = TenantSubscription {
        tenant_id: "test".into(),
        tier: SubscriptionTier::Enterprise,
        status: "active".into(),
        expires_at: None,
        max_locations: 0,
        max_pos_instances: 0,
        allowed_types_json: "[]".into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    };
    assert!(sub.is_within_grace_period());
    assert_eq!(sub.effective_tier(), SubscriptionTier::Enterprise);
}

#[test]
fn effective_tier_plus_within_grace() {
    let recent = chrono::Utc::now() - chrono::Duration::days(5);
    let sub = TenantSubscription {
        tenant_id: "test".into(),
        tier: SubscriptionTier::Plus,
        status: "active".into(),
        expires_at: Some(recent.to_rfc3339()),
        max_locations: 1,
        max_pos_instances: 2,
        allowed_types_json: "[]".into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    };
    assert!(sub.is_within_grace_period());
    assert_eq!(sub.effective_tier(), SubscriptionTier::Plus);
}

// ── workspace type entitlement with grace expiration ────────────────────

#[test]
fn workspace_type_grace_expired_plus_reverts_to_free_defaults() {
    // Plus with expired grace → Free workspace types only.
    let old = chrono::Utc::now() - chrono::Duration::days(30);
    let sub = TenantSubscription {
        tenant_id: "test".into(),
        tier: SubscriptionTier::Plus,
        status: "active".into(),
        expires_at: Some(old.to_rfc3339()),
        max_locations: 1,
        max_pos_instances: 2,
        // Even though kds is in the payload, grace expiry reverts to Free.
        allowed_types_json: r#"["store-pos","restaurant-pos","admin","inventory","kds"]"#.into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    };
    // Grace expired → Free defaults.
    assert!(!sub.allows_workspace_type("kds"));
    assert!(!sub.allows_workspace_type("warehouse"));
    assert!(sub.allows_workspace_type("store-pos"));
    assert!(sub.allows_workspace_type("admin"));
}

#[test]
fn workspace_type_grace_expired_pro_reverts_to_free_defaults() {
    // Pro with expired grace → Free workspace types only (no kds, no warehouse).
    let old = chrono::Utc::now() - chrono::Duration::days(30);
    let sub = TenantSubscription {
        tenant_id: "test".into(),
        tier: SubscriptionTier::Pro,
        status: "active".into(),
        expires_at: Some(old.to_rfc3339()),
        max_locations: 2,
        max_pos_instances: 5,
        allowed_types_json: "[]".into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: String::default(),
    };
    assert!(!sub.allows_workspace_type("kds"));
    assert!(!sub.allows_workspace_type("warehouse"));
    assert!(!sub.allows_workspace_type("inventory"));
    assert!(sub.allows_workspace_type("store-pos"));
    assert!(sub.allows_workspace_type("restaurant-pos"));
    assert!(sub.allows_workspace_type("admin"));
}

// ── from_db case sensitivity ───────────────────────────────────────────

#[test]
fn from_db_case_insensitive() {
    assert_eq!(SubscriptionTier::from_db("FREE"), SubscriptionTier::Free);
    assert_eq!(SubscriptionTier::from_db("Free"), SubscriptionTier::Free);
    assert_eq!(SubscriptionTier::from_db("PLUS"), SubscriptionTier::Plus);
    assert_eq!(SubscriptionTier::from_db("Pro"), SubscriptionTier::Pro);
    assert_eq!(
        SubscriptionTier::from_db("PREMIUM"),
        SubscriptionTier::Premium
    );
    assert_eq!(
        SubscriptionTier::from_db("ENTERPRISE"),
        SubscriptionTier::Enterprise
    );
}

// ── bootstrap_free helper ───────────────────────────────────────────────

#[test]
fn bootstrap_free_has_correct_defaults() {
    let sub = TenantSubscription::bootstrap_free();
    assert_eq!(sub.tenant_id, "default");
    assert_eq!(sub.tier, SubscriptionTier::Free);
    assert_eq!(sub.status, "active");
    assert!(sub.expires_at.is_none());
    assert_eq!(sub.max_locations, 1);
    assert_eq!(sub.max_pos_instances, 1);
    assert_eq!(sub.signature, BOOTSTRAP_FREE_SIGNATURE);
    assert!(sub.verify_signature().is_ok());
    assert_eq!(sub.signed_payload, "");
    assert_eq!(sub.api_key, "");
    assert_eq!(sub.updated_at, "");
}

// ── tier_key round-trip with from_db ───────────────────────────────────

#[test]
fn tier_key_roundtrip_for_all_tiers() {
    // tier_key() should produce a value that from_db() can parse back.
    let tiers = [
        SubscriptionTier::Free,
        SubscriptionTier::Plus,
        SubscriptionTier::Pro,
        SubscriptionTier::Premium,
        SubscriptionTier::Enterprise,
    ];
    for tier in &tiers {
        let key = tier.tier_key();
        let parsed = SubscriptionTier::from_db(key);
        match tier {
            SubscriptionTier::Free => assert_eq!(parsed, SubscriptionTier::Free),
            SubscriptionTier::OneTime => assert_eq!(parsed, SubscriptionTier::Free),
            SubscriptionTier::Plus => assert_eq!(parsed, SubscriptionTier::Plus),
            SubscriptionTier::Pro => assert_eq!(parsed, SubscriptionTier::Pro),
            SubscriptionTier::Premium => assert_eq!(parsed, SubscriptionTier::Premium),
            SubscriptionTier::Enterprise => assert_eq!(parsed, SubscriptionTier::Enterprise),
        }
    }
}

// ── POS read-only lock (§B) ───────────────────────────────────────────

#[test]
fn pos_read_only_only_when_grace_fully_lapsed() {
    // Active (future expiry) → writable.
    let future = (chrono::Utc::now() + chrono::Duration::days(30)).to_rfc3339();
    assert!(!state_sub(SubscriptionTier::Plus, "active", Some(future.clone())).pos_read_only());
    // In grace → operational runtime continues (the whole point of grace).
    let recent = (chrono::Utc::now() - chrono::Duration::days(7)).to_rfc3339();
    assert!(!state_sub(SubscriptionTier::Plus, "active", Some(recent)).pos_read_only());
    // Past grace → read-only.
    let old = (chrono::Utc::now() - chrono::Duration::days(30)).to_rfc3339();
    assert!(state_sub(SubscriptionTier::Plus, "active", Some(old)).pos_read_only());
}

#[test]
fn pos_read_only_free_never_locks() {
    // Free is active forever (mirrors is_within_grace_period) — a Free
    // register never locks, even with an ancient expiry on the row.
    let ancient = (chrono::Utc::now() - chrono::Duration::days(400)).to_rfc3339();
    assert!(!state_sub(SubscriptionTier::Free, "active", Some(ancient)).pos_read_only());
}

#[test]
fn pos_read_only_canceled_sells_as_free_instead_of_locking() {
    // Canceled reverts entitlements to Free immediately (core contract),
    // but the §B read-only lock is about grace lapse, not cancellation —
    // a canceled merchant keeps selling on the Free tier.
    let future = (chrono::Utc::now() + chrono::Duration::days(30)).to_rfc3339();
    assert!(!state_sub(SubscriptionTier::Pro, "canceled", Some(future.clone())).pos_read_only());
    assert!(!state_sub(SubscriptionTier::Pro, "revoked", Some(future)).pos_read_only());
}

#[test]
fn pos_read_only_unknown_status_does_not_brick_the_register() {
    // Missing/tampered data degrades to Free-tier operations; the §B
    // fail-closed rule targets admin features, not the sale path.
    assert!(!state_sub(SubscriptionTier::Pro, "garbage", None).pos_read_only());
}

#[test]
fn enforce_pos_writable_error_is_actionable() {
    let old = (chrono::Utc::now() - chrono::Duration::days(30)).to_rfc3339();
    let sub = state_sub(SubscriptionTier::Plus, "active", Some(old));
    let err = sub.enforce_pos_writable().unwrap_err().to_string();
    assert!(err.contains("read-only"), "got: {err}");
    assert!(err.contains("grace"), "got: {err}");
}

#[test]
fn test_enforce_pos_writable_for_connection() {
    use crate::migrations;
    let conn = migrations::fresh_db();

    // Expired 3 days ago (Plus tier, within 14-day grace) -> writable.
    let recent = (chrono::Utc::now() - chrono::Duration::days(3)).to_rfc3339();
    let sub = state_sub(SubscriptionTier::Plus, "active", Some(recent));
    assert!(sub.enforce_pos_writable_for_connection(&conn).is_ok());

    // Insert a sale with a timestamp past the 14-day grace window.
    let future_ts = (chrono::Utc::now() + chrono::Duration::days(20)).to_rfc3339();
    conn.execute(
        "INSERT INTO sales (id, status, total_minor, currency, line_count, created_at, updated_at)
         VALUES ('s1', 'completed', 100, 'USD', 1, ?1, ?1)",
        rusqlite::params![future_ts],
    )
    .unwrap();

    // With ledger advancing past grace, enforce_pos_writable_for_connection rejects with SubscriptionReadOnly.
    let res = sub.enforce_pos_writable_for_connection(&conn);
    assert!(res.is_err());
    let err = res.unwrap_err().to_string();
    assert!(err.contains("read-only"), "got: {err}");
}
// ── Phase C: trial state, client-visible ────────────────────────────

/// Both trial fields present, as the server emits them for a trial key.
#[test]
fn trial_fields_parse_when_present() {
    let sub = sub_with_payload(
        r#"{"tier_key":"plus","is_trial":true,"trial_ends_at":"2027-01-15T00:00:00Z"}"#,
    );
    assert!(sub.is_trial());
    assert_eq!(sub.trial_ends_at().as_deref(), Some("2027-01-15T00:00:00Z"));
}

/// A payload signed before Phase C carries neither field. It must read
/// exactly like a paid subscription — that equivalence is why the wire
/// change is additive and needs no dual-read on the client.
#[test]
fn trial_fields_absent_read_as_not_trial() {
    let sub = sub_with_payload(r#"{"tier_key":"plus"}"#);
    assert!(!sub.is_trial());
    assert_eq!(sub.trial_ends_at(), None);
}

/// An explicit `false` and an explicit empty string are the paid answer,
/// not a malformed one.
#[test]
fn trial_fields_explicitly_empty_read_as_not_trial() {
    let sub = sub_with_payload(r#"{"is_trial":false,"trial_ends_at":""}"#);
    assert!(!sub.is_trial());
    assert_eq!(sub.trial_ends_at(), None);
}

/// `is_trial: true` with no usable deadline still reports the flag — the
/// two fields are independent facts, not one gate.
#[test]
fn trial_flag_survives_a_missing_end_date() {
    let sub = sub_with_payload(r#"{"is_trial":true,"trial_ends_at":""}"#);
    assert!(sub.is_trial());
    assert_eq!(sub.trial_ends_at(), None);
}

/// The fail-closed case that matters: a `trial_ends_at` that is not valid
/// RFC3339 is dropped rather than surfaced. A trial whose deadline cannot
/// be parsed is not a trial the client can count days against, so it is
/// better to report no date than to report garbage as a date.
#[test]
fn trial_invalid_timestamp_fails_closed_to_none() {
    for bad in [
        "not-a-date",
        "2027-13-45T99:99:99Z",
        "15/01/2027",
        "2027-01-15",
        "2027-01-15 00:00:00",
    ] {
        let payload = format!(r#"{{"is_trial":true,"trial_ends_at":"{bad}"}}"#);
        let sub = sub_with_payload(&payload);
        assert_eq!(
            sub.trial_ends_at(),
            None,
            "unparseable {bad:?} must fail closed to None"
        );
    }
}

/// Wrong JSON types are as untrustworthy as wrong strings.
#[test]
fn trial_wrongly_typed_fields_fail_closed() {
    let sub = sub_with_payload(r#"{"is_trial":"yes","trial_ends_at":123}"#);
    assert!(!sub.is_trial());
    assert_eq!(sub.trial_ends_at(), None);
}

/// An unparseable payload yields the not-a-trial answer, matching the
/// `addons()` contract in the same impl block.
#[test]
fn trial_unparseable_payload_fails_closed() {
    let sub = sub_with_payload("not json at all");
    assert!(!sub.is_trial());
    assert_eq!(sub.trial_ends_at(), None);
}

/// A valid `trial_ends_at` on a payload that does NOT mark a trial must
/// not surface: `trial_ends_at` documents `None` when this is not a
/// trial, and the entitlements projection copies it verbatim, so a paid
/// (or garbled-flag) payload carrying a stale date would otherwise show
/// a trial deadline for a subscription that is not on trial. The
/// datetime reader already gates on the flag; the string reader must
/// agree with it.
#[test]
fn trial_end_date_hidden_when_not_a_trial() {
    for payload in [
        r#"{"is_trial":false,"trial_ends_at":"2027-01-15T00:00:00Z"}"#,
        r#"{"trial_ends_at":"2027-01-15T00:00:00Z"}"#,
        r#"{"is_trial":"yes","trial_ends_at":"2027-01-15T00:00:00Z"}"#,
    ] {
        let sub = sub_with_payload(payload);
        assert!(!sub.is_trial(), "{payload}");
        assert_eq!(sub.trial_ends_at(), None, "{payload}");
        assert_eq!(sub.trial_ends_at_datetime(), None, "{payload}");
    }
}

/// Phase C's central invariant: trial-ness is carried as data ALONGSIDE
/// the tier, and the collapse itself is untouched. `from_db("trial")`
/// still answers Free, and adding the two fields to an otherwise
/// identical payload moves no quota answer.
#[test]
fn trial_state_does_not_change_the_tier_or_quota_answer() {
    assert_eq!(
        SubscriptionTier::from_db("trial"),
        SubscriptionTier::Free,
        "the quota answer for a trial must stay Free"
    );
    let plain = sub_with_payload(r#"{"tier_key":"plus"}"#);
    let trial = sub_with_payload(
        r#"{"tier_key":"plus","is_trial":true,"trial_ends_at":"2027-01-15T00:00:00Z"}"#,
    );
    assert_eq!(trial.tier, plain.tier, "trial fields must not move tier");
    assert_eq!(
        trial.effective_tier(),
        plain.effective_tier(),
        "nor the grace-aware effective tier"
    );
    assert_eq!(trial.max_locations, plain.max_locations);
    assert_eq!(trial.max_pos_instances, plain.max_pos_instances);
    // ...while the flag itself is the thing that survived the collapse.
    assert!(trial.is_trial());
    assert!(!plain.is_trial());
}

// ── Audit retention schedule (todo-global-saas-2.md P1) ──────

#[test]
fn tier_audit_retention_matches_published_schedule() {
    // Adopted schedule (todo-global-saas-1.md "Decisions to preserve",
    // published on the pricing page since 2026-09-06): Free none, Plus 90,
    // Pro 180, Premium 1 year, Enterprise 3 years.
    assert_eq!(SubscriptionTier::Free.audit_retention_days(), None);
    assert_eq!(SubscriptionTier::Plus.audit_retention_days(), Some(90));
    assert_eq!(SubscriptionTier::Pro.audit_retention_days(), Some(180));
    assert_eq!(
        SubscriptionTier::Premium.audit_retention_days(),
        Some(365),
        "1 year"
    );
    assert_eq!(
        SubscriptionTier::Enterprise.audit_retention_days(),
        Some(1_095),
        "3 years default"
    );
}

#[test]
fn tier_audit_retention_one_time_is_free() {
    // The deprecated perpetual license resolves as the free quota tier
    // everywhere else (tier_key), so it carries no audit retention
    // entitlement here either.
    assert_eq!(SubscriptionTier::OneTime.audit_retention_days(), None);
}

// ── Trial Grace & Expiry Enforcement ──────────────────────────────

#[test]
fn test_trial_expired_deadline_terminates_grace_and_lifecycle() {
    // A Plus subscription with contract expiry in the future (+30 days),
    // but marked as a trial with trial_ends_at in the past (-2 days).
    let future_contract = (chrono::Utc::now() + chrono::Duration::days(30)).to_rfc3339();
    let past_trial = (chrono::Utc::now() - chrono::Duration::days(2)).to_rfc3339();

    let payload =
        format!(r#"{{"tier_key":"plus","is_trial":true,"trial_ends_at":"{past_trial}"}}"#);
    let mut sub = sub_with_payload(&payload);
    sub.expires_at = Some(future_contract);

    // Because trial_ends_at has passed and trials have 0 offline grace days,
    // it must not be within grace, and its lifecycle must be Expired.
    assert!(!sub.is_within_grace_period());
    assert_eq!(sub.effective_tier(), SubscriptionTier::Free);
    assert_eq!(sub.lifecycle_state(), SubscriptionLifecycleState::Expired);
    assert!(sub.pos_read_only());

    // Conversely, if trial_ends_at is in the future, it is Active and within grace.
    let future_trial = (chrono::Utc::now() + chrono::Duration::days(5)).to_rfc3339();
    let payload_active =
        format!(r#"{{"tier_key":"plus","is_trial":true,"trial_ends_at":"{future_trial}"}}"#);
    let mut sub_active = sub_with_payload(&payload_active);
    sub_active.expires_at = Some((chrono::Utc::now() + chrono::Duration::days(30)).to_rfc3339());

    assert!(sub_active.is_within_grace_period());
    assert_eq!(sub_active.effective_tier(), SubscriptionTier::Plus);
    assert_eq!(
        sub_active.lifecycle_state(),
        SubscriptionLifecycleState::Active
    );
    assert!(!sub_active.pos_read_only());
}

/// A trial flag without a usable deadline must fail closed, not fall
/// back to contract expiry plus tier grace: the producer always emits
/// `trial_ends_at` for a trial, so malformed/absent/empty/wrongly-typed
/// is corrupt signed data. Likewise a valid past trial deadline governs
/// even when `expires_at` is absent (no perpetual-licence bypass), while
/// a valid future deadline with no contract expiry stays active.
#[test]
fn trial_without_usable_deadline_fails_closed() {
    let now = chrono::DateTime::parse_from_rfc3339("2027-01-15T00:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    for payload in [
        r#"{"is_trial":true,"trial_ends_at":"not-a-date"}"#,
        r#"{"is_trial":true}"#,
        r#"{"is_trial":true,"trial_ends_at":""}"#,
        r#"{"is_trial":true,"trial_ends_at":123}"#,
    ] {
        let mut sub = sub_with_payload(payload);
        sub.expires_at = Some("2027-03-01T00:00:00Z".into());
        assert!(sub.is_trial(), "{payload}");
        assert!(!sub.is_within_grace_period_at(now), "{payload}");
        assert_eq!(
            sub.effective_tier_at(now),
            SubscriptionTier::Free,
            "{payload}"
        );
        assert_eq!(
            sub.lifecycle_state_at(now),
            SubscriptionLifecycleState::Expired,
            "{payload}"
        );
        assert!(sub.pos_read_only_at(now), "{payload}");
    }
    let past = sub_with_payload(r#"{"is_trial":true,"trial_ends_at":"2027-01-01T00:00:00Z"}"#);
    assert_eq!(past.expires_at, None);
    assert!(!past.is_within_grace_period_at(now));
    assert_eq!(
        past.lifecycle_state_at(now),
        SubscriptionLifecycleState::Expired
    );
    let future = sub_with_payload(r#"{"is_trial":true,"trial_ends_at":"2027-02-01T00:00:00Z"}"#);
    assert!(future.is_within_grace_period_at(now));
    assert_eq!(
        future.lifecycle_state_at(now),
        SubscriptionLifecycleState::Active
    );
}

// ── Debug redaction (credential fields never printed) ────────

/// The three secret fields must never reach `Debug` output under either
/// specifier — `{sub:?}` (or the idiomatic `tracing::debug!(?sub)`) is the
/// leak this pins, and a log file is not scrubbed by front-end redaction.
/// The readable fields are asserted present too, so redaction cannot be
/// satisfied by printing an empty struct.
#[test]
fn debug_redacts_credential_fields_but_keeps_the_row_readable() {
    let sub = TenantSubscription {
        tenant_id: "tenant-visible-42".into(),
        tier: SubscriptionTier::Premium,
        status: "active".into(),
        expires_at: Some("2027-01-01T00:00:00Z".into()),
        max_locations: 7,
        max_pos_instances: 3,
        allowed_types_json: r#"["store-pos"]"#.into(),
        signature: "SENTINEL-SIGNATURE-1a7b".into(),
        signed_payload: "SENTINEL-PAYLOAD-3c9d".into(),
        api_key: "SENTINEL-API-KEY-8f2c".into(),
        updated_at: "2026-09-09T00:00:00Z".into(),
    };

    for (specifier, out) in [("{:?}", format!("{sub:?}")), ("{:#?}", format!("{sub:#?}"))] {
        for sentinel in [
            "SENTINEL-API-KEY-8f2c",
            "SENTINEL-SIGNATURE-1a7b",
            "SENTINEL-PAYLOAD-3c9d",
        ] {
            assert!(
                !out.contains(sentinel),
                "{specifier} leaked a secret field: {out}"
            );
        }
        // One marker per secret field — three, not zero and not fewer.
        assert_eq!(
            out.matches("<redacted>").count(),
            3,
            "{specifier} must redact api_key, signature and signed_payload: {out}"
        );
        // Quota and sync work debugs this row: the rest stays readable.
        assert!(out.contains("tenant-visible-42"), "tenant_id vanished");
        assert!(out.contains("Premium"), "tier vanished");
        assert!(out.contains("active"), "status vanished");
        assert!(out.contains("2027-01-01T00:00:00Z"), "expires_at vanished");
        assert!(out.contains("max_locations: 7"), "max_locations vanished");
        assert!(
            out.contains("max_pos_instances: 3"),
            "max_pos_instances vanished"
        );
        assert!(out.contains("store-pos"), "allowed_types vanished");
        assert!(out.contains("2026-09-09T00:00:00Z"), "updated_at vanished");
    }
}
// -- The two date engines: what they really promise ---------------------
//
// `lifecycle_state_at` (subscription.rs:1128) and `is_within_grace_period_at`
// (:752) are PARALLEL implementations over the same fields, and the doc
// paragraph at :1070 records that it used to claim the two can never disagree
// with `effective_tier`.
//
// **That claim is false.** The two ask different questions and deliberately
// answer two statuses differently:
//
//   - `is_within_grace_period_at` asks: does the paid grant still stand?
//     `canceled` and `revoked` return false in the `matches!` at :734.
//   - `lifecycle_state_at` asks: what state is this row in? `canceled` and
//     `paused` are their own states (:1069-1071), because callers must tell a
//     billing outcome from an abuse verdict (ADR #58 section 2.1).
//
// This test pins the honest contract: the grace engine, `effective_tier`
// and `lifecycle_state` agree on whether the grant stands on every cell.
// The two former carve-outs (`grace_period` reported unbounded, unknown
// statuses answered on the date alone) are closed.
#[test]
fn lifecycle_state_and_grace_period_agree_on_every_cell() {
    let now = chrono::Utc::now();
    let day = chrono::Duration::days(1);
    let iso =
        |off: chrono::Duration| (now + off).to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    let statuses = [
        "active",
        "canceled",
        "revoked",
        "paused",
        "expired",
        "grace_period",
        "something_else",
    ];
    let tiers = [
        SubscriptionTier::Free,
        SubscriptionTier::OneTime,
        SubscriptionTier::Plus,
        SubscriptionTier::Pro,
        SubscriptionTier::Premium,
        SubscriptionTier::Enterprise,
    ];
    let expiries: [Option<String>; 6] = [
        None,
        Some(iso(day * 30)),
        Some(iso(day)),
        Some(iso(-day)),
        Some(iso(-day * 400)),
        Some("not-a-date".into()),
    ];

    let mut checked = 0usize;
    let mut carve_outs = 0usize;
    for status in statuses {
        for tier in &tiers {
            for expiry in &expiries {
                let sub = TenantSubscription {
                    tenant_id: "default".into(),
                    tier: tier.clone(),
                    status: status.into(),
                    expires_at: expiry.clone(),
                    max_locations: 1,
                    max_pos_instances: 1,
                    allowed_types_json: "[]".into(),
                    signature: String::default(),
                    signed_payload: String::default(),
                    api_key: String::default(),
                    updated_at: String::default(),
                };
                let state = sub.lifecycle_state_at(now);
                let within_grace = sub.is_within_grace_period_at(now);
                // Compare the DECISION, not the returned tier: on a Free row
                // `effective_tier_at` answers Free whether or not the grant
                // stands, so value-equality is trivially true and would assert
                // nothing. Downgrading to Free is only observable on a PAID
                // tier, which is the same collapse `effective_tier_at`'s own
                // log line names.
                let downgraded = tier != &SubscriptionTier::Free
                    && sub.effective_tier_at(now) == SubscriptionTier::Free;
                let ctx = format!(
                    "status={status} tier={tier:?} expiry={expiry:?} grace={within_grace} state={state:?}"
                );

                // The grace engine and effective_tier are two readers of ONE
                // decision and must never disagree — but only on a PAID tier,
                // where the decision is observable. On a Free row
                // `effective_tier_at` answers Free regardless, so it is not a
                // second reader of the grace verdict there at all; asserting on
                // it would be asserting a tautology that happens to fail for
                // the canceled case.
                if tier != &SubscriptionTier::Free {
                    assert_eq!(!downgraded, within_grace, "effective_tier vs grace: {ctx}");
                }
                checked += 1;

                // Everything the lifecycle engine reports must match the grace
                // verdict, except the two statuses that get their own state on
                // purpose and are documented as not grace cases.
                let state_is_usable = matches!(
                    state,
                    SubscriptionLifecycleState::Active | SubscriptionLifecycleState::Grace
                );
                // No carve-outs remain: `grace_period` is bounded by the
                // same expiry-plus-grace deadline in both engines, and
                // an unrecognised status fails closed in both
                // (`Unavailable` / not within grace) instead of the
                // grace engine answering on the date alone.
                if state_is_usable != within_grace {
                    carve_outs += 1;
                }
            }
        }
    }
    assert_eq!(checked, 7 * 6 * 6, "the matrix must be walked in full");
    assert_eq!(carve_outs, 0, "the engines must agree on every cell");
}

/// MSL-13: the server's explicit `expired` verdict is ignored by the grace
/// engine, so an expired tenant keeps its PAID tier wherever `effective_tier`
/// is the source of truth -- including the central quota gate.
#[test]
fn server_expired_status_does_not_keep_the_paid_tier() {
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    // A row the SERVER marked expired while the date is still in the future:
    // a contradictory row, which is exactly what an explicit verdict is for.
    let sub = TenantSubscription {
        tenant_id: "default".into(),
        tier: SubscriptionTier::Enterprise,
        status: "expired".into(),
        expires_at: Some((chrono::Utc::now() + chrono::Duration::days(30)).to_rfc3339()),
        max_locations: 99,
        max_pos_instances: 99,
        allowed_types_json: "[]".into(),
        signature: String::default(),
        signed_payload: String::default(),
        api_key: String::default(),
        updated_at: now,
    };
    assert_eq!(
        sub.lifecycle_state(),
        SubscriptionLifecycleState::Expired,
        "the lifecycle engine honours the server verdict",
    );
    assert_eq!(
        sub.effective_tier(),
        SubscriptionTier::Free,
        "an expired row must not keep an Enterprise tier, or the quota gate grants paid limits to a subscription the server has ended",
    );
}

/// `as_str` and `lifecycle_state_at` speak TWO DIFFERENT vocabularies, and this
/// pins both so neither drifts into the other.
///
/// I first wrote this as a round-trip test (`lifecycle_state_at(as_str()) == self`)
/// and it FAILED on `Grace`, which looked like a defect. It is not: the two
/// strings come from different sources and only happen to overlap.
///
///   - `as_str` is the WIRE/DB form of the *normalized* state. It is the serde
///     `snake_case` form (`ui/src/api/subscription.ts` types this exact union
///     and its `SubscriptionContext` tests assert `state === "grace"`), and it
///     is what `AvailabilityFacts::state` is rendered from.
///   - `lifecycle_state_at` reads the SERVER's `tenant_subscription.status`
///     column, whose vocabulary is the license server's: `active`,
///     `grace_period`, `paused`, `canceled`, `revoked`, `expired`.
///
/// So `Grace` is "grace" on the wire and `grace_period` in the column, and the
/// licensing layer's `GracePeriod` (camelCase, `kasirmu-bridge/src/license.rs`)
/// is a THIRD spelling on a third axis. Round-tripping across them is not a
/// contract and must not be made one -- the only statuses the two share
/// literally are the five that are spelled identically.
#[test]
fn lifecycle_state_as_str_is_the_wire_form_not_the_status_column_vocabulary() {
    // The wire form, pinned against the UI union in ui/src/api/subscription.ts.
    assert_eq!(SubscriptionLifecycleState::Grace.as_str(), "grace");

    // The column vocabulary, pinned at the reader. `grace` is NOT a status the
    // server writes, so it fails closed to Unavailable -- correctly.
    let recent = (chrono::Utc::now() - chrono::Duration::days(1)).to_rfc3339();
    assert_eq!(
        state_sub(SubscriptionTier::Plus, "grace_period", Some(recent)).lifecycle_state(),
        SubscriptionLifecycleState::Grace,
    );
    assert_eq!(
        state_sub(SubscriptionTier::Plus, "grace", None).lifecycle_state(),
        SubscriptionLifecycleState::Unavailable,
        "the column never holds the wire spelling; Unavailable is the fail-closed answer",
    );

    // Every state's wire form is a value the UI union declares, and each is
    // distinct -- so a new variant cannot silently collide with an old one.
    let all = [
        SubscriptionLifecycleState::Active,
        SubscriptionLifecycleState::Grace,
        SubscriptionLifecycleState::Expired,
        SubscriptionLifecycleState::Canceled,
        SubscriptionLifecycleState::Revoked,
        SubscriptionLifecycleState::Paused,
        SubscriptionLifecycleState::Unavailable,
    ];
    let mut seen = std::collections::BTreeSet::new();
    for state in all {
        assert!(
            seen.insert(state.as_str()),
            "two states share the wire string {state:?}",
        );
    }
    assert_eq!(seen.len(), 7, "every variant must have its own wire form");
}

// ── MSL-32: a ledger READ failure must not look like an empty ledger ──

/// A database that cannot answer the `MAX(created_at)` queries is not a
/// database with an empty ledger.
///
/// `compute_max_ledger_timestamp` treated both the same: `.unwrap_or(None)`
/// turned every `rusqlite::Error` into "no rows", and the `(None, None)` arm
/// is defined as "no ledger data -- use current time", so the function
/// answered with `Utc::now()`. Every consumer of that answer is a
/// clock-tampering defence, and each one is defeated by handing it the wall
/// clock:
///
/// * `validate_clock_rollback` compares the result against `Utc::now()`, so
///   it compares the clock against itself and passes -- the rollback goes
///   undetected on a broken database.
/// * `effective_tier_for_connection` is the fail-CLOSED tier resolver
///   (`db::quota_gate::Store::resolve_tier_fail_closed`); the wall clock is
///   the one input that makes it over-credit (a live subscription is
///   "within grace") instead of degrade to `Free`.
/// * `get_license_status` reports the failure as `ClockTampered` and prints
///   the database error as the user-facing message: a wrong diagnosis.
///
/// Renaming the tables away is the smallest way to make the reads fail while
/// leaving the connection itself healthy -- so the only thing under test is
/// the swallow, not a dead connection.
#[test]
fn a_broken_ledger_read_is_not_reported_as_an_empty_ledger() {
    use crate::migrations;
    let conn = migrations::fresh_db();

    conn.execute_batch(
        "ALTER TABLE sales RENAME TO sales_hidden;\
         ALTER TABLE audit_log RENAME TO audit_log_hidden;",
    )
    .unwrap();

    // The read failed. Saying "the ledger is empty" here hands the caller
    // `Utc::now()` -- the wall clock the guard exists to distrust.
    let ts = TenantSubscription::compute_max_ledger_timestamp(&conn);
    assert!(
        ts.is_err(),
        "a failed ledger read must not be answered as an empty ledger; got {ts:?}"
    );

    // The live consequence: the rollback guard must fail closed (Err), not
    // silently pass by comparing the system clock against itself.
    assert!(
        TenantSubscription::validate_clock_rollback(&conn).is_err(),
        "the rollback guard must not pass when the ledger cannot be read"
    );
}

// -- ADR-81: entitlement comes from the verified payload ------------------

/// A throwaway signing key and its public PEM.
///
/// The production key's private half is not in the repo, so a test that wants
/// a VERIFYING row has to mint its own and pass the PEM to
/// [`TenantSubscription::load_with_public_key`].
fn adr81_keypair() -> (rsa::PrivateKey, String) {
    use rsa::pkcs8::EncodePublicKey;

    let private = rsa::PrivateKey::new(&mut rand::rng(), 2048).expect("generate test RSA key");
    let public_pem = private
        .to_public_key()
        .to_public_key_pem(rsa::pkcs8::LineEnding::LF)
        .expect("export public key PEM");
    (private, public_pem)
}

fn adr81_sign(key: &rsa::PrivateKey, payload: &str) -> String {
    use base64::Engine;
    use rsa::pkcs1v15::SigningKey;
    use rsa::signature::{SignatureEncoding, Signer};

    let signing_key = SigningKey::<sha2::Sha256>::new(key.clone());
    base64::engine::general_purpose::STANDARD
        .encode(signing_key.sign(payload.as_bytes()).to_bytes())
}

fn adr81_payload(tier: &str, expires_at: &str) -> String {
    format!(
        r#"{{"tenant_id":"default","tier_key":"{tier}","status":"active",
            "max_locations":5,"max_pos_instances":7,"allowed_types":["store-pos"],
            "starts_at":"2026-01-01T00:00:00Z","expires_at":"{expires_at}",
            "grace_until":"2027-01-15T00:00:00Z","issued_at":"2026-01-01T00:00:00Z"}}"#
    )
}

/// Replace the seeded bootstrap row with one whose columns and payload are
/// supplied independently, so a test can make them disagree.
fn adr81_insert_row(
    conn: &rusqlite::Connection,
    column_tier: &str,
    column_expires: &str,
    column_max_locations: i64,
    signature: &str,
    payload: &str,
) {
    conn.execute(
        "INSERT OR REPLACE INTO tenant_subscription
         (tenant_id, tier_key, status, expires_at, max_locations, max_pos_instances,
          allowed_types_json, signature, signed_payload, updated_at)
         VALUES ('default', ?1, 'active', ?2, ?3, 3, '[]', ?4, ?5, '2026-01-01T00:00:00Z')",
        rusqlite::params![
            column_tier,
            column_expires,
            column_max_locations,
            signature,
            payload
        ],
    )
    .expect("seed tenant_subscription row");
}

/// A validly signed licence yields the tier it names.
#[test]
fn a_valid_signed_licence_yields_its_tier() {
    let conn = crate::migrations::fresh_db();
    let (key, public_pem) = adr81_keypair();
    let payload = adr81_payload("pro", "2027-01-01T00:00:00Z");
    let signature = adr81_sign(&key, &payload);
    adr81_insert_row(
        &conn,
        "pro",
        "2027-01-01T00:00:00Z",
        5,
        &signature,
        &payload,
    );

    let row = TenantSubscription::load_with_public_key(&conn, "default", Some(&public_pem))
        .expect("load")
        .expect("row must exist");
    assert_eq!(row.tier, SubscriptionTier::Pro);
    assert_eq!(row.expires_at.as_deref(), Some("2027-01-01T00:00:00Z"));
    assert_eq!(row.max_locations, 5);
    assert_eq!(row.max_pos_instances, 7);

    let claims = row
        .verified_claims_with_key(Some(&public_pem))
        .expect("claims")
        .expect("a signed row has claims");
    assert_eq!(claims.tier(), SubscriptionTier::Pro);
}

/// Tampering with the tier COLUMN while the payload is intact yields the
/// payload's tier: the column never gates a feature again (ADR-81 D1/D2).
#[test]
fn tampering_with_the_tier_column_yields_the_payloads_tier() {
    let conn = crate::migrations::fresh_db();
    let (key, public_pem) = adr81_keypair();
    let payload = adr81_payload("pro", "2027-01-01T00:00:00Z");
    let signature = adr81_sign(&key, &payload);
    // Every entitlement column is rewritten to a higher tier / longer lease.
    adr81_insert_row(
        &conn,
        "premium",
        "2035-01-01T00:00:00Z",
        99,
        &signature,
        &payload,
    );

    let row = TenantSubscription::load_with_public_key(&conn, "default", Some(&public_pem))
        .expect("load")
        .expect("row must exist");
    assert_eq!(
        row.tier,
        SubscriptionTier::Pro,
        "the signed payload wins over a tampered tier_key column"
    );
    assert_eq!(row.expires_at.as_deref(), Some("2027-01-01T00:00:00Z"));
    assert_eq!(row.max_locations, 5, "the signed quota wins, not the 99");
}

/// One flipped byte inside the signed payload yields FREE and does not panic,
/// even when the columns still claim a paid tier.
#[test]
fn a_single_tampered_payload_byte_yields_free_without_panicking() {
    let conn = crate::migrations::fresh_db();
    let (key, public_pem) = adr81_keypair();
    let payload = adr81_payload("pro", "2027-01-01T00:00:00Z");
    let signature = adr81_sign(&key, &payload);
    let tampered = payload.replacen("\"pro\"", "\"prx\"", 1);
    assert_ne!(tampered, payload, "the tamper must actually change a byte");
    adr81_insert_row(
        &conn,
        "pro",
        "2027-01-01T00:00:00Z",
        5,
        &signature,
        &tampered,
    );

    let row = TenantSubscription::load_with_public_key(&conn, "default", Some(&public_pem))
        .expect("load")
        .expect("row must exist");
    assert_eq!(row.tier, SubscriptionTier::Free);
    assert_eq!(row.max_locations, 1);
    // The payload is kept, so the row stays visibly unverifiable instead of
    // looking like a fresh activation.
    assert_eq!(row.signed_payload, tampered);

    // The production key path agrees, and does not panic either.
    let embedded = TenantSubscription::load(&conn, "default")
        .expect("load")
        .expect("row must exist");
    assert_eq!(embedded.tier, SubscriptionTier::Free);
}

/// An expired licence yields FREE at the entitlement level (the POS gate keeps
/// its existing read-only bite for a VERIFIED out-of-grace row).
#[test]
fn an_expired_licence_yields_free() {
    let conn = crate::migrations::fresh_db();
    let (key, public_pem) = adr81_keypair();
    let payload = adr81_payload("pro", "2020-01-01T00:00:00Z");
    let signature = adr81_sign(&key, &payload);
    adr81_insert_row(
        &conn,
        "pro",
        "2020-01-01T00:00:00Z",
        5,
        &signature,
        &payload,
    );

    let row = TenantSubscription::load_with_public_key(&conn, "default", Some(&public_pem))
        .expect("load")
        .expect("row must exist");
    assert_eq!(
        row.tier,
        SubscriptionTier::Pro,
        "the payload still names pro"
    );
    assert_eq!(
        row.effective_tier(),
        SubscriptionTier::Free,
        "an expired licence must resolve to the free entitlement"
    );
}

/// A missing or garbage licence yields a USABLE free entitlement: the POS
/// keeps selling instead of returning an error (ADR-81 D3).
#[test]
fn a_missing_or_garbage_licence_keeps_the_pos_sellable() {
    use crate::migrations;

    let conn = migrations::fresh_db();

    // Missing row: exactly what the loader hands the gate.
    let missing = TenantSubscription::pos_entitlement_or_free(None);
    assert_eq!(missing.tier, SubscriptionTier::Free);
    assert!(
        missing.enforce_pos_writable().is_ok(),
        "a missing licence must not block selling"
    );

    // Garbage row: paid columns, unparseable payload, junk signature.
    adr81_insert_row(
        &conn,
        "enterprise",
        "2035-01-01T00:00:00Z",
        99,
        "!!not-base64!!",
        "not json",
    );
    let row = TenantSubscription::load(&conn, "default")
        .expect("load")
        .expect("row must exist");
    assert_eq!(row.tier, SubscriptionTier::Free);

    let gated = TenantSubscription::pos_entitlement_or_free(Some(row));
    assert_eq!(gated.tier, SubscriptionTier::Free);
    assert!(
        gated.enforce_pos_writable().is_ok(),
        "an unverifiable licence must not block selling"
    );
}

/// The server status verdict is written verbatim from an unsigned
/// response (`apply_license_verdict_to_cache`), and the revoked checks
/// already read it case-insensitively. The grace/lifecycle engines
/// matched exact lowercase, so a verdict spelled `Expired`/`Canceled`
/// kept the paid tier while `verify_signature_with_crl` treated
/// `Revoked` as revoked — one verdict, two readings, paid side winning.
#[test]
fn server_status_verdict_spelling_variants_still_narrow_the_grant() {
    let now = chrono::DateTime::parse_from_rfc3339("2026-12-29T00:00:00Z")
        .unwrap()
        .with_timezone(&chrono::Utc);
    let future = Some("2027-06-01T00:00:00Z".to_string());
    for (status, state) in [
        ("Canceled", SubscriptionLifecycleState::Canceled),
        ("REVOKED", SubscriptionLifecycleState::Revoked),
        (" Paused ", SubscriptionLifecycleState::Paused),
        ("Expired", SubscriptionLifecycleState::Expired),
    ] {
        let sub = state_sub(SubscriptionTier::Pro, status, future.clone());
        assert_eq!(sub.lifecycle_state_at(now), state, "status={status:?}");
        assert!(
            !sub.is_within_grace_period_at(now),
            "status={status:?} must never be within grace"
        );
        assert_eq!(
            sub.effective_tier_at(now),
            SubscriptionTier::Free,
            "status={status:?} must not keep the paid tier"
        );
    }
    let active = state_sub(SubscriptionTier::Pro, "Active", future);
    assert_eq!(
        active.lifecycle_state_at(now),
        SubscriptionLifecycleState::Active
    );
    assert!(active.is_within_grace_period_at(now));
}
