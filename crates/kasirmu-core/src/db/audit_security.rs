//! Basic security events — the auth-path half of the audit baseline
//! (todo-global-saas-2.md P1 "audit baseline and retention schedule").
//!
//! `db/audit.rs` owns the append-only `audit_log` store and the tier
//! retention sweep. This file owns the one event class that schedule was
//! adopted to protect and that nothing was emitting: authentication
//! outcomes. `Store::record_security_event` writes through the SAME
//! `log_audit` INSERT path, so the immutability triggers from
//! 20260813_init.sql apply unchanged and no trigger carve-out is needed —
//! the 20260920 exemption exists only for DELETE.
//!
//! Key type: [`SecurityEvent`](crate::db::audit_security::SecurityEvent). Key constants: `SECURITY_ACTION_*`,
//! `SECURITY_REASON_*`, `SYSTEM_ACTOR`.
//!
//! Invariants:
//! - A credential never reaches this table. The recorder accepts no PIN or
//!   hash at all, and `log_audit` redacts the AUD-06 key list as a second
//!   line of defence.
//! - The action strings are the ones `ui/src/features/audit/auditCatalog.ts`
//!   already maps to Fluent labels (`login`, `login.failed`); `logout` has
//!   no label yet and renders through the catalog's fallback.
//! - Free records nothing, because Free has no retention entitlement — the
//!   sweep would purge the rows on the next tick anyway.

use crate::AuditEntry;
use crate::error::CoreError;

use super::Store;

pub use foundation::audit_security::*;

impl Store<'_> {
    /// Persist one basic security event, honouring the tier rule the adopted
    /// schedule states: **Free keeps no tenant-facing audit records, paid
    /// tiers keep them**.
    ///
    /// Returns whether a row was written (`false` = skipped by the tier
    /// gate). Never returns an error for a skipped event, so a caller cannot
    /// mistake "not recorded" for "recording is broken".
    ///
    /// The gate is expressed through
    /// [`SubscriptionTier::audit_retention_days`](crate::subscription::SubscriptionTier::audit_retention_days)
    /// rather than a second tier match: no retention entitlement means the
    /// sweep would purge the row on its next tick anyway, so writing it would
    /// be pointless as well as against the rule.
    ///
    /// # Fail-open on an unreadable subscription row
    ///
    /// This is the deliberate OPPOSITE of the retention sweep's fail-closed
    /// rule, and the asymmetry is the point. `build_entitlements` projects
    /// Free when the row is missing, tampered or unreadable — honouring that
    /// projection here would mean an attacker who corrupts one row turns off
    /// the security audit trail and then acts un-audited. The sweep skips on
    /// the same input because a purge is irreversible; a stray audit row costs
    /// nothing, while a missing security event costs the evidence. So the
    /// skip requires a CONFIRMED Free row (`loaded == true`), never the
    /// fail-closed guess of one.
    ///
    /// `debug_upgrade` is the caller's per-client policy, passed through
    /// unchanged: desktop's dev Free→Premium promotion records in a debug
    /// build and stays out of a release one (`apply_debug_upgrade` is
    /// `cfg!(debug_assertions)`-gated), and tablet passes `false` so it never
    /// mirrors the desktop divergence.
    ///
    /// Written through [`Store::log_audit`], which JOINS a transaction already
    /// open on this connection and OWNS one otherwise, so an in-transaction
    /// caller gets the row inside its own transaction and loses it if that
    /// transaction rolls back — deliberate, and explained in full on that
    /// method. AUD-06 redaction and the append-only triggers apply either way.
    /// A caller that must not let an audit failure break authentication should
    /// log the `Err` and continue — both clients do.
    pub fn record_security_event(
        &self,
        event: &SecurityEvent,
        debug_upgrade: bool,
    ) -> Result<bool, CoreError> {
        let ent = crate::entitlements::build_entitlements(
            self,
            crate::availability::UsageCounts::default(),
            debug_upgrade,
        );
        if ent.loaded && ent.tier.audit_retention_days().is_none() {
            return Ok(false);
        }

        let entry = AuditEntry::new(
            event.user_id.clone(),
            event.action,
            Some(
                if event.action.starts_with("lan.peer.") {
                    "lan_peer"
                } else {
                    "user"
                }
                .to_string(),
            ),
            Some(event.target_ref().to_string()),
            Some(event.details_json()),
            event.outcome,
        );
        self.log_audit(&entry)?;
        Ok(true)
    }

    /// Read the security-event slice of the audit trail.
    ///
    /// Identical page contract to [`Store::list_audit_entries_filtered`]:
    /// pages clamped to `[1, 200]`, a `(created_at, id)` keyset cursor, and a
    /// total counted before the cursor — but restricted to [`SECURITY_ACTIONS`],
    /// so an ordinary business-audit row can never appear here and a security
    /// row cannot be hidden by a business-events view. Both share one SQL
    /// builder, so the LIKE-escaping and cursor semantics cannot drift.
    ///
    /// This reads WHICHEVER database the caller opened, and that is the point.
    /// Identity is a global record in this design (ADR #4 / ADR #7: the
    /// store-scoped files contain no `users` rows), so the whole auth trail
    /// lives in the global DB while the ordinary audit screen reads a per-store
    /// file. A caller that wants both opens both connections — which is what
    /// the `_scoped` commands do.
    pub fn list_security_events(
        &self,
        outcome: Option<&str>,
        query: Option<&str>,
        before_created_at: Option<&str>,
        before_id: Option<&str>,
        limit: u64,
    ) -> Result<(Vec<AuditEntry>, u64, bool), CoreError> {
        self.list_audit_entries_page(
            outcome,
            query,
            before_created_at,
            before_id,
            limit,
            Some(SECURITY_ACTIONS),
        )
    }
}

#[cfg(test)]
#[path = "audit_security_tests.rs"]
mod tests;
