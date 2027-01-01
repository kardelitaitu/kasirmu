//! Per-request LAN tier gate (ADR-88 D10).
//!
//! The commercial default D10 records: LAN read on every paid plan,
//! LAN write (grantable-write operations) on Pro and above, and the
//! free plan cannot use LAN mode at all. Enforcement is per request,
//! not only at enable/save time, so a downgrade takes effect without
//! a restart: below Pro, grantable writes refuse `403` naming the
//! tier remedy while reads continue; on lapse to free (or an
//! unreadable entitlement, which the provider must report as
//! [`LanTierAccess::NoAccess`](crate::lan_tier::LanTierAccess::NoAccess)) every LAN request refuses.
//!
//! The crate knows nothing about subscription rows: the embedder
//! supplies a [`LanTierProvider`](crate::lan_tier::LanTierProvider) consulted on EVERY request (no
//! cache here, so no invalidation to forget). The desktop provider
//! reads the verified entitlement payload from the global DB; tests
//! flip a shared value to prove downgrade-without-restart.
//!
//! This middleware runs INSIDE authentication (layered before the
//! auth layer, so auth stays outermost): an unauthenticated LAN peer
//! still gets the keys-only `401` and learns nothing about the
//! shop's plan. Operations subtracted from the LAN surface fall
//! through to the router's `404`, exactly as in the scope gate — a
//! tier refusal must not confirm a subtracted route exists.

use std::sync::Arc;

use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::mount::MountSurface;
use crate::read_tiers::{WRITE_KEY_MAP, WriteClass, path_matches};

/// What the current entitlement allows on the LAN surface
/// (ADR-88 D10), resolved fresh per request by the provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LanTierAccess {
    /// Free, lapsed, or unreadable entitlement: LAN mode refuses
    /// every request. Fail-closed is the provider's duty — an
    /// unknown state is this variant, never a grant.
    NoAccess,
    /// A paid plan below Pro (Plus): reads continue, grantable
    /// writes refuse naming the Pro remedy.
    Read,
    /// Pro and above: reads and grantable writes (scope still
    /// decides per key; tier never widens a key's scope).
    ReadWrite,
}

impl LanTierAccess {
    /// Wire spelling for status DTOs (`none` / `read` / `read_write`).
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NoAccess => "none",
            Self::Read => "read",
            Self::ReadWrite => "read_write",
        }
    }
}

/// Embedder-supplied entitlement seam for the LAN mount. Consulted
/// on every request; implementations must fail closed
/// ([`LanTierAccess::NoAccess`]) on any unreadable state and must
/// not block the request path beyond one local entitlement read.
pub trait LanTierProvider: Send + Sync + 'static {
    /// The access the current entitlement grants right now.
    fn lan_tier_access(&self) -> LanTierAccess;
}

/// A provider with a fixed answer, for embedders and tests that
/// resolve entitlement elsewhere. The desktop mount uses a
/// DB-backed provider instead, so downgrades land per request.
#[derive(Debug, Clone, Copy)]
pub struct FixedLanTierProvider(pub LanTierAccess);

impl LanTierProvider for FixedLanTierProvider {
    fn lan_tier_access(&self) -> LanTierAccess {
        self.0
    }
}

/// True when `(method, path)` is a grantable-write operation — the
/// writes D10 reserves for Pro and above. Read-class POSTs (a read
/// wearing a POST) are reads; admin-only and terminal-channel
/// operations are refused by the scope gate / subtraction whatever
/// the tier, so they are not tier writes either.
#[must_use]
pub fn is_grantable_write(method: &str, path: &str) -> bool {
    WRITE_KEY_MAP.iter().any(|entry| {
        entry.method == method
            && entry.class == WriteClass::Grantable
            && path_matches(entry.path, path)
    })
}

fn tier_refused(access: LanTierAccess, write: bool) -> Response {
    // NoAccess names the paid-plan remedy for reads and writes
    // alike; only the Plus write refusal names Pro specifically.
    let message = if write && access == LanTierAccess::Read {
        "LAN writes require the Pro plan or above; reads continue on the current plan — upgrade the plan to write over LAN"
    } else {
        "LAN mode requires a paid plan; the current plan does not include LAN access — upgrade the plan to use LAN mode"
    };
    (
        StatusCode::FORBIDDEN,
        axum::Json(serde_json::json!({
            "error": "lan_tier_required",
            "message": message,
        })),
    )
        .into_response()
}

/// LAN tier middleware (ADR-88 D10). Layer it inside auth on the
/// LAN surface only. A missing provider (`None`) is
/// [`LanTierAccess::NoAccess`] — a network mount must never guess
/// an entitlement, mirroring the empty Host allowlist.
pub async fn lan_tier_middleware(
    State(provider): State<Option<Arc<dyn LanTierProvider>>>,
    req: Request,
    next: Next,
) -> Response {
    // Subtracted from this surface: plain 404 downstream, never a
    // tier refusal confirming the route exists elsewhere (D5).
    if crate::mount::operation_subtracted(
        MountSurface::Lan,
        req.method().as_str(),
        req.uri().path(),
    ) {
        return next.run(req).await;
    }
    let access = provider
        .as_ref()
        .map_or(LanTierAccess::NoAccess, |p| p.lan_tier_access());
    let write = is_grantable_write(req.method().as_str(), req.uri().path());
    match access {
        LanTierAccess::ReadWrite => next.run(req).await,
        LanTierAccess::Read if !write => next.run(req).await,
        LanTierAccess::Read => tier_refused(access, true),
        LanTierAccess::NoAccess => tier_refused(access, write),
    }
}

#[cfg(test)]
#[path = "lan_tier_tests.rs"]
mod tests;
