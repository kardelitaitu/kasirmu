//! The audit retention sweep's tier gate, kept out of
//! `setup_daemons` so it is testable (same reason as `sync_origin`:
//! `setup_daemons` is `cfg(not(test))`, so a gate living there is
//! compiled out of every test build). The desktop twin is
//! `audit_retention_tier` in `apps/desktop-tauri/src/setup_daemons.rs`
//! (pinned in 0130e406e); keep the two decisions identical.

/// Resolve the tier the audit retention sweep may purge under, or
/// `None` to skip the tick entirely.
///
/// NOT fail-closed, deliberately inverted from the caps projection:
/// a missing/tampered/unreadable subscription row (`loaded ==
/// false`) projects to Free, and Free's retention window is
/// purge-everything — so handing that projection to the sweep
/// would irreversibly delete the whole audit log because a row
/// was corrupted. Skipping only delays deletion to a later tick.
/// A validly-signed Free row returns `Some(Free)` and purges, as
/// the schedule demands. `debug_upgrade` is false: the dev
/// Free-to-Premium promotion must never change a purge decision.
pub(crate) fn audit_retention_tier(
    store: &kasirmu_core::db::Store,
) -> Option<kasirmu_core::SubscriptionTier> {
    let ent = kasirmu_core::entitlements::build_entitlements(
        store,
        kasirmu_core::availability::UsageCounts::default(),
        false,
    );
    if !ent.loaded { None } else { Some(ent.tier) }
}

#[cfg(test)]
#[path = "audit_retention_tests.rs"]
mod tests;
