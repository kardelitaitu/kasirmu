//! KDS event announcement decisions for the tablet LAN client.
//!
//! `setup_lan.rs` is compiled only for the real app (`#[cfg(not(test))]`), so
//! the decision of whether a received KDS event may be announced to the UI
//! lived where no test could reach it. It now lives here, and the daemon in
//! `setup_lan` reads it (same extraction as `lan_discovery`).
//!
//! The rule mirrors the CRDT, table-lease, table-status, and discovery
//! arms: only a KDS event this store actually applied (or, for the
//! placed/bumped/recalled arms whose per-event refusals are judged inside
//! `kds_ticket`, at least attempted to apply) is announced as
//! `kds:orders-changed`. The KDS arm used to emit unconditionally, so a
//! missing `AppState` — where nothing could be applied at all — and an
//! order-ready the forward-only status machine refused both announced a
//! board change that never landed, forcing a refetch of an unchanged
//! kitchen board.

/// What happened to one received KDS event.
///
/// `apply_placed` / `apply_line_bumped` / `apply_recalled` report no
/// verdict: per-event refusals (impossible wire quantities, a line
/// resident on another ticket, ingest failures) are judged and logged
/// inside `kds_ticket`. So for those arms the strongest verdict available
/// here is that apply was attempted; an event refused in there still
/// announces one board refetch, which reloads DB truth and is wasteful
/// rather than wrong. Tightening that needs a verdict out of
/// `kds_ticket`. The order-ready arm does report its result, so a ready
/// that did not apply announces nothing.
pub(crate) enum KdsEventOutcome {
    /// The event was handed to apply (placed/bumped/recalled), or the
    /// order-ready transition applied.
    Attempted,
    /// The order-ready transition did not apply: the forward-only status
    /// machine refused a late/replayed event, or the write failed.
    ReadyNotApplied,
    /// No `AppState` was available, so nothing could be applied.
    NoAppState,
}

impl KdsEventOutcome {
    /// Classify a placed/bumped/recalled event by whether apply could
    /// be attempted at all.
    pub(crate) fn from_apply_attempt(has_app_state: bool) -> Self {
        if has_app_state {
            KdsEventOutcome::Attempted
        } else {
            KdsEventOutcome::NoAppState
        }
    }

    /// Classify an order-ready event by its apply result: `Ok(true)`
    /// applied, `Ok(false)` is the forward-only machine refusing a
    /// late/replayed event, and `Err` is a real write failure. Only
    /// called with an `AppState` in hand; the no-state case is
    /// [`KdsEventOutcome::NoAppState`].
    pub(crate) fn from_ready_result<E>(result: &Result<bool, E>) -> Self {
        match result {
            Ok(true) => KdsEventOutcome::Attempted,
            Ok(false) | Err(_) => KdsEventOutcome::ReadyNotApplied,
        }
    }

    /// Only an attempted/applied event may be announced to the UI.
    pub(crate) fn should_announce(&self) -> bool {
        matches!(self, KdsEventOutcome::Attempted)
    }
}

#[cfg(test)]
#[path = "lan_kds_tests.rs"]
mod tests;
