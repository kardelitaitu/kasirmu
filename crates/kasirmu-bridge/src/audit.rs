//! Audit command bodies (Wave E / E5) — the tauri-free half of
//! `apps/desktop-tauri/src/commands/audit.rs`.
//!
//! Key functions: the store-scoped audit reads ([`list_audit_log_scoped`](crate::audit::list_audit_log_scoped),
//! [`get_audit_review_status_scoped`](crate::audit::get_audit_review_status_scoped)), the organization-level security trail
//! read ([`list_security_events_scoped`](crate::audit::list_security_events_scoped)), the review-checkpoint write
//! ([`mark_audit_reviewed_scoped`](crate::audit::mark_audit_reviewed_scoped)) and the two CSV exports
//! ([`export_audit_log_scoped`](crate::audit::export_audit_log_scoped), [`export_security_events_scoped`](crate::audit::export_security_events_scoped)).
//!
//! Gate order is a verbatim port of the shell: resolve the scope, enforce the
//! Premium+ audit tier, then `audit:view` / `audit:export` — the domain's own
//! non-scope-aware gate pair, kept as local helpers rather than swapped for a
//! `BridgeCtx` method — and only then read or write.
//!
//! The wire DTOs/args and the pure cursor, review-mark, day-bound,
//! CSV, filter-normalization and value-construction rules live in
//! [`foundation::audit_dto`] and are re-exported here; this module
//! keeps only the gated doors — session/scope resolution, tier and
//! permission gates, lock order, store reads/writes, and the exact
//! `BridgeError` mapping of every foundation refusal — so call sites
//! and wire shapes are unchanged.

use kasirmu_core::availability::UsageCounts;
use kasirmu_core::db::Store;
use kasirmu_core::entitlements::build_entitlements;
use kasirmu_core::permissions;
use kasirmu_core::subscription::SubscriptionTier;

use crate::ctx::BridgeCtx;
use crate::error::BridgeError;

/// Audit wire DTOs/args and the CSV row builder live in
/// [`foundation::audit_dto`]; re-exported here so shell imports and
/// the Specta registry keep naming `kasirmu_bridge::audit::*`.
pub use foundation::audit_dto::{
    AuditEntryDto, AuditExportDto, AuditLogPageDto, AuditReviewStatusDto, ExportAuditLogArgs,
    ExportSecurityEventsArgs, ListAuditLogArgs, ListAuditLogScopedArgs,
    ListSecurityEventsScopedArgs, MarkAuditReviewedArgs, ReviewCheckpointDto, csv_row,
};

use foundation::audit_dto::{
    audit_csv, audit_export_details, audit_tier_denial, build_review_checkpoint, review_cursor,
    security_export_details, system_export_entry, validate_cursor_pair,
};
#[cfg(test)]
use foundation::audit_dto::{default_limit, default_limit_u64};

// ── Store-scoped audit log (AUD-01/AUD-02/AUD-03) ───────────────

/// Fetch audit log entries scoped to the session's store (AUD-01).
///
/// Resolves the store and authenticated user from the session token,
/// enforces `audit:view`, and reads the session store's audit table — so a
/// multi-store deployment cannot disclose another store's events. Filtering
/// and pagination run server-side with a stable `(created_at, id)` cursor
/// (AUD-02/AUD-03).
pub async fn list_audit_log_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: ListAuditLogScopedArgs,
) -> Result<AuditLogPageDto, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    require_audit_tier(ctx).await?;
    require_audit_permission(ctx, &session.user_id, permissions::AUDIT_VIEW).await?;
    validate_cursor_pair(args.before_created_at.as_deref(), args.before_id.as_deref())
        .map_err(BridgeError::from)?;
    let db = lock_store(&conn)?;
    let store = Store::new(&db);
    let (items, total, has_more) = store.list_audit_entries_filtered(
        args.outcome.as_deref(),
        args.query.as_deref(),
        args.before_created_at.as_deref(),
        args.before_id.as_deref(),
        args.limit,
    )?;
    Ok(AuditLogPageDto::from_entries(items, total, has_more))
}

/// Read the ORGANIZATION-level security trail — logins, logouts and staff
/// account changes — from the GLOBAL identity database
/// (todo-global-saas-2.md P1 "audit baseline").
///
/// # Why this reads a different database than its sibling
///
/// `list_audit_log_scoped` reads the session store's file, which is right for
/// sales/stock/product events. Security events cannot live there: identity is
/// a global record in this design (ADR #4 / ADR #7 — the store-scoped files
/// contain no `users` rows), so `staff_login` and the staff-management
/// commands all write the global DB. A store-scoped read would find nothing.
///
/// # Scope isolation, and why this is not a cross-store leak
///
/// The obvious objection — can one store's admin read another store's staff
/// auth trail? — does not bite, because there is no per-store partition of
/// this data to leak across. Every row concerns the global `users` table,
/// which the staff list already exposes in full to any session holding
/// `staff:read`, and a login happens BEFORE a store is even selected, so an
/// auth event carries no store attribution to withhold. This command
/// discloses nothing the same session cannot already read; it makes an
/// existing global dataset queryable, which is the point.
///
/// The gates are the audit surface's own and unchanged: Premium+ tier
/// (`require_audit_tier`, fail-closed on an unreadable subscription row) plus
/// `audit:view` resolved for the caller. A session that cannot open the audit
/// screen cannot open this one either.
///
/// Results are restricted server-side to the security action set, so an
/// ordinary business-audit row never appears here; the restriction is on this
/// surface, not a hiding rule — security rows remain on the general page.
pub async fn list_security_events_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: ListSecurityEventsScopedArgs,
) -> Result<AuditLogPageDto, BridgeError> {
    // resolve_scope (not resolve_session) so this command fails on a session
    // whose store cannot be opened exactly as its sibling does; the store
    // connection itself is not read — only the caller's identity is needed.
    let (session, _store_conn) = ctx.resolve_scope(session_token)?;
    require_audit_tier(ctx).await?;
    require_audit_permission(ctx, &session.user_id, permissions::AUDIT_VIEW).await?;
    validate_cursor_pair(args.before_created_at.as_deref(), args.before_id.as_deref())
        .map_err(BridgeError::from)?;
    let db = ctx.lock_global().await;
    let store = Store::new(&db);
    let (items, total, has_more) = store.list_security_events(
        args.outcome.as_deref(),
        args.query.as_deref(),
        args.before_created_at.as_deref(),
        args.before_id.as_deref(),
        args.limit,
    )?;
    Ok(AuditLogPageDto::from_entries(items, total, has_more))
}

/// Lock the session store's connection, mapping a poisoned lock to the
/// one Internal message every audit door reports. A poisoned lock means a
/// previous holder panicked mid-write; faulting is the only honest answer
/// — proceeding on a possibly torn connection is not.
fn lock_store(
    conn: &std::sync::Mutex<rusqlite::Connection>,
) -> Result<std::sync::MutexGuard<'_, rusqlite::Connection>, BridgeError> {
    conn.lock()
        .map_err(|e| BridgeError::Internal(format!("store db lock: {e}")))
}

/// Users and roles are global authentication records (ADR #4 / ADR #7);
/// audit events are read from the store-scoped connection after this check
/// succeeds. Mirror of `require_customer_permission` in customers.rs.
async fn require_audit_permission(
    ctx: &BridgeCtx<'_>,
    user_id: &str,
    permission: &str,
) -> Result<(), BridgeError> {
    let db = ctx.lock_global().await;
    let store = Store::new(&db);
    ctx.require_permission_for_user(&store, user_id, permission)
}

/// Tier gate for every tenant-facing audit-log read surface (AUD-01/04/09,
/// todo-global-saas-2.md P1 "audit baseline").
///
/// The adopted decision (todo-global-saas-1.md "Decisions to preserve",
/// published on the pricing page): **Audit Log is Premium+** — which
/// subsumes the Free rule "no tenant-facing audit logs and no audit-log
/// retention entitlement": Free/Plus/Pro sessions get
/// [`BridgeError::PermissionDenied`](crate::error::BridgeError::PermissionDenied) before any audit row is read, reviewed,
/// or exported, no matter which roles they hold.
///
/// Reads the SAME fail-closed entitlement read model the caps command
/// projects from: a missing/tampered/unreadable subscription row projects
/// Free here too (lock the gate rather than error open — §B), and the
/// desktop dev Free→Premium upgrade applies in debug builds so dev
/// machines keep exercising the screen. Premium+ passes; the paid-tier
/// retention schedule (Plus 90d / Pro 180d) governs only the SWEEP, not
/// the read gate.
/// ## Why this is `async` and awaits the lock
///
/// It was a plain `fn` doing `state.db.blocking_lock()`. `state.db` is a
/// `tokio::sync::Mutex`, and in tokio 1.49 `blocking_lock` is
/// `future::block_on(self.lock())`, whose first act is
/// `context::try_enter_blocking_region().expect("Cannot block the current
/// thread from within a runtime...")`. There is NO uncontended fast path:
/// the check fails whenever the thread is driving async tasks — which is
/// every thread that polls a Tauri command. So each call site was a
/// guaranteed panic on first use, on a surface that had no Rust-layer test
/// and a dev-mock that answers the invoke in JavaScript, so E2E never
/// reached it either.
///
/// Keep it `async`. Reintroducing `blocking_lock()` to "avoid an await in a
/// hot path" reintroduces the panic.
async fn require_audit_tier(ctx: &BridgeCtx<'_>) -> Result<(), BridgeError> {
    let db = ctx.lock_global().await;
    let store = Store::new(&db);
    let ent = build_entitlements(&store, UsageCounts::default(), true);
    drop(db);
    match ent.tier {
        SubscriptionTier::Premium | SubscriptionTier::Enterprise => Ok(()),
        other => Err(BridgeError::PermissionDenied(audit_tier_denial(
            other.name(),
        ))),
    }
}

// ── Review checkpoints (AUD-04) ───────────────────────────────────

/// Fetch the session store's latest review checkpoint + unreviewed count
/// (AUD-04). Resolves the store from the session token and enforces
/// `audit:view` plus the Premium+ audit tier.
pub async fn get_audit_review_status_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
) -> Result<AuditReviewStatusDto, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    require_audit_tier(ctx).await?;
    require_audit_permission(ctx, &session.user_id, permissions::AUDIT_VIEW).await?;
    let db = lock_store(&conn)?;
    let store = Store::new(&db);
    let checkpoint = store.latest_review_checkpoint()?;
    let (after_created_at, after_id) = review_cursor(checkpoint.as_ref());
    let unreviewed_count = store.count_audit_entries_after_cursor(after_created_at, after_id)?;
    Ok(AuditReviewStatusDto::new(checkpoint, unreviewed_count))
}

/// Persist a server-side review checkpoint for the session's store (AUD-04).
///
/// Writes the checkpoint row and an `audit.review` audit event in one
/// transaction, so the review action is durable, shared across managers,
/// and itself auditable. Enforces `audit:view` plus the Premium+ tier.
pub async fn mark_audit_reviewed_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: MarkAuditReviewedArgs,
) -> Result<ReviewCheckpointDto, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    require_audit_tier(ctx).await?;
    require_audit_permission(ctx, &session.user_id, permissions::AUDIT_VIEW).await?;
    // Build (and refuse a garbage mark) before taking the store lock,
    // exactly as the normalize step always ran ahead of it.
    let cp = build_review_checkpoint(&args, &session.store_id, &session.user_id)
        .map_err(BridgeError::from)?;
    let db = lock_store(&conn)?;
    let store = Store::new(&db);
    store.save_review_checkpoint(&cp)?;
    Ok(ReviewCheckpointDto::from(cp))
}

// ── Export (AUD-09) ──────────────────────────────────────────────────

/// Export the session store's audit log to CSV (AUD-09).
///
/// Resolves the store and authenticated user from the session token,
/// enforces `audit:export`, and reads the full matching set (bounded by
/// `MAX_AUDIT_EXPORT_ROWS`) from the store DB. Records an `audit.export`
/// event capturing the filter scope, requesting user, and row count so the
/// handoff itself is auditable.
pub async fn export_audit_log_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: ExportAuditLogArgs,
) -> Result<AuditExportDto, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    require_audit_tier(ctx).await?;
    require_audit_permission(ctx, &session.user_id, permissions::AUDIT_EXPORT).await?;
    // Read + export-event write happen on the SAME store connection (matching
    // every other scoped audit mutation, e.g. mark_audit_reviewed_scoped), so
    // the export action is visible in the store-scoped audit log. The guard
    // never crosses an await, keeping the command future Send.
    let db = lock_store(&conn)?;
    let store = Store::new(&db);
    let entries =
        store.list_audit_entries_export(args.outcome.as_deref(), args.query.as_deref())?;
    let csv = audit_csv(&entries);

    // The export action itself becomes an audit event (AUD-09 handoff
    // scope), persisted to the store DB so it appears in the same audit
    // log being exported.
    let details = audit_export_details(&args.outcome, &args.query, entries.len());
    store.log_audit(&system_export_entry(session.user_id.clone(), details))?;

    Ok(AuditExportDto::new(csv, entries.len(), session.user_id))
}

// ── Security-event export (owner ruling D61-7 / D84) ────────────────

/// Test-seam wrapper over [`foundation::audit_dto::normalize_day_bound`],
/// kept at this path so the refusal's exact `BridgeError::Invalid`
/// wire arm stays pinned beside the doors; production reaches the rule
/// through `normalize_security_export_filters`.
#[cfg(test)]
fn normalize_day_bound(day: &str, end_of_day: bool) -> Result<String, BridgeError> {
    foundation::audit_dto::normalize_day_bound(day, end_of_day).map_err(BridgeError::from)
}

/// Test-seam wrapper over
/// [`foundation::audit_dto::normalize_parsed_day_bound`], kept at this
/// path so the successor-refusal seam stays pinned beside the doors;
/// production doors reach it through `normalize_day_bound`.
#[cfg(test)]
fn normalize_parsed_day_bound(
    day: &str,
    parsed: chrono::NaiveDate,
    end_of_day: bool,
) -> Result<String, BridgeError> {
    foundation::audit_dto::normalize_parsed_day_bound(day, parsed, end_of_day)
        .map_err(BridgeError::from)
}

/// Export the ORGANIZATION-level security trail to CSV (owner ruling
/// D61-7, D84): the AUD-09 export narrowed to the SECURITY_ACTIONS
/// allowlist, with an exact-actor filter and a day-range filter.
///
/// Reads the GLOBAL identity database — the same one
/// [`list_security_events_scoped`] reads — because security events
/// cannot live in store-scoped files (identity is global; logins happen
/// before a store is chosen). Gate order per D84: tier (Premium+)
/// FIRST, then `audit:export` (Owner/Manager/Admin; Auditor has no
/// export permission).
///
/// The handoff itself is auditable: a `system.export` row lands in the
/// session store's audit log exactly as AUD-09's does, so the general
/// audit page records who exported what. It is deliberately NOT in
/// SECURITY_ACTIONS, so it never re-enters this export.
pub async fn export_security_events_scoped(
    ctx: &BridgeCtx<'_>,
    session_token: &str,
    args: ExportSecurityEventsArgs,
) -> Result<AuditExportDto, BridgeError> {
    let (session, conn) = ctx.resolve_scope(session_token)?;
    require_audit_tier(ctx).await?;
    require_audit_permission(ctx, &session.user_id, permissions::AUDIT_EXPORT).await?;

    // D84 rulings 2+3 (exact actor, fixed-width day bounds) normalize
    // in foundation; the refusal keeps the `BridgeError::Invalid` arm.
    let filters = foundation::audit_dto::normalize_security_export_filters(&args)?;

    // Read the GLOBAL identity DB (see list_security_events_scoped's doc):
    // a store-scoped read would find no security rows at all.
    let entries = {
        let db = ctx.lock_global().await;
        Store::new(&db).list_audit_entries_export_filtered(
            Some(kasirmu_core::db::audit_security::SECURITY_ACTIONS),
            filters.actor.as_deref(),
            filters.created_after,
            filters.created_before,
            None,
            None,
        )?
    };
    let csv = audit_csv(&entries);

    // AUD-09-style self-audit row, written to the session store's audit
    // log so the general audit page records the handoff.
    let details =
        security_export_details(&args.actor, &args.date_from, &args.date_to, entries.len());
    {
        let db = lock_store(&conn)?;
        Store::new(&db).log_audit(&system_export_entry(session.user_id.clone(), details))?;
    }

    Ok(AuditExportDto::new(csv, entries.len(), session.user_id))
}

#[cfg(test)]
#[path = "audit_tests.rs"]
mod audit_tests;

#[cfg(test)]
#[path = "audit_security_events_tests.rs"]
mod audit_security_events_tests;
