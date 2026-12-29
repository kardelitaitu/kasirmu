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
