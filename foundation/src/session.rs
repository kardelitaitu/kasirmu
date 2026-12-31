/*
last audited 31-08-26 by TDD-Agent (round J; COR-5 open question answered, B53 traced through this module)
crate: foundation (moved from kasirmu-core 2026-12-31) | status: SAFE | lint: CLEAN
findings: immutable scope struct, TTL via expires_at sound. COR-5 ANSWERED — the production default is fail-CLOSED: both clients read the setting with .unwrap_or(86400) (desktop state.rs:251, tablet state.rs:145), so a missing or unparseable session.ttl_seconds yields a 24h expiry, not an infinite session. expires_at: None requires an operator to set the TTL to 0 or negative explicitly, which is the documented dev-mode switch, so the type cannot enforce it but no default path reaches it. Note the comment above the desktop read says "0 or missing = no expiry" — missing means 24h; the comment is wrong, the code is not. resolve_session's expiry check is enforced and tested (state_tests.rs::resolve_session_rejects_and_removes_expired_token). B53 traced through here: 10 client log lines wrote raw session tokens; now masked via kasirmu_security::mask::mask_token.
next: none for this module | perf: N/A
*/
//! Session context — immutable scope resolved at login/startup.
//!
//! Moved here from `kasirmu-core` 2026-12-31 (core-ceiling extraction);
//! core re-exports it as `kasirmu_core::session` so call sites are unchanged.
//!
//! ADR #4: Every authenticated session carries a `SessionContext` that
//! binds the user to their resolved scope (store + instance + type).
//!
//! ADR #7 (TTL): Sessions now carry an optional `expires_at` unix timestamp.
//! When set, `resolve_session` rejects expired tokens with
//! `AppError::InvalidSession`. A background daemon purges expired entries
//! every 5 minutes.
//!
//! The frontend never passes `store_id` as a command parameter.
//! Instead, commands receive an opaque `session_token` which the backend
//! maps to this context via an in-memory session store.

use std::time::{SystemTime, UNIX_EPOCH};

use crate::time_verdict::{Boundary, deadline_verdict};

/// Immutable session scope resolved at authentication time.
///
/// Each field encodes one level of the three-tier resolution hierarchy:
///
/// | Level | Field | Resolved From |
/// |---|---|---|
/// | 1 — Store | `store_id` | Device binding or user's primary store |
/// | 2 — Instance | `instance_id` | Device binding or instance resolution |
/// | 3 — Type | `type_key` | Instance's type (always implicit) |
///
/// The frontend never passes `store_id` as a command parameter.
/// Instead, commands receive an opaque `session_token` which the backend
/// maps to this context via an in-memory session store.
///
/// **Multi-terminal model**: Each POS terminal runs its own process with
/// its own `AppState`, but they all share the same `store_id` database.
/// The `(terminal_id, store_id)` pair uniquely identifies a terminal
/// instance within a store — two terminals bound to the same store have
/// different `terminal_id` values but identical `store_id`. All stores
/// within the same workspace instance share the same `instance_id`.
#[derive(Debug, Clone)]
pub struct SessionContext {
    /// Authenticated user ID.
    pub user_id: String,
    /// User's active role ID.
    pub role_id: String,
    /// Terminal/device ID.
    pub terminal_id: String,
    /// Active store ID — determines which database file to open.
    pub store_id: String,
    /// Active workspace instance ID.
    pub instance_id: String,
    /// Workspace type key — determines which vertical shell the session
    /// addresses (`store-pos`, `restaurant-pos`, `kds`, ...). The renderer
    /// decides what to draw from this; the core only reports it.
    pub type_key: String,
    /// Unix timestamp (seconds) after which the session is considered
    /// expired. Set at creation time from the effective
    /// `session.ttl_seconds` TTL, which is always bounded (no setting
    /// value disables expiry). `None` is reachable only from explicit
    /// internal/test construction, never from a TTL setting.
    pub expires_at: Option<i64>,
    /// Unix timestamp (seconds) of when this session was created.
    /// Used for deterministic LRU eviction when the session store is full.
    pub created_at: i64,
    /// Optional Restaurant POS identifier for multi-KDS routing.
    ///
    /// When `Some(id)`, the session is scoped to a specific Restaurant POS
    /// and `resolve_store` opens that POS's database. When `None` (the
    /// default for all current sessions), falls back to `store_id` scoping
    /// — identical to today's behavior.
    ///
    /// Added as part of multi-KDS architecture (plan_multi_kds_one_location).
    pub restaurant_pos_id: Option<String>,
}

impl SessionContext {
    /// Create a new session context (legacy 8-field constructor).
    ///
    /// Sets `restaurant_pos_id` to `None` (default for all current sessions).
    /// For multi-KDS sessions, use [`new_with_restaurant_pos`](crate::session::SessionContext::new_with_restaurant_pos) instead.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        user_id: String,
        role_id: String,
        terminal_id: String,
        store_id: String,
        instance_id: String,
        type_key: String,
        expires_at: Option<i64>,
        created_at: i64,
    ) -> Self {
        Self {
            user_id,
            role_id,
            terminal_id,
            store_id,
            instance_id,
            type_key,
            expires_at,
            created_at,
            restaurant_pos_id: None,
        }
    }

    /// Create a session context scoped to a specific Restaurant POS.
    ///
    /// Used by KDS devices that need to be isolated to a single Restaurant POS.
    /// When `restaurant_pos_id` is `None`, behaves identically to [`new`](crate::session::SessionContext::new).
    #[allow(clippy::too_many_arguments)]
    pub fn new_with_restaurant_pos(
        user_id: String,
        role_id: String,
        terminal_id: String,
        store_id: String,
        instance_id: String,
        type_key: String,
        expires_at: Option<i64>,
        created_at: i64,
        restaurant_pos_id: Option<String>,
    ) -> Self {
        Self {
            user_id,
            role_id,
            terminal_id,
            store_id,
            instance_id,
            type_key,
            expires_at,
            created_at,
            restaurant_pos_id,
        }
    }

    /// Returns `true` if the session has an expiry timestamp and that
    /// timestamp is in the past (relative to the system clock).
    ///
    /// A session with `expires_at: None` is never considered expired.
    pub fn is_expired(&self) -> bool {
        self.expires_at.is_some_and(|ts| {
            // `as_secs()` is u64; `i64::try_from` rather than `as i64` so a
            // clock past 2262 (where u64 seconds exceed i64) fails the
            // comparison as expired-true rather than wrapping negative and
            // reporting a long-dead session as live.
            //
            // A clock that cannot be read is EXPIRED-TRUE, which corrects what
            // stood here. `.unwrap_or_default()` returned `Duration::ZERO`, so
            // `now` became 0 and `0 >= ts` was false for every real expiry
            // timestamp: `is_expired()` answered false for sessions that had
            // long expired. The gate at `apps/*/src/state.rs`
            // (`Some(ctx) if !ctx.is_expired() => return Ok(ctx.clone())`) then
            // handed back an expired context as VALID, so a pre-epoch clock
            // left every expired bearer token usable. The old comment called
            // that covering "the pre-epoch case"; it covered it in the one
            // direction that must never be reached.
            //
            // A session whose expiry cannot be evaluated is not a live session.
            match SystemTime::now().duration_since(UNIX_EPOCH) {
                Ok(d) => match i64::try_from(d.as_secs()) {
                    // Exclusive: at the expiry second already expired.
                    Ok(now) => deadline_verdict(now, ts, Boundary::Exclusive).is_expired(),
                    // Past 2262: expired-true, as before.
                    Err(_) => true,
                },
                Err(e) => {
                    tracing::error!(
                        error = %e,
                        "system clock is before the UNIX epoch; treating the session as expired"
                    );
                    true
                }
            }
        })
    }
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
