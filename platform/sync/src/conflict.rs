//! Conflict Resolution — strategies for resolving conflicts between local
//! and remote versions of the same data.
/*
last audited 25-07-26 by RSA-Agent (platform-sync slice C: conflict deep read)
crate: platform-sync | status: SAFE | lint: CLEAN
findings: exemplary ADR-21 entity dispatch — sale status DAG rank prevents a stale remote item from reverting a completed sale to pending (the critical POS property); version LWW with documented missing-field fallbacks and remote-authoritative ties; CRDT merge preserves both deltas under a fresh UUID; unknown status ranks 0 (fail-safe lowest); settings dispatched to version LWW consistent with SYNC-10; tests cover tie/missing/fallback matrices
next: none | perf: N/A
*/
//!
//! ADR-21 defines entity-type dispatch:
//!
//! | Action prefix           | Strategy                | Key field   |
//! |-------------------------|-------------------------|-------------|
//! | `product.*`, `category.*`, `tax.*`, `user.*`, `staff.*`, `location.*` | Version LWW | `version`   |
//! | `sale.*`, `complete_sale`, `void_sale`, `refund_sale`, `finalize_sale` | Sale LWW | `status` |
//! | `stock.*`               | CRDT merge              | —           |
//! | `*` (fallback)          | Created-at LWW          | `created_at`|

use kasirmu_core::offline::OfflineQueueItem;
use serde_json::Value;

use crate::queue::ResolvedItem;

// ── Payload field extractors ─────────────────────────────────────────

/// Extract an i64 `version` field from a JSON payload.
/// Returns `None` if the field is missing or not a valid integer.
fn extract_version(payload: &str) -> Option<i64> {
    let v: Value = serde_json::from_str(payload).ok()?;
    v.get("version")?.as_i64()
}

/// Extract a string `status` field from a JSON payload.
/// Returns `None` if the field is missing or not a string.
fn extract_status(payload: &str) -> Option<String> {
    let v: Value = serde_json::from_str(payload).ok()?;
    v.get("status")?.as_str().map(String::from)
}

/// Priority order of sale statuses (higher index = more advanced).
const SALE_STATUS_ORDER: &[&str] = &["active", "pending", "completed", "voided", "refunded"];

fn sale_status_rank(status: &str) -> usize {
    // Known statuses rank 1..=5; unknown ranks 0, BELOW active. Ranking
    // unknown at active's old position tied them, so the version
    // fallback let a garbled status with a higher version override a
    // real active sale.
    SALE_STATUS_ORDER
        .iter()
        .position(|&s| s == status)
        .map(|pos| pos + 1)
        .unwrap_or(0)
}

/// The instant a `created_at` stamp names, in the producer shapes
/// the ingest gate accepts (`refuse_implausible_created_at` in
/// `queue/appliers_validation.rs`): RFC 3339 with any offset or
/// fractional precision, or the legacy SQLite space-separated
/// naive form read as UTC. `None` is a shape no legitimate
/// producer emits — garbage, a bare date, a zone-less `T` form.
fn created_at_instant(created_at: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    let trimmed = created_at.trim();
    if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(trimmed) {
        return Some(parsed.with_timezone(&chrono::Utc));
    }
    ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%d %H:%M:%S"]
        .iter()
        .find_map(|fmt| chrono::NaiveDateTime::parse_from_str(trimmed, fmt).ok())
        .map(|parsed| parsed.and_utc())
}

/// Whether the local stamp is strictly later than the remote one,
/// by instant — never by spelling. The gate admits offset and
/// naive spellings whose text order is not chronological (the
/// anchor twin, `queue::canonical_anchor_stamp`): comparing the
/// strings let a `12:00+07:00` write (05:00Z) beat a real 10:00Z
/// write, so the stale side won and the newer local row was
/// marked resolved behind it. A stamp naming no instant never
/// beats a real one, whichever side carries it; equal instants
/// and two unnameable stamps are ties, which the callers resolve
/// remote-authoritative. Far-future stamps still win here —
/// bounding clock skew is the ingest gate's policy, not the
/// resolver's.
fn local_created_at_wins(local: &str, remote: &str) -> bool {
    match (created_at_instant(local), created_at_instant(remote)) {
        (Some(local), Some(remote)) => local > remote,
        (Some(_), None) => true,
        (None, _) => false,
    }
}

// ── Legacy resolver (unchanged) ──────────────────────────────────────

/// Resolve a conflict using Last-Write-Wins (LWW) by `created_at`.
///
/// Compares the `created_at` timestamps of the local and remote items
/// by the instant each names, whatever offset or producer spelling
/// carries it. The item with the later instant wins. If the instants
/// are equal, the remote item wins (server-authoritative).
///
/// This is the **fallback** resolver for unknown action types (ADR-21 §1).
pub fn resolve_lww(local: &OfflineQueueItem, remote: &OfflineQueueItem) -> ResolvedItem {
    let winner = if local_created_at_wins(&local.created_at, &remote.created_at) {
        local.clone()
    } else {
        // Remote wins on tie (server-authoritative).
        remote.clone()
    };

    ResolvedItem {
        local: Some(local.clone()),
        remote: Some(remote.clone()),
        winner,
    }
}

// ── ADR-21 resolvers ────────────────────────────────────────────────

/// Resolve a conflict using Version LWW for reference data.
///
/// Extracts the `version` field from each item's JSON payload and compares
/// as integers. The item with the higher version wins. On tie, the remote
/// item wins (server-authoritative).
///
/// If either payload lacks a `version` field, falls back to `created_at` LWW.
///
/// **Used for:** `product.*`, `category.*`, `tax.*`, `user.*`, `staff.*`,
/// `location.*` (whose producer emits no `version` today, so the
/// missing-field fallback — created-at LWW — is the live rule)
pub fn resolve_version_lww(local: &OfflineQueueItem, remote: &OfflineQueueItem) -> ResolvedItem {
    let local_ver = extract_version(&local.payload);
    let remote_ver = extract_version(&remote.payload);

    let winner = match (local_ver, remote_ver) {
        (Some(lv), Some(rv)) if lv > rv => local.clone(),
        (Some(_), Some(_)) => remote.clone(), // remote wins on tie or lower
        (Some(_), None) => local.clone(),     // local has version, remote doesn't
        (None, Some(_)) => remote.clone(),    // remote has version, local doesn't
        (None, None) => {
            // Neither has version — fall back to created_at LWW,
            // by instant like the bare resolver.
            if local_created_at_wins(&local.created_at, &remote.created_at) {
                local.clone()
            } else {
                remote.clone()
            }
        }
    };

    ResolvedItem {
        local: Some(local.clone()),
        remote: Some(remote.clone()),
        winner,
    }
}

/// Resolve a conflict for sale items using status DAG ordering.
///
/// Sale statuses follow a legal transition graph:
/// `active → pending → completed → voided → refunded`
///
/// The item with the **most advanced** status wins — not the most recent
/// timestamp. This prevents a completed sale from being reverted to
/// "pending" by a stale remote item.
///
/// If both items have the same status rank, falls back to version LWW.
///
/// **Used for:** `sale.*`, `complete_sale`, `void_sale`, `refund_sale`,
/// `finalize_sale`
pub fn resolve_sale_lww(local: &OfflineQueueItem, remote: &OfflineQueueItem) -> ResolvedItem {
    let local_status = extract_status(&local.payload).unwrap_or_default();
    let remote_status = extract_status(&remote.payload).unwrap_or_default();

    let local_rank = sale_status_rank(&local_status);
    let remote_rank = sale_status_rank(&remote_status);

    let winner = if local_rank > remote_rank {
        local.clone()
    } else if remote_rank > local_rank {
        remote.clone()
    } else {
        // Same status rank — fall back to version LWW.
        // Call the version resolver directly on the items.
        return resolve_version_lww(local, remote);
    };

    ResolvedItem {
        local: Some(local.clone()),
        remote: Some(remote.clone()),
        winner,
    }
}

/// Whether a value is a `crdt_delta` envelope (the shape
/// `resolve_stock_crdt` writes), as opposed to a leaf delta.
fn is_crdt_envelope(value: &Value) -> bool {
    value.get("merge_type").and_then(|m| m.as_str()) == Some("crdt_delta")
}

/// Push one envelope side onto `deltas`, flattening it first if it is
/// itself an envelope. The walk is over references: an earlier form
/// re-serialised and re-parsed every nested side, so a deeply nested
/// envelope cost time and memory proportional to depth × payload
/// (measured 2026-12-25: a 3.6 KB, 100-level nest took ~15 ms to
/// merge). Recursion depth is bounded by the JSON parser, which
/// refuses nesting past its own limit (~127 levels) before this
/// code runs — such a payload is unparseable and arrives here as
/// the null side, never as unbounded recursion.
fn push_stock_side(side: &Value, deltas: &mut Vec<Value>) {
    if is_crdt_envelope(side) {
        collect_envelope_deltas(side, deltas);
    } else {
        deltas.push(side.clone());
    }
}

/// Collect every leaf delta an envelope carries, in slot order:
/// `local`, `remote`, then the surplus in `extra` (the shape this
/// module's own `resolve_stock_crdt` writes), then any legacy
/// `local_extra` / `remote_extra` keys. Ordered so the first two
/// deltas stay the envelope's `local` and `remote` (stable for the
/// four `queue.rs` consumers); the rest follow, so a re-merge of an
/// already-flattened envelope loses none.
fn collect_envelope_deltas(envelope: &Value, deltas: &mut Vec<Value>) {
    for key in ["local", "remote"] {
        if let Some(side) = envelope.get(key) {
            push_stock_side(side, deltas);
        }
    }
    // The surplus deltas a prior flatten carried, in their original order.
    // A present but non-array `extra` is preserved as a side rather than
    // dropped: this resolver's job is to lose no fact, and the applier is
    // the authority on malformed shapes (it refuses a non-array `extra`
    // on the pull path, and its deserialiser refuses a preserved side
    // that is not a delta). Dropping it here lost the fact silently,
    // before any authority saw it (measured 2026-12-25).
    if let Some(extra) = envelope.get("extra") {
        match extra.as_array() {
            Some(extras) => {
                for extra in extras {
                    push_stock_side(extra, deltas);
                }
            }
            None => push_stock_side(extra, deltas),
        }
    }
    // Legacy keys, kept for rows written before `extra` existed.
    for key in ["local_extra", "remote_extra"] {
        if let Some(side) = envelope.get(key) {
            push_stock_side(side, deltas);
        }
    }
    // Any other top-level field is preserved as one residual side
    // rather than dropped: a hybrid envelope carrying its own
    // `{sku, delta}` is carrying a further stock fact, and an unknown
    // key from a newer client may carry facts this build cannot read.
    // Dropping either lost a movement silently, before any authority
    // saw it — the same lose-no-fact rule that preserves a non-array
    // `extra` above. As a side, the hybrid delta reaches the applier
    // as the plain delta it is, and an unreadable residual reaches it
    // as a malformed side it refuses visibly. The residual never
    // carries `merge_type` (a known key), so it cannot re-nest.
    if let Some(object) = envelope.as_object() {
        let residual: serde_json::Map<String, Value> = object
            .iter()
            .filter(|(key, _)| {
                !matches!(
                    key.as_str(),
                    "merge_type" | "local" | "remote" | "extra" | "local_extra" | "remote_extra"
                )
            })
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        if !residual.is_empty() {
            deltas.push(Value::Object(residual));
        }
    }
}

/// Flatten one payload into the ordered list of leaf stock deltas it carries.
///
/// A plain delta (or any value that is not a `crdt_delta` envelope) yields a
/// one-element list containing itself. An envelope yields its leaf deltas in
/// slot order (see `collect_envelope_deltas`). The returned flag says
/// whether a flattening actually happened, which is what the caller logs.
fn flatten_stock_deltas(payload: &str) -> (Vec<Value>, bool) {
    let Ok(value) = serde_json::from_str::<Value>(payload) else {
        // Unparseable: one null side ("no fact to offer"), which the
        // appliers skip; the payload itself is not invented into a delta.
        return (vec![Value::Null], false);
    };

    if !is_crdt_envelope(&value) {
        return (vec![value], false);
    }

    let mut deltas = Vec::with_capacity(4);
    collect_envelope_deltas(&value, &mut deltas);
    (deltas, true)
}

/// Canonical identity of one leaf delta: object keys sorted
/// recursively, integral floats folded to the integer they equal
/// (`10.0`, `1e1`, `-0.0` -> `10`, `10`, `0`). The fold is
/// exactness-checked both ways, so a large integer and the nearest
/// float (9007199254740993 vs 9007199254740992.0) stay distinct
/// facts — folding must never merge two different quantities into
/// one leaf. Mirrors the applier walk's canonical form in
/// `queue/appliers_envelope.rs`.
fn canonical_delta_key(delta: &Value) -> String {
    fn write(value: &Value, out: &mut String) {
        match value {
            Value::Object(map) => {
                let mut keys: Vec<&String> = map.keys().collect();
                keys.sort();
                out.push('{');
                for (i, key) in keys.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(&Value::String((*key).clone()).to_string());
                    out.push(':');
                    write(&map[*key], out);
                }
                out.push('}');
            }
            Value::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write(item, out);
                }
                out.push(']');
            }
            Value::Number(number) => write_number(number, out),
            other => out.push_str(&other.to_string()),
        }
    }
    fn write_number(number: &serde_json::Number, out: &mut String) {
        if let Some(int) = number.as_i64() {
            out.push_str(&int.to_string());
            return;
        }
        if let Some(uint) = number.as_u64() {
            out.push_str(&uint.to_string());
            return;
        }
        let Some(float) = number.as_f64() else {
            out.push_str(&number.to_string());
            return;
        };
        if float == 0.0 {
            out.push('0');
            return;
        }
        if float.fract() == 0.0 {
            if (-9_223_372_036_854_775_808.0..9_223_372_036_854_775_808.0).contains(&float) {
                let int = float as i64;
                if int as f64 == float {
                    out.push_str(&int.to_string());
                    return;
                }
            }
            if (0.0..18_446_744_073_709_551_616.0).contains(&float) {
                let uint = float as u64;
                if uint as f64 == float {
                    out.push_str(&uint.to_string());
                    return;
                }
            }
        }
        out.push_str(&number.to_string());
    }
    let mut key = String::default();
    write(delta, &mut key);
    key
}

/// Resolve a conflict for stock movements using CRDT delta merge.
///
/// Stock movements are immutable delta rows — both deltas are valid and
/// should be applied. The merged winner carries both payloads combined.
///
/// **Used for:** `stock.adjusted`, `stock.movement`
///
/// # Refusing to nest (the depth guard)
///
/// A merged winner is itself a queue row, so a later conflict on it arrives
/// here with a side that is ALREADY an envelope. Wrapping it again produced
/// `{local: {local, remote, merge_type}, ...}`, and the appliers read only one
/// level (`payload.get("local")`), so the inner envelope failed to deserialize
/// as a stock delta. That failure — not a guard — was the only thing stopping a
/// conflict loop, and it was silent.
///
/// This function now refuses to nest. Every leaf delta on both sides is
/// FLATTENED into one level: the first two become the envelope's `local` and
/// `remote` (the keys the four `queue.rs` consumers already read), and any
/// further deltas are carried in an `extra` array that those consumers also
/// apply. When both sides are envelopes the four sub-deltas therefore survive as
/// `local`, `remote` and two `extra` entries — no delta is dropped, and the
/// result is never more than one level deep.
///
/// A side that is neither a valid envelope nor a valid delta is passed through
/// as-is: this function must not invent a payload, and the applier's own error
/// message is the authority on a malformed one.
pub fn resolve_stock_crdt(local: &OfflineQueueItem, remote: &OfflineQueueItem) -> ResolvedItem {
    // CRDT merge: every leaf delta on both sides is valid and must survive.
    let (mut deltas, local_flattened) = flatten_stock_deltas(&local.payload);
    let (remote_deltas, remote_flattened) = flatten_stock_deltas(&remote.payload);
    deltas.extend(remote_deltas);

    // Merging a row with ITSELF must be idempotent: X ∪ X = X, not X twice.
    // The flatten above carries a re-merge's surplus deltas in `extra`, so a
    // self-merge (which is what a converged pair of replicas presents) would
    // otherwise list every delta twice. Two IDENTICAL deltas are the same CRDT
    // fact here — they arise only from repeating one input, never from two
    // independent adjustments, which arrive on the distinct local/remote sides
    // and stay distinct (a stock.adjusted delta carries no id, so content is
    // the only identity it has). Applying the repeats would double-count:
    // adjust_stock is not idempotent by design, so a +10/-3 self-merge landed
    // +14 instead of +7. Collapse exact duplicates, keeping first occurrence so
    // the local/remote ordering stays stable. Null sides collapse like any
    // other duplicate: ONE null is the whole "no fact" signal the appliers
    // skip, and exempting nulls from the dedupe made every self-merge of a
    // malformed envelope double its null count without bound (measured
    // 2026-12-25: 1 → 3 → 7 → 15 → 31).
    //
    // A stock.movement delta whose `id` repeats with DIFFERENT content is
    // deliberately NOT collapsed here: the same ledger primary key carrying
    // a different delta is divergence, not a replay, and the applier is the
    // authority that refuses it as a conflict (dead-lettered, first
    // movement standing). Collapsing first-wins in the resolver would hide
    // that divergence silently. Exact duplicates still collapse above.
    // The dedupe key is the CANONICAL form, not the verbatim
    // serialisation: a relay that re-serialises through a float-typed
    // layer respells `10` as `10.0` (and PG `jsonb` reorders keys), so
    // keying on the verbatim text let a respelled replay of the same
    // delta through as a second leaf — the merge was not idempotent
    // under respelling and replicas merging the same pair through
    // different relays held different winner payloads for one union.
    // This is the same identity the pull applier's envelope walk and
    // the ADR-78 effect key already dedupe on; the three walks must
    // agree on what one fact is.
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    deltas.retain(|delta| seen.insert(canonical_delta_key(delta)));

    // The envelope shape is fixed by its four consumers in `queue.rs`: they read
    // `local` and `remote`. Keep those two keys for the first two deltas and
    // carry any remaining ones in `extra`, so an already-flattened re-merge
    // loses nothing while every existing reader keeps working unchanged.
    let mut env = serde_json::Map::new();
    let mut extras: Vec<Value> = Vec::new();
    for (i, delta) in deltas.into_iter().enumerate() {
        match i {
            0 => env.insert("local".to_string(), delta),
            1 => env.insert("remote".to_string(), delta),
            _ => {
                extras.push(delta);
                continue;
            }
        };
    }
    if !extras.is_empty() {
        env.insert("extra".to_string(), Value::Array(extras));
    }
    env.insert("merge_type".to_string(), Value::String("crdt_delta".into()));

    // A nested envelope is a defect the old code tolerated by accident; record
    // it once per flattening so the repair is visible in a log rather than
    // silent. Never the payload contents — these are merchant stock deltas.
    if local_flattened || remote_flattened {
        tracing::warn!(
            local_flattened,
            remote_flattened,
            "crdt: a merged stock envelope was flattened instead of re-nested (depth guard)"
        );
    }

    let merged_payload = Value::Object(env).to_string();

    let winner = OfflineQueueItem {
        id: uuid::Uuid::now_v7().to_string(),
        action: local.action.clone(),
        payload: merged_payload,
        status: local.status,
        retry_count: local.retry_count.max(remote.retry_count),
        last_error: local
            .last_error
            .clone()
            .or_else(|| remote.last_error.clone()),
        created_at: local.created_at.clone(),
        synced_at: None,
        tenant_id: local.tenant_id.clone(),
        priority: local.priority,
        // The merged item is the local mutation, so it keeps the local
        // origin; C3 reads it to recognise a terminal's own push.
        origin_terminal_id: local.origin_terminal_id.clone(),
        sale_id: local.sale_id.clone(),
        // Never launder a newer envelope down to this build's version:
        // the merged winner carries the newest `v` of its inputs, so a
        // receiver that cannot speak it still refuses (G3.1).
        v: local.v.max(remote.v),
    };

    ResolvedItem {
        local: Some(local.clone()),
        remote: Some(remote.clone()),
        winner,
    }
}

// ── Dispatch ─────────────────────────────────────────────────────────

/// Whether this build knows an action well enough to let it win a
/// conflict (G3.2): the ADR-21 dispatched families plus the exact
/// actions the pull appliers implement (`payment.recorded` has an
/// applier but no dispatch family and keeps created-at LWW;
/// `customer.erased`, the erasure tombstone both pull dispatchers
/// apply, is the same shape and was missing here, so a push conflict
/// between two terminals' tombstones quarantined instead of
/// converging; the sale transitions, `finalize_sale` included,
/// dispatch to the sale status DAG). Anything else is unknown — from
/// a newer client, a rename, or corruption — and must quarantine,
/// never win.
pub fn is_known_sync_action(action: &str) -> bool {
    action.starts_with("sale.")
        || action.starts_with("stock.")
        || action.starts_with("product.")
        || action.starts_with("category.")
        || action.starts_with("tax.")
        || action.starts_with("user.")
        || action.starts_with("staff.")
        || action.starts_with("location.")
        || action.starts_with("setting.")
        || action.starts_with("settings.")
        || action.starts_with("preference.")
        || matches!(
            action,
            "complete_sale"
                | "void_sale"
                | "refund_sale"
                | "finalize_sale"
                | "payment.recorded"
                | "customer.erased"
        )
}

/// The entity family a conflict dispatch can resolve within.
/// Cross-action conflicts INSIDE one family are legitimate (a
/// versioned `product.deleted` against `product.updated`, a
/// `void_sale` against `complete_sale`); across families there is
/// no strategy that means anything — dispatch keys on the local
/// action, so a stock local would CRDT-merge a sale payload as a
/// delta. `apply_push_conflict` preserve-and-quarantines those.
pub fn conflict_entity(action: &str) -> &str {
    if action.starts_with("sale.")
        || matches!(
            action,
            "complete_sale" | "void_sale" | "refund_sale" | "finalize_sale"
        )
    {
        "sale"
    } else if action.starts_with("stock.") {
        "stock"
    } else if action.starts_with("product.") {
        "product"
    } else if action.starts_with("category.") {
        "category"
    } else if action.starts_with("tax.") {
        "tax"
    } else if action.starts_with("user.") {
        "user"
    } else if action.starts_with("staff.") {
        "staff"
    } else if action.starts_with("location.") {
        "location"
    } else if action.starts_with("setting.")
        || action.starts_with("settings.")
        || action.starts_with("preference.")
    {
        "settings"
    } else {
        action
    }
}

/// Resolve a conflict between a local and remote offline queue item.
///
/// Dispatches to the appropriate strategy based on the action prefix
/// (ADR-21 §1 — Entity-Type Dispatch).
///
/// | Action prefix | Strategy | Behaviour |
/// |---|---|---|
/// | `product.*`, `category.*`, `tax.*`, `user.*`, `staff.*`, `location.*` | Version LWW | Higher `version` wins |
/// | `sale.*`, `complete_sale`, `void_sale`, `refund_sale`, `finalize_sale` | Sale LWW | Higher `status` rank wins |
/// | `stock.*` | CRDT merge | Both deltas preserved |
/// | `*` (fallback) | Created-at LWW | Later `created_at` wins |
pub fn resolve_conflict(local: &OfflineQueueItem, remote: &OfflineQueueItem) -> ResolvedItem {
    // G3.2: an unknown action never wins. Whichever side carries it,
    // the local item is the winner on paper — `apply_push_conflict`
    // turns that into preserve-and-quarantine (local stays pending,
    // the unknown remote dead-letters) rather than marking anything
    // resolved behind an action this build does not implement.
    // Mismatched actions likewise never resolve: dispatch below
    // keys on the local action, so a stock local would merge a sale
    // payload as a delta. `apply_push_conflict` quarantines this
    // before resolving; the resolver refuses on its own too.
    // A tenant mismatch likewise never resolves (SYNC-CONFLICT-
    // TENANT-GATE-01): the two items name different stores, so no
    // strategy may let the remote win or merge its delta into a
    // winner stamped with the local tenant. `apply_push_conflict`
    // quarantines this before resolving; the resolver refuses on
    // its own too.
    if local.tenant_id != remote.tenant_id
        || conflict_entity(&local.action) != conflict_entity(&remote.action)
        || !is_known_sync_action(&local.action)
        || !is_known_sync_action(&remote.action)
    {
        return ResolvedItem {
            local: Some(local.clone()),
            remote: Some(remote.clone()),
            winner: local.clone(),
        };
    }
    let action = local.action.as_str();

    // Every sale-family transition dispatches here, finalize_sale
    // included: it is the pending -> completed transition the cloud
    // webhook enqueues, so leaving it to the created-at fallback made
    // a finalize/complete pair resolve by the DAG in one direction
    // and by the clock in the other.
    if action.starts_with("sale.")
        || action == "complete_sale"
        || action == "void_sale"
        || action == "refund_sale"
        || action == "finalize_sale"
    {
        resolve_sale_lww(local, remote)
    } else if action.starts_with("stock.") {
        resolve_stock_crdt(local, remote)
    } else if action.starts_with("product.")
        || action.starts_with("category.")
        || action.starts_with("tax.")
        || action.starts_with("user.")
        || action.starts_with("staff.")
        || action.starts_with("location.")
        || action.starts_with("setting.")
        || action.starts_with("settings.")
        || action.starts_with("preference.")
    {
        resolve_version_lww(local, remote)
    } else {
        // Fallback: original LWW by created_at.
        resolve_lww(local, remote)
    }
}

#[cfg(test)]
#[path = "conflict_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "conflict_proptests.rs"]
mod proptests;
