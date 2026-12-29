use super::*;

use crate::testing::{
    FAIL_CLOSED_GATES_LOCKED, FAIL_CLOSED_STATE, FAIL_CLOSED_TIER, seeded_row_loads,
    seeded_row_reaches_a_paid_tier, seeded_row_verdict_for_tier,
};
use kasirmu_core::availability::AvailabilityReason;
use kasirmu_core::subscription::TenantSubscription;

/// A provisioned store, via the shared harness so the seeded baseline
/// (ADR #56 §2.6: location, legal entity, workspace instances, BOOTSTRAP_FREE
/// subscription) is present. Calling `migrations::fresh_db()` directly would
/// skip that seed and make every fail-closed arm pass for the wrong reason.
fn fresh_db() -> rusqlite::Connection {
    crate::testing::temp_conn()
}

fn seed_tier(conn: &rusqlite::Connection, tier_key: &str) {
    conn.execute(
        "UPDATE tenant_subscription SET tier_key = ?1 WHERE tenant_id = 'default'",
        [tier_key],
    )
    .unwrap();
}

fn caps(conn: &rusqlite::Connection) -> SubscriptionCapabilitiesDto {
    load_capabilities(conn, SubscriptionReadPolicy::DESKTOP).unwrap()
}

// -- The shared fork contract (crate::testing; RULE at testing.rs:217-221) --

// Every entitlement expectation below is a RUNTIME fork, never a single
// arm, and since 19-09-26 it forks on TWO predicates rather than one: a row
// stamped `free` follows `seeded_row_verdict_for_tier("free")` =
// `seeded_row_loads()` (true in BOTH profiles - the sentinel is honoured on a
// free-tier row everywhere), while any PAID stamp follows
// `seeded_row_reaches_a_paid_tier()` (debug only). The unverifiable arm
// asserts the FAIL-CLOSED PROJECTION rather than the debug truth. No
// #[cfg(not(debug_assertions))] arm is introduced here: such an arm cannot be
// reached through a runtime branch, and it also trips unused_imports under
// RUSTFLAGS=-D warnings in dev-ci#cargo-check.

/// The guard every unverifiable-row arm runs FIRST. seeded_row_loads() == false
// collapses five causes (lost row, mis-shaped table, public-key failure, the
// intended base64 reject, a real RSA mismatch), so a fail-closed assertion
// about an ABSENT row proves nothing: pin the row, the tier stamp this
// fixture wrote, and the row's own signature verdict before projecting.
fn assert_seeded_row(conn: &rusqlite::Connection, stamped_tier: &str) -> TenantSubscription {
    let row = TenantSubscription::load(conn, "default")
        .expect("the tenant_subscription read must succeed")
        .expect("the seeded default row must EXIST: seeded_row_loads() == false is also the answer for a lost seed, and a fixture fork must never read a broken migration as a profile difference");
    assert_eq!(
        row.tier.tier_key(),
        stamped_tier,
        "the fixture's tier stamp must be on the row the release arm is reading"
    );
    assert_eq!(
        row.verify_signature().is_ok(),
        seeded_row_verdict_for_tier(stamped_tier),
        "the row this fixture reads must be the row the fork predicate is about"
    );
    row
}

/// The caps DTO as the read projects it when NO row verifies. The Free caps
// (1 / 1 / 1 / 90 days) are the same numbers
// capabilities_reflect_free_tier_and_zero_usage pins on its release leg, so
// nothing here is invented to fit this fork.
fn assert_caps_fail_closed(dto: &SubscriptionCapabilitiesDto) {
    assert_eq!(
        dto.tier, FAIL_CLOSED_TIER,
        "an unverifiable row projects the fail-closed tier, never the stamped one"
    );
    assert_eq!(
        dto.state, FAIL_CLOSED_STATE,
        "the lifecycle axis reports the failed read, not the row's status column"
    );
    assert_eq!(dto.status, FAIL_CLOSED_STATE, "status reads the same row");
    assert_eq!(dto.expires_at, None, "an unreadable row yields no date");
    assert_eq!(dto.grace_until, None, "and no grace deadline");
    assert!(!dto.is_expired, "Unavailable is deliberately not Expired");
    assert!(dto.addons.is_empty(), "no add-on survives a failed read");
    assert_eq!(
        dto.max_locations,
        Some(1),
        "the caps are Free caps, because the tier is the fail-closed Free"
    );
    assert_eq!(dto.max_pos_instances, Some(1), "Free POS cap");
    assert_eq!(dto.max_staff_users, Some(1), "Free staff cap");
    assert_eq!(dto.sales_history_days, Some(90), "Free history cap");
    assert_eq!(
        dto.supports_qris, FAIL_CLOSED_GATES_LOCKED,
        "a rejected row grants nothing"
    );
    assert_eq!(
        dto.supports_analytics, FAIL_CLOSED_GATES_LOCKED,
        "a rejected row grants nothing"
    );
    assert_eq!(
        dto.supports_loyalty, FAIL_CLOSED_GATES_LOCKED,
        "a rejected row grants nothing"
    );
}

/// The verdict as the read explains itself when NO row verifies: lifecycle
// outranks the other five axes, so a forked verdict fixture lands on
// lifecycle whatever tier, quota, role, scope or server-policy answer the
// debug arm names. Pinned to the product accessor, not a remembered string.
fn assert_verdict_fail_closed(v: &FeatureVerdict) {
    assert_eq!(
        v.available, FAIL_CLOSED_GATES_LOCKED,
        "no gate opens for an unverifiable row"
    );
    assert_eq!(
        v.reason_code(),
        Some(AvailabilityReason::Lifecycle.as_str()),
        "lifecycle is the highest-precedence denial left standing when nothing verified"
    );
    assert_eq!(
        v.detail.tier, FAIL_CLOSED_TIER,
        "the verdict echoes the fail-closed tier"
    );
    assert_eq!(
        v.detail.state, FAIL_CLOSED_STATE,
        "the verdict echoes the fail-closed state"
    );
    assert_eq!(
        v.detail.expires_at, None,
        "no expiry is readable from the row"
    );
    assert_eq!(v.detail.grace_until, None, "and no grace deadline");
}

#[test]
fn capabilities_reflect_free_tier_and_zero_usage() {
    let conn = fresh_db();
    let dto = caps(&conn);
    // In debug builds, load_capabilities upgrades Free -> Premium
    // so all features are available during development.
    #[cfg(debug_assertions)]
    {
        assert_eq!(
            dto.tier, "premium",
            "debug builds upgrade Free tier to Premium"
        );
        assert_eq!(dto.max_locations, Some(5));
        assert_eq!(dto.max_staff_users, Some(50));
        assert_eq!(dto.sales_history_days, None, "Premium = unlimited history");
        assert!(dto.supports_qris);
        assert!(dto.supports_analytics);
        assert!(dto.supports_loyalty);
    }
    #[cfg(not(debug_assertions))]
    {
        assert_eq!(dto.tier, "free");
        assert_eq!(dto.max_locations, Some(1));
        assert_eq!(dto.max_staff_users, Some(1));
        assert_eq!(dto.sales_history_days, Some(90));
        // Dynamic QRIS is included on every tier, Free included
        // (owner ruling, c862c21fec); fail-closed/expired still lock it.
        assert!(dto.supports_qris);
        assert!(!dto.supports_analytics);
        assert!(!dto.supports_loyalty);
    }
    assert_eq!(dto.location_count, 1, "fresh DB seeds the primary store");
    assert_eq!(dto.staff_count, 0);
    assert_eq!(dto.terminal_count, 0);
}

#[test]
fn capabilities_reflect_plus_and_pro_tiers() {
    let conn = fresh_db();
    seed_tier(&conn, "plus");
    let dto = caps(&conn);
    if seeded_row_reaches_a_paid_tier() {
        assert_eq!(dto.tier, "plus");
        assert_eq!(dto.max_locations, Some(1));
        assert_eq!(dto.max_pos_instances, Some(2));
        assert_eq!(dto.max_staff_users, Some(5));
        assert_eq!(dto.sales_history_days, Some(365));
        assert!(dto.supports_qris);
        assert!(!dto.supports_analytics, "analytics stays Pro+");
        assert!(!dto.supports_loyalty, "loyalty stays Premium+");

        seed_tier(&conn, "pro");
        let dto = caps(&conn);
        assert_eq!(dto.tier, "pro");
        assert_eq!(dto.max_locations, Some(2));
        assert_eq!(dto.max_pos_instances, Some(5));
        assert_eq!(dto.max_staff_users, Some(20));
        assert!(dto.supports_analytics);
        assert!(!dto.supports_loyalty);
    } else {
        // Release: the row exists and still carries the PLUS stamp in its own
        // column, and none of it reaches the caller — the caps are the
        // fail-closed Free projection for both legs.
        assert_seeded_row(&conn, "plus");
        assert_caps_fail_closed(&dto);
        seed_tier(&conn, "pro");
        let dto = caps(&conn);
        assert_seeded_row(&conn, "pro");
        assert_caps_fail_closed(&dto);
    }
}

#[test]
fn capabilities_reflect_premium_tier() {
    let conn = fresh_db();
    seed_tier(&conn, "premium");
    let dto = caps(&conn);
    if seeded_row_reaches_a_paid_tier() {
        assert_eq!(dto.tier, "premium");
        // C4.2: Premium allows up to 5 stores self-serve
        assert_eq!(dto.max_locations, Some(5));
        assert_eq!(dto.max_pos_instances, None);
        assert_eq!(dto.max_staff_users, Some(50));
        assert_eq!(dto.sales_history_days, None); // unlimited
        assert!(dto.supports_qris);
        assert!(dto.supports_analytics);
        assert!(dto.supports_loyalty);
    } else {
        // Release: the PREMIUM stamp is on the row; the caps are Free.
        assert_seeded_row(&conn, "premium");
        assert_caps_fail_closed(&dto);
    }
}

// ── Lifecycle state + fail-closed (todo-global-saas-1.md §B) ─────────

#[test]
fn capabilities_report_active_state_for_bootstrap_row() {
    let conn = fresh_db();
    let dto = caps(&conn);
    if seeded_row_loads() {
        assert_eq!(dto.state, "active");
        assert_eq!(dto.status, "active");
        assert_eq!(dto.expires_at, None);
        assert_eq!(dto.grace_until, None);
        assert!(!dto.is_expired);
    } else {
        // Release: the row is present, its status COLUMN still reads active,
        // and the read projects unavailable for all of it.
        let row = assert_seeded_row(&conn, "free");
        assert_eq!(
            row.status, "active",
            "the seeded column must still say active - it is the READ that fails, not the data"
        );
        assert_eq!(dto.state, FAIL_CLOSED_STATE, "the read is unavailable");
        assert_eq!(dto.status, FAIL_CLOSED_STATE, "status reads the same row");
        assert_eq!(dto.expires_at, None, "no date survives an unreadable row");
        assert_eq!(dto.grace_until, None);
        assert!(!dto.is_expired, "Unavailable is not Expired");
    }
}

#[test]
fn capabilities_fail_closed_when_subscription_row_missing() {
    let conn = fresh_db();
    conn.execute(
        "DELETE FROM tenant_subscription WHERE tenant_id = 'default'",
        [],
    )
    .unwrap();
    let dto = caps(&conn);
    assert_eq!(dto.state, "unavailable");
    assert_eq!(dto.status, "unavailable");
    assert_eq!(dto.expires_at, None);
    assert_eq!(dto.grace_until, None);
    assert!(!dto.is_expired);
    // Fail closed: Free entitlements — the debug Premium upgrade must not
    // apply, so every tier gate locks even in dev builds.
    assert_eq!(dto.tier, "free");
    assert!(!dto.supports_qris);
    assert!(!dto.supports_analytics);
    assert!(!dto.supports_loyalty);
    assert_eq!(dto.addons, [] as [std::string::String; 0]);
    // Usage counts stay best-effort readable (banner inputs only).
    assert_eq!(dto.location_count, 1, "fresh DB seeds the primary store");
}

#[test]
fn capabilities_fail_closed_when_signature_tampered() {
    let conn = fresh_db();
    conn.execute(
        "UPDATE tenant_subscription SET signature = 'tampered' WHERE tenant_id = 'default'",
        [],
    )
    .unwrap();
    let dto = caps(&conn);
    assert_eq!(dto.state, "unavailable");
    assert_eq!(dto.status, "unavailable");
    assert_eq!(dto.tier, "free");
    assert!(!dto.supports_qris);
}

#[test]
fn capabilities_report_grace_state_within_offline_grace() {
    // Row columns are independent of the signature (verify_signature
    // covers only signed_payload), so a local snapshot edit is enough to
    // drive the state machine. Premium grace is 30 days.
    let conn = fresh_db();
    seed_tier(&conn, "premium");
    let recent = (chrono::Utc::now() - chrono::Duration::days(7)).to_rfc3339();
    conn.execute(
        "UPDATE tenant_subscription SET expires_at = ?1 WHERE tenant_id = 'default'",
        [&recent],
    )
    .unwrap();
    let dto = caps(&conn);
    if seeded_row_reaches_a_paid_tier() {
        assert_eq!(dto.state, "grace");
        assert_eq!(dto.status, "active");
        assert_eq!(dto.expires_at.as_deref(), Some(recent.as_str()));
        assert!(dto.grace_until.is_some(), "grace deadline must be computed");
        assert!(!dto.is_expired);
        // Within grace the REAL tier applies (operational continuity) — the
        // debug Free→Premium upgrade does not mask the state.
        assert_eq!(dto.tier, "premium");
    } else {
        // Release: the PREMIUM stamp and the expiry this fixture wrote are both
        // still on the row; the grace machine never sees them, because the
        // signature gate closes before the state machine runs.
        let row = assert_seeded_row(&conn, "premium");
        assert_eq!(
            row.expires_at.as_deref(),
            Some(recent.as_str()),
            "the fixture expiry stamp must be on the row the release arm reads"
        );
        assert_caps_fail_closed(&dto);
    }
}

#[test]
fn capabilities_report_expired_state_and_free_entitlements() {
    let conn = fresh_db();
    seed_tier(&conn, "plus");
    // Plus grace is 14 days — 30 days past expiry is outside it.
    let old = (chrono::Utc::now() - chrono::Duration::days(30)).to_rfc3339();
    conn.execute(
        "UPDATE tenant_subscription SET expires_at = ?1 WHERE tenant_id = 'default'",
        [&old],
    )
    .unwrap();
    let dto = caps(&conn);
    if seeded_row_reaches_a_paid_tier() {
        assert_eq!(dto.state, "expired");
        assert_eq!(dto.status, "active");
        assert_eq!(dto.expires_at.as_deref(), Some(old.as_str()));
        assert_eq!(dto.grace_until, None, "grace deadline is None when expired");
        assert!(dto.is_expired, "is_expired is true when in expired state");
        assert_eq!(
            dto.tier, "free",
            "outside grace the tier downgrades to Free"
        );
        assert!(!dto.supports_qris);
    } else {
        // Release: the PLUS stamp and the past expiry are on the row, and the
        // read still cannot get to them - so the answer is the fail-closed
        // projection, which is NOT the same fact as "expired": a rejected
        // signature yields unknown, never a date.
        let row = assert_seeded_row(&conn, "plus");
        assert_eq!(
            row.expires_at.as_deref(),
            Some(old.as_str()),
            "the fixture expiry stamp must be on the row the release arm reads"
        );
        assert_caps_fail_closed(&dto);
    }
}

#[test]
fn capabilities_report_canceled_state_even_with_live_expiry() {
    let conn = fresh_db();
    seed_tier(&conn, "pro");
    let future = (chrono::Utc::now() + chrono::Duration::days(30)).to_rfc3339();
    conn.execute(
        "UPDATE tenant_subscription SET status = 'canceled', expires_at = ?1
         WHERE tenant_id = 'default'",
        [future],
    )
    .unwrap();
    let dto = caps(&conn);
    if seeded_row_reaches_a_paid_tier() {
        assert_eq!(dto.state, "canceled");
        assert_eq!(dto.tier, "free", "canceled is never within grace");
    } else {
        // Release: the CANCELED status is on the row (and the PRO stamp), yet
        // the projected state is unavailable - the read never reaches the
        // lifecycle machine that would name it canceled.
        let row = assert_seeded_row(&conn, "pro");
        assert_eq!(
            row.status, "canceled",
            "the fixture status stamp must be on the row"
        );
        assert_caps_fail_closed(&dto);
    }
}

#[test]
fn capabilities_report_paused_state() {
    let conn = fresh_db();
    seed_tier(&conn, "plus");
    conn.execute(
        "UPDATE tenant_subscription SET status = 'paused' WHERE tenant_id = 'default'",
        [],
    )
    .unwrap();
    let dto = caps(&conn);
    if seeded_row_reaches_a_paid_tier() {
        assert_eq!(dto.state, "paused");
        // AMENDED 2026-09-25 for MSL-13 (2c34d8b47, same day).
        //
        // This asserted tier == "plus" with the reason "pause flags the state;
        // entitlements unchanged here". That was the behaviour before MSL-13 added
        // `paused` to the explicit-verdict family, and it is now WRONG. The rule it
        // replaced is stated at subscription.rs:695-699: an EXPLICIT server-written
        // verdict about the grant must beat the date arithmetic, because `paused`
        // (like `canceled`, `revoked`, `expired`) IS the verdict. Before it, a row
        // the server had ended while `expires_at` was still in the future counted as
        // "within grace" and `effective_tier` returned the PAID tier, granting full
        // paid limits to a subscription the server had already stopped.
        //
        // So paused reverts entitlements to Free, exactly as `canceled` does one test
        // above and `expired` does in the sibling — this test was the only one of the
        // three still asserting the pre-MSL-13 behaviour. The STATE assertion above is
        // unchanged and still passes: the lifecycle machine names `paused`, and only
        // the entitlement half moved.
        assert_eq!(
            dto.tier, "free",
            "paused is an explicit verdict: it reverts entitlements to Free, as canceled and expired do"
        );
    } else {
        // Release: PAUSED is on the row and PLUS is the stamped tier; the
        // projection is unavailable + Free because nothing verified.
        let row = assert_seeded_row(&conn, "plus");
        assert_eq!(
            row.status, "paused",
            "the fixture status stamp must be on the row"
        );
        assert_caps_fail_closed(&dto);
    }
}

#[test]
fn capabilities_reflect_server_status_refresh() {
    let conn = fresh_db();
    seed_tier(&conn, "pro");
    let future = (chrono::Utc::now() + chrono::Duration::days(45)).to_rfc3339();

    // Initially active without expiry
    let before = caps(&conn);
    if seeded_row_reaches_a_paid_tier() {
        assert_eq!(before.status, "active");
        assert_eq!(before.expires_at, None);
    } else {
        assert_seeded_row(&conn, "pro");
        assert_eq!(
            before.status, FAIL_CLOSED_STATE,
            "release reads unavailable whatever the status column says"
        );
        assert_eq!(before.expires_at, None);
    }

    // ADR-81 D4: the status endpoint may refresh the lifecycle STATUS
    // unsigned, but `expires_at` is a signature-covered claim. Offering a
    // new expiry through the refresh does not write it — an unsigned expiry
    // write is exactly the grant-forgery the ruling closes — while the
    // status verdict in the same refresh still lands. (The refresh used to
    // refuse totally, which discarded revoked verdicts whose expiry the
    // stored payload did not bind; the decoupling is asserted, not assumed.)
    kasirmu_core::license_verification::refresh_subscription_status_from_server(
        &conn,
        "default",
        "active",
        Some(&future),
    )
    .expect("an unbound expiry is ignored, not an error (ADR-81 D4)");
    let row = assert_seeded_row(&conn, "pro");
    assert_eq!(row.status, "active", "the status verdict refreshes the row");
    assert_eq!(
        row.expires_at, None,
        "the unsigned expiry must not reach the row"
    );

    // A real extension arrives as a freshly signed payload through
    // `store_subscription` — the re-sign path. The signature below is the
    // BOOTSTRAP_FREE sentinel, the only signature a test can seed (the
    // production private key is not in the repo; see license_tests.rs),
    // so the row forks exactly as the seeded paid stamp above does:
    // debug reads the columns, release fails closed.
    let grace = (chrono::Utc::now() + chrono::Duration::days(59)).to_rfc3339();
    let payload = format!(
        "{{\"tenant_id\":\"default\",\"tier_key\":\"pro\",\"status\":\"active\",\
          \"max_locations\":2,\"max_pos_instances\":5,\
          \"allowed_types\":[\"store-pos\",\"restaurant-pos\",\"admin\"],\
          \"starts_at\":\"2026-01-01T00:00:00Z\",\"expires_at\":\"{future}\",\
          \"grace_until\":\"{grace}\",\"issued_at\":\"2026-01-01T00:00:00Z\"}}"
    );
    kasirmu_core::license_verification::store_subscription(
        &conn,
        "default",
        &payload,
        "BOOTSTRAP_FREE",
    )
    .unwrap();

    // Cache should immediately reflect the re-signed status and expiry
    let after = caps(&conn);
    if seeded_row_reaches_a_paid_tier() {
        assert_eq!(after.status, "active");
        assert_eq!(after.expires_at.as_deref(), Some(future.as_str()));
        assert_eq!(after.state, "active");
        assert!(!after.is_expired);
    } else {
        // Release: the re-sign DID write - the row carries both stamps - and
        // the read still projects the fail-closed pair, because an
        // unverifiable row is never trusted with a status or a date.
        let row = assert_seeded_row(&conn, "pro");
        assert_eq!(
            row.status, "active",
            "the re-signed status stamp must be on the row"
        );
        assert_eq!(
            row.expires_at.as_deref(),
            Some(future.as_str()),
            "the re-signed expiry stamp must be on the row"
        );
        assert_caps_fail_closed(&after);
    }

    // Now simulate cancellation from server. Status-only (`None` expiry):
    // the lifecycle verdict is the server's to refresh unsigned, and a
    // missing expiry must leave the signed one untouched rather than
    // clearing it into a perpetual licence (ADR-81 D4).
    kasirmu_core::license_verification::refresh_subscription_status_from_server(
        &conn, "default", "canceled", None,
    )
    .unwrap();

    let canceled = caps(&conn);
    if seeded_row_reaches_a_paid_tier() {
        assert_eq!(canceled.status, "canceled");
        assert_eq!(canceled.state, "canceled");
        assert_eq!(
            canceled.expires_at.as_deref(),
            Some(future.as_str()),
            "a status-only refresh must not clear the signed expiry"
        );
    } else {
        let row = assert_seeded_row(&conn, "pro");
        assert_eq!(
            row.status, "canceled",
            "the server-sent cancellation must be on the row the release arm reads"
        );
        assert_eq!(
            row.expires_at.as_deref(),
            Some(future.as_str()),
            "a status-only refresh must not clear the signed expiry"
        );
        assert_caps_fail_closed(&canceled);
    }
}

// ── Feature-availability verdicts (Phase 3 observability) ────────────

/// An owner user: `role-owner`'s `*` grant holds every gate permission,
/// so the role axis never fires and the other axes stand alone.
fn verdict_with_owner(conn: &rusqlite::Connection, feature: &str) -> FeatureVerdict {
    conn.execute(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at)
         VALUES ('role-owner', 'Owner', '', '[\"*\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')
         ON CONFLICT(id) DO NOTHING",
        [],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-owner', 'owner', 'hash', 'Owner', 'role-owner', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z')
         ON CONFLICT(id) DO NOTHING",
        [],
    )
    .unwrap();
    // Session context: the seeded primary location ("default") and a
    // retail-pos workspace — the pair the session gate itself scopes on.
    load_feature_verdict(
        conn,
        "user-owner",
        feature,
        "default",
        "retail-pos",
        SubscriptionReadPolicy::DESKTOP,
    )
    .unwrap()
}

#[test]
fn verdict_names_tier_when_the_flag_is_missing() {
    let conn = fresh_db();
    seed_tier(&conn, "plus");
    let v = verdict_with_owner(&conn, "supports_analytics");
    // The feature key and the gate permission it consults are read from the
    // registry, not from the subscription, so they are profile-independent.
    assert_eq!(v.feature, "supports_analytics");
    assert_eq!(v.detail.permission.as_deref(), Some("analytics:view"));
    if seeded_row_reaches_a_paid_tier() {
        assert!(!v.available);
        assert_eq!(v.reason_code(), Some("tier"));
        assert_eq!(v.detail.state, "active");
    } else {
        // Release: the tier axis is never reached - lifecycle outranks it.
        assert_seeded_row(&conn, "plus");
        assert_verdict_fail_closed(&v);
    }
}

#[test]
fn verdict_names_quota_at_the_cap_and_clears_one_below() {
    let conn = fresh_db();
    seed_tier(&conn, "pro");
    // Pro caps locations at 2; the fresh DB seeds the primary store, so
    // one more reaches the cap.
    conn.execute(
        "INSERT INTO locations (id, name) VALUES ('loc-2', 'Second')",
        [],
    )
    .unwrap();
    let v = verdict_with_owner(&conn, "locations");
    if seeded_row_reaches_a_paid_tier() {
        assert!(!v.available, "pro at its 2-location cap must deny");
        assert_eq!(v.reason_code(), Some("quota"));
        assert_eq!(v.detail.limit, Some(2));
        assert_eq!(v.detail.usage, Some(2));

        conn.execute("DELETE FROM locations WHERE id = 'loc-2'", [])
            .unwrap();
        let v = load_feature_verdict(
            &conn,
            "user-owner",
            "locations",
            "default",
            "retail-pos",
            SubscriptionReadPolicy::DESKTOP,
        )
        .unwrap();
        assert!(v.available, "one below the cap must clear");
        assert_eq!(v.reason_code(), None);
    } else {
        // Release: the quota machine is never consulted - and note the
        // fail-closed Entitlements carries DEFAULT usage, not gathered usage,
        // so even the numbers below are the failed read, not the topology.
        assert_seeded_row(&conn, "pro");
        assert_verdict_fail_closed(&v);

        conn.execute("DELETE FROM locations WHERE id = 'loc-2'", [])
            .unwrap();
        let v = load_feature_verdict(
            &conn,
            "user-owner",
            "locations",
            "default",
            "retail-pos",
            SubscriptionReadPolicy::DESKTOP,
        )
        .unwrap();
        assert_seeded_row(&conn, "pro");
        assert_verdict_fail_closed(&v);
    }
}

#[test]
fn verdict_names_server_policy_when_the_tier_withholds_the_workspace_type() {
    let conn = fresh_db();
    seed_tier(&conn, "plus");
    let v = verdict_with_owner(&conn, "supports_qris");
    if seeded_row_reaches_a_paid_tier() {
        assert!(v.available, "plus supports qris");
    } else {
        // Release: PLUS supports qris on the tier ladder and the row says so;
        // the caller never learns, because the row did not verify.
        assert_seeded_row(&conn, "plus");
        assert_verdict_fail_closed(&v);
    }

    // The bootstrap Free row's allowed workspace types exclude
    // `warehouse` — the same `allows_workspace_type` answer the
    // workspace-creation gate enforces, so the verdict is server_policy
    // whatever the effective tier's flags say.
    let conn = fresh_db();
    let v = verdict_with_owner(&conn, "warehouses");
    // The gate permission is registry data, not subscription data, so it
    // echoes for diagnostics in either profile.
    assert_eq!(
        v.detail.permission.as_deref(),
        Some("inventory:locations_manage")
    );
    // Since 19-09-26 the bootstrap Free row loads in release as well as in
    // debug, so the allowed-workspace-types answer is readable in BOTH profiles
    // and the fork that used to separate them is gone. The old release arm
    // asserted fail-closed `lifecycle` on the premise that the payload was
    // unreadable — the very premise the ruling removed — so keeping it would
    // pin a verdict the product no longer produces.
    assert_seeded_row(&conn, "free");
    assert!(!v.available);
    assert_eq!(v.reason_code(), Some("server_policy"));
}

#[test]
fn verdict_names_role_for_a_role_without_the_gate_permission() {
    let conn = fresh_db();
    seed_tier(&conn, "premium");
    conn.execute_batch(
        "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-lite', 'Lite', 'No analytics', '[\"loyalty:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
         VALUES ('user-lite', 'lite', 'hash', 'Lite', 'role-lite', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    let v = load_feature_verdict(
        &conn,
        "user-lite",
        "supports_analytics",
        "default",
        "retail-pos",
        SubscriptionReadPolicy::DESKTOP,
    )
    .unwrap();
    if seeded_row_reaches_a_paid_tier() {
        // Premium grants analytics on the tier; the caller's role is the
        // missing axis.
        assert!(!v.available);
        assert_eq!(v.reason_code(), Some("role"));
    } else {
        // Release: lifecycle outranks role, so the role axis is never named.
        assert_seeded_row(&conn, "premium");
        assert_verdict_fail_closed(&v);
    }

    let v = load_feature_verdict(
        &conn,
        "user-lite",
        "supports_loyalty",
        "default",
        "retail-pos",
        SubscriptionReadPolicy::DESKTOP,
    )
    .unwrap();
    if seeded_row_reaches_a_paid_tier() {
        assert!(v.available, "loyalty:view holds the loyalty gate");
    } else {
        // Release: the row exists and the role axis really does hold - the
        // permission is registry data and still echoes - but the failed
        // subscription read denies before any of it is consulted.
        assert_seeded_row(&conn, "premium");
        assert_eq!(v.detail.permission.as_deref(), Some("loyalty:view"));
        assert_verdict_fail_closed(&v);
    }
}

#[test]
fn verdict_names_lifecycle_for_an_expired_subscription() {
    let conn = fresh_db();
    seed_tier(&conn, "premium");
    // Long past both expiry and the 60-day enterprise/premium grace —
    // hard-expired.
    conn.execute(
        "UPDATE tenant_subscription SET status = 'active', expires_at = '2025-01-01T00:00:00Z'
         WHERE tenant_id = 'default'",
        [],
    )
    .unwrap();
    let v = verdict_with_owner(&conn, "supports_loyalty");
    assert!(!v.available);
    assert_eq!(v.reason_code(), Some("lifecycle"));
    if seeded_row_reaches_a_paid_tier() {
        assert_eq!(v.detail.state, "expired");
        assert_eq!(v.detail.expires_at.as_deref(), Some("2025-01-01T00:00:00Z"));
    } else {
        // Release: the SAME reason code for a different reason. Debug names
        // this verdict lifecycle off a real expiry the row carries; release
        // names it lifecycle off the failed read - so the detail, which is
        // the part that came from the row, reads unavailable with no date.
        let row = assert_seeded_row(&conn, "premium");
        assert_eq!(
            row.expires_at.as_deref(),
            Some("2025-01-01T00:00:00Z"),
            "the expired-row stamp must be on the row the release arm reads"
        );
        assert_eq!(v.detail.state, FAIL_CLOSED_STATE);
        assert_eq!(v.detail.expires_at, None);
        assert_eq!(v.detail.grace_until, None);
    }
}

#[test]
fn verdict_in_grace_stays_available_and_carries_the_deadline() {
    let conn = fresh_db();
    seed_tier(&conn, "premium");
    // Expired 3 days ago: inside premium's 60-day grace window.
    let three_days_ago = (chrono::Utc::now() - chrono::Duration::days(3)).to_rfc3339();
    conn.execute(
        "UPDATE tenant_subscription SET status = 'active', expires_at = ?1
         WHERE tenant_id = 'default'",
        [three_days_ago],
    )
    .unwrap();
    let v = verdict_with_owner(&conn, "supports_loyalty");
    if seeded_row_reaches_a_paid_tier() {
        assert!(v.available, "grace passes operational entitlements (§B)");
        assert_eq!(v.reason_code(), None);
        assert_eq!(v.detail.state, "grace");
        assert!(v.detail.grace_until.is_some(), "UI renders the deadline");
    } else {
        // Release: the grace window is a property of a VERIFIED row; an
        // unverifiable one has no window to grant, so the deadline the UI
        // would render is gone with the rest of it.
        assert_seeded_row(&conn, "premium");
        assert_verdict_fail_closed(&v);
    }
}

#[test]
fn verdict_addon_grant_clears_the_tier_denial_for_analytics() {
    let conn = fresh_db();
    seed_tier(&conn, "plus");
    // Signed payload carrying the advanced_analytics add-on (C4.3).
    conn.execute(
        "UPDATE tenant_subscription SET signed_payload = ?1 WHERE tenant_id = 'default'",
        [r#"{"addons":["advanced_analytics"]}"#],
    )
    .unwrap();
    let v = verdict_with_owner(&conn, "supports_analytics");
    if seeded_row_reaches_a_paid_tier() {
        assert!(v.available, "the add-on answers the tier question");
        assert_eq!(v.reason_code(), None);
    } else {
        // Release: the add-on list is read OUT of the signed payload, so a
        // row that will not verify carries no add-on the caller can spend.
        let row = assert_seeded_row(&conn, "plus");
        assert!(
            row.signed_payload.contains("advanced_analytics"),
            "the fixture must still have written the add-on payload onto the row - otherwise this leg would be asserting about a row it never shaped"
        );
        assert_verdict_fail_closed(&v);
    }
}

// ── Over-quota report (§J remediation) ───────────────────────────────

/// The report assesses against the EFFECTIVE tier — the one the creation
/// gates enforce — so a dimension reported over quota is exactly one
/// whose next creation the gate rejects. On the fresh seeded row (Free,
/// active) the report shows the Free quotas and the seeded primary
/// location at-cap-not-over.
#[test]
fn over_quota_report_assesses_the_effective_tier() {
    let conn = fresh_db();
    // B3: the seam now also returns the effective tier the per-location
    // fan-out is driven by; these tenant-global tests do not need it.
    let (report, _tier) = load_over_quota_report(&conn).unwrap();
    assert_eq!(report.tier_key, "free");
    // Locations: the seeded primary location sits at the Free cap (1) —
    // at-cap-not-over, the §J "compliant but blocks creation" distinction.
    let locations = report
        .usage(kasirmu_core::downgrade::QuotaDimension::Locations)
        .unwrap();
    assert_eq!(locations.limit, Some(1));
    assert_eq!(locations.current, 1);
    assert!(!locations.is_over_quota());
    // Nothing is over quota on the fresh row.
    assert!(!report.is_over_quota());
}

/// A downgrade simulation: stuffing the DB past the Free caps makes the
/// report name exactly the over dimensions with the right excess — the
/// numbers an archive-or-upgrade view renders. Staff users sit under the
/// `role-staff` preset id (count_staff_users excludes only the owner);
/// terminals need the schema's NOT NULL device_id.
#[test]
fn over_quota_report_names_dimensions_and_excess_after_downgrade() {
    let conn = fresh_db();
    conn.execute_batch(
        "INSERT INTO locations (id, name) VALUES ('loc-2', 'Second'), ('loc-3', 'Third');
         INSERT INTO terminals (id, name, device_id) VALUES ('t-1', 'T1', 'dev-1'), ('t-2', 'T2', 'dev-2');
         INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
            ('role-staff', 'Staff', '', '[\"sales:process\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
         INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at) VALUES
            ('u-1', 'a', 'h', 'A', 'role-staff', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z'),
            ('u-2', 'b', 'h', 'B', 'role-staff', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');",
    )
    .unwrap();
    // B3: the seam now also returns the effective tier the per-location
    // fan-out is driven by; these tenant-global tests do not need it.
    let (report, _tier) = load_over_quota_report(&conn).unwrap();
    assert!(
        report.is_over_quota(),
        "3 locations / 3 staff / 3 terminals on Free must report over"
    );
    let locations = report
        .usage(kasirmu_core::downgrade::QuotaDimension::Locations)
        .unwrap();
    assert_eq!(locations.excess(), 2);
    let staff = report
        .usage(kasirmu_core::downgrade::QuotaDimension::Staff)
        .unwrap();
    assert_eq!(
        staff.excess(),
        1,
        "2 staff on the Free cap of 1 -> excess 1"
    );
    let terminals = report
        .usage(kasirmu_core::downgrade::QuotaDimension::PosRegisters)
        .unwrap();
    assert_eq!(
        terminals.excess(),
        1,
        "2 terminals on the Free cap of 1 -> excess 1"
    );
    assert_eq!(report.total_excess(), 4);
}

#[test]
fn verdict_rejects_unknown_keys_fail_closed() {
    let conn = fresh_db();
    assert!(matches!(
        load_feature_verdict(
            &conn,
            "nobody",
            "analytics",
            "default",
            "retail-pos",
            SubscriptionReadPolicy::DESKTOP
        ),
        Err(BridgeError::Invalid(_))
    ));
    assert!(matches!(
        load_feature_verdict(
            &conn,
            "nobody",
            "max_stores",
            "default",
            "retail-pos",
            SubscriptionReadPolicy::DESKTOP
        ),
        Err(BridgeError::Invalid(_))
    ));
}

// ── Scope axis (ADR #47 v1 ruling: current-location) ─────────────────

/// A user whose assignment row is a scoped, location-bound manager.
struct ScopedUser;

impl ScopedUser {
    const USER: &str = "user-scoped";
    const LOCATION: &str = "loc-scoped";

    /// Seed the role, user, assignment (scoped to [`Self::LOCATION`]
    /// for the `retail-pos` workspace only), and that location itself.
    fn seed(conn: &rusqlite::Connection) {
        conn.execute_batch(
            "INSERT INTO roles (id, name, description, permissions, created_at, updated_at) VALUES
                ('role-scoped', 'Scoped Manager', '', '[\"loyalty:view\"]', '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
             INSERT INTO users (id, username, pin_hash, display_name, role_id, is_active, created_at, updated_at)
                VALUES ('user-scoped', 'scoped', 'hash', 'Scoped', 'role-scoped', 1, '2026-07-31T00:00:00.000Z', '2026-07-31T00:00:00.000Z');
             INSERT INTO assignments (user_id, role_id, scope_mode, branch_scope, workspace_scope)
                VALUES ('user-scoped', 'role-scoped', 'scoped', 'list', 'list');
             INSERT INTO assignment_branches (assignment_user_id, branch_id)
                VALUES ('user-scoped', 'loc-scoped');
             INSERT INTO assignment_workspaces (assignment_user_id, workspace_key)
                VALUES ('user-scoped', 'retail-pos');"
        )
        .unwrap();
        // The location the assignment is bound to, with its entity.
        conn.execute_batch(
            "INSERT INTO legal_entities (id, tenant_id, name) VALUES
                ('ent-1', 'default', 'Entity One');
             INSERT INTO locations (id, name, legal_entity_id)
                VALUES ('loc-scoped', 'Scoped Location', 'ent-1');",
        )
        .unwrap();
    }
}

#[test]
fn verdict_scope_denies_when_the_assignment_excludes_the_session_location() {
    let conn = fresh_db();
    seed_tier(&conn, "premium");
    ScopedUser::seed(&conn);
    // Session stands in the seeded primary location ("default"), which
    // the assignment does NOT cover — the 0048 branch dimension denies.
    let v = load_feature_verdict(
        &conn,
        ScopedUser::USER,
        "supports_loyalty",
        "default",
        "retail-pos",
        SubscriptionReadPolicy::DESKTOP,
    )
    .unwrap();
    // The scope axis is an assignment question, not a subscription question,
    // so it answers the same way in either profile.
    assert_eq!(v.detail.scope_granted, Some(false));
    if seeded_row_reaches_a_paid_tier() {
        // Premium + the gate permission both clear; scope is the missing axis.
        assert!(!v.available, "out-of-scope session location must deny");
        assert_eq!(v.reason_code(), Some("scope"));
    } else {
        // Release: scope still denies on the facts, but lifecycle outranks it,
        // so the verdict is not about scope at all.
        assert_seeded_row(&conn, "premium");
        assert_verdict_fail_closed(&v);
    }
}

#[test]
fn verdict_scope_clears_inside_the_assigned_location() {
    let conn = fresh_db();
    seed_tier(&conn, "premium");
    ScopedUser::seed(&conn);
    // Session stands in the location the assignment covers.
    let v = load_feature_verdict(
        &conn,
        ScopedUser::USER,
        "supports_loyalty",
        ScopedUser::LOCATION,
        "retail-pos",
        SubscriptionReadPolicy::DESKTOP,
    )
    .unwrap();
    // The scope axis is an assignment question, not a subscription question:
    // in-scope clears on the facts in either profile.
    assert_eq!(v.detail.scope_granted, Some(true));
    if seeded_row_reaches_a_paid_tier() {
        assert!(v.available, "in-scope session location must clear");
        assert_eq!(v.reason_code(), None);
    } else {
        // Release: an in-scope caller on an unverifiable row is still denied,
        // and the reason is the read, not the assignment.
        assert_seeded_row(&conn, "premium");
        assert_verdict_fail_closed(&v);
    }
}

#[test]
fn verdict_scope_denies_when_the_workspace_dimension_excludes_the_session_type() {
    let conn = fresh_db();
    seed_tier(&conn, "premium");
    ScopedUser::seed(&conn);
    // Right location, but the assignment only covers retail-pos workspaces.
    let v = load_feature_verdict(
        &conn,
        ScopedUser::USER,
        "supports_loyalty",
        ScopedUser::LOCATION,
        "warehouse",
        SubscriptionReadPolicy::DESKTOP,
    )
    .unwrap();
    assert_eq!(v.detail.scope_granted, Some(false));
    if seeded_row_reaches_a_paid_tier() {
        assert!(!v.available, "out-of-scope workspace type must deny");
        assert_eq!(v.reason_code(), Some("scope"));
    } else {
        // Release: same shape as the location leg - the workspace axis is
        // answered, and lifecycle is what the verdict reports.
        assert_seeded_row(&conn, "premium");
        assert_verdict_fail_closed(&v);
    }
}

// ── Phase D1 payload feature-grant precedence (recorded debt: coder-1 ──
// landed the verdicts without pinning the explicit-grant precedence) ──

/// Seed a signed payload. Debug test builds accept the `BOOTSTRAP_FREE`
/// sentinel signature for ANY payload, so the default seeded row's
/// signature keeps verifying after this update — no license server needed
/// to exercise the Phase D1 `features` block.
fn seed_payload(conn: &rusqlite::Connection, payload: &str) {
    conn.execute(
        "UPDATE tenant_subscription SET signed_payload = ?1 WHERE tenant_id = 'default'",
        [payload],
    )
    .unwrap();
}

#[test]
fn verdict_payload_false_withholds_where_tier_allows() {
    let conn = fresh_db();
    seed_tier(&conn, "premium");
    // Premium natively supports analytics; an explicit `false` in the
    // signed `features` block must outrank the tier and withhold it.
    seed_payload(&conn, r#"{"features":{"supports_analytics":false}}"#);
    let v = verdict_with_owner(&conn, "supports_analytics");
    assert!(
        !v.available,
        "explicit false must withhold where the tier allows"
    );
    if seeded_row_reaches_a_paid_tier() {
        assert_eq!(v.reason_code(), Some("server_policy"));
    } else {
        // Release: the explicit instruction lives INSIDE the signed payload,
        // so an unverifiable row cannot deliver it. The denial is the same
        // size, but it is named lifecycle and not server_policy - and the
        // payload is still on the row, so this is a read failure, not a lost
        // write.
        let row = assert_seeded_row(&conn, "premium");
        assert!(
            row.signed_payload.contains("supports_analytics"),
            "the fixture must still have written the payload onto the row the release arm reads"
        );
        assert_verdict_fail_closed(&v);
    }
}

#[test]
fn verdict_payload_true_grants_beyond_tier() {
    let conn = fresh_db();
    // Plus does NOT natively support analytics (Pro+ only, no add-on here).
    seed_tier(&conn, "plus");
    // An explicit `true` in the signed `features` block grants the feature
    // beyond what the tier would allow. Uses Plus (not Free) deliberately:
    // the desktop debug Free→Premium upgrade would otherwise mask the
    // "beyond tier" behaviour.
    seed_payload(&conn, r#"{"features":{"supports_analytics":true}}"#);
    let v = verdict_with_owner(&conn, "supports_analytics");
    if seeded_row_reaches_a_paid_tier() {
        assert!(v.available, "explicit true must grant beyond the tier");
        assert_eq!(v.reason_code(), None);
    } else {
        // Release: a server grant can outrank the TIER axis, but it never
        // outlives the signature that carries it. The explicit true is on the
        // row and grants nothing to a caller who cannot read it.
        let row = assert_seeded_row(&conn, "plus");
        assert!(
            row.signed_payload.contains("supports_analytics"),
            "the fixture must still have written the payload onto the row the release arm reads"
        );
        assert_verdict_fail_closed(&v);
    }
}

#[test]
fn verdict_absent_features_block_leaves_the_tier_answer() {
    let conn = fresh_db();
    // Premium natively supports analytics: with no `features` block the
    // tier answer stands (available, no denial reason).
    seed_tier(&conn, "premium");
    if seeded_row_reaches_a_paid_tier() {
        let v = verdict_with_owner(&conn, "supports_analytics");
        assert!(
            v.available,
            "absent payload must not withhold a tier-granted feature"
        );
        assert_eq!(v.reason_code(), None);

        // Plus denies analytics on the tier: with no `features` block the tier
        // denial stands (no payload opinion, so the tier answers).
        let conn = fresh_db();
        seed_tier(&conn, "plus");
        let v = verdict_with_owner(&conn, "supports_analytics");
        assert!(
            !v.available,
            "absent payload must not grant a tier-denied feature"
        );
        assert_eq!(v.reason_code(), Some("tier"));
    } else {
        // Release: with no readable payload there is no tier answer either.
        // Both legs collapse onto the same fail-closed projection - the
        // precedence table this case is really about stays pinned in
        // kasirmu-core/availability_tests.rs, where no sentinel row is involved.
        let v = verdict_with_owner(&conn, "supports_analytics");
        assert_seeded_row(&conn, "premium");
        assert_verdict_fail_closed(&v);

        let conn = fresh_db();
        seed_tier(&conn, "plus");
        let v = verdict_with_owner(&conn, "supports_analytics");
        assert_seeded_row(&conn, "plus");
        assert_verdict_fail_closed(&v);
    }
}

// ── §J B3: per-location quota rows ───────────────────────────────────

fn b3_manager() -> (StoreDatabaseManager, kasirmu_test_support::ScratchDir) {
    // A per-call unique directory under `target/test-scratch`, not
    // `std::env::temp_dir()`: on this project's Windows machines the
    // MACHINE-level `TEMP` is `C:\WINDOWS\TEMP`, where an ordinary
    // user can create but not delete. This used to hand the bare temp root to the
    // manager, so every `b3-*` store database landed directly in it (and could
    // never be removed). `ScratchDir::new` returns a fresh, empty directory the
    // manager can own outright, and the GUARD travels back with the manager (the
    // `testing::unique_store_dir` shape): bound here it would drop on return and
    // delete the store databases the test is still reading, while the former
    // bare `scratch_dir` path leaked one directory per case.
    let scratch = kasirmu_test_support::ScratchDir::new("kasirmu-bridge-b3");
    (
        StoreDatabaseManager::new(scratch.path().to_path_buf(), kasirmu_core::migrations::ALL),
        scratch,
    )
}

/// A store id unique to this process and test, because `b3_manager` opens a
/// fresh scratch directory per call: a fixed name would let one run's leftover
/// database satisfy the next run's `store_db_exists` and turn the skip test
/// into a pass that proves nothing.
fn b3_store_id(tag: &str) -> String {
    format!("b3-{}-{}", std::process::id(), tag)
}

#[test]
fn per_location_rows_skip_a_store_with_no_database_and_create_none() {
    // The invariant the ruling asked for: this runs on the read path of a
    // settings screen, and `open_store` CREATES the file when missing. A
    // location row whose database does not exist yet must be skipped, and the
    // skip must not leave a file behind.
    let (manager, _scratch) = b3_manager();
    let sid = b3_store_id("ghost");
    assert!(!manager.store_db_exists(&sid));
    let rows = per_location_over_quota_rows(
        &[(sid.clone(), "Ghost Store".into())],
        &manager,
        &SubscriptionTier::Pro,
    );
    assert!(
        rows.is_empty(),
        "a store with no database has no instances to flag"
    );
    assert!(
        !manager.store_db_exists(&sid),
        "reads must never create a store database"
    );
}

#[test]
fn per_location_rows_emit_at_cap_and_omit_zero_counts() {
    let (manager, _scratch) = b3_manager();
    let sid = b3_store_id("pro-kds");
    {
        let conn = manager.open_store(&sid).unwrap();
        let db = conn.lock().unwrap();
        let store = Store::new(&db);
        store
            .create_location_profile(&kasirmu_core::LocationProfile {
                id: sid.clone(),
                name: "Pro Store".into(),
                address: String::default(),
                tax_id: String::default(),
                currency: "IDR".into(),
                timezone: "UTC".into(),
                is_primary: true,
                created_at: "2026-07-01T00:00:00Z".into(),
                updated_at: "2026-07-01T00:00:00Z".into(),
            })
            .unwrap();
        // Pro caps KDS screens at 2 per location: exactly 2 is `at`, not `over`.
        for n in 1..=2 {
            store
                .create_workspace_instance(
                    &format!("{sid}-kds-{n}"),
                    "kds",
                    &sid,
                    &format!("Kitchen {n}"),
                    "",
                    None,
                )
                .unwrap();
        }
        // One quota-suspended instance: the production suspension state
        // (`suspend_surplus` parks instances as 'quota_suspended'). It still
        // exists in the topology — so it counts as a node — and its presence
        // alone is the "over" verdict for the aggregate row.
        store
            .create_workspace_instance(&format!("{sid}-kds-3"), "kds", &sid, "Kitchen 3", "", None)
            .unwrap();
        store
            .conn()
            .execute(
                "UPDATE workspace_instances SET status = 'quota_suspended' WHERE id = ?1",
                rusqlite::params![format!("{sid}-kds-3")],
            )
            .unwrap();
    }
    let rows = per_location_over_quota_rows(
        &[(sid.clone(), "Pro Store".into())],
        &manager,
        &SubscriptionTier::Pro,
    );
    let kds: Vec<_> = rows
        .iter()
        .filter(|r| r.dimension == QuotaDimension::KdsScreens)
        .collect();
    assert_eq!(
        kds.len(),
        1,
        "exactly one KDS row for the store, got {kds:?}"
    );
    assert_eq!(kds[0].current, 2);
    assert_eq!(kds[0].limit, Some(2));
    assert_eq!(kds[0].severity, OverQuotaSeverity::At);
    assert_eq!(
        kds[0].resource_id, sid,
        "the row carries its own store as target"
    );
    assert_eq!(kds[0].resource_type, "kds_screen");
    // Zero warehouses is not an "at cap" row. Pro caps warehouses at 0 since
    // the workspace moved to Premium+ (2026-09-29), so without the
    // un-included-dimension rule the 0/0 pair would read as "at the cap" and
    // flag every single store — the same shape Free/Plus have for KDS.
    assert!(
        !rows.iter().any(|r| r.resource_type == "warehouse"),
        "{rows:?}"
    );
    // Topology-node aggregate (D61 ruling: marker-only dimension riding the
    // existing per-location caps — no tier cap of its own). Limit = SUM of
    // Pro's finite caps: pos 5 + warehouses 0 + kds 2 = 7. Current = the
    // store's non-archived instances (2 active KDS + 1 suspended = 3), and
    // the suspended instance alone forces the Over verdict even though 3 is
    // far below the summed cap.
    let topo: Vec<_> = rows
        .iter()
        .filter(|r| r.resource_type == "topology_node")
        .collect();
    assert_eq!(
        topo.len(),
        1,
        "exactly one topology-node row for the store, got {rows:?}"
    );
    assert_eq!(topo[0].dimension, QuotaDimension::TopologyNodes);
    assert_eq!(topo[0].resource_id, sid);
    assert_eq!(topo[0].current, 3, "suspended nodes still exist");
    assert_eq!(
        topo[0].limit,
        Some(7),
        "sum of Pro's finite per-location caps (warehouses contribute 0)"
    );
    assert_eq!(
        topo[0].severity,
        OverQuotaSeverity::Over,
        "≥1 quota-suspended instance is the over verdict"
    );
}

#[test]
fn per_location_rows_emit_nothing_for_an_unlimited_cap() {
    // Premium is unlimited on both dims, so no location can be at or over — the
    // reason the dev-mock fixture legitimately returns an empty marker list
    // rather than an invented one.
    let mut rows = Vec::new();
    push_dim_row(
        &mut rows,
        "now",
        "store-1",
        "kds_screen",
        QuotaDimension::KdsScreens,
        None,
        9,
        0,
    );
    push_dim_row(
        &mut rows,
        "now",
        "store-1",
        "warehouse",
        QuotaDimension::Warehouses,
        None,
        9,
        0,
    );
    // The topology aggregate on an all-unlimited tier: no constraint exists
    // (the limit would be the SUM of zero finite caps), so even data that
    // somehow carries quota-suspended instances produces no honest row.
    push_dim_row(
        &mut rows,
        "now",
        "store-1",
        "topology_node",
        QuotaDimension::TopologyNodes,
        None,
        9,
        2,
    );
    assert!(rows.is_empty(), "an unlimited cap must never produce a row");
}

// ── MSL-37: the caps payload must agree with the gate it describes ──

/// After MSL-36 the creation gates resolve the tier against the LEDGER, so the
/// caps DTO — the payload the UI renders every gate from — has to answer with
/// the same tier. Otherwise a rolled-back clock shows Premium caps while the
/// gate refuses, which is exactly the "verdict contradicts the gate" drift the
/// one-read-model work exists to prevent.
///
/// The divergence needs the two clocks to disagree; a unit test cannot move the
/// OS clock, so it moves the LEDGER forward instead — the same relative state a
/// rollback produces. The row is stamped Premium and expires inside Premium's
/// grace window relative to real time, so the aligned-clock answer is Premium.
#[test]
fn caps_report_the_ledger_tier_the_gate_enforces() {
    use kasirmu_core::availability::UsageCounts;
    use kasirmu_core::entitlements::Entitlements;

    let conn = fresh_db();
    let ledger_now = chrono::Utc::now();
    let expiry = ledger_now - chrono::Duration::days(20);
    conn.execute(
        "UPDATE tenant_subscription SET tier_key = 'premium', status = 'active', expires_at = ?1 WHERE tenant_id = 'default'",
        rusqlite::params![expiry.to_rfc3339()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO sales (id, status, total_minor, currency, line_count, created_at, updated_at) VALUES ('s1', 'completed', 1000, 'USD', 1, ?1, ?1)",
        rusqlite::params![ledger_now.to_rfc3339()],
    )
    .unwrap();

    if seeded_row_reaches_a_paid_tier() {
        // Aligned clocks: both answers are Premium, so this fixture is not
        // accidentally testing some other difference.
        assert_eq!(caps(&conn).tier, "premium", "aligned clocks must agree");

        // Roll the world forward 40 days of ledger time while the wall clock stays
        // put: exactly the state a rolled-back install presents.
        let rolled = ledger_now + chrono::Duration::days(40);
        conn.execute(
            "UPDATE sales SET created_at = ?1, updated_at = ?1 WHERE id = 's1'",
            rusqlite::params![rolled.to_rfc3339()],
        )
        .unwrap();

        let gate_tier = {
            let store = Store::new(&conn);
            store.resolve_tier_fail_closed().unwrap()
        };
        let dto = caps(&conn);

        assert_eq!(
            gate_tier.tier_key(),
            "free",
            "past grace the enforcement gate downgrades to Free"
        );
        assert_eq!(
            dto.tier,
            gate_tier.tier_key(),
            "the caps payload must report the tier the gate enforces, not the wall clock's"
        );

        // And the limits it publishes must follow that same tier, or the UI
        // renders a cap the gate will refuse.
        let free_max = QuotaDimension::Locations.limit_for(&kasirmu_core::SubscriptionTier::Free);
        assert_eq!(
            dto.max_locations, free_max,
            "published caps follow the gate tier"
        );

        // Sanity: the wall-clock reader really does disagree, so this test would
        // notice if `caps` were switched back.
        let sub = TenantSubscription::load(&conn, "default").unwrap().unwrap();
        let wall = Entitlements::from_subscription(&sub, UsageCounts::default());
        assert_eq!(
            wall.tier.tier_key(),
            "premium",
            "the wall-clock reader still grants Premium — the divergence this pins"
        );
    } else {
        // Release: an unverifiable row fails closed to Free under either clock,
        // so the gate and caps agree on Free from the start.
        assert_seeded_row(&conn, "premium");
        let dto = caps(&conn);
        assert_caps_fail_closed(&dto);
    }
}

// ── Slice 12b: subscription doors, usage faults and marker rows ─────
//
// The tests above pin the synchronous read models; the async doors
// (`get_subscription_capabilities`, `explain_feature_availability_scoped`,
// both over-quota twins), the usage-gather fault arms, the verdict's
// missing/tampered/unreadable-row arms and `push_dim_row`'s decision
// table had no direct pin. Free-tier QRIS is INTENTIONAL (owner
// ruling, pinned in capabilities_reflect_free_tier_and_zero_usage):
// nothing below asserts it away — the fail-closed arms are the only
// place QRIS locks, and they lock because no row verified.

#[tokio::test]
async fn get_subscription_capabilities_door_projects_the_seeded_row() {
    use crate::testing::TestBridge;

    let bridge = TestBridge::new().with_conn(fresh_db());
    let dto = get_subscription_capabilities(&bridge.ctx())
        .await
        .expect("the caps door is a local read and must answer");
    assert_eq!(dto.state, "active");
    assert_eq!(dto.status, "active");
    // QRIS on Free is intentional, and debug promotes the active Free
    // row to Premium: the flag is true in both profiles, for
    // different reasons. Only the tier name forks.
    assert!(dto.supports_qris, "QRIS is included on every tier");
    #[cfg(debug_assertions)]
    assert_eq!(dto.tier, "premium", "debug promotes the active Free row");
    #[cfg(not(debug_assertions))]
    assert_eq!(dto.tier, "free");
    assert_eq!(dto.location_count, 1, "fresh DB seeds the primary store");
}

#[tokio::test]
async fn explain_feature_availability_scoped_refuses_before_it_explains() {
    use crate::testing::TestBridge;
    use kasirmu_core::permissions;

    let bridge = TestBridge::new().with_conn(fresh_db());

    // Unknown token: the session gate fires before any verdict work.
    let err = explain_feature_availability_scoped(&bridge.ctx(), "never-issued", "supports_qris")
        .await
        .expect_err("an unknown token must not get a verdict");
    assert!(matches!(err, BridgeError::InvalidSession), "got {err:?}");

    // A real session without settings:read: the verdict echoes quota
    // numbers and permission keys, so it is not staff-ephemeral data.
    let staff = bridge.token_granting(permissions::SALES_PROCESS).await;
    let err = explain_feature_availability_scoped(&bridge.ctx(), &staff, "supports_qris")
        .await
        .expect_err("a session without settings:read must not get a verdict");
    assert!(
        matches!(err, BridgeError::PermissionDenied(_)),
        "got {err:?}"
    );

    // With settings:read the door answers — and an unknown feature
    // key still fails closed rather than resolving to available.
    let reader = bridge.token_granting(permissions::SETTINGS_READ).await;
    let err = explain_feature_availability_scoped(&bridge.ctx(), &reader, "not_a_feature")
        .await
        .expect_err("an unknown feature key must fail closed");
    assert!(matches!(err, BridgeError::Invalid(_)), "got {err:?}");

    // The honest verdict for this caller: QRIS is on every tier
    // (Free included, intentionally), so the only denial left is the
    // role axis — this session holds settings:read, not sales:process.
    let v = explain_feature_availability_scoped(&bridge.ctx(), &reader, "supports_qris")
        .await
        .expect("a settings:read session gets its verdict");
    assert!(!v.available);
    assert_eq!(v.reason_code(), Some("role"));
    assert_eq!(
        v.detail.permission.as_deref(),
        Some(permissions::SALES_PROCESS)
    );
}

#[tokio::test]
async fn over_quota_doors_refuse_and_the_twins_agree() {
    use crate::testing::TestBridge;
    use kasirmu_core::permissions;

    let bridge = TestBridge::new().with_conn(fresh_db());

    for err in [
        get_over_quota_report(&bridge.ctx(), "never-issued")
            .await
            .expect_err("an unknown token must not get the report"),
        get_over_quota_report_scoped(&bridge.ctx(), "never-issued")
            .await
            .expect_err("an unknown token must not get the scoped report"),
    ] {
        assert!(matches!(err, BridgeError::InvalidSession), "got {err:?}");
    }

    let staff = bridge.token_granting(permissions::SALES_PROCESS).await;
    for err in [
        get_over_quota_report(&bridge.ctx(), &staff)
            .await
            .expect_err("a session without settings:read must not get the report"),
        get_over_quota_report_scoped(&bridge.ctx(), &staff)
            .await
            .expect_err("a session without settings:read must not get the scoped report"),
    ] {
        assert!(
            matches!(err, BridgeError::PermissionDenied(_)),
            "got {err:?}"
        );
    }

    // Both twins run the one shared body, so a settings:read caller
    // gets the same assessment from each: the seeded Free row, the
    // primary location at (not over) its cap.
    let reader = bridge.token_granting(permissions::SETTINGS_READ).await;
    let plain = get_over_quota_report(&bridge.ctx(), &reader)
        .await
        .expect("a settings:read session gets the report");
    let scoped = get_over_quota_report_scoped(&bridge.ctx(), &reader)
        .await
        .expect("a settings:read session gets the scoped report");
    assert_eq!(plain.tier_key, "free");
    assert_eq!(scoped.tier_key, plain.tier_key, "the twins cannot drift");
    assert_eq!(scoped.total_excess(), plain.total_excess());
    let locations = plain
        .usage(kasirmu_core::downgrade::QuotaDimension::Locations)
        .unwrap();
    assert_eq!(locations.limit, Some(1));
    assert_eq!(locations.current, 1);
    assert!(!locations.is_over_quota());
}

#[test]
fn verdict_fail_closed_for_missing_tampered_and_unreadable_rows() {
    // The verdict twin of the caps fail-closed pins: each way the row
    // can fail to verify — absent, signature-tampered, table gone —
    // lands on the same lifecycle denial, never on "available".
    let conn = fresh_db();
    conn.execute(
        "DELETE FROM tenant_subscription WHERE tenant_id = 'default'",
        [],
    )
    .unwrap();
    assert_verdict_fail_closed(&verdict_with_owner(&conn, "supports_qris"));

    let conn = fresh_db();
    conn.execute(
        "UPDATE tenant_subscription SET signature = 'tampered' WHERE tenant_id = 'default'",
        [],
    )
    .unwrap();
    assert_verdict_fail_closed(&verdict_with_owner(&conn, "supports_qris"));

    let conn = fresh_db();
    conn.execute_batch("DROP TABLE tenant_subscription")
        .unwrap();
    assert_verdict_fail_closed(&verdict_with_owner(&conn, "supports_qris"));
}

#[test]
fn verdict_names_role_for_an_unknown_user_on_a_free_row() {
    // QRIS is included on Free (intentional), the row verifies and
    // the lifecycle is active — so for a user who does not exist the
    // role axis is the one and only denial, in either profile.
    let conn = fresh_db();
    let v = load_feature_verdict(
        &conn,
        "nobody",
        "supports_qris",
        "default",
        "retail-pos",
        SubscriptionReadPolicy::DESKTOP,
    )
    .unwrap();
    assert!(!v.available);
    assert_eq!(v.reason_code(), Some("role"));
    assert_eq!(
        v.detail.permission.as_deref(),
        Some(kasirmu_core::permissions::SALES_PROCESS)
    );
}

#[test]
fn verdict_pos_instances_clears_on_the_seeded_free_row() {
    // The server-policy producer for pos_instances reads the payload's
    // allowed workspace types: the bootstrap row allows store-pos, so
    // no server denial stands, and zero terminals is under every cap.
    // (Warehouses is the withheld twin, pinned above.)
    let conn = fresh_db();
    let v = verdict_with_owner(&conn, "pos_instances");
    assert!(v.available, "pos_instances must clear: {v:?}");
    assert_eq!(v.reason_code(), None);
}

#[test]
fn verdict_gate_permission_mapping_covers_every_feature() {
    // Each feature's verdict must name the registry permission the
    // real gate consults — a swapped arm would explain a denial with
    // the wrong permission and send support chasing the wrong grant.
    use kasirmu_core::permissions;

    let conn = fresh_db();
    let expected = [
        ("supports_qris", permissions::SALES_PROCESS),
        ("supports_analytics", permissions::ANALYTICS_VIEW),
        ("supports_loyalty", permissions::LOYALTY_VIEW),
        ("supports_daily_dashboard", permissions::REPORTS_VIEW),
        ("supports_cloud_sync", permissions::SYNC_MANAGE),
        ("sales_history_days", permissions::SALES_VIEW),
        ("locations", permissions::TOPOLOGY_WRITE),
        ("pos_instances", permissions::TOPOLOGY_WRITE),
        ("staff_users", permissions::STAFF_CREATE),
        ("warehouses", permissions::INVENTORY_LOCATIONS_MANAGE),
    ];
    for (feature, permission) in expected {
        let v = verdict_with_owner(&conn, feature);
        assert_eq!(v.feature, feature);
        assert_eq!(
            v.detail.permission.as_deref(),
            Some(permission),
            "{feature} must gate on {permission}"
        );
    }
}

#[test]
fn gather_usage_reports_max_for_a_broken_axis() {
    // Desktop policy: a usage read fault must fail CLOSED: the broken
    // axis reports i64::MAX so quota gates lock, never zero
    // consumption (the tablet policy reports zero; pinned below). Each
    // axis is broken in isolation so one fault cannot mask another.
    for (table, axis) in [
        ("locations", "locations"),
        ("users", "staff_users"),
        ("terminals", "pos_instances"),
        ("inventory_locations", "warehouses"),
    ] {
        let conn = fresh_db();
        conn.execute_batch(&format!("PRAGMA foreign_keys = OFF; DROP TABLE {table}"))
            .unwrap();
        let usage = gather_usage(&Store::new(&conn), SubscriptionReadPolicy::DESKTOP);
        let broken = match axis {
            "locations" => usage.locations,
            "staff_users" => usage.staff_users,
            "pos_instances" => usage.pos_instances,
            _ => usage.warehouses,
        };
        assert_eq!(
            broken,
            i64::MAX,
            "a broken {axis} count must report the fail-closed limit"
        );
    }
    // And the unbroken gather still reads the seeded baseline, so
    // the MAX above is the fault arm and not the normal answer.
    let conn = fresh_db();
    let usage = gather_usage(&Store::new(&conn), SubscriptionReadPolicy::DESKTOP);
    assert_eq!(usage.locations, 1);
    assert_eq!(usage.staff_users, 0);
    assert_eq!(usage.pos_instances, 0);
}

#[test]
fn caps_payload_features_addons_and_trial_reach_the_dto() {
    // The signed payload's explicit grants ride the caps wire: the
    // features map, the add-on list and the trial pair must reach
    // the DTO verbatim on a verified row (the bootstrap Free row
    // verifies in both profiles), not be dropped in projection.
    let conn = fresh_db();
    seed_payload(
        &conn,
        r#"{"features":{"supports_analytics":true},"addons":["advanced_analytics"],"is_trial":true,"trial_ends_at":"2030-01-01T00:00:00Z"}"#,
    );
    let dto = caps(&conn);
    assert_eq!(dto.features.get("supports_analytics"), Some(&true));
    assert_eq!(dto.addons, vec!["advanced_analytics".to_string()]);
    assert!(dto.is_trial, "the payload marks this period a trial");
    assert_eq!(dto.trial_ends_at.as_deref(), Some("2030-01-01T00:00:00Z"));
}

#[test]
fn grace_until_for_only_names_a_parseable_grace_deadline() {
    // The deadline exists only in the Grace state with a parseable
    // expiry; every other combination is None so the UI never
    // invents a grace deadline client-side.
    let conn = fresh_db();
    let mut sub = TenantSubscription::load(&conn, "default")
        .unwrap()
        .expect("the seeded row exists");
    sub.expires_at = Some("2026-01-01T00:00:00Z".into());

    let deadline = grace_until_for(
        Some(&sub),
        &SubscriptionTier::Premium,
        &SubscriptionLifecycleState::Grace,
    )
    .expect("grace with a parseable expiry names its deadline");
    let expected = (chrono::DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z").unwrap()
        + chrono::Duration::days(SubscriptionTier::Premium.offline_grace_days()))
    .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
    assert_eq!(deadline, expected);

    assert_eq!(
        grace_until_for(
            Some(&sub),
            &SubscriptionTier::Premium,
            &SubscriptionLifecycleState::Active,
        ),
        None,
        "no grace deadline outside the grace state"
    );
    assert_eq!(
        grace_until_for(
            None,
            &SubscriptionTier::Premium,
            &SubscriptionLifecycleState::Grace,
        ),
        None,
        "no row, no deadline"
    );
    sub.expires_at = Some("not-a-date".into());
    assert_eq!(
        grace_until_for(
            Some(&sub),
            &SubscriptionTier::Premium,
            &SubscriptionLifecycleState::Grace,
        ),
        None,
        "an unparseable expiry yields no invented deadline"
    );
    sub.expires_at = None;
    assert_eq!(
        grace_until_for(
            Some(&sub),
            &SubscriptionTier::Premium,
            &SubscriptionLifecycleState::Grace,
        ),
        None,
        "an absent expiry yields no invented deadline"
    );
}

/// LICENCE-GRACE-ADD-OVERFLOW-01 twin: the verdict's grace-until
/// diagnostic computes the same deadline; the largest spellable expiry
/// (9999-12-31) must yield its year-10000 deadline, not panic.
#[test]
fn grace_until_for_at_max_spellable_expiry_never_panics() {
    let conn = fresh_db();
    let mut sub = TenantSubscription::load(&conn, "default")
        .unwrap()
        .expect("the seeded row exists");
    sub.expires_at = Some("9999-12-31T00:00:00Z".into());
    let deadline = grace_until_for(
        Some(&sub),
        &SubscriptionTier::Enterprise,
        &SubscriptionLifecycleState::Grace,
    )
    .expect("grace with a max-spellable expiry still names a deadline");
    assert_eq!(
        deadline, "+10000-02-29T00:00:00Z",
        "the largest spellable expiry plus 60 grace days lands in year 10000, never panics or wraps"
    );
}

#[test]
fn push_dim_row_decision_table() {
    // The one over/at/none decision every per-location dimension
    // shares: below cap is silent, at cap is At, over cap is Over, a
    // zero cap with nothing in it is an un-included dimension (not a
    // remediation row), and a quota suspension outvotes both the
    // below-cap silence and the zero-cap skip.
    let mut rows = Vec::new();
    let push = |rows: &mut Vec<OverQuotaMarker>, limit, current, suspended| {
        push_dim_row(
            rows,
            "2026-07-31T00:00:00.000Z",
            "store-1",
            "kds_screen",
            QuotaDimension::KdsScreens,
            limit,
            current,
            suspended,
        );
    };

    push(&mut rows, Some(2), 1, 0);
    assert!(rows.is_empty(), "below cap is silent");

    push(&mut rows, Some(0), 0, 0);
    assert!(
        rows.is_empty(),
        "a zero cap with nothing in it is un-included, not at-cap"
    );

    push(&mut rows, Some(2), 2, 0);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].severity, OverQuotaSeverity::At);
    assert_eq!(rows[0].limit, Some(2));
    assert_eq!(rows[0].current, 2);
    assert_eq!(rows[0].resource_id, "store-1");
    assert_eq!(rows[0].resource_type, "kds_screen");
    assert_eq!(rows[0].dimension, QuotaDimension::KdsScreens);
    assert_eq!(rows[0].marked_at, "2026-07-31T00:00:00.000Z");

    push(&mut rows, Some(2), 3, 0);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1].severity, OverQuotaSeverity::Over);

    push(&mut rows, Some(0), 1, 0);
    assert_eq!(
        rows.len(),
        3,
        "a zero cap WITH contents is over, not skipped"
    );
    assert_eq!(rows[2].severity, OverQuotaSeverity::Over);

    push(&mut rows, Some(5), 1, 1);
    assert_eq!(rows.len(), 4, "a suspension is an over verdict below cap");
    assert_eq!(rows[3].severity, OverQuotaSeverity::Over);

    push(&mut rows, Some(0), 0, 1);
    assert_eq!(
        rows.len(),
        5,
        "a suspension outvotes the zero-cap skip: parked instances are real work"
    );
    assert_eq!(rows[4].severity, OverQuotaSeverity::Over);
}

// ── Slice 29c: per-location fault skips, report faults, grant order ──
//
// The fan-out's three skip arms (unopenable store, poisoned lock,
// uncountable store) are documented as "one unreadable location must
// not hide the others" but had no pin: aborting the whole report on
// the first bad store would have passed every existing test.

fn s29c_seed_instances(
    manager: &StoreDatabaseManager,
    sid: &str,
    instances: &[(&str, &str, &str)],
) {
    let conn = manager.open_store(sid).unwrap();
    let db = conn.lock().unwrap();
    let store = Store::new(&db);
    store
        .create_location_profile(&kasirmu_core::LocationProfile {
            id: sid.into(),
            name: format!("Store {sid}"),
            address: String::default(),
            tax_id: String::default(),
            currency: "IDR".into(),
            timezone: "UTC".into(),
            is_primary: true,
            created_at: "2026-07-01T00:00:00Z".into(),
            updated_at: "2026-07-01T00:00:00Z".into(),
        })
        .unwrap();
    for (id, type_key, status) in instances {
        store
            .create_workspace_instance(id, type_key, sid, id, "", None)
            .unwrap();
        if *status != "active" {
            db.execute(
                "UPDATE workspace_instances SET status = ?1 WHERE id = ?2",
                rusqlite::params![status, id],
            )
            .unwrap();
        }
    }
}

fn s29c_healthy_kds_store(manager: &StoreDatabaseManager, tag: &str) -> String {
    let sid = b3_store_id(tag);
    s29c_seed_instances(
        manager,
        &sid,
        &[
            (&format!("{sid}-kds-1"), "kds", "active"),
            (&format!("{sid}-kds-2"), "kds", "active"),
        ],
    );
    sid
}

#[test]
fn s29c_per_location_faulty_stores_skip_without_hiding_healthy_rows() {
    // (a) A store file that exists but cannot be opened (corrupt bytes):
    // skipped, and the healthy store's at-cap KDS row still reports.
    let (manager, scratch) = b3_manager();
    let healthy = s29c_healthy_kds_store(&manager, "s29c-healthy-a");
    let corrupt = b3_store_id("s29c-corrupt");
    std::fs::write(
        scratch.path().join(format!("store-{corrupt}.sqlite")),
        b"not a sqlite database",
    )
    .unwrap();
    assert!(manager.store_db_exists(&corrupt));
    let rows = per_location_over_quota_rows(
        &[
            (corrupt.clone(), "Corrupt".into()),
            (healthy.clone(), "Healthy".into()),
        ],
        &manager,
        &SubscriptionTier::Pro,
    );
    assert!(
        rows.iter().all(|r| r.resource_id != corrupt),
        "the corrupt store contributes no invented rows: {rows:?}"
    );
    assert!(
        rows.iter()
            .any(|r| r.resource_id == healthy && r.dimension == QuotaDimension::KdsScreens),
        "one unreadable location must not hide the others: {rows:?}"
    );

    // (b) A poisoned store lock: same skip, same healthy row.
    let (manager, _scratch) = b3_manager();
    let healthy = s29c_healthy_kds_store(&manager, "s29c-healthy-b");
    let poisoned = b3_store_id("s29c-poisoned");
    s29c_seed_instances(
        &manager,
        &poisoned,
        &[(&format!("{poisoned}-kds-1"), "kds", "active")],
    );
    let conn = manager.open_store(&poisoned).unwrap();
    let poisoner = std::thread::spawn(move || {
        let _guard = conn.lock().unwrap();
        panic!("s29c deliberate poison");
    });
    assert!(poisoner.join().is_err());
    let rows = per_location_over_quota_rows(
        &[
            (poisoned.clone(), "Poisoned".into()),
            (healthy.clone(), "Healthy".into()),
        ],
        &manager,
        &SubscriptionTier::Pro,
    );
    assert!(rows.iter().all(|r| r.resource_id != poisoned), "{rows:?}");
    assert!(
        rows.iter()
            .any(|r| r.resource_id == healthy && r.dimension == QuotaDimension::KdsScreens),
        "{rows:?}"
    );

    // (c) A store whose instance table is gone: the count fault skips
    // that store only.
    let (manager, _scratch) = b3_manager();
    let healthy = s29c_healthy_kds_store(&manager, "s29c-healthy-c");
    let broken = b3_store_id("s29c-broken");
    s29c_seed_instances(
        &manager,
        &broken,
        &[(&format!("{broken}-kds-1"), "kds", "active")],
    );
    {
        let conn = manager.open_store(&broken).unwrap();
        let db = conn.lock().unwrap();
        db.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE workspace_instances")
            .unwrap();
    }
    let rows = per_location_over_quota_rows(
        &[
            (broken.clone(), "Broken".into()),
            (healthy.clone(), "Healthy".into()),
        ],
        &manager,
        &SubscriptionTier::Pro,
    );
    assert!(rows.iter().all(|r| r.resource_id != broken), "{rows:?}");
    assert!(
        rows.iter()
            .any(|r| r.resource_id == healthy && r.dimension == QuotaDimension::KdsScreens),
        "{rows:?}"
    );
}

#[test]
fn s29c_per_location_premium_unlimited_and_pro_over_rows() {
    // Premium: every per-location cap is unlimited, so even suspended
    // instances produce no row through the real fan-out (the topology
    // aggregate limit is None, not a sum of zero finite caps).
    let (manager, _scratch) = b3_manager();
    let sid = b3_store_id("s29c-premium");
    s29c_seed_instances(
        &manager,
        &sid,
        &[
            (&format!("{sid}-kds-1"), "kds", "active"),
            (&format!("{sid}-kds-2"), "kds", "active"),
            (&format!("{sid}-kds-3"), "kds", "active"),
            (&format!("{sid}-wh-1"), "warehouse", "active"),
            (&format!("{sid}-kds-4"), "kds", "quota_suspended"),
        ],
    );
    let rows = per_location_over_quota_rows(
        &[(sid.clone(), "Premium".into())],
        &manager,
        &SubscriptionTier::Premium,
    );
    assert!(
        rows.is_empty(),
        "an all-unlimited tier has no honest per-location row: {rows:?}"
    );

    // Pro: 3 active KDS is Over (not merely At), and one warehouse on a
    // zero cap is Over with limit 0 — the un-included-dimension skip
    // only applies when the dimension is also empty.
    let rows = per_location_over_quota_rows(
        &[(sid.clone(), "Pro".into())],
        &manager,
        &SubscriptionTier::Pro,
    );
    let kds = rows
        .iter()
        .find(|r| r.dimension == QuotaDimension::KdsScreens)
        .expect("kds over row");
    assert_eq!(kds.severity, OverQuotaSeverity::Over);
    assert_eq!(kds.current, 3);
    assert_eq!(kds.limit, Some(2));
    let warehouse = rows
        .iter()
        .find(|r| r.dimension == QuotaDimension::Warehouses)
        .expect("warehouse over row");
    assert_eq!(warehouse.severity, OverQuotaSeverity::Over);
    assert_eq!(warehouse.current, 1);
    assert_eq!(warehouse.limit, Some(0));
    assert_eq!(warehouse.resource_type, "warehouse");
}

#[tokio::test]
async fn s29c_over_quota_report_faults_refuse_on_both_twins() {
    use crate::testing::TestBridge;
    use kasirmu_core::permissions;

    // The synchronous body: a missing marker table faults the refresh
    // instead of reporting a clean bill of health.
    let conn = fresh_db();
    conn.execute_batch("DROP TABLE over_quota_markers").unwrap();
    assert!(matches!(
        load_over_quota_report(&conn),
        Err(BridgeError::Core { .. })
    ));

    // Both async twins surface the same fault as Core.
    let bridge = TestBridge::new().with_conn(fresh_db());
    let reader = bridge.token_granting(permissions::SETTINGS_READ).await;
    {
        let db = bridge.ctx().db.lock().await;
        db.execute_batch("DROP TABLE over_quota_markers").unwrap();
    }
    for denied in [
        get_over_quota_report(&bridge.ctx(), &reader).await,
        get_over_quota_report_scoped(&bridge.ctx(), &reader).await,
    ] {
        assert!(
            matches!(denied, Err(BridgeError::Core { .. })),
            "a broken marker table must fault, not report fine: {denied:?}"
        );
    }
}

#[test]
fn s29c_verdict_assignment_fault_refuses_instead_of_explaining() {
    // The scope axis reads the assignment tables; if they are gone the
    // verdict must fault (Core) rather than explain with an invented
    // scope answer.
    let conn = fresh_db();
    let _ = verdict_with_owner(&conn, "supports_qris");
    conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE assignments")
        .unwrap();
    assert!(matches!(
        load_feature_verdict(
            &conn,
            "user-owner",
            "supports_qris",
            "default",
            "retail-pos",
            SubscriptionReadPolicy::DESKTOP,
        ),
        Err(BridgeError::Core { .. })
    ));
}

#[test]
fn s29c_explicit_payload_withhold_outranks_the_analytics_addon() {
    // The add-on answers the TIER question for analytics on Plus; it
    // must not also erase an explicit signed `features: false`, which
    // server_grant_for documents as the server speaking about THIS
    // feature. A payload carrying both is a withhold, not a grant.
    let conn = fresh_db();
    seed_tier(&conn, "plus");
    seed_payload(
        &conn,
        r#"{"features":{"supports_analytics":false},"addons":["advanced_analytics"]}"#,
    );
    let v = verdict_with_owner(&conn, "supports_analytics");
    assert!(
        !v.available,
        "an explicit withhold must not be overridden by the add-on: {v:?}"
    );
    if seeded_row_reaches_a_paid_tier() {
        assert_eq!(v.reason_code(), Some("server_policy"));
    } else {
        assert_seeded_row(&conn, "plus");
        assert_verdict_fail_closed(&v);
    }
}

// ── SubscriptionReadPolicy::TABLET: the parameterised tablet divergences ──
//
// The tablet shell runs the same bodies under its own policy. Each test
// below pins one divergence against the desktop answer on the same
// fixture, so collapsing a policy field to a single value for both
// shells fails here rather than silently changing a shell's behaviour.

#[test]
fn tablet_policy_caps_and_verdict_apply_no_debug_upgrade() {
    let conn = fresh_db();
    // Seeded active Free row: precisely the input the desktop debug
    // upgrade promotes. The tablet caps payload must stay Free in
    // every profile, and its verdict must agree with that payload.
    let dto = load_capabilities(&conn, SubscriptionReadPolicy::TABLET).unwrap();
    assert_eq!(dto.tier, "free", "tablet caps apply no debug upgrade");
    assert_eq!(dto.state, "active");
    assert_eq!(dto.max_locations, Some(1));

    // Seed the owner the verdict helper uses, then ask under TABLET.
    let _ = verdict_with_owner(&conn, "supports_qris");
    let v = load_feature_verdict(
        &conn,
        "user-owner",
        "supports_qris",
        "default",
        "retail-pos",
        SubscriptionReadPolicy::TABLET,
    )
    .unwrap();
    assert_eq!(
        v.detail.tier, "free",
        "tablet verdict must not report premium beside a free caps payload"
    );
}

#[test]
fn tablet_policy_usage_count_fault_reports_zero_desktop_reports_limit() {
    let conn = fresh_db();
    conn.execute_batch("PRAGMA foreign_keys = OFF; DROP TABLE locations")
        .unwrap();
    let tablet = load_capabilities(&conn, SubscriptionReadPolicy::TABLET).unwrap();
    assert_eq!(
        tablet.location_count, 0,
        "tablet reports zero usage when the count query faults"
    );
    let desktop = load_capabilities(&conn, SubscriptionReadPolicy::DESKTOP).unwrap();
    assert_eq!(
        desktop.location_count,
        i64::MAX,
        "desktop reports the fail-closed limit on the same fault"
    );
}

#[test]
fn tablet_policy_addon_answers_after_an_explicit_withhold() {
    // Same fixture as s29c_explicit_payload_withhold_outranks_the_
    // analytics_addon, opposite answer: the tablet verdict has always
    // let the add-on grant answer last.
    let conn = fresh_db();
    seed_tier(&conn, "plus");
    seed_payload(
        &conn,
        r#"{"features":{"supports_analytics":false},"addons":["advanced_analytics"]}"#,
    );
    let _ = verdict_with_owner(&conn, "supports_analytics");
    let v = load_feature_verdict(
        &conn,
        "user-owner",
        "supports_analytics",
        "default",
        "retail-pos",
        SubscriptionReadPolicy::TABLET,
    )
    .unwrap();
    if seeded_row_reaches_a_paid_tier() {
        assert!(
            v.available,
            "tablet add-on grant overrides the explicit withhold: {v:?}"
        );
        assert_eq!(v.reason_code(), None);
    } else {
        assert_seeded_row(&conn, "plus");
        assert_verdict_fail_closed(&v);
    }
}

#[test]
fn s29c_pos_instances_server_grant_reads_both_pos_types() {
    // Neither POS type allowed: server_policy, in both profiles (the
    // bootstrap Free row verifies everywhere; debug's tier promotion
    // does not rewrite the loaded row's allowed types).
    let conn = fresh_db();
    conn.execute(
        "UPDATE tenant_subscription SET allowed_types_json = '[\"kds\"]' \
         WHERE tenant_id = 'default'",
        [],
    )
    .unwrap();
    let v = verdict_with_owner(&conn, "pos_instances");
    assert!(!v.available, "no POS type allowed must deny: {v:?}");
    assert_eq!(v.reason_code(), Some("server_policy"));

    // Restaurant POS alone clears the server axis (the second arm of
    // the producer's OR): zero terminals is under every cap.
    let conn = fresh_db();
    conn.execute(
        "UPDATE tenant_subscription SET allowed_types_json = '[\"restaurant-pos\"]' \
         WHERE tenant_id = 'default'",
        [],
    )
    .unwrap();
    let v = verdict_with_owner(&conn, "pos_instances");
    assert!(v.available, "restaurant-pos alone must clear: {v:?}");
    assert_eq!(v.reason_code(), None);
}

// ── Slice 34e: the over-quota fan-out's location read ───────────────

/// The per-location fan-out keys off the global location list; when
/// that list cannot be read, both report twins must fault as Core
/// rather than report a tenant-global-only assessment that silently
/// omits every per-location row. The control answers first, so the
/// fault is the mis-shaped table and not the fixture.
#[tokio::test]
async fn s34e_over_quota_twins_fault_when_the_location_list_is_unreadable() {
    use crate::testing::TestBridge;
    use kasirmu_core::permissions;

    let bridge = TestBridge::new().with_conn(fresh_db());
    let reader = bridge.token_granting(permissions::SETTINGS_READ).await;
    get_over_quota_report(&bridge.ctx(), &reader)
        .await
        .expect("the control report answers while locations exist");
    {
        // Countable but not listable: the tenant-global assessment
        // (COUNT(*)) still answers, so the fault below can only be
        // the fan-out's own location-list read.
        let db = bridge.ctx().db.lock().await;
        db.execute_batch(
            "PRAGMA foreign_keys = OFF;
             ALTER TABLE locations RENAME TO locations_away;
             CREATE VIEW locations AS SELECT id FROM locations_away;",
        )
        .unwrap();
    }
    for denied in [
        get_over_quota_report(&bridge.ctx(), &reader).await,
        get_over_quota_report_scoped(&bridge.ctx(), &reader).await,
    ] {
        assert!(
            matches!(&denied, Err(BridgeError::Core { message, .. }) if message.contains("name")),
            "an unreadable location list must fault, not omit per-location rows: {denied:?}"
        );
    }
}
