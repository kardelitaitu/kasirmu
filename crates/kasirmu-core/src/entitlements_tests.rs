use super::*;
use crate::availability::AvailabilityFeature;
use crate::db::Store;
use crate::downgrade::QuotaDimension;
use crate::migrations;
use crate::subscription::SubscriptionTier;

/// A provisioned store. See `migrations::seed_provisioned_baseline` for why
/// the baseline rows are seeded here rather than shipped by the migration
/// (ADR #56 §2.6).
fn fresh_db() -> rusqlite::Connection {
    let conn = migrations::fresh_db();
    migrations::seed_provisioned_baseline(&conn);
    conn
}

/// Every tier's caps projection must equal the one limit table
/// (Phase B correspondence, pinned from the read-model side): a
/// tier-limit change surfaces identically in a gate rejection, an
/// `OverQuotaReport` row, and a caps payload.
#[test]
fn limits_match_the_one_limit_table_for_every_tier() {
    let tiers = [
        SubscriptionTier::Free,
        SubscriptionTier::Plus,
        SubscriptionTier::Pro,
        SubscriptionTier::Premium,
        SubscriptionTier::Enterprise,
    ];
    for tier in tiers {
        let e = Entitlements {
            tier: tier.clone(),
            state: SubscriptionLifecycleState::Active,
            loaded: true,
            addons: Vec::new(),
            is_trial: false,
            trial_ends_at: None,
            usage: UsageCounts::default(),
        };
        assert_eq!(
            e.max_locations(),
            QuotaDimension::Locations.limit_for(&tier)
        );
        assert_eq!(
            e.max_pos_instances(),
            QuotaDimension::PosRegisters.limit_for(&tier)
        );
        assert_eq!(
            e.max_warehouses(),
            QuotaDimension::Warehouses.limit_for(&tier)
        );
        assert_eq!(e.max_staff_users(), QuotaDimension::Staff.limit_for(&tier));
        // And the table itself must still agree with the tier accessors —
        // the identity the five gates now route through.
        assert_eq!(
            QuotaDimension::Locations.limit_for(&tier),
            tier.max_locations()
        );
        assert_eq!(
            QuotaDimension::PosRegisters.limit_for(&tier),
            tier.max_pos_instances()
        );
        assert_eq!(
            QuotaDimension::Warehouses.limit_for(&tier),
            tier.max_warehouses()
        );
        assert_eq!(
            QuotaDimension::Staff.limit_for(&tier),
            tier.max_staff_users()
        );
        assert_eq!(
            QuotaDimension::Products.limit_for(&tier),
            tier.max_products()
        );
    }
}

/// The fail-closed projection is exactly what the caps commands have
/// always produced for an unreadable row: Free entitlements on
/// `unavailable`, no add-ons, `loaded: false` — not an error.
#[test]
fn fail_closed_projects_free_unavailable() {
    let e = Entitlements::fail_closed(UsageCounts::default());
    assert_eq!(e.tier, SubscriptionTier::Free);
    assert_eq!(e.state, SubscriptionLifecycleState::Unavailable);
    assert!(!e.loaded);
    assert_eq!(e.addons, [] as [std::string::String; 0]);
    assert!(!e.supports_qris());
    assert!(!e.supports_analytics());
    assert!(!e.supports_loyalty());
    assert!(!e.supports_cloud_sync());
    assert_eq!(e.max_locations(), SubscriptionTier::Free.max_locations());
}

/// ADR-89 D9: the webhook cap is fail-closed like `supports_qris` —
/// only a loaded row in a granting state projects the tier cap; every
/// other shape answers cap 0 / unsupported, never the tier number.
#[test]
fn webhook_cap_is_fail_closed() {
    let mk =
        |tier: SubscriptionTier, state: SubscriptionLifecycleState, loaded: bool| Entitlements {
            tier,
            state,
            loaded,
            addons: Vec::new(),
            is_trial: false,
            trial_ends_at: None,
            usage: UsageCounts::default(),
        };
    let pro = mk(
        SubscriptionTier::Pro,
        SubscriptionLifecycleState::Active,
        true,
    );
    assert_eq!(pro.max_webhook_endpoints(), Some(5));
    assert!(pro.supports_webhooks());
    let plus = mk(
        SubscriptionTier::Plus,
        SubscriptionLifecycleState::Active,
        true,
    );
    assert_eq!(plus.max_webhook_endpoints(), Some(0));
    assert!(!plus.supports_webhooks());
    for e in [
        mk(
            SubscriptionTier::Premium,
            SubscriptionLifecycleState::Active,
            false,
        ),
        mk(
            SubscriptionTier::Premium,
            SubscriptionLifecycleState::Expired,
            true,
        ),
        Entitlements::fail_closed(UsageCounts::default()),
    ] {
        assert_eq!(e.max_webhook_endpoints(), Some(0), "{e:?}");
        assert!(!e.supports_webhooks(), "{e:?}");
    }
}

/// An active row projects the tier's own answers with the usage counts
/// passed in (usage identity: what the caller gathers is what the
/// projections report).
#[test]
fn active_row_projects_tier_answers_and_usage_identity() {
    let conn = fresh_db();
    let usage = UsageCounts {
        locations: 1,
        staff_users: 3,
        pos_instances: 2,
        warehouses: 1,
    };
    let e = build_entitlements(&Store::new(&conn), usage, false);
    // fresh_db seeds a signed active Free row.
    assert!(e.loaded);
    assert_eq!(e.state, SubscriptionLifecycleState::Active);
    assert_eq!(e.tier, SubscriptionTier::Free);
    assert_eq!(e.usage, usage, "usage identity: in == out");
    assert_eq!(
        e.offline_grace_days(),
        SubscriptionTier::Free.offline_grace_days()
    );
    assert_eq!(
        e.sales_history_days(),
        SubscriptionTier::Free.sales_history_days()
    );
}

/// The analytics add-on flows only while the subscription is active or
/// in grace — an expired row with the same payload keeps the downgraded
/// answer (the caps commands' C4.3 rule, now on the read model).
#[test]
fn analytics_addon_flows_only_while_active_or_grace() {
    let conn = fresh_db();
    conn.execute(
        "UPDATE tenant_subscription SET signed_payload = ?1 WHERE tenant_id = 'default'",
        [r#"{"addons":["advanced_analytics"]}"#],
    )
    .unwrap();
    let e = build_entitlements(&Store::new(&conn), UsageCounts::default(), false);
    // Active Free row + advanced_analytics: the add-on answers analytics
    // even though the Free tier does not.
    assert!(e.supports_analytics(), "active row: addon grant flows");

    // Expire the same row: the grant stops flowing.
    conn.execute(
        "UPDATE tenant_subscription SET status = 'expired' WHERE tenant_id = 'default'",
        [],
    )
    .unwrap();
    let e = build_entitlements(&Store::new(&conn), UsageCounts::default(), false);
    assert_eq!(e.state, SubscriptionLifecycleState::Expired);
    assert!(!e.supports_analytics(), "expired row: addon grant stops");
}

/// The named dev upgrade promotes only a genuinely active Free row;
/// expired/canceled/paused/unavailable rows keep their downgraded
/// entitlements so dev can exercise those paths. In release builds the
/// upgrade is a no-op by definition, so the promote half of this test
/// is debug-only while the not-promoted halves always run.
#[cfg(debug_assertions)]
#[test]
fn debug_upgrade_promotes_only_active_free() {
    let conn = fresh_db();
    let e = build_entitlements(&Store::new(&conn), UsageCounts::default(), true);
    assert_eq!(
        e.tier,
        SubscriptionTier::Premium,
        "active Free upgraded in dev"
    );

    // Expired Free is NOT promoted.
    let conn = fresh_db();
    conn.execute(
        "UPDATE tenant_subscription SET status = 'expired' WHERE tenant_id = 'default'",
        [],
    )
    .unwrap();
    let mut e = build_entitlements(&Store::new(&conn), UsageCounts::default(), true);
    e.apply_debug_upgrade();
    assert_eq!(e.tier, SubscriptionTier::Free, "expired row keeps Free");
}

/// `debug_upgrade: false` (the tablet's builder call) never promotes,
/// even in dev — the per-client divergence is a named decision, not an
/// accident of which crate compiled the call.
#[cfg(debug_assertions)]
#[test]
fn builder_without_debug_upgrade_never_promotes() {
    let conn = fresh_db();
    let e = build_entitlements(&Store::new(&conn), UsageCounts::default(), false);
    assert_eq!(
        e.tier,
        SubscriptionTier::Free,
        "tablet path stays on the row tier"
    );
}

/// An unreadable row fails closed through the builder — the projection,
/// not an error, exactly like the caps commands' contract.
#[test]
fn builder_fails_closed_when_the_row_is_missing() {
    let conn = fresh_db();
    conn.execute(
        "DELETE FROM tenant_subscription WHERE tenant_id = 'default'",
        [],
    )
    .unwrap();
    let e = build_entitlements(&Store::new(&conn), UsageCounts::default(), true);
    assert!(!e.loaded);
    assert_eq!(e.state, SubscriptionLifecycleState::Unavailable);
    assert_eq!(e.tier, SubscriptionTier::Free);
}

// ── What the seven correspondence tests do not reach ──────────────────
//
// The shipped suite pins the limit table, the fail-closed projection,
// usage identity, the add-on rule on two of six states, and both
// debug-upgrade decisions. Three things it never touches are exactly the
// ones Phase A's "cannot disagree" claim rests on: the loader's tamper
// arm, the grace half of the add-on predicate, and availability_facts
// itself — the join point, which no test in this file calls.

#[test]
fn a_signature_that_does_not_verify_fails_closed_and_the_upgrade_cannot_resurrect_it() {
    // This is the arm that decides whether a hand-edited subscription row
    // can buy a tier. fresh_db seeds the BOOTSTRAP_FREE sentinel, which
    // verify_license_signature accepts only in debug builds — that is why
    // the add-on test above can rewrite signed_payload and still load.
    // Swap the sentinel for a well-formed but wrong signature and the same
    // payload must stop granting anything, and the desktop's dev upgrade
    // must not promote the corpse: build_entitlements returns fail_closed
    // BEFORE debug_upgrade is consulted, so reordering those two lines
    // would hand an active Free tier to a tampered row.
    let conn = fresh_db();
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

    let e = build_entitlements(&Store::new(&conn), UsageCounts::default(), true);
    assert!(!e.loaded, "an unverifiable row is not a loaded row");
    assert_eq!(e.state, SubscriptionLifecycleState::Unavailable);
    assert_eq!(
        e.tier,
        SubscriptionTier::Free,
        "the dev upgrade promotes a loaded active Free row, never a fail-closed one"
    );
    assert!(
        !e.supports_qris(),
        "no tier answer survives a failed verification"
    );
    assert_eq!(
        e.max_locations(),
        SubscriptionTier::Free.max_locations(),
        "and no quota answer does either"
    );
}

#[test]
fn the_analytics_addon_flows_in_grace_and_stops_in_every_other_terminal_state() {
    // The predicate is matches!(Active | Grace). The shipped test pins
    // Active (flows) and Expired (stops), so Grace — the payment-retry
    // window — is the arm nothing holds up: drop it and a tenant that is
    // mid-retry loses an add-on it paid for while every existing test
    // stays green. The unparsable status is here too, because it maps to
    // Unavailable and must not be swept into the active arm.
    let cases = [
        (
            "grace_period",
            true,
            "grace is a payment-retry window, not a denial",
        ),
        (
            "canceled",
            false,
            "a canceled subscription has no grant to flow",
        ),
        (
            "revoked",
            false,
            "ADR #58 §2.1 audit: `new` now maps to its own Revoked variant, NOT Canceled — and the answer is still false because addon_grant_flows matches an Active|Grace ALLOW-LIST, so the new arm falls to the false branch with no compile error. That is the whole reason this row is pinned rather than left to the compiler",
        ),
        ("paused", false, "paused keeps the downgraded answer"),
        (
            "who-knows",
            false,
            "an unparsable status is Unavailable, not Active",
        ),
    ];
    for (status, expected, why) in cases {
        let conn = fresh_db();
        conn.execute(
            "UPDATE tenant_subscription SET signed_payload = ?1 WHERE tenant_id = 'default'",
            [r#"{"addons":["advanced_analytics"]}"#],
        )
        .unwrap();
        conn.execute(
            "UPDATE tenant_subscription SET status = ?1 WHERE tenant_id = 'default'",
            [status],
        )
        .unwrap();

        let e = build_entitlements(&Store::new(&conn), UsageCounts::default(), false);
        assert!(
            e.loaded,
            "{status}: the row still verifies (BOOTSTRAP_FREE)"
        );
        assert_eq!(e.addon_grant_flows(), expected, "{status}: {why}");
        assert_eq!(
            e.supports_analytics(),
            expected,
            "{status}: the analytics answer follows the flow rule, since Free never grants it"
        );
    }
}

#[test]
fn a_verdict_and_the_caps_payload_are_read_from_one_instance() {
    // Phase A's claim is that a verdict and the caps payload beside it
    // cannot disagree, because both come from one Entitlements. Nothing
    // called availability_facts until now, so the join was convention.
    // It matters most on desktop, which applies the dev upgrade between
    // loading the row and gathering the facts: gather from the raw row and
    // project from the upgraded instance, and the two surfaces split.
    let conn = fresh_db();
    let usage = UsageCounts {
        locations: 4,
        staff_users: 2,
        pos_instances: 1,
        warehouses: 3,
    };
    let e = build_entitlements(&Store::new(&conn), usage, true);
    let facts = e.availability_facts(
        AvailabilityFeature::Locations,
        true,
        None,
        Some("topology:write"),
        None,
        Some("2027-01-01T00:00:00Z"),
        None,
    );

    // Every limit the caps DTO projects must equal the table read at the
    // tier the resolver is actually holding.
    assert_eq!(facts.tier, &e.tier);
    assert_eq!(
        e.max_locations(),
        QuotaDimension::Locations.limit_for(facts.tier)
    );
    assert_eq!(
        e.max_pos_instances(),
        QuotaDimension::PosRegisters.limit_for(facts.tier)
    );
    assert_eq!(
        e.max_warehouses(),
        QuotaDimension::Warehouses.limit_for(facts.tier)
    );
    assert_eq!(
        e.max_staff_users(),
        QuotaDimension::Staff.limit_for(facts.tier)
    );

    // Usage identity reaches the resolver, not just the DTO, and the
    // caller-only axes pass through untouched. Ruling 5 survives the trip:
    // no scope answer stays None, so scope cannot win a precedence contest
    // it has no part in.
    assert_eq!(facts.usage, usage);
    assert_eq!(facts.state, e.state);
    assert_eq!(facts.scope_granted, None);
    assert_eq!(facts.permission, Some("topology:write"));
    assert_eq!(facts.expires_at, Some("2027-01-01T00:00:00Z"));
    assert_eq!(facts.grace_until, None);

    #[cfg(debug_assertions)]
    {
        assert_eq!(e.tier, SubscriptionTier::Premium, "active Free promoted");
        assert_eq!(
            facts.tier,
            &SubscriptionTier::Premium,
            "and the verdict was promoted with it, not left on the row's Free"
        );
    }
}

// ── MSL-36: the tier must be read against the ledger, not the wall clock ──

/// A rolled-back OS clock must not re-grant a lapsed subscription.
///
/// `from_subscription` resolves the tier with `effective_tier()`, which compares
/// the paid window against `Utc::now()`. Roll the clock back far enough and a
/// subscription whose grace window has genuinely lapsed reads as still inside it,
/// so a tenant that should have downgraded to Free keeps the paid caps. The
/// database holds the monotonic ledger time that defeats this, and
/// `effective_tier_for_connection` is the reader that consults it.
///
/// The two constructors are the fix: doors that grant a capability ask the
/// ledger-aware one. This test pins that they disagree on exactly the state a
/// rollback produces, which is what makes the choice load-bearing rather than
/// cosmetic.
#[test]
fn the_ledger_reader_refuses_a_tier_the_rolled_wall_clock_would_grant() {
    use crate::migrations;
    let conn = migrations::fresh_db();

    // Ledger time = the last recorded sale. The subscription expired 20 days
    // before it — INSIDE Premium's 30-day grace, so the ledger says "still in
    // grace, keep Premium".
    let ledger_now = chrono::Utc::now();
    let expiry = ledger_now - chrono::Duration::days(20);
    conn.execute(
        "INSERT INTO tenant_subscription (tenant_id, tier_key, status, expires_at, max_locations, max_pos_instances, allowed_types_json, signature, signed_payload, api_key, updated_at) VALUES (?1, ?2, ?3, ?4, 5, 99, '[]', 'BOOTSTRAP_FREE', '{}', '', '')",
        rusqlite::params!["default", "premium", "active", expiry.to_rfc3339()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO sales (id, status, total_minor, currency, line_count, created_at, updated_at) VALUES ('s1', 'completed', 1000, 'USD', 1, ?1, ?1)",
        rusqlite::params![ledger_now.to_rfc3339()],
    )
    .unwrap();

    let sub = TenantSubscription::load(&conn, "default").unwrap().unwrap();

    // With the clocks aligned the two agree, which is why this survived:
    assert_eq!(
        sub.effective_tier_for_connection(&conn),
        sub.effective_tier(),
        "aligned clocks must agree — otherwise this divergence is a different bug"
    );

    // Now the ROLLBACK. Rather than mutate the OS clock (impossible in a unit
    // test), move the LEDGER forward: 40 days on, the grace window is provably
    // lapsed, and a wall clock 40 days behind is exactly what an attacker
    // produces. The ledger reader sees the truth; the wall-clock reader cannot.
    let rolled_ledger = ledger_now + chrono::Duration::days(40);
    conn.execute(
        "UPDATE sales SET created_at = ?1, updated_at = ?1 WHERE id = 's1'",
        rusqlite::params![rolled_ledger.to_rfc3339()],
    )
    .unwrap();

    let wall = Entitlements::from_subscription(&sub, UsageCounts::default());
    let ledger =
        Entitlements::from_subscription_for_connection(&sub, &conn, UsageCounts::default());

    assert_eq!(
        ledger.tier,
        SubscriptionTier::Free,
        "past the grace window the ledger reader must downgrade to Free"
    );
    assert_eq!(
        ledger.max_locations(),
        QuotaDimension::Locations.limit_for(&SubscriptionTier::Free),
        "and the caps must follow the downgraded tier"
    );
    assert_eq!(
        wall.tier,
        SubscriptionTier::Premium,
        "the wall-clock reader still grants Premium — this is the exposure the ledger reader closes"
    );
}

/// The lifecycle state is part of the same verdict as the tier: the
/// ledger reader must not pair a downgraded Free tier with a wall-clock
/// Grace state. A rolled-back clock would otherwise keep
/// `addon_grant_flows` (and the analytics add-on it gates) alive past
/// the grace deadline the ledger proves has lapsed.
#[test]
fn the_ledger_reader_expires_the_state_a_rolled_wall_clock_calls_grace() {
    let conn = migrations::fresh_db();
    let wall_now = chrono::Utc::now();
    // Plus grace is 14 days: expired 7 days ago reads Grace on the wall
    // clock; the ledger, 40 days ahead, proves grace lapsed long ago.
    let expiry = wall_now - chrono::Duration::days(7);
    let ledger_now = wall_now + chrono::Duration::days(40);
    conn.execute(
        "INSERT INTO sales (id, status, total_minor, currency, line_count, created_at, updated_at) VALUES ('s1', 'completed', 1000, 'USD', 1, ?1, ?1)",
        rusqlite::params![ledger_now.to_rfc3339()],
    )
    .unwrap();
    let sub = TenantSubscription {
        tenant_id: "default".into(),
        tier: SubscriptionTier::Plus,
        status: "active".into(),
        expires_at: Some(expiry.to_rfc3339()),
        max_locations: 5,
        max_pos_instances: 99,
        allowed_types_json: "[]".into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: r#"{"addons":["advanced_analytics"]}"#.into(),
        api_key: String::default(),
        updated_at: String::default(),
    };

    let wall = Entitlements::from_subscription(&sub, UsageCounts::default());
    assert_eq!(wall.state, SubscriptionLifecycleState::Grace);
    assert!(wall.addon_grant_flows());
    assert!(wall.supports_analytics());

    let ledger =
        Entitlements::from_subscription_for_connection(&sub, &conn, UsageCounts::default());
    assert_eq!(ledger.tier, SubscriptionTier::Free);
    assert_eq!(
        ledger.state,
        SubscriptionLifecycleState::Expired,
        "state must be judged at the same effective time as the tier"
    );
    assert!(
        !ledger.addon_grant_flows(),
        "a rolled-back clock must not keep add-on grants flowing past grace"
    );
    assert!(!ledger.supports_analytics());
}

// ── Phase C: trial state in the read model ──────────────────────────

/// Helper: a row whose signed payload carries the given trial fields.
fn sub_with_trial_payload(signed_payload: &str) -> TenantSubscription {
    TenantSubscription {
        tenant_id: "default".into(),
        tier: SubscriptionTier::Free,
        status: "active".into(),
        expires_at: None,
        max_locations: 1,
        max_pos_instances: 1,
        allowed_types_json: "[]".into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: signed_payload.into(),
        api_key: String::default(),
        updated_at: String::default(),
    }
}

/// The trial flag and end date are a read-model projection: they flow from
/// the signed payload through `from_subscription` onto `Entitlements`, so a
/// new consumer reads them from the one assembled instance instead of
/// re-parsing the payload — Phase A's whole point applied to a new axis.
#[test]
fn trial_state_flows_into_the_read_model() {
    let sub = sub_with_trial_payload(
        r#"{"tier_key":"free","is_trial":true,"trial_ends_at":"2027-01-15T00:00:00Z"}"#,
    );
    let e = Entitlements::from_subscription(&sub, UsageCounts::default());
    assert!(e.is_trial, "flag must flow through");
    assert_eq!(
        e.trial_ends_at.as_deref(),
        Some("2027-01-15T00:00:00Z"),
        "end date must flow through"
    );
    assert!(e.loaded, "a trial row is still a loaded row");
}

/// Carrying trial state must not change the quota answer — the tier stays
/// the effective tier the collapse produced, and every limit still comes
/// from the one limit table for that tier.
#[test]
fn trial_state_leaves_the_quota_answer_untouched() {
    let plain = sub_with_trial_payload(r#"{"tier_key":"free"}"#);
    let trial = sub_with_trial_payload(
        r#"{"tier_key":"free","is_trial":true,"trial_ends_at":"2027-01-15T00:00:00Z"}"#,
    );
    let e_plain = Entitlements::from_subscription(&plain, UsageCounts::default());
    let e_trial = Entitlements::from_subscription(&trial, UsageCounts::default());

    assert_eq!(e_trial.tier, e_plain.tier);
    assert_eq!(e_trial.tier, SubscriptionTier::Free);
    assert_eq!(e_trial.state, e_plain.state);
    for (got, want, name) in [
        (
            e_trial.max_locations(),
            e_plain.max_locations(),
            "locations",
        ),
        (
            e_trial.max_pos_instances(),
            e_plain.max_pos_instances(),
            "pos_instances",
        ),
        (
            e_trial.max_warehouses(),
            e_plain.max_warehouses(),
            "warehouses",
        ),
        (
            e_trial.max_staff_users(),
            e_plain.max_staff_users(),
            "staff",
        ),
    ] {
        assert_eq!(got, want, "trial must not move the {name} cap");
    }
    // Identity with the one limit table still holds for a trial row.
    assert_eq!(
        e_trial.max_locations(),
        QuotaDimension::Locations.limit_for(&e_trial.tier)
    );
    // And the flag is the only difference between the two instances.
    assert!(!e_plain.is_trial);
    assert!(e_trial.is_trial);
}

/// Fail-closed is never a trial: an unreadable row reports Free +
/// `unavailable` with no trial state, so a broken payload cannot make the
/// UI promise a trial that was never signed.
#[test]
fn fail_closed_reports_no_trial() {
    let e = Entitlements::fail_closed(UsageCounts::default());
    assert!(!e.is_trial);
    assert_eq!(e.trial_ends_at, None);
}

// ── Phase B: caps-DTO consolidation parity ────────────────────────────────────────────────────────────────────────────────────────

/// Helper: an in-memory subscription row for the given lifecycle status and
/// (nominal) tier, mirroring `sub_with_trial_payload` but parametric.
fn sub_for_state(status: &str, tier: SubscriptionTier) -> TenantSubscription {
    TenantSubscription {
        tenant_id: "default".into(),
        tier,
        status: status.into(),
        expires_at: None,
        max_locations: 1,
        max_pos_instances: 1,
        allowed_types_json: "[]".into(),
        signature: "BOOTSTRAP_FREE".into(),
        signed_payload: "{}".into(),
        api_key: String::default(),
        updated_at: String::default(),
    }
}

/// The four consolidated gates (locations, pos, warehouses, staff) must read
/// the same number from the read model as the gate would from
/// `QuotaDimension::X.limit_for(tier)` - for every tier. This is the safety
/// net: consolidation cannot change a gate's quota silently, because the
/// read-model accessor and the gate share the one limit table.
#[test]
fn caps_dto_parity_matrix_every_tier_every_dim() {
    let tiers = [
        SubscriptionTier::Free,
        SubscriptionTier::Plus,
        SubscriptionTier::Pro,
        SubscriptionTier::Premium,
        SubscriptionTier::Enterprise,
    ];
    for tier in tiers {
        let e = Entitlements {
            tier: tier.clone(),
            state: SubscriptionLifecycleState::Active,
            loaded: true,
            addons: Vec::new(),
            is_trial: false,
            trial_ends_at: None,
            usage: UsageCounts::default(),
        };
        assert_eq!(
            e.max_locations(),
            QuotaDimension::Locations.limit_for(&tier),
            "{tier:?}: locations parity"
        );
        assert_eq!(
            e.max_pos_instances(),
            QuotaDimension::PosRegisters.limit_for(&tier),
            "{tier:?}: pos parity"
        );
        assert_eq!(
            e.max_warehouses(),
            QuotaDimension::Warehouses.limit_for(&tier),
            "{tier:?}: warehouses parity"
        );
        assert_eq!(
            e.max_staff_users(),
            QuotaDimension::Staff.limit_for(&tier),
            "{tier:?}: staff parity"
        );
    }
}

/// The fifth gate (`enforce_product_quota`) is intentionally NOT yet routed
/// through `Entitlements`. It still feeds from `tier` directly, so this is a
/// *visible* gap, not a silent one: the product cap is pinned to the published
/// `SubscriptionTier::max_products` contract and to the one limit table, and
/// the read model now exposes `max_products()` for the day its caller is
/// consolidated. The accessor must stay equal to the gate's current source so
/// consolidation is a no-op when it lands.
#[test]
fn products_gate_awaits_read_model_accessor() {
    let tiers = [
        SubscriptionTier::Free,
        SubscriptionTier::Plus,
        SubscriptionTier::Pro,
        SubscriptionTier::Premium,
        SubscriptionTier::Enterprise,
    ];
    for tier in tiers {
        let e = Entitlements {
            tier: tier.clone(),
            state: SubscriptionLifecycleState::Active,
            loaded: true,
            addons: Vec::new(),
            is_trial: false,
            trial_ends_at: None,
            usage: UsageCounts::default(),
        };
        assert_eq!(
            e.max_products(),
            QuotaDimension::Products.limit_for(&tier),
            "{tier:?}: product cap follows the one limit table"
        );
        assert_eq!(
            QuotaDimension::Products.limit_for(&tier),
            tier.max_products(),
            "{tier:?}: product cap matches the published SubscriptionTier contract"
        );
    }
}

/// Fail-closed is driven by the offline grace window (`effective_tier`), not
/// by the lifecycle status string alone. A paid row whose grace has elapsed
/// projects Free caps; a row still within grace (perpetual, or active inside
/// its window) projects its nominal tier. The gates read the read model's
/// `tier`, so this is exactly what they enforce.
#[test]
fn lifecycle_variants_fail_closed_to_free_caps() {
    let free = QuotaDimension::Locations.limit_for(&SubscriptionTier::Free);

    // fail_closed() constructor projects Free across every dimension.
    let fc = Entitlements::fail_closed(UsageCounts::default());
    assert_eq!(fc.tier, SubscriptionTier::Free);
    assert_eq!(fc.max_locations(), free);
    assert_eq!(
        fc.max_pos_instances(),
        QuotaDimension::PosRegisters.limit_for(&SubscriptionTier::Free)
    );
    assert_eq!(
        fc.max_warehouses(),
        QuotaDimension::Warehouses.limit_for(&SubscriptionTier::Free)
    );
    assert_eq!(
        fc.max_staff_users(),
        QuotaDimension::Staff.limit_for(&SubscriptionTier::Free)
    );

    // A canceled paid row is never within grace -> Free caps.
    let canceled = sub_for_state("canceled", SubscriptionTier::Premium);
    let c = Entitlements::from_subscription(&canceled, UsageCounts::default());
    assert_eq!(c.tier, SubscriptionTier::Free, "canceled collapses to Free");
    assert_eq!(c.max_locations(), free);

    // A paid row with an unparseable expiry fails closed -> Free caps.
    let mut bad_exp = sub_for_state("expired", SubscriptionTier::Premium);
    bad_exp.expires_at = Some("not-a-date".into());
    let b = Entitlements::from_subscription(&bad_exp, UsageCounts::default());
    assert_eq!(b.tier, SubscriptionTier::Free, "unparseable expiry -> Free");
    assert_eq!(
        b.max_staff_users(),
        QuotaDimension::Staff.limit_for(&SubscriptionTier::Free)
    );

    // A perpetual (no-expiry) paid row is within grace -> its nominal tier.
    let active = sub_for_state("active", SubscriptionTier::Premium);
    let a = Entitlements::from_subscription(&active, UsageCounts::default());
    assert_eq!(
        a.tier,
        SubscriptionTier::Premium,
        "perpetual paid stays Premium"
    );
    assert_eq!(
        a.max_locations(),
        QuotaDimension::Locations.limit_for(&SubscriptionTier::Premium)
    );
}
