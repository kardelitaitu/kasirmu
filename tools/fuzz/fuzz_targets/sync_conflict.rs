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
//! Oracle (strengthened 2026-12-29): the previous target discarded the
//! `resolve_lww` / `resolve_version_lww` / `resolve_sale_lww` results
//! (`let _ =`) and checked the dispatched winner's action only, so a
//! flipped tie-break, a wrong status rank, a version comparison
//! reading the wrong field, or a stock merge silently dropping a
//! delta would all have passed. Every strategy is now checked against
//! an exact reference winner (the whole item, byte for byte), the
//! dispatch gate (tenant / entity / unknown-action quarantine) and
//! family routing are checked exactly against a reference vocabulary
//! encoded here — never derived from the production predicates under
//! test, which would let a dropped known action (the `customer.erased`
//! tombstone was exactly that, 2026-12-29) quarantine in both the
//! resolver and its oracle and pass — and the stock envelope must
//! equal the reference flatten-dedupe of both payloads — every leaf
//! delta present exactly once, in order, with the winner metadata
//! (retry/v maxima, local origin fields) pinned. The reference
//! encodes the documented contracts in `conflict.rs` (remote wins
//! ties, unknown status ranks below active, lose-no-fact flattening);
//! it is a regression oracle, not a second implementation to drift.
//!
//! Strengthened again 2026-12-30: the exact oracle above only ever
//! saw stock-merge metadata (envelope `v`, priority, origin, sale id,
//! status, `last_error`, `synced_at`) at equal defaults — table-mode
//! items share every default and both wire seeds carried nulls — so
//! a merge laundering a newer remote `v` down to the local one
//! (the G3.1 refusal bypass `conflict.rs` documents), taking the
//! remote origin/priority, or keeping a stale `synced_at` would have
//! passed corpus replay. Wire seeds now pin differing metadata in
//! both directions, the stock winner id must be fresh (distinct
//! from both inputs, not merely non-empty: reusing an input id
//! collides with that queue row), every pair is checked in BOTH
//! orders (commutativity of the exact winner, quarantine and
//! remote-wins-ties included), and each item must resolve against
//! itself to itself (idempotence) for every non-stock strategy.
//!
//! Strengthened further 2026-12-30 (later run): stock dispatch was
//! compared to the direct merge on payload/retry/`v` only, so a
//! dispatch path laundering tenant/priority/origin/status would have
//! passed; dispatch must now equal the direct merge in every field
//! (fresh id aside). The merged winner must also absorb each
//! constituent exactly — re-merging winner with local or remote
//! reproduces the reference envelope and the winner metadata
//! (CRDT absorption, the converged-replica re-presentation shape).
//! Wire seeds pin that case/whitespace
//! variants of known actions (`Sale.completed`, ` stock.adjusted`,
//! `payment.recorded `) stay unknown and never win, while bare
//! family prefixes (`stock.`, `settings.`) are known and dispatch;
//! table seeds pin empty/residual-only envelopes, a case-variant
//! `merge_type` staying a leaf, huge-u64/nested `version` counting
//! absent, and a whitespace-padded sale status ranking unknown.
//!
//! Strengthened 2026-12-31: the stock oracle deduped leaf deltas by
//! verbatim serialisation, but production dedupes by canonical
//! identity (object keys sorted recursively, integral floats folded
//! to the integer they equal: `10.0`/`1e1` is `10`, `-0.0` is `0`) —
//! the identity a relay re-serialising through a float-typed layer
//! or PG `jsonb` key reordering produces for the same fact. A
//! respelled replay therefore collapsed in production while the
//! oracle expected both leaves (false crash), and no seed pinned
//! that respelling must NOT double-count stock, nor that the fold
//! stops at exactness: `9007199254740993` and `9007199254740992.0`
//! are different quantities and must stay two leaves, as must
//! array-order variants. The oracle now dedupes and compares leaf
//! multisets by the same canonical identity, encoded here from the
//! documented contract in `conflict.rs`; seeds pin respelled
//! duplicates (flat, nested, negative-zero, in `extra`) collapsing
//! and near-miss quantities staying distinct.
//!
//! Strengthened 2026-12-31 (later run): the stock winner was checked
//! field by field, so a field added to `OfflineQueueItem` tomorrow
//! would be laundered unchecked until someone remembered to extend
//! the list — the winner is now compared whole against the local
//! item with only payload/retry/`v`/`last_error`/`synced_at`/id
//! overridden, so any new field defaults to expecting the local
//! value. Fresh-id checks only proved distinctness from the two
//! inputs, so a deterministic derived id (local id plus a suffix, a
//! payload hash) would have passed while colliding with the winner
//! row of a repeat merge of the same pair (crash retry, second
//! replica); a repeat merge must now mint a different id and
//! otherwise reproduce the winner exactly. Replicas that merged in
//! opposite orders and then merge each other's winners must absorb
//! to the reference envelope with the local winner's metadata
//! (cross-winner convergence), a state pairwise checks never
//! present. Corpus seeds are byte-exact inputs, so the corpus now
//! carries the same `-text` gitattribute as `sku_parse`: a CR-bearing
//! seed must not be silently LF-normalised on commit.
//!
//! Strengthened 2027-01-01: the created-at oracle compared stamp
//! SPELLINGS (`local.created_at > remote.created_at`) after
//! production moved to instant ordering (offset/naive producer
//! shapes, a stamp naming no instant never beats a real one), so
//! the nightly fuzzer crashed on a correct winner: a valid
//! `1013-...Z` local stamp beat a garbage `2026-...00#:00Z` remote
//! stamp in production while the oracle expected the garbage side
//! for sorting later as text. The oracle now parses each stamp to
//! the instant it names -- RFC 3339 in any offset, or the legacy
//! SQLite naive shape read as UTC; anything else names no instant
//! and loses to a real stamp, ties (equal instants, two unnameable
//! stamps) going remote -- encoded here from the documented
//! contract in `conflict.rs`. Seeds pin the exact crash pair and
//! an offset-spelled older instant.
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
    conflict_entity, is_known_sync_action, resolve_conflict, resolve_lww, resolve_sale_lww,
    resolve_stock_crdt, resolve_version_lww,
};
#[cfg(feature = "platform-sync-fuzz")]
use platform_sync::queue::ResolvedItem;

/// Every dispatch family, every exact action the pull appliers
/// implement, plus the quarantine cases: unknown/future actions and
/// names that merely resemble a family prefix. Appended entries keep
/// the earlier indices stable so committed seeds keep their meaning;
/// `assert_action_table_parity` pins the exact-applier set so a
/// future applier action cannot silently stay ungenerated (as
/// `customer.erased` did: known to both appliers, absent here, so
/// tombstone conflicts were never fuzzed).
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
    // Appended 2026-12-29 (indices above are seed-stable): the exact
    // applier actions that had no representative at all
    // (`customer.erased`, its own entity) or only a family sibling
    // (`product.created`, `location.created`/`location.deleted`,
    // `settings.change`), plus the audit-only erasure spelling that
    // must keep quarantining.
    "customer.erased",
    "product.created",
    "location.created",
    "location.deleted",
    "settings.change",
    "customer.deleted",
];

/// The exact actions both pull dispatchers implement
/// (`platform/sync/src/queue.rs`, `queue/legacy_apply.rs`). Every one
/// must be generatable, or its conflict shape is never fuzzed.
#[cfg(feature = "platform-sync-fuzz")]
const APPLIER_ACTIONS: &[&str] = &[
    "complete_sale",
    "finalize_sale",
    "void_sale",
    "refund_sale",
    "payment.recorded",
    "customer.erased",
    "stock.adjusted",
    "stock.movement",
    "product.created",
    "product.deleted",
    "location.created",
    "location.updated",
    "location.deleted",
    "settings.update",
    "settings.change",
];

/// Reference known-action vocabulary: the dispatched families plus
/// the exact applier actions with no family (`payment.recorded`,
/// `customer.erased`) and the sale transitions. Encoded independently
/// of `is_known_sync_action` so dropping an entry there fails here
/// instead of moving the oracle with it.
#[cfg(feature = "platform-sync-fuzz")]
fn expected_known(action: &str) -> bool {
    [
        "sale.",
        "stock.",
        "product.",
        "category.",
        "tax.",
        "user.",
        "staff.",
        "location.",
        "setting.",
        "settings.",
        "preference.",
    ]
    .iter()
    .any(|prefix| action.starts_with(prefix))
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

/// Reference entity family, likewise independent of
/// `conflict_entity`: sale transitions share the sale entity, the
/// three settings spellings share one, exact actions with no family
/// (`payment.recorded`, `customer.erased`) are their own entity.
#[cfg(feature = "platform-sync-fuzz")]
fn expected_entity(action: &str) -> &str {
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

/// Generation parity, checked on every input: every exact applier
/// action is in the generation table, and every table entry is
/// classified by production exactly as the reference says — known
/// actions known, quarantine spellings (`customer.deleted`,
/// `future.action`, bare prefixes, empty) unknown.
#[cfg(feature = "platform-sync-fuzz")]
fn assert_action_table_parity() {
    for action in APPLIER_ACTIONS {
        assert!(
            ACTIONS.contains(action),
            "applier action {action} must be generatable by the fuzz table"
        );
        assert!(
            is_known_sync_action(action),
            "applier action {action} must be known to the resolver"
        );
    }
    for action in ACTIONS {
        assert_eq!(
            is_known_sync_action(action),
            expected_known(action),
            "known-action classification of {action:?}"
        );
        assert_eq!(
            conflict_entity(action),
            expected_entity(action),
            "conflict entity of {action:?}"
        );
    }
}

#[cfg(feature = "platform-sync-fuzz")]
fn item(action: &str, payload: &[u8], created_at: &str, retry_count: i64) -> OfflineQueueItem {
    let mut it = OfflineQueueItem::new(action, String::from_utf8_lossy(payload).into_owned());
    it.created_at = created_at.to_owned();
    it.retry_count = retry_count;
    it
}

// ── Exact reference winners ──────────────────────────────────────────

/// The instant a `created_at` stamp names, in the producer shapes
/// the documented contract accepts: RFC 3339 with any offset or
/// fractional precision, or the legacy SQLite space-separated
/// naive form read as UTC. `None` is a shape no legitimate
/// producer emits -- garbage, a bare date, a zone-less `T` form.
#[cfg(feature = "platform-sync-fuzz")]
fn expected_created_at_instant(created_at: &str) -> Option<chrono::DateTime<chrono::Utc>> {
    let trimmed = created_at.trim();
    if let Ok(parsed) = chrono::DateTime::parse_from_rfc3339(trimmed) {
        return Some(parsed.with_timezone(&chrono::Utc));
    }
    ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%d %H:%M:%S"]
        .iter()
        .find_map(|fmt| chrono::NaiveDateTime::parse_from_str(trimmed, fmt).ok())
        .map(|parsed| parsed.and_utc())
}

/// Created-at LWW by instant, never by spelling: local iff its
/// stamp names a strictly later instant than the remote one, or
/// the remote stamp names no instant while the local one does. A
/// stamp naming no instant never beats a real one, whichever side
/// carries it; equal instants and two unnameable stamps are ties,
/// and remote wins ties (server-authoritative).
#[cfg(feature = "platform-sync-fuzz")]
fn expected_lww<'a>(
    local: &'a OfflineQueueItem,
    remote: &'a OfflineQueueItem,
) -> &'a OfflineQueueItem {
    let local_wins = match (
        expected_created_at_instant(&local.created_at),
        expected_created_at_instant(&remote.created_at),
    ) {
        (Some(local), Some(remote)) => local > remote,
        (Some(_), None) => true,
        (None, _) => false,
    };
    if local_wins { local } else { remote }
}

#[cfg(feature = "platform-sync-fuzz")]
fn payload_version(payload: &str) -> Option<i64> {
    let v: serde_json::Value = serde_json::from_str(payload).ok()?;
    v.get("version")?.as_i64()
}

/// Version LWW: higher integer `version` wins, remote on tie; a side
/// carrying a version beats a side without; neither falls back to
/// created-at LWW. Non-integer versions (string/float/huge) count as
/// absent.
#[cfg(feature = "platform-sync-fuzz")]
fn expected_version_lww<'a>(
    local: &'a OfflineQueueItem,
    remote: &'a OfflineQueueItem,
) -> &'a OfflineQueueItem {
    match (
        payload_version(&local.payload),
        payload_version(&remote.payload),
    ) {
        (Some(lv), Some(rv)) if lv > rv => local,
        (Some(_), Some(_)) => remote,
        (Some(_), None) => local,
        (None, Some(_)) => remote,
        (None, None) => expected_lww(local, remote),
    }
}

#[cfg(feature = "platform-sync-fuzz")]
fn status_rank(payload: &str) -> usize {
    let status = serde_json::from_str::<serde_json::Value>(payload)
        .ok()
        .and_then(|v| v.get("status").and_then(|s| s.as_str()).map(String::from))
        .unwrap_or_default();
    // active < pending < completed < voided < refunded; anything
    // else (missing, non-string, garbled) ranks below active.
    match status.as_str() {
        "active" => 1,
        "pending" => 2,
        "completed" => 3,
        "voided" => 4,
        "refunded" => 5,
        _ => 0,
    }
}

/// Sale LWW: most advanced status wins regardless of clock/version;
/// equal rank falls back to version LWW.
#[cfg(feature = "platform-sync-fuzz")]
fn expected_sale_lww<'a>(
    local: &'a OfflineQueueItem,
    remote: &'a OfflineQueueItem,
) -> &'a OfflineQueueItem {
    let (lr, rr) = (status_rank(&local.payload), status_rank(&remote.payload));
    if lr > rr {
        local
    } else if rr > lr {
        remote
    } else {
        expected_version_lww(local, remote)
    }
}

/// Assert a strategy returned exactly the reference winner and echoed
/// both inputs untouched.
#[cfg(feature = "platform-sync-fuzz")]
fn assert_exact(
    resolved: &ResolvedItem,
    local: &OfflineQueueItem,
    remote: &OfflineQueueItem,
    expected: &OfflineQueueItem,
    strategy: &str,
) {
    assert_eq!(
        resolved.local.as_ref(),
        Some(local),
        "{strategy}: local echo must be the input"
    );
    assert_eq!(
        resolved.remote.as_ref(),
        Some(remote),
        "{strategy}: remote echo must be the input"
    );
    assert_eq!(
        &resolved.winner, expected,
        "{strategy}: winner must be exactly the reference item"
    );
}

// ── Stock envelope reference ─────────────────────────────────────────

#[cfg(feature = "platform-sync-fuzz")]
fn is_envelope(value: &serde_json::Value) -> bool {
    value.get("merge_type").and_then(|m| m.as_str()) == Some("crdt_delta")
}

#[cfg(feature = "platform-sync-fuzz")]
fn push_side(side: &serde_json::Value, deltas: &mut Vec<serde_json::Value>) {
    if is_envelope(side) {
        collect_deltas(side, deltas);
    } else {
        deltas.push(side.clone());
    }
}

/// Lose-no-fact flattening: `local`, `remote`, `extra` (array or a
/// preserved non-array side), legacy `local_extra`/`remote_extra`,
/// then any residual top-level fields as one side.
#[cfg(feature = "platform-sync-fuzz")]
fn collect_deltas(envelope: &serde_json::Value, deltas: &mut Vec<serde_json::Value>) {
    for key in ["local", "remote"] {
        if let Some(side) = envelope.get(key) {
            push_side(side, deltas);
        }
    }
    if let Some(extra) = envelope.get("extra") {
        match extra.as_array() {
            Some(extras) => {
                for extra in extras {
                    push_side(extra, deltas);
                }
            }
            None => push_side(extra, deltas),
        }
    }
    for key in ["local_extra", "remote_extra"] {
        if let Some(side) = envelope.get(key) {
            push_side(side, deltas);
        }
    }
    if let Some(object) = envelope.as_object() {
        let residual: serde_json::Map<String, serde_json::Value> = object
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
            deltas.push(serde_json::Value::Object(residual));
        }
    }
}

#[cfg(feature = "platform-sync-fuzz")]
fn flatten(payload: &str) -> Vec<serde_json::Value> {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(payload) else {
        return vec![serde_json::Value::Null];
    };
    if !is_envelope(&value) {
        return vec![value];
    }
    let mut deltas = Vec::new();
    collect_deltas(&value, &mut deltas);
    deltas
}

/// Canonical identity of one leaf delta, per the documented
/// contract in `conflict.rs`: object keys sorted recursively
/// (array order is identity and is kept), integral floats folded
/// to the integer they equal (`10.0`, `1e1`, `-0.0` -> `10`, `10`,
/// `0`). The fold is exactness-checked both ways, so a large
/// integer and the nearest float (`9007199254740993` vs
/// `9007199254740992.0`) stay distinct facts — folding must never
/// merge two different quantities into one leaf.
#[cfg(feature = "platform-sync-fuzz")]
fn canonical_delta_key(delta: &serde_json::Value) -> String {
    fn write(value: &serde_json::Value, out: &mut String) {
        match value {
            serde_json::Value::Object(map) => {
                let mut keys: Vec<&String> = map.keys().collect();
                keys.sort();
                out.push('{');
                for (i, key) in keys.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(&serde_json::Value::String((*key).clone()).to_string());
                    out.push(':');
                    write(&map[*key], out);
                }
                out.push('}');
            }
            serde_json::Value::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write(item, out);
                }
                out.push(']');
            }
            serde_json::Value::Number(number) => write_number(number, out),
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

/// The exact envelope payload a stock merge of the pair must produce:
/// both sides flattened, canonically identical duplicates collapsed
/// keeping first occurrence, first two deltas in `local`/`remote`,
/// rest in `extra`.
#[cfg(feature = "platform-sync-fuzz")]
fn expected_stock_payload(local: &OfflineQueueItem, remote: &OfflineQueueItem) -> String {
    let mut deltas = flatten(&local.payload);
    deltas.extend(flatten(&remote.payload));
    let mut seen = std::collections::HashSet::new();
    deltas.retain(|delta| seen.insert(canonical_delta_key(delta)));

    let mut env = serde_json::Map::new();
    let mut extras = Vec::new();
    for (i, delta) in deltas.into_iter().enumerate() {
        match i {
            0 => {
                env.insert("local".to_string(), delta);
            }
            1 => {
                env.insert("remote".to_string(), delta);
            }
            _ => extras.push(delta),
        }
    }
    if !extras.is_empty() {
        env.insert("extra".to_string(), serde_json::Value::Array(extras));
    }
    env.insert(
        "merge_type".to_string(),
        serde_json::Value::String("crdt_delta".into()),
    );
    serde_json::Value::Object(env).to_string()
}

/// Canonical leaf identities carried by an envelope payload, in
/// slot order. Canonical, not verbatim: merging in the opposite
/// order keeps the other side's spelling of a respelled duplicate
/// (`10` vs `10.0`), so verbatim multisets would differ for a
/// merge that converged on exactly the same facts.
#[cfg(feature = "platform-sync-fuzz")]
fn envelope_leaves(payload: &str) -> Vec<String> {
    let v: serde_json::Value = serde_json::from_str(payload).expect("envelope parses");
    let mut leaves = Vec::new();
    for key in ["local", "remote"] {
        if let Some(side) = v.get(key) {
            leaves.push(canonical_delta_key(side));
        }
    }
    if let Some(extras) = v.get("extra").and_then(|e| e.as_array()) {
        leaves.extend(extras.iter().map(canonical_delta_key));
    }
    leaves
}

#[cfg(feature = "platform-sync-fuzz")]
fn check_pair_directed(local: &OfflineQueueItem, remote: &OfflineQueueItem) {
    assert_action_table_parity();
    // The pair itself (wire inputs can carry actions outside the
    // table) must be classified exactly as the reference says.
    for item in [local, remote] {
        assert_eq!(
            is_known_sync_action(&item.action),
            expected_known(&item.action),
            "known-action classification of {:?}",
            item.action
        );
        assert_eq!(
            conflict_entity(&item.action),
            expected_entity(&item.action),
            "conflict entity of {:?}",
            item.action
        );
    }
    // Every strategy directly, checked exactly: a strategy must be
    // total over arbitrary payloads even for an action family
    // dispatch would never route to it, and must pick the reference
    // winner — not merely avoid panicking.
    assert_exact(
        &resolve_lww(local, remote),
        local,
        remote,
        expected_lww(local, remote),
        "resolve_lww",
    );
    assert_exact(
        &resolve_version_lww(local, remote),
        local,
        remote,
        expected_version_lww(local, remote),
        "resolve_version_lww",
    );
    assert_exact(
        &resolve_sale_lww(local, remote),
        local,
        remote,
        expected_sale_lww(local, remote),
        "resolve_sale_lww",
    );

    // Stock merge: exact envelope, exact metadata, convergence.
    let stock = resolve_stock_crdt(local, remote);
    assert_eq!(stock.local.as_ref(), Some(local), "stock: local echo");
    assert_eq!(stock.remote.as_ref(), Some(remote), "stock: remote echo");
    assert_eq!(
        stock.winner.payload,
        expected_stock_payload(local, remote),
        "stock winner must carry every distinct leaf delta exactly once, in order"
    );
    // Whole winner, not a field list: the merged item is the local
    // item with payload, retry/`v` maxima, local-preferred
    // `last_error`, cleared `synced_at` and a fresh id. Comparing
    // whole means a field added to `OfflineQueueItem` later is
    // expected to carry the local value until the contract says
    // otherwise, instead of passing laundered because nobody
    // extended a field list here.
    let mut expected_winner = local.clone();
    expected_winner.payload = expected_stock_payload(local, remote);
    expected_winner.retry_count = local.retry_count.max(remote.retry_count);
    expected_winner.v = local.v.max(remote.v);
    expected_winner.last_error = local
        .last_error
        .clone()
        .or_else(|| remote.last_error.clone());
    expected_winner.synced_at = None;
    expected_winner.id = stock.winner.id.clone();
    assert_eq!(
        stock.winner, expected_winner,
        "stock: winner must be exactly the local item with merged payload/metadata"
    );
    assert!(!stock.winner.id.is_empty(), "stock: fresh id present");
    assert_ne!(
        stock.winner.id, local.id,
        "stock: winner id must not reuse the local row id"
    );
    assert_ne!(
        stock.winner.id, remote.id,
        "stock: winner id must not reuse the remote row id"
    );
    // Fresh per merge, not merely distinct from the inputs: a
    // deterministic derived id (local id plus a suffix, a payload
    // hash) is distinct from both inputs yet collides with the
    // winner row a repeat merge of the same pair inserts (crash
    // retry, a second replica merging the same conflict). The
    // repeat must mint a different id and otherwise reproduce the
    // winner exactly — merge determinism aside from the id.
    let repeated = resolve_stock_crdt(local, remote);
    assert_ne!(
        repeated.winner.id, stock.winner.id,
        "stock: repeat merge must mint a fresh winner id, not a derived one"
    );
    let mut repeated_winner = repeated.winner.clone();
    repeated_winner.id = stock.winner.id.clone();
    assert_eq!(
        repeated_winner, stock.winner,
        "stock: repeat merge must reproduce the winner (fresh id aside)"
    );

    // Convergence: merging in the opposite order carries the same
    // multiset of leaf deltas (slot order may differ).
    let swapped = resolve_stock_crdt(remote, local);
    let mut leaves = envelope_leaves(&stock.winner.payload);
    let mut swapped_leaves = envelope_leaves(&swapped.winner.payload);
    leaves.sort();
    swapped_leaves.sort();
    assert_eq!(
        leaves, swapped_leaves,
        "stock merge must converge to the same delta multiset either order"
    );

    // Cross-winner convergence: two replicas that merged in opposite
    // orders, then merge each other's winners, must absorb to
    // exactly the reference envelope of the two winners and keep
    // the local winner's metadata (retry/`v` maxima and
    // local-preferred `last_error` already agree between the
    // winners, so nothing may drift). Pairwise checks never present
    // two merged envelopes with winner metadata as the pair.
    let cross = resolve_stock_crdt(&stock.winner, &swapped.winner);
    assert_eq!(
        cross.local.as_ref(),
        Some(&stock.winner),
        "cross: local echo"
    );
    assert_eq!(
        cross.remote.as_ref(),
        Some(&swapped.winner),
        "cross: remote echo"
    );
    assert_eq!(
        cross.winner.payload,
        expected_stock_payload(&stock.winner, &swapped.winner),
        "cross-winner merge must reproduce the reference envelope"
    );
    let mut cross_winner = cross.winner.clone();
    cross_winner.id = stock.winner.id.clone();
    cross_winner.payload = stock.winner.payload.clone();
    assert_eq!(
        cross_winner, stock.winner,
        "cross-winner metadata must equal the local winner (fresh id and payload aside)"
    );
    assert_ne!(
        cross.winner.id, stock.winner.id,
        "cross: winner id must be fresh"
    );
    assert_ne!(
        cross.winner.id, swapped.winner.id,
        "cross: winner id must not reuse the swapped winner row id"
    );

    // No-growth over repeated self-merges, NOT string equality: a
    // malformed payload carrying a huge float (fuzz seeds
    // stock-float-drift / stock-float-oscillation: 46 nines, 60
    // fives) drifts by an ulp on every serde_json round-trip and can
    // oscillate forever. That is inside a delta shape the applier
    // refuses (a bare number is not a stock delta), so it is not a
    // production defect; what must NOT happen is delta growth —
    // converged replicas listing the same fact more times per merge.
    let mut current = stock.winner.clone();
    for _ in 0..3 {
        let next = resolve_stock_crdt(&current, &current).winner;
        assert_eq!(
            envelope_leaves(&next.payload).len(),
            envelope_leaves(&current.payload).len(),
            "stock self-merge must not grow the delta count"
        );
        current = next;
    }

    // Absorption: the merged winner re-presented with either
    // constituent (a converged replica that kept its original row)
    // must reproduce exactly the reference envelope of winner +
    // constituent and the winner's metadata — the constituent's
    // deltas are already in the winner, so no fact may be lost, and
    // the maxima/local fields the winner already carries must not
    // drift. No leaf-count ceiling here: in the float-drift corner
    // (stock-float-drift) the winner's leaf has drifted an ulp from
    // the constituent's original, so the two no longer dedupe and
    // the count legitimately grows by the drifted duplicate —
    // inside a bare-number shape the applier refuses, as the
    // self-merge comment above records. The exact reference
    // payload is the pin; it dedupes exactly as production must.
    for constituent in [local, remote] {
        let absorbed = resolve_stock_crdt(&stock.winner, constituent);
        assert_eq!(
            absorbed.local.as_ref(),
            Some(&stock.winner),
            "stock absorption: local echo"
        );
        assert_eq!(
            absorbed.remote.as_ref(),
            Some(constituent),
            "stock absorption: remote echo"
        );
        assert_eq!(
            absorbed.winner.payload,
            expected_stock_payload(&stock.winner, constituent),
            "stock absorption must reproduce the reference envelope"
        );
        let mut absorbed_winner = absorbed.winner.clone();
        absorbed_winner.id = stock.winner.id.clone();
        absorbed_winner.payload = stock.winner.payload.clone();
        assert_eq!(
            absorbed_winner, stock.winner,
            "stock absorption metadata must equal the winner (fresh id and payload aside)"
        );
        assert_ne!(
            absorbed.winner.id, stock.winner.id,
            "stock absorption: winner id must be fresh"
        );
        assert_ne!(
            absorbed.winner.id, constituent.id,
            "stock absorption: winner id must not reuse the constituent row id"
        );
    }

    // Dispatch, exactly: tenant mismatch, cross-entity pairs, and
    // unknown actions on either side quarantine to the local item;
    // otherwise the local action's family strategy decides.
    let resolved = resolve_conflict(local, remote);
    let quarantined = local.tenant_id != remote.tenant_id
        || expected_entity(&local.action) != expected_entity(&remote.action)
        || !expected_known(&local.action)
        || !expected_known(&remote.action);
    if quarantined {
        assert_exact(
            &resolved,
            local,
            remote,
            local,
            "resolve_conflict quarantine",
        );
    } else if local.action.starts_with("stock.") {
        // Stock dispatch produces the same merge as the direct call
        // (fresh id aside, so compare payload and metadata).
        assert_eq!(resolved.local.as_ref(), Some(local), "dispatch: local echo");
        assert_eq!(
            resolved.remote.as_ref(),
            Some(remote),
            "dispatch: remote echo"
        );
        // Every field, not payload/retry/`v` only: a dispatch path
        // laundering tenant/priority/origin/status/sale_id would
        // otherwise pass while the direct merge stayed correct.
        let mut dispatched = resolved.winner.clone();
        dispatched.id = stock.winner.id.clone();
        assert_eq!(
            dispatched, stock.winner,
            "stock dispatch must produce exactly the direct merge (fresh id aside)"
        );
        assert_ne!(
            resolved.winner.id, local.id,
            "stock dispatch: winner id must not reuse the local row id"
        );
        assert_ne!(
            resolved.winner.id, remote.id,
            "stock dispatch: winner id must not reuse the remote row id"
        );
        assert_ne!(
            resolved.winner.id, stock.winner.id,
            "stock dispatch: winner id must be fresh per merge, not derived"
        );
    } else {
        let expected = if local.action.starts_with("sale.")
            || matches!(
                local.action.as_str(),
                "complete_sale" | "void_sale" | "refund_sale" | "finalize_sale"
            ) {
            expected_sale_lww(local, remote)
        } else if local.action.starts_with("product.")
            || local.action.starts_with("category.")
            || local.action.starts_with("tax.")
            || local.action.starts_with("user.")
            || local.action.starts_with("staff.")
            || local.action.starts_with("location.")
            || local.action.starts_with("setting.")
            || local.action.starts_with("settings.")
            || local.action.starts_with("preference.")
        {
            expected_version_lww(local, remote)
        } else {
            // payment.recorded / customer.erased: known, own
            // entity, created-at LWW (remote wins ties).
            expected_lww(local, remote)
        };
        assert_exact(
            &resolved,
            local,
            remote,
            expected,
            "resolve_conflict dispatch",
        );
    }
}

/// Both orders, exactly: replicas presenting the same pair from
/// opposite sides must reach the oracle winner for their direction
/// (remote-wins-ties and quarantine are directional by contract, so
/// this pins each direction rather than demanding one winner), and
/// an item resolved against itself must come back itself — a
/// converged replica re-presenting its own row must not drift.
#[cfg(feature = "platform-sync-fuzz")]
fn check_pair(local: &OfflineQueueItem, remote: &OfflineQueueItem) {
    check_pair_directed(local, remote);
    check_pair_directed(remote, local);
    for item in [local, remote] {
        assert_exact(
            &resolve_lww(item, item),
            item,
            item,
            item,
            "resolve_lww idempotent",
        );
        assert_exact(
            &resolve_version_lww(item, item),
            item,
            item,
            item,
            "resolve_version_lww idempotent",
        );
        assert_exact(
            &resolve_sale_lww(item, item),
            item,
            item,
            item,
            "resolve_sale_lww idempotent",
        );
        if !item.action.starts_with("stock.") {
            // Stock dispatch merges into a fresh envelope by design;
            // its self-merge is pinned by the no-growth check above.
            assert_exact(
                &resolve_conflict(item, item),
                item,
                item,
                item,
                "resolve_conflict idempotent",
            );
        }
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
