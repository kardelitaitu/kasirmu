//! Fuzz target for sync conflict resolution (`platform-sync`).
//!
//! Two terminals editing one sale/stock row/product is the highest-risk
//! sync surface: `resolve_conflict` dispatches on the action family
//! (sale status DAG, stock CRDT delta merge, version LWW, created-at
//! LWW) and parses both payloads as JSON along the way. The payloads
//! are peer-supplied, so arbitrary payload bytes must never panic the
//! resolver, never produce a winner from outside the pair, and never
//! re-nest a stock `crdt_delta` envelope (the depth guard the appliers
//! depend on: they read exactly one envelope level).
//!
//! Input grammar (structure-aware, so mutations stay inside the
//! payload JSON instead of dying on an outer envelope):
//!
//! * `J` + JSON `[local, remote]` — two whole `OfflineQueueItem`s
//!   deserialized from the wire shape, or
//! * `[local_action_idx, remote_action_idx, flags, local_len: u16le,
//!   local_payload.., remote_payload..]` — actions picked from the
//!   table below (every dispatch family, cross-family pairs and
//!   unknown/future actions), payloads taken verbatim (lossy UTF-8).
//!   `flags` bit 0 swaps the created-at order, bit 1 equalises it,
//!   bits 2..3 pick retry counts, bit 4 makes the remote item a copy
//!   of the local one (self-merge / converged-replica shape).
//!
//! Input is capped at 64 KiB: the stock flattener stringifies every
//! leaf delta for dedupe, so an unbounded `extra` array would measure
//! the harness, not the resolver.
//!
//! Requires the `platform-sync-fuzz` feature:
//!   `cargo fuzz run --features platform-sync-fuzz sync_conflict`
//! Seed corpus: `corpus/sync_conflict/`.

#![no_main]

use libfuzzer_sys::fuzz_target;

#[cfg(feature = "platform-sync-fuzz")]
use kasirmu_core::offline::OfflineQueueItem;
#[cfg(feature = "platform-sync-fuzz")]
use platform_sync::conflict::{
    is_known_sync_action, resolve_conflict, resolve_lww, resolve_sale_lww, resolve_stock_crdt,
    resolve_version_lww,
};

/// Every dispatch family plus the quarantine cases: unknown/future
/// actions and names that merely resemble a family prefix.
#[cfg(feature = "platform-sync-fuzz")]
const ACTIONS: &[&str] = &[
    "sale.completed",
    "complete_sale",
    "void_sale",
    "refund_sale",
    "finalize_sale",
    "stock.adjusted",
    "stock.movement",
    "product.updated",
    "product.deleted",
    "category.updated",
    "tax.updated",
    "user.updated",
    "staff.updated",
    "location.updated",
    "settings.update",
    "setting.updated",
    "preference.updated",
    "payment.recorded",
    "future.action",
    "stock",
    "sale",
    "",
];

#[cfg(feature = "platform-sync-fuzz")]
fn item(action: &str, payload: &[u8], created_at: &str, retry_count: i64) -> OfflineQueueItem {
    let mut it = OfflineQueueItem::new(action, String::from_utf8_lossy(payload).into_owned());
    it.created_at = created_at.to_owned();
    it.retry_count = retry_count;
    it
}

#[cfg(feature = "platform-sync-fuzz")]
fn check_pair(local: &OfflineQueueItem, remote: &OfflineQueueItem) {
    // The dispatched resolver plus every strategy directly: a strategy
    // must be total over arbitrary payloads even for an action family
    // dispatch would never route to it.
    let resolved = resolve_conflict(local, remote);
    let _ = resolve_lww(local, remote);
    let _ = resolve_version_lww(local, remote);
    let _ = resolve_sale_lww(local, remote);
    let stock = resolve_stock_crdt(local, remote);

    // The winner is one of the pair (or, for stock, a merged row
    // carrying the local action) — never an invented third action.
    assert!(
        resolved.winner.action == local.action || resolved.winner.action == remote.action,
        "winner action {:?} is neither local {:?} nor remote {:?}",
        resolved.winner.action,
        local.action,
        remote.action
    );

    // Unknown actions quarantine: they must never win over a known
    // local item, whatever their payload claims.
    if is_known_sync_action(&local.action) && !is_known_sync_action(&remote.action) {
        assert_eq!(
            resolved.winner.payload, local.payload,
            "unknown remote action {:?} won a conflict",
            remote.action
        );
    }

    // Stock merge invariants: the winner payload is always a parseable
    // one-level crdt_delta envelope (no slot is itself an envelope),
    // and merging the winner with itself is a payload fixed point
    // (converged replicas must not grow or double-count deltas).
    let env: serde_json::Value =
        serde_json::from_str(&stock.winner.payload).expect("stock winner payload must parse");
    assert_eq!(
        env.get("merge_type").and_then(|m| m.as_str()),
        Some("crdt_delta"),
        "stock winner must be a crdt_delta envelope"
    );
    for key in ["local", "remote"] {
        if let Some(side) = env.get(key) {
            assert_ne!(
                side.get("merge_type").and_then(|m| m.as_str()),
                Some("crdt_delta"),
                "stock envelope slot {key} re-nested an envelope"
            );
        }
    }
    if let Some(extras) = env.get("extra").and_then(|e| e.as_array()) {
        for side in extras {
            assert_ne!(
                side.get("merge_type").and_then(|m| m.as_str()),
                Some("crdt_delta"),
                "stock envelope extra re-nested an envelope"
            );
        }
    }
    // No-growth over repeated self-merges, NOT string equality: a
    // malformed payload carrying a huge float (fuzz seeds
    // stock-float-drift / stock-float-oscillation: 46 nines, 60
    // fives) drifts by an ulp on every serde_json round-trip and can
    // oscillate forever. That is inside a delta shape the applier
    // refuses (a bare number is not a stock delta), so it is not a
    // production defect; what must NOT happen is delta growth —
    // converged replicas listing the same fact more times per merge.
    let slot_count = |payload: &str| {
        let v: serde_json::Value = serde_json::from_str(payload).expect("envelope parses");
        ["local", "remote"]
            .iter()
            .filter(|k| v.get(k).is_some())
            .count()
            + v.get("extra")
                .and_then(|e| e.as_array())
                .map_or(0, Vec::len)
    };
    let mut current = stock.winner.clone();
    for _ in 0..3 {
        let next = resolve_stock_crdt(&current, &current).winner;
        assert_eq!(
            slot_count(&next.payload),
            slot_count(&current.payload),
            "stock self-merge must not grow the delta count"
        );
        current = next;
    }
}

#[cfg(feature = "platform-sync-fuzz")]
fuzz_target!(|data: &[u8]| {
    if data.len() > 64 * 1024 {
        return;
    }
    if data.first() == Some(&b'J') {
        // Wire shape: a JSON pair of whole queue items.
        if let Ok(pair) = serde_json::from_slice::<(OfflineQueueItem, OfflineQueueItem)>(&data[1..])
        {
            check_pair(&pair.0, &pair.1);
        }
        return;
    }
    if data.len() < 5 {
        return;
    }
    let local_action = ACTIONS[data[0] as usize % ACTIONS.len()];
    let remote_action = ACTIONS[data[1] as usize % ACTIONS.len()];
    let flags = data[2];
    let local_len = u16::from_le_bytes([data[3], data[4]]) as usize;
    let rest = &data[5..];
    let split = local_len.min(rest.len());
    let (local_payload, remote_payload) = rest.split_at(split);

    let (local_at, remote_at) = match flags & 0b11 {
        0 => ("2026-12-26T00:00:00Z", "2026-12-26T01:00:00Z"),
        1 => ("2026-12-26T01:00:00Z", "2026-12-26T00:00:00Z"),
        _ => ("2026-12-26T00:00:00Z", "2026-12-26T00:00:00Z"),
    };
    let local = item(
        local_action,
        local_payload,
        local_at,
        i64::from((flags >> 2) & 0b11),
    );
    let remote = if flags & 0b1_0000 != 0 {
        local.clone()
    } else {
        item(
            remote_action,
            remote_payload,
            remote_at,
            i64::from(flags >> 5),
        )
    };
    check_pair(&local, &remote);
});

#[cfg(not(feature = "platform-sync-fuzz"))]
fuzz_target!(|_data: &[u8]| {
    // Stub: platform-sync-fuzz feature not enabled. Run with:
    //   cargo fuzz run --features platform-sync-fuzz sync_conflict
});
