use super::audit_retention_tier;

/// A provisioned install: migrations plus the seeded baseline,
/// whose signed active Free row is what a real first boot carries.
/// Plain `migrations::fresh_db()` has no subscription row at all.
fn provisioned_db() -> rusqlite::Connection {
    let conn = kasirmu_core::migrations::fresh_db();
    kasirmu_core::migrations::seed_provisioned_baseline(&conn);
    conn
}

#[test]
fn audit_retention_tier_valid_free_row_purges_as_free() {
    // A validly-signed Free row is NOT the fail-closed case: the
    // schedule says Free purges everything, so the gate must hand
    // back Free — and exactly Free. `debug_upgrade` is false in the
    // gate, so even in a debug build (where the seeded
    // Free row loads and the dev upgrade would promote it to
    // Premium) the retention decision must see the real tier, never
    // the promoted one.
    let conn = provisioned_db();
    let store = kasirmu_core::db::Store::new(&conn);

    assert_eq!(
        audit_retention_tier(&store),
        Some(kasirmu_core::SubscriptionTier::Free)
    );
}

#[test]
fn audit_retention_tier_tampered_row_skips_the_sweep() {
    // The fail-closed projection of an unverifiable row is Free,
    // and Free's retention window is purge-everything — so handing
    // that projection to the sweep would irreversibly delete the
    // whole audit log because a row was corrupted or hand-edited
    // (here: a hand-written premium payload under a bogus
    // signature). The gate must refuse: no tier, no sweep this tick.
    let conn = provisioned_db();
    conn.execute(
        "UPDATE tenant_subscription
             SET signed_payload = ?1, signature = ?2
             WHERE tenant_id = 'default'",
        rusqlite::params![
            r#"{"tier":"premium","status":"active"}"#,
            "bm90LWEtcmVhbC1zaWduYXR1cmU="
        ],
    )
    .unwrap();
    let store = kasirmu_core::db::Store::new(&conn);

    assert_eq!(audit_retention_tier(&store), None);
}

#[test]
fn audit_retention_tier_garbled_row_skips_the_sweep() {
    // Corruption that is not even well-formed — a non-JSON payload
    // and a signature that is not valid base64 — is the same
    // refusal: an unreadable row must never authorise the
    // purge-all sweep via its fail-closed Free projection.
    let conn = provisioned_db();
    conn.execute(
        "UPDATE tenant_subscription
             SET signed_payload = ?1, signature = ?2
             WHERE tenant_id = 'default'",
        rusqlite::params!["not-json{{{", "!!!not-base64!!!"],
    )
    .unwrap();
    let store = kasirmu_core::db::Store::new(&conn);

    assert_eq!(audit_retention_tier(&store), None);
}

#[test]
fn audit_retention_tier_missing_row_skips_the_sweep() {
    // Same refusal when there is no subscription row at all: an
    // absent row projects to fail-closed Free, and that projection
    // must never authorise the purge-all sweep.
    let conn = provisioned_db();
    conn.execute("DELETE FROM tenant_subscription", []).unwrap();
    let store = kasirmu_core::db::Store::new(&conn);

    assert_eq!(audit_retention_tier(&store), None);
}

#[test]
fn audit_retention_tier_non_active_status_skips_the_sweep() {
    // The row's `status` is the server's UNSIGNED lifecycle verdict
    // (ADR-81 D4): it can only narrow the effective tier, and every
    // narrowing verdict -- paused, canceled, revoked, expired --
    // projects a paid row to Free. Free's window is purge-everything,
    // so treating that projection as a genuine Free row would let a
    // temporary pause (or a hand-edited status column) irreversibly
    // delete the whole audit log. An unrecognised status is the same
    // refusal (unreadable data), and `grace_period` on a Free
    // projection is incoherent -- Free has no grace window; that
    // pairing is what a lapsed paid row projects to. Only a coherent
    // active Free row may authorise the purge-all sweep; skipping
    // merely delays deletion to a later tick.
    for status in [
        "paused",
        "canceled",
        "revoked",
        "expired",
        "grace_period",
        "not-a-real-status",
        // Blank/whitespace-only is corruption, not a verdict, and a
        // control-char-suffixed spelling must not pass as `active`
        // by prefix: only the exact normalised grant statuses may
        // authorise the purge-all sweep. `suspended` is the
        // tenant-axis value core warns gets conflated into this
        // column; it is not a subscription verdict either.
        "",
        "   ",
        "active\u{0}",
        "suspended",
    ] {
        let conn = provisioned_db();
        conn.execute(
            "UPDATE tenant_subscription SET status = ?1 WHERE tenant_id = 'default'",
            rusqlite::params![status],
        )
        .unwrap();
        let store = kasirmu_core::db::Store::new(&conn);

        assert_eq!(
            audit_retention_tier(&store),
            None,
            "status {status:?} must not authorise the purge-all sweep"
        );
    }
}

/// Whether the seeded sentinel row can reach the gate carrying a
/// paid tier in the profile running this test, derived from
/// behaviour rather than `cfg!`: the sentinel verifies for a paid
/// stamp only under the debug short-circuit, so in release the
/// same fixture row is unverifiable and the gate must refuse it.
/// Mirrors `seeded_row_reaches_a_paid_tier` in the command tests.
fn paid_stamp_reaches_gate() -> bool {
    let conn = provisioned_db();
    conn.execute(
        "UPDATE tenant_subscription SET tier_key = 'premium' WHERE tenant_id = 'default'",
        [],
    )
    .unwrap();
    let Ok(Some(row)) = kasirmu_core::subscription::TenantSubscription::load(&conn, "default")
    else {
        return false;
    };
    row.tier == kasirmu_core::SubscriptionTier::Premium && row.verify_signature().is_ok()
}

#[test]
fn audit_retention_tier_windowed_paid_tier_sweeps_under_its_window() {
    // The windowed branch of the gate: a paid tier retains audit
    // rows for its published window, so the sweep must run under
    // exactly that tier -- never the Free projection, which would
    // purge rows the merchant paid to retain. `Grace` must sweep
    // too: a paid row in its grace window still holds the
    // retention entitlement, and skipping would only delay the
    // windowed deletion, but an Active-only gate would silently
    // stop enforcing the window for every grace-period merchant.
    // In release the sentinel-stamped fixture row does not verify
    // at all, so the same rows must refuse instead.
    for status in ["active", "grace_period"] {
        let conn = provisioned_db();
        conn.execute(
            "UPDATE tenant_subscription
                 SET tier_key = 'premium', status = ?1,
                     expires_at = '2999-01-01T00:00:00Z'
                 WHERE tenant_id = 'default'",
            rusqlite::params![status],
        )
        .unwrap();
        let store = kasirmu_core::db::Store::new(&conn);

        let expected = if paid_stamp_reaches_gate() {
            Some(kasirmu_core::SubscriptionTier::Premium)
        } else {
            None
        };
        assert_eq!(
            audit_retention_tier(&store),
            expected,
            "paid row with status {status:?} must sweep under Premium or not at all"
        );
    }
}

#[test]
fn audit_retention_tier_paused_paid_row_skips_the_sweep() {
    // A paused paid row projects to effective Free; that projection
    // must never authorise the purge-all sweep, in any profile.
    // The merchant still holds the paid retention window -- the
    // pause is temporary, the deletion would not be.
    let conn = provisioned_db();
    conn.execute(
        "UPDATE tenant_subscription
             SET tier_key = 'premium', status = 'paused',
                 expires_at = '2999-01-01T00:00:00Z'
             WHERE tenant_id = 'default'",
        [],
    )
    .unwrap();
    let store = kasirmu_core::db::Store::new(&conn);

    assert_eq!(audit_retention_tier(&store), None);
}

#[test]
#[allow(deprecated)] // OneTime is the legacy row under test
fn audit_retention_tier_legacy_one_time_row_needs_active_to_purge() {
    // OneTime is the other purge-all tier: like Free it carries no
    // audit-retention window, but it is not Free, so the gate must
    // key the coherence check on the missing window, not on the
    // Free variant. A legacy one_time row the server has moved to
    // grace_period still holds whatever the merchant bought; its
    // effective tier stays OneTime in grace, so a gate that only
    // demanded Active for Free would fall into the windowed branch,
    // see Grace granting entitlements, and purge the whole log.
    // The same row genuinely active purges as OneTime, as the
    // schedule demands. The sentinel stamp verifies a one_time row
    // in every profile (its tier_key reports free), so both halves
    // hold in debug and release alike.
    for (status, expected) in [
        ("active", Some(kasirmu_core::SubscriptionTier::OneTime)),
        ("grace_period", None),
    ] {
        let conn = provisioned_db();
        conn.execute(
            "UPDATE tenant_subscription
                 SET tier_key = 'one_time', status = ?1,
                     expires_at = '2999-01-01T00:00:00Z'
                 WHERE tenant_id = 'default'",
            rusqlite::params![status],
        )
        .unwrap();
        let store = kasirmu_core::db::Store::new(&conn);

        assert_eq!(
            audit_retention_tier(&store),
            expected,
            "one_time row with status {status:?} must purge only while active"
        );
    }
}

#[test]
fn audit_retention_tier_date_lapsed_paid_row_skips_the_sweep() {
    // The clock-driven twin of the paused-paid pin above: the row
    // still SAYS `active`, but its expiry is long past the tier's
    // offline grace window, so the effective tier projects to Free
    // while the lifecycle state is Expired. That projection is a
    // lapsed paid merchant, not a Free subscriber -- handing it to
    // the sweep would purge the whole audit log the paid window
    // retained. A malformed or empty expiry is the same refusal:
    // unreadable date data must never authorise purge-all either.
    // This holds in every profile (in release the sentinel-stamped
    // fixture row does not verify at all, which also refuses).
    for expires_at in ["2020-01-01T00:00:00Z", "not-a-date", ""] {
        let conn = provisioned_db();
        conn.execute(
            "UPDATE tenant_subscription
                 SET tier_key = 'premium', status = 'active',
                     expires_at = ?1
                 WHERE tenant_id = 'default'",
            rusqlite::params![expires_at],
        )
        .unwrap();
        let store = kasirmu_core::db::Store::new(&conn);

        assert_eq!(
            audit_retention_tier(&store),
            None,
            "paid row with expires_at {expires_at:?} must not authorise the purge-all sweep"
        );
    }

    // The boundary on the other side: expiry one day ago is inside
    // Premium's 30-day offline grace, so the merchant still holds
    // the paid retention window and the sweep must keep running
    // under Premium -- a gate that skipped every past-expiry row
    // would silently stop enforcing the window during grace.
    let conn = provisioned_db();
    conn.execute(
        "UPDATE tenant_subscription
             SET tier_key = 'premium', status = 'active',
                 expires_at = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', '-1 day')
             WHERE tenant_id = 'default'",
        [],
    )
    .unwrap();
    let store = kasirmu_core::db::Store::new(&conn);

    let expected = if paid_stamp_reaches_gate() {
        Some(kasirmu_core::SubscriptionTier::Premium)
    } else {
        None
    };
    assert_eq!(
        audit_retention_tier(&store),
        expected,
        "paid row inside its grace window must sweep under Premium or not at all"
    );
}
