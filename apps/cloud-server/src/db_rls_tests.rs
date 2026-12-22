//! Unit tests for the tenant-isolation (RLS) posture decision.
//!
//! Pure posture decisions run without PostgreSQL; the catalog query's facts and
//! live role/policy checks are covered by the separately gated integration test.

use super::*;

/// Expected protected-table count, pinned to the generator list below.
const EXPECTED_TOTAL: u32 = EXPECTED_RLS_TABLES.len() as u32;

fn facts(role: &str, is_superuser: bool, forced: u32, total: u32) -> RlsFacts {
    let expected_count = EXPECTED_RLS_TABLES.len() as u32;
    let expected_tables_present = if total == expected_count {
        total
    } else {
        total.min(expected_count)
    };
    RlsFacts {
        role: role.to_string(),
        is_superuser,
        can_bypass_rls: false,
        forced_tables: forced,
        protected_tables: total,
        expected_tables_present,
        tenant_scoped_policy_tables: expected_tables_present,
        rls_enabled_tables: expected_tables_present,
        granted_tables: expected_tables_present,
    }
}

/// A superuser bypasses row-level security even where FORCE is set, so a
/// fully-FORCEd schema still reads as bypassed.
/// This test pins the expected-table list against the schema generator so both
/// the runtime posture check and its fixtures stay aligned when coverage changes.
/// It compares the SET of names, not just the count: a same-count rename or
/// replacement would otherwise pass while the runtime query protected a
/// different set of tables than the generator.
#[test]
fn rls_table_reference_count_is_pinned_against_the_generator_list() {
    const GENERATOR: &str = include_str!("../../../scripts/db/generate-pg-migration.py");

    let start = GENERATOR
        .find("RLS_TABLES = [")
        .expect("the generator must keep its curated RLS_TABLES list");
    let rest = &GENERATOR[start..];
    let end = rest.find(']').expect("RLS_TABLES must be closed");
    let body = &rest[..end];

    // One quoted name per line; the list is curated and hand-formatted, so this
    // reads what a reader sees rather than trying to parse Python.
    let listed: Vec<&str> = body
        .lines()
        .filter_map(|line| line.trim().strip_prefix('"'))
        .filter_map(|rest| rest.split('"').next())
        .collect();

    assert!(
        listed.len() >= 20,
        "expected the curated RLS_TABLES to hold the tenant tables; parsed {} — if the \
         generator reformatted the list, fix THIS parse rather than the list",
        listed.len()
    );

    let generated: std::collections::BTreeSet<&str> = listed.iter().copied().collect();
    let runtime: std::collections::BTreeSet<&str> = EXPECTED_RLS_TABLES.iter().copied().collect();

    // PINNED. Adding or removing a table from the protected set is a security
    // decision, so it must be deliberate; the diff names exactly which table
    // moved rather than a silently different number.
    let missing: Vec<&&str> = runtime.difference(&generated).collect();
    let unexpected: Vec<&&str> = generated.difference(&runtime).collect();
    assert!(
        missing.is_empty() && unexpected.is_empty(),
        "runtime EXPECTED_RLS_TABLES and the generator's RLS_TABLES diverged: \
         runtime-only={missing:?} generator-only={unexpected:?}"
    );
    assert_eq!(listed.len(), EXPECTED_RLS_TABLES.len());
    assert_eq!(listed.len(), EXPECTED_TOTAL as usize);
}

#[test]
fn superuser_is_reported_as_bypassed_even_when_every_table_is_forced() {
    let posture = RlsPosture::from_facts(&facts("postgres", true, EXPECTED_TOTAL, EXPECTED_TOTAL));
    assert_eq!(
        posture,
        RlsPosture::BypassedBySuperuser {
            tables: EXPECTED_TOTAL
        }
    );
    assert!(!posture.is_enforced());
    assert_eq!(posture.as_str(), "bypassed_by_superuser");

    let message = posture.message("postgres");
    assert!(
        message.contains("postgres"),
        "the message must name the role: {message}"
    );
    assert!(
        message.contains("superuser"),
        "the message must say why: {message}"
    );
}

/// A cutover that FORCEs RLS but does not GRANT a protected table to the
/// application role fails closed at request time (permission denied), not
/// silently. Counting reachable tables keeps the boot verdict honest: the
/// schema is policy-complete yet unusable, so it must not read `enforced`.
#[test]
fn missing_table_grant_is_reported_as_incomplete_not_enforced() {
    let mut facts = facts("oz_app", false, EXPECTED_TOTAL, EXPECTED_TOTAL);
    facts.granted_tables = EXPECTED_TOTAL - 1;

    let posture = RlsPosture::from_facts(&facts);
    assert_eq!(
        posture,
        RlsPosture::IncompletePolicySet {
            present: EXPECTED_TOTAL,
            actual: EXPECTED_TOTAL,
            expected: EXPECTED_TOTAL,
        },
        "one unreachable table must downgrade the verdict"
    );
    assert!(!posture.is_enforced());
    assert_eq!(posture.as_str(), "incomplete_policy_set");
    assert!(
        posture.message("oz_app").contains("grants"),
        "the message must point at the grant gap: {}",
        posture.message("oz_app")
    );
}

#[test]
fn owner_without_force_is_reported_as_bypassed() {
    let posture = RlsPosture::from_facts(&facts("kasirmu", false, 0, EXPECTED_TOTAL));
    assert_eq!(
        posture,
        RlsPosture::BypassedByOwnerRole {
            total: EXPECTED_TOTAL
        }
    );
    assert!(!posture.is_enforced());
    assert_eq!(posture.as_str(), "bypassed_by_owner_role");

    let message = posture.message("kasirmu");
    assert!(message.contains("kasirmu"), "{message}");
    assert!(
        message.contains("FORCE ROW LEVEL SECURITY"),
        "the message must name the missing mechanism: {message}"
    );
    assert!(
        message.contains(&EXPECTED_TOTAL.to_string()),
        "the message must carry the count: {message}"
    );
}

/// A half-finished cutover: some tables forced, some not.
#[test]
fn partially_forced_is_reported_with_both_counts() {
    let posture = RlsPosture::from_facts(&facts("kasirmu", false, 12, EXPECTED_TOTAL));
    assert_eq!(
        posture,
        RlsPosture::PartiallyEnforced {
            forced: 12,
            total: EXPECTED_TOTAL
        }
    );
    assert!(!posture.is_enforced());
    assert_eq!(posture.as_str(), "partially_enforced");

    let message = posture.message("kasirmu");
    assert!(message.contains("12"), "{message}");
    assert!(message.contains(&EXPECTED_TOTAL.to_string()), "{message}");
    assert!(
        message.contains(&EXPECTED_TOTAL.saturating_sub(12).to_string()),
        "the message must state the remaining count: {message}"
    );
}

#[test]
fn bypassrls_attribute_is_rejected_even_when_every_expected_table_is_forced() {
    let mut posture_facts = facts("oz_app", false, EXPECTED_TOTAL, EXPECTED_TOTAL);
    posture_facts.can_bypass_rls = true;
    let posture = RlsPosture::from_facts(&posture_facts);
    assert_eq!(
        posture,
        RlsPosture::BypassedByRoleAttribute {
            tables: EXPECTED_TOTAL
        }
    );
    assert!(!posture.is_enforced());
    assert!(posture.message("oz_app").contains("BYPASSRLS"));
}

#[test]
fn missing_policy_or_disabled_rls_is_not_reported_as_enforced() {
    let mut missing_policy = facts("oz_app", false, EXPECTED_TOTAL - 1, EXPECTED_TOTAL - 1);
    missing_policy.expected_tables_present = EXPECTED_TOTAL - 1;
    missing_policy.tenant_scoped_policy_tables = EXPECTED_TOTAL - 1;
    assert!(matches!(
        RlsPosture::from_facts(&missing_policy),
        RlsPosture::IncompletePolicySet { present, actual, expected }
            if present == EXPECTED_TOTAL - 1 && actual == EXPECTED_TOTAL - 1 && expected == EXPECTED_TOTAL
    ));

    let mut altered_policy = facts("oz_app", false, EXPECTED_TOTAL, EXPECTED_TOTAL);
    altered_policy.tenant_scoped_policy_tables = EXPECTED_TOTAL - 1;
    assert!(matches!(
        RlsPosture::from_facts(&altered_policy),
        RlsPosture::IncompletePolicySet { .. }
    ));

    let mut disabled_rls = facts("oz_app", false, EXPECTED_TOTAL - 1, EXPECTED_TOTAL);
    disabled_rls.rls_enabled_tables = EXPECTED_TOTAL - 1;
    assert!(matches!(
        RlsPosture::from_facts(&disabled_rls),
        RlsPosture::IncompletePolicySet { .. }
    ));
}

/// The post-cutover shape: a non-superuser role with every table FORCEd.
#[test]
fn fully_forced_non_superuser_is_enforced() {
    let enforced_facts = facts("oz_app", false, EXPECTED_TOTAL, EXPECTED_TOTAL);
    let posture = RlsPosture::from_facts(&enforced_facts);
    assert_eq!(
        posture,
        RlsPosture::Enforced {
            tables: EXPECTED_TOTAL
        }
    );
    assert!(posture.is_enforced());
    assert_eq!(posture.as_str(), "enforced");

    let message = posture.message("oz_app");
    assert!(message.contains("oz_app"), "{message}");
    assert!(message.contains("ENFORCED"), "{message}");
}

/// No named policies yields its own missing-schema verdict. Production boot
/// still rejects this because it is not evidence of tenant isolation.
#[test]
fn no_protected_tables_is_its_own_verdict() {
    let posture = RlsPosture::from_facts(&facts("kasirmu", false, 0, 0));
    assert_eq!(posture, RlsPosture::NoProtectedTables);
    assert!(!posture.is_enforced());
    assert_eq!(posture.as_str(), "no_protected_tables");
}

/// A superuser on a database with no protected tables: "nothing to enforce"
/// describes the schema, so it wins — there is no bypass to report.
#[test]
fn no_protected_tables_outranks_the_superuser_verdict() {
    assert_eq!(
        RlsPosture::from_facts(&facts("postgres", true, 0, 0)),
        RlsPosture::NoProtectedTables
    );
}

/// 'is_enforced' is the only verdict the boot path treats as good news.
#[test]
fn is_enforced_is_true_for_exactly_one_verdict() {
    let all = [
        RlsPosture::NoProtectedTables,
        RlsPosture::Enforced {
            tables: EXPECTED_TOTAL,
        },
        RlsPosture::BypassedBySuperuser {
            tables: EXPECTED_TOTAL,
        },
        RlsPosture::BypassedByRoleAttribute {
            tables: EXPECTED_TOTAL,
        },
        RlsPosture::IncompletePolicySet {
            present: EXPECTED_TOTAL - 1,
            actual: EXPECTED_TOTAL,
            expected: EXPECTED_TOTAL,
        },
        RlsPosture::BypassedByOwnerRole {
            total: EXPECTED_TOTAL,
        },
        RlsPosture::PartiallyEnforced {
            forced: 1,
            total: EXPECTED_TOTAL,
        },
    ];
    let enforced: Vec<&'static str> = all
        .iter()
        .filter(|p| p.is_enforced())
        .map(|p| p.as_str())
        .collect();
    assert_eq!(enforced, vec!["enforced"]);
}

/// The verdict ids are a published surface (/health), so they are pinned.
#[test]
fn verdict_ids_are_stable() {
    assert_eq!(
        RlsPosture::NoProtectedTables.as_str(),
        "no_protected_tables"
    );
    assert_eq!(RlsPosture::Enforced { tables: 1 }.as_str(), "enforced");
    assert_eq!(
        RlsPosture::BypassedByRoleAttribute { tables: 1 }.as_str(),
        "bypassed_by_role_attribute"
    );
    assert_eq!(
        RlsPosture::IncompletePolicySet {
            present: 0,
            actual: 0,
            expected: 1
        }
        .as_str(),
        "incomplete_policy_set"
    );
    assert_eq!(
        RlsPosture::BypassedBySuperuser { tables: 1 }.as_str(),
        "bypassed_by_superuser"
    );
    assert_eq!(
        RlsPosture::BypassedByOwnerRole { total: 1 }.as_str(),
        "bypassed_by_owner_role"
    );
    assert_eq!(
        RlsPosture::PartiallyEnforced {
            forced: 1,
            total: 2
        }
        .as_str(),
        "partially_enforced"
    );
}

/// Forced > total cannot happen against a real catalog, but the decision must
/// not read it as "partially enforced" if it ever does.
#[test]
fn forced_above_total_still_reads_as_enforced() {
    assert_eq!(
        RlsPosture::from_facts(&facts("oz_app", false, 40, EXPECTED_TOTAL)),
        RlsPosture::Enforced {
            tables: EXPECTED_TOTAL
        }
    );
}

/// The catalog query must reject a protected table that carries more than the
/// one expected policy: PostgreSQL ORs permissive policies together, so a second
/// `USING (true)` policy would widen access even with `tenant_isolation` intact.
/// It must also pin policy permissiveness and role applicability. Pinned as SQL
/// text because the query's effect needs a live server; the matching integration
/// acceptance is in `db_tests.rs`.
#[test]
fn catalog_query_rejects_extra_or_role_scoped_policies() {
    assert!(
        RLS_FACTS_SQL.contains("p.permissive = 'PERMISSIVE'"),
        "the query must only count permissive policies"
    );
    assert!(
        RLS_FACTS_SQL.contains("p.roles = ARRAY['public']::name[]"),
        "the query must pin the policy's role applicability"
    );
    assert!(
        RLS_FACTS_SQL.contains("pg_policies extra"),
        "the query must require exactly one policy per protected table"
    );
}
