//! Subscription capability command (C2.2 in-app upgrade triggers).
//!
//! Tablet mirror of the desktop command: exposes the active tenant
//! subscription's quotas and feature flags plus current usage counts so the
//! shared UI can render tier gates (QRIS gate, terminal-limit banner, …).
//!
//! Fail-closed (todo-global-saas-1.md §B): the payload always carries a
//! lifecycle `state`; a missing/tampered/unreadable subscription yields
//! Free entitlements + `unavailable` instead of an IPC error, because the
//! UI's error path renders gates open.
//!
//! # One parameterised body, tablet doors
//!
//! The capability projection, the feature-availability verdict and their
//! helpers live once in `kasirmu_bridge::subscription`, parameterised by
//! `SubscriptionReadPolicy`. This file passes
//! `SubscriptionReadPolicy::TABLET`, which preserves every divergence the
//! tablet copy carried: no dev Free→Premium upgrade in caps or verdict
//! (so the two surfaces cannot contradict each other), zero usage counts
//! on a count fault, and the `advanced_analytics` add-on answering after
//! an explicit signed withhold. Collapsing any of those to the desktop
//! value is a ruling, not a refactor.
//!
//! The doors themselves stay in this shell, exactly as they were:
//!
//! 1. `get_subscription_capabilities` resolves no session and names no
//!    permission — it is on the registration-gate debt ledger
//!    (`registration_gate_debt.generated.rs`), and delegating its body
//!    to the equally ungated bridge read neither gates it nor erases
//!    that debt.
//! 2. `explain_feature_availability_scoped` and both over-quota doors
//!    resolve the session and require `settings:read` through this
//!    shell's own authz path, in that order, before locking `state.db`.
//! 3. The over-quota doors run the synchronous
//!    `load_over_quota_report(&db)` under that lock — no per-location
//!    fan-out, unlike the desktop bridge door — so lock order, report
//!    shape and error mapping are unchanged.

use tauri::{State, command};

use kasirmu_bridge::subscription::{
    SubscriptionReadPolicy, load_capabilities, load_feature_verdict as load_verdict,
    load_over_quota_report,
};
use kasirmu_core::availability::FeatureVerdict;
use kasirmu_core::downgrade::OverQuotaReport;
use kasirmu_core::permissions;

use crate::commands::authz::require_permission_for_session;
use crate::error::AppError;
use crate::state::AppState;

pub use kasirmu_bridge::subscription::SubscriptionCapabilitiesDto;

/// Read the tenant's subscription capabilities and current usage.
///
/// Fail-closed (todo-global-saas-1.md §B): a missing row, a tampered
/// signature, or an unreadable subscription table returns Free-tier
/// capabilities with `state: "unavailable"` instead of an IPC error — the
/// UI's error path renders gates open, so the authoritative fail-closed
/// representation must come from here.
#[command]
#[specta::specta]
pub async fn get_subscription_capabilities(
    state: State<'_, AppState>,
) -> Result<SubscriptionCapabilitiesDto, AppError> {
    let db = state.db.lock().await;
    // Tablet policy: this client's caps apply no dev Free→Premium
    // upgrade, so the verdict beside it must not either.
    let dto = load_capabilities(&db, SubscriptionReadPolicy::TABLET);
    drop(db); // skipcq: RS-E1011 -- not a Copy type; early drop is load-bearing
    dto.map_err(Into::into)
}

/// Adapter over the parameterised bridge verdict under the tablet
/// policy, mapping `BridgeError` to this shell's `AppError` field for
/// field. The mounted test file exercises this exact path.
fn load_feature_verdict(
    db: &rusqlite::Connection,
    user_id: &str,
    feature_key: &str,
    branch: &str,
    workspace: &str,
) -> Result<FeatureVerdict, AppError> {
    load_verdict(
        db,
        user_id,
        feature_key,
        branch,
        workspace,
        SubscriptionReadPolicy::TABLET,
    )
    .map_err(Into::into)
}

/// Explain WHY a feature is (un)available for the session user — the
/// diagnostics surface behind support's "why can't I use X" question
/// (todo-global-saas-3.md, feature-flag observability).
///
/// Gated on `settings:read`: the verdict is a diagnostics read, but it
/// echoes quota numbers and permission keys, so it is not staff-ephemeral
/// data. Reads only the local signed subscription row and the global
/// identity DB — no network round-trip — so it is honest offline, where
/// "why" questions are most often asked.
#[command]
#[specta::specta]
pub async fn explain_feature_availability_scoped(
    session_token: String,
    feature: String,
    state: State<'_, AppState>,
) -> Result<FeatureVerdict, AppError> {
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::SETTINGS_READ).await?;
    let db = state.db.lock().await;
    load_feature_verdict(
        &db,
        &session.user_id,
        &feature,
        &session.store_id,
        &session.type_key,
    )
}

/// Tablet mirror of the desktop over-quota assessment (todo-global-saas-2.md
/// §J remediation): which resources exceed the effective tier's quota.
/// Read-only; gated `settings:read`; fails closed against the effective
/// (gates-enforced) tier exactly like the caps command.
#[command]
#[specta::specta]
pub async fn get_over_quota_report(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<OverQuotaReport, AppError> {
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::SETTINGS_READ).await?;
    let db = state.db.lock().await;
    let (report, _tier) = load_over_quota_report(&db)?;
    Ok(report)
}

/// The `_scoped` twin of [`get_over_quota_report`] (todo-global-saas-3.md
/// L142 recorded the surface as lacking one and failing
/// `verify-scoped-coverage.sh`). Same report, same `settings:read` gate,
/// and the scope is the authenticated session: an unknown `session_token`
/// fails closed via `resolve_session`. The dimensions the report assesses
/// are tenant ceilings (locations, registers, warehouses, staff, products)
/// rather than per-store ones — the reasoning that keeps the topology
/// commands in the scoped-coverage allowlist's category 2 — so there is
/// deliberately no store connection to resolve here, exactly like
/// `list_permission_keys_scoped` scopes the session without a store.
#[command]
#[specta::specta]
pub async fn get_over_quota_report_scoped(
    session_token: String,
    state: State<'_, AppState>,
) -> Result<OverQuotaReport, AppError> {
    let session = state.resolve_session(&session_token)?;
    require_permission_for_session(&state, &session, permissions::SETTINGS_READ).await?;
    let db = state.db.lock().await;
    let (report, _tier) = load_over_quota_report(&db)?;
    Ok(report)
}

// The synchronous body of both tablet over-quota commands is the bridge's
// `kasirmu_bridge::subscription::load_over_quota_report`, imported above rather
// than re-implemented here (§1b.9): the two bodies were statement-identical
// apart from the error type, and `From<BridgeError> for AppError` maps
// `Core { sub_kind, message }` field-for-field, so the error shape is
// unchanged. The desktop twin of this helper carries the same rationale.

// ── Tests ──────────────────────────────────────────────────────────────

#[cfg(test)]
#[path = "subscription_tests.rs"]
mod tests;
