//! Stamp a pushed payload with the sender's causality metadata.
/*
last audited 2026-09-13 by Agent 1 (sync-conflict work order)
crate: platform-sync | status: SAFE | lint: CLEAN
findings: stamping is additive and never destructive — a payload that is not a
JSON object is returned byte-for-byte unchanged rather than wrapped, because
rewrapping would change the wire shape the server already parses. The vector is
a single-entry one ({own terminal: counter}); that is a valid VersionVector and
is exactly what cross-terminal concurrency needs — terminal A sending {A:n}
against B's {B:m} is concurrent, while A's own later push {A:n+1} is ordered
after it.
next: none | perf: N/A
FIXED 2026-10-04: daemon_tick now persists the counter after EVERY push attempt (success or failure) via persist_stamped_counter, so a rejected push can no longer let the surviving counter range be re-emitted and a restart never resumes from a value the server has already seen
FIXED 2026-12-31: stamping could emit or preserve a zero counter ({terminal:0}), which VersionVector normalises away as causally absent — is_stamped reported a usable vector the server read as empty. Stamping now emits only the canonical form (no zero entries) and is_stamped requires a positive counter.
FIXED 2026-12-25: re-stamping a payload that already carried a vector overwrote it wholesale — a lower counter regressed this terminal's entry and every peer entry was dropped, so the server's detector read the push as dominated. Stamping now merges pointwise (max), and is_stamped requires a well-formed vector instead of mere key presence (a null _vector reported as stamped).
*/
//!
//! Without these two fields the server cannot compare a push against what it
//! already holds, and every item is skipped by the detector. The server treats
//! a missing vector as "peer predates vector support", which is safe but
//! blind.

use serde_json::Value;

use foundation::identity::classify_identity;

use super::lamport::Counter;

/// Payload field carrying the sender's version vector. Must match
/// `kasirmu_cloud::conflict_resolution::VECTOR_FIELD`.
pub const VECTOR_FIELD: &str = "_vector";

/// Payload field carrying the sending terminal's id. Must match
/// `kasirmu_cloud::conflict_resolution::TERMINAL_FIELD`.
pub const TERMINAL_FIELD: &str = "_terminal";

/// Whether a payload already carries a usable vector: a
/// `{terminal: counter}` object whose counters are all u64 and at
/// least one of which is positive — the shape the server's
/// `extract_vector` accepts as a non-empty vector. A null, string,
/// empty, malformed-counter, or all-zero `_vector` is not a stamp:
/// zero is the absent reading (`VersionVector` normalises it away),
/// so reporting an all-zero vector as stamped would hide a peer
/// that predates (or garbles) vector support behind a vector the
/// server reads as empty.
fn valid_terminal_id(terminal_id: &str) -> bool {
    classify_identity(terminal_id).is_ok()
}

/// Whether a payload already carries a usable vector.
pub fn is_stamped(payload: &str) -> bool {
    let Ok(value) = serde_json::from_str::<Value>(payload) else {
        return false;
    };
    match value.get(VECTOR_FIELD).and_then(|v| v.as_object()) {
        Some(vector) => {
            vector.keys().all(|terminal| valid_terminal_id(terminal))
                && vector.values().all(|counter| counter.as_u64().is_some())
                && vector
                    .values()
                    .any(|counter| counter.as_u64().is_some_and(|counter| counter > 0))
        }
        None => false,
    }
}

/// Add `_vector` and `_terminal` to a payload, preserving every existing key.
///
/// Returns the input unchanged when it is not a JSON object — an array or a
/// bare string payload keeps its exact wire shape, and the server will simply
/// skip detection for it. Silently rewriting it into an object would be worse:
/// the server would parse a shape the producer never sent.
///
/// A payload that already carries a vector (a relayed peer item, a retry)
/// keeps it: stamping merges pointwise, so peer entries survive and this
/// terminal's counter is the maximum of the existing entry and `counter` —
/// re-stamping with a lower counter (a restarted terminal whose persisted
/// counter was lost) must not regress the vector the server already saw, or
/// the detector reads the push as dominated and skips it. Malformed entries
/// are dropped (the server's extractor rejects the whole vector over one);
/// well-formed siblings survive. Zero entries are dropped too, and
/// stamping at counter 0 mints no entry: zero is the absent
/// reading, and emitting it would produce a vector the server
/// normalises to empty while [`is_stamped`] called it usable, so
/// causally identical payloads would take different detector paths.
pub fn stamp_payload(payload: &str, terminal_id: &str, counter: Counter) -> String {
    if !valid_terminal_id(terminal_id) {
        return payload.to_string();
    }
    let Ok(mut value) = serde_json::from_str::<Value>(payload) else {
        return payload.to_string();
    };

    let Some(object) = value.as_object_mut() else {
        return payload.to_string();
    };

    let mut vector = serde_json::Map::new();
    if let Some(existing) = object.get(VECTOR_FIELD).and_then(|v| v.as_object()) {
        for (terminal, existing_counter) in existing {
            if valid_terminal_id(terminal)
                && let Some(existing_counter) = existing_counter.as_u64()
                && existing_counter > 0
            {
                vector.insert(terminal.clone(), Value::from(existing_counter));
            }
        }
    }
    let own = vector
        .get(terminal_id)
        .and_then(|c| c.as_u64())
        .unwrap_or(0)
        .max(counter);
    if own > 0 {
        vector.insert(terminal_id.to_string(), Value::from(own));
    }

    object.insert(
        TERMINAL_FIELD.to_string(),
        Value::String(terminal_id.to_string()),
    );
    object.insert(VECTOR_FIELD.to_string(), Value::Object(vector));

    serde_json::to_string(&value).unwrap_or_else(|_| payload.to_string())
}

#[cfg(test)]
#[path = "push_stamp_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "push_stamp_proptests.rs"]
mod proptests;
