//! The audit retention sweep's tier gate, kept out of
//! `setup_daemons` so it is testable in isolation. The desktop twin is
//! `audit_retention_tier` in `apps/desktop-tauri/src/setup_daemons.rs`
//! (pinned in 0130e406e); keep the two decisions identical -- the
//! lifecycle-coherence check below still needs mirroring there.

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
///
/// `loaded` alone is not enough: `tier` is the EFFECTIVE tier, and
/// the row's `status` is the server's unsigned lifecycle verdict
/// (ADR-81 D4), which can only narrow it. Every narrowing verdict
/// (paused/canceled/revoked/expired, or a paid row past its grace
/// window) projects to Free, so an effective-Free answer is not
/// evidence the merchant is on the Free schedule -- a temporary
/// pause, an abuse revocation, or a hand-edited status column
/// would otherwise authorise the purge-all sweep. The purge-all
/// tiers (no retention window) therefore require a coherent
/// `Active` state; a windowed paid tier requires a state that
/// grants entitlements (`Active`/`Grace`), which is also what
/// keeps a lapsed paid row -- effective Free under a `Grace`
/// status -- from purging.
pub(crate) fn audit_retention_tier(
    store: &kasirmu_core::db::Store,
) -> Option<kasirmu_core::SubscriptionTier> {
    let ent = kasirmu_core::entitlements::build_entitlements(
        store,
        kasirmu_core::availability::UsageCounts::default(),
        false,
    );
    if !ent.loaded {
        return None;
    }
    let coherent = if ent.tier.audit_retention_days().is_none() {
        ent.state == kasirmu_core::subscription::SubscriptionLifecycleState::Active
    } else {
        ent.state.grants_entitlements()
    };
    coherent.then_some(ent.tier)
}

#[cfg(test)]
#[path = "audit_retention_tests.rs"]
mod tests;
