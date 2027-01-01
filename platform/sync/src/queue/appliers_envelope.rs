//! Envelope/effect-key derivation for the remote-effect appliers: CRDT
//! envelope delta flattening, canonical JSON, and the per-action effect key
//! the receipt is pre-checked against, split out of `appliers.rs`
//! (2026-12-25, per-file size budget). Behaviour-preserving move only.

use kasirmu_core::error::CoreError;
use serde_json::Value;

/// The EFFECT a remote item will have, derived from its action and payload (C3).
///
/// `sync_applied_items` records DELIVERY: `item_id` proves this item arrived
/// once, and nothing about the mutation it caused. A redelivery of the same
/// mutation under a DIFFERENT item id is therefore invisible to an item-keyed
/// receipt, and the mutation is applied a second time — a second stock
/// deduction. The effect key is the identity of the mutation itself, and it is
/// this function — not the arms — that names it, because the receipt is
/// pre-checked BEFORE the item is applied, so the key must be derivable
/// without applying it.
///
/// One key per arm, and the identity is always the one the originator minted:
///
/// - `complete_sale`   → `sale:<sale_id>:deduct`
/// - `finalize_sale`   → `sale:<sale_id>:finalize`
/// - `void_sale`       → `sale:<sale_id>:void`
/// - `refund_sale`     → `refund:<refund_id>`
/// - `payment.recorded`→ `payment:<payment_id>`
/// - `stock.movement`  → `stock_movement:<movement_id>`
/// - `product.created` → `product:<sku>:create`
/// - `product.deleted` → `product:<sku>:delete`
/// - `customer.erased` → `customer:<id>:erase`
/// - `location.created` → `location:<id>:create`
/// - `location.deleted` → `location:<id>:delete`
///
/// `settings.update` / `settings.change` and `location.updated`
/// deliberately name NO effect (see the arms below): successive
/// writes to the same row are distinct effects.
///
/// TWO ARMS CANNOT CARRY A SINGLE KEY, and they return `None` rather than a
/// fabricated one:
///
/// - `stock.adjusted` — `StockAdjustmentPayload` is `{sku, delta, location_id}`
///   with no id, and two genuinely distinct identical deltas ARE two effects
///   (`adjust_stock` is not idempotent by design). Any key invented from the
///   sku and delta would silently swallow the second, legitimate one.
/// - a stock action under the `crdt_delta` envelope — one item carrying the
///   sub-effects of a merge, so no single originator id describes it. ADR-78
///   keys that receipt on the merged payload itself instead (see
///   `merged_stock_effect_key`): the winner id is minted fresh per merge, so
///   only the payload can recognise a redelivered union.
///
/// A `None` key stays SQL NULL: the partial unique index ignores NULL, so
/// these rows behave exactly as they did before C3 — recorded per delivery —
/// and can never collide with each other.
///
/// A payload whose identity field is absent or unreadable yields `None` rather
/// than an error: the arm itself is the authority on malformed payloads and
/// reports them with its own message, so this function must not shadow that.
/// The ordered, DEDUPLICATED leaf deltas a stock envelope carries.
///
/// The four stock arms in `crate::queue` (stock.adjusted and stock.movement,
/// in both the atomic and legacy dispatchers) must apply the SAME set of
/// facts, so the walk lives here once rather than four times.
///
/// A plain (non-envelope) payload yields itself. A `crdt_delta` envelope
/// yields `local`, `remote`, then each entry of its `extra` array (the
/// surplus a flattened re-merge carries), then any legacy
/// `local_extra` / `remote_extra` sides, then any residual top-level
/// fields as one side (see below). Exact duplicates are collapsed,
/// keeping first occurrence: a re-merge of a row with itself repeats every
/// delta, and the appliers are not all idempotent — `adjust_stock` appends a
/// fresh mutation, so applying the repeats would double-count. Two
/// independent adjustments arrive on the distinct local/remote sides and stay
/// distinct (a `stock.adjusted` delta carries no id, so content is its only
/// identity).
///
/// A `Value::Null` SIDE (in a `crdt_delta` envelope) is skipped: a null side
/// is "this replica had no fact to offer" (both inputs unparseable, or one
/// side unparseable), which is normal in a merge and must not abort the
/// apply. A non-envelope payload is emitted verbatim, so a top-level null
/// still reaches the arm's deserialiser and is reported as the malformed
/// item it is.
///
/// A side that is itself a `crdt_delta` envelope (an old row from
/// before the conflict depth guard, or a peer that wrapped a merge
/// twice) FLATTENS recursively, exactly as the conflict walk flattens
/// it on re-merge: pushed verbatim, a nested hybrid side deserialised
/// as just its own `{sku, delta}` and its inner deltas were silently
/// dropped while the delivery receipted, and a plain nested side
/// quarantined whole, losing its valid siblings too (measured
/// 2026-12-29). Recursion depth is bounded by the JSON parser's own
/// nesting limit, as in the conflict walk. Flattening also makes the
/// ADR-78 effect key name the same union whether it arrives nested or
/// flattened, so a replay in the other shape dedupes instead of
/// double-applying.
///
/// A present but non-array `extra` REFUSES the whole envelope: the only
/// producer (`resolve_stock_crdt`) writes `extra` as an array of surplus
/// deltas, so any other shape is payload drift. Reading it as "no surplus"
/// silently dropped whatever fact it carried and receipted the delivery
/// as applied (measured 2026-12-25, `Ok(true)` with the extra delta
/// lost). Permanent Validation, before any side lands, so the item
/// quarantines visibly instead of losing a stock movement.
pub(super) fn envelope_deltas(payload: &Value) -> Result<Vec<Value>, CoreError> {
    let is_envelope = payload.get("merge_type").and_then(|m| m.as_str()) == Some("crdt_delta");
    if !is_envelope {
        return Ok(vec![payload.clone()]);
    }
    let mut out: Vec<Value> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    collect_envelope_deltas(payload, &mut seen, &mut out)?;
    Ok(out)
}

/// Push one envelope side onto `out`, flattening it first if it is
/// itself an envelope (see `envelope_deltas`). Null sides carry
/// nothing and are skipped at every level; exact duplicates collapse
/// across levels, keeping first occurrence.
fn push_envelope_side(
    side: &Value,
    seen: &mut std::collections::HashSet<String>,
    out: &mut Vec<Value>,
) -> Result<(), CoreError> {
    if side.is_null() {
        return Ok(());
    }
    if side.get("merge_type").and_then(|m| m.as_str()) == Some("crdt_delta") {
        return collect_envelope_deltas(side, seen, out);
    }
    // The dedup key is the CANONICAL form, not the verbatim side: two
    // spellings of the same side (key order, numeric spelling) are one
    // fact, and keying on the verbatim text let a respelled repeat
    // through to apply twice inside one envelope.
    let mut canonical = String::default();
    write_canonical_json(side, &mut canonical);
    if seen.insert(canonical) {
        out.push(side.clone());
    }
    Ok(())
}

/// The slot walk for one envelope level: `local`, `remote`, each
/// `extra` entry, legacy `local_extra` / `remote_extra`, then any
/// residual top-level fields as one side. A non-array `extra` at any
/// level refuses the whole envelope before any side lands.
fn collect_envelope_deltas(
    payload: &Value,
    seen: &mut std::collections::HashSet<String>,
    out: &mut Vec<Value>,
) -> Result<(), CoreError> {
    for key in ["local", "remote"] {
        if let Some(side) = payload.get(key) {
            push_envelope_side(side, seen, out)?;
        }
    }
    if let Some(extra) = payload.get("extra") {
        let Some(extras) = extra.as_array() else {
            return Err(CoreError::Validation {
                field: "payload",
                message: "invalid pull payload: crdt_delta extra must be an array of deltas"
                    .to_string(),
            });
        };
        for extra in extras {
            push_envelope_side(extra, seen, out)?;
        }
    }
    // Legacy keys, kept for rows written before `extra` existed. The
    // conflict walk preserves them on re-merge; reading only the known
    // slots here dropped them on a direct pull and receipted the
    // delivery, losing the movement (measured 2026-12-29).
    for key in ["local_extra", "remote_extra"] {
        if let Some(side) = payload.get(key) {
            push_envelope_side(side, seen, out)?;
        }
    }
    // Any other top-level field is preserved as one residual side
    // rather than dropped, mirroring the conflict walk: a hybrid
    // envelope carrying its own `{sku, delta}` is carrying a further
    // stock fact, and an unknown key from a newer client may carry
    // facts this build cannot read. Dropping either lost a movement
    // silently while the delivery receipted as applied (measured
    // 2026-12-29). As a side, the hybrid delta applies as the plain
    // delta it is, and an unreadable residual reaches the arm's
    // deserialiser, which refuses the whole envelope visibly before
    // the receipt. The residual never carries `merge_type` (a known
    // key), so it cannot re-nest.
    if let Some(object) = payload.as_object() {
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
            push_envelope_side(&Value::Object(residual), seen, out)?;
        }
    }
    Ok(())
}

/// Canonical JSON for hashing: object keys sorted recursively, so key
/// order and whitespace — serialisation, not meaning — cannot mint a
/// second identity for the same merged payload. Numbers are canonical
/// too (see `write_canonical_number`): a relay that re-serialises
/// through a float-typed layer respells `10` as `10.0`/`1e1`, and
/// hashing the verbatim text made that redelivery miss its receipt
/// and apply the union a second time (measured 2026-12-30).
fn write_canonical_json(value: &Value, out: &mut String) {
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
                write_canonical_json(&map[*key], out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_canonical_json(item, out);
            }
            out.push(']');
        }
        Value::Number(number) => write_canonical_number(number, out),
        other => out.push_str(&other.to_string()),
    }
}

/// The dedup identity of one enqueue payload: the canonical form
/// above, or `None` for a payload that is not a JSON object (the
/// only shape an enqueue door accepts, so a legacy row in any other
/// shape cannot be the same effect). The enqueue dedup fallback in
/// `queue.rs` compares identities through here because the core
/// door's canonicalisation sorts keys but writes numbers verbatim —
/// `10` and `10.0` stay distinct bytes there, so comparing those
/// bytes let a respelled legacy row queue the same effect twice.
pub(super) fn canonical_payload_identity(payload: &str) -> Option<String> {
    let value: Value = serde_json::from_str(payload).ok()?;
    if !value.is_object() {
        return None;
    }
    let mut identity = String::with_capacity(payload.len());
    write_canonical_json(&value, &mut identity);
    Some(identity)
}

/// One canonical spelling per numeric VALUE: integers verbatim (every
/// legitimate producer emits i64 quantities, so existing keys are
/// byte-identical), integral floats folded to the integer they equal
/// (`10.0`, `1e1`, `-0.0` -> `10`, `10`, `0`), and non-integral floats
/// in serde_json shortest round-trip form, which depends only on the
/// f64 value, never on the input spelling. The fold is exactness-
/// checked both ways, so a large integer and the nearest float
/// (9007199254740993 vs 9007199254740992.0) stay distinct identities —
/// folding must never merge two different quantities into one receipt.
fn write_canonical_number(number: &serde_json::Number, out: &mut String) {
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

/// ADR-78 / G3.4: the receipt key for a MERGED stock payload.
///
/// `resolve_stock_crdt` mints a fresh winner id for every merge — a
/// deliberate pin (`crdt_merge_mints_a_fresh_winner_id_each_call`), because
/// callers deduping on the winner id would silently drop a delta if the id
/// were deterministic. The gap that leaves is receiving-side: the same
/// union redelivered under a new id (the originator receiving its own
/// deltas back) was applied again. So the effect is named by the payload:
/// `stock-merge:<sku>:<sha256 of the canonical merged deltas>`, where the
/// deltas are the deduplicated set `envelope_deltas` would apply, sorted
/// so slot order (local/remote/extra) is not identity either. A genuine
/// re-merge — both sides moved again, a different union — hashes
/// differently and applies; a semantically identical later merge dedupes,
/// which is correct: the effect is the same. Flat (non-envelope) deltas
/// keep no key: two distinct identical adjustments are two effects.
fn merged_stock_effect_key(action: &str, payload: &Value) -> Option<String> {
    if action != "stock.adjusted" && action != "stock.movement" {
        return None;
    }
    let deltas = envelope_deltas(payload).ok()?;
    if deltas.is_empty() {
        return None;
    }
    let mut canonical: Vec<String> = deltas
        .iter()
        .map(|delta| {
            let mut text = String::default();
            write_canonical_json(delta, &mut text);
            text
        })
        .collect();
    canonical.sort();
    canonical.dedup();
    use sha2::Digest;
    let digest = sha2::Sha256::digest(canonical.join("\n").as_bytes());
    let hash: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    // The readable sku prefix is canonical too — the smallest sku the
    // union carries, never the first delta in slot order. Reading it
    // from the first slot made a multi-sku union merged with its
    // sides swapped mint a different key over the same hash, so the
    // receipt missed and both deltas applied again. The minimum
    // leaves every single-sku key byte-identical to the old form.
    let sku = deltas
        .iter()
        .filter_map(|delta| {
            delta
                .get("sku")
                .or_else(|| delta.get("item_id"))
                .and_then(|v| v.as_str())
                .filter(|v| !v.trim().is_empty())
        })
        .min()
        .unwrap_or("-");
    Some(format!("stock-merge:{sku}:{hash}"))
}

pub(super) fn remote_effect_key(action: &str, payload: &str) -> Option<String> {
    let value: Value = serde_json::from_str(payload).ok()?;
    // The CRDT merge envelope carries the sub-effects of one union in one
    // item; ADR-78 names that effect by its payload hash, not by the fresh
    // winner id it arrived under.
    let is_crdt_envelope = value.get("merge_type").and_then(|m| m.as_str()) == Some("crdt_delta");
    if is_crdt_envelope && let Some(key) = merged_stock_effect_key(action, &value) {
        return Some(key);
    }
    // An EMPTY identity field names no effect: keying the receipt on it
    // would make every such item share one effect key (`stock_movement:`,
    // `refund:`), suppressing later distinct effects as redeliveries.
    // A whitespace-PADDED identity names no real effect either: the
    // arms refuse it as payload drift, so keying a receipt on the
    // padded spelling would name an effect that can never legitimately
    // apply. The arms refuse both shapes themselves; this keeps the
    // receipt honest even for an arm that does not.
    let field = |name: &str| -> Option<&str> {
        value
            .get(name)
            .and_then(|v| v.as_str())
            .filter(|v| !v.trim().is_empty() && v.trim() == *v)
    };
    match action {
        "complete_sale" => Some(format!("sale:{}:deduct", field("sale_id")?)),
        "finalize_sale" => Some(format!("sale:{}:finalize", field("sale_id")?)),
        "void_sale" => Some(format!("sale:{}:void", field("sale_id")?)),
        "refund_sale" => Some(format!("refund:{}", field("id")?)),
        "payment.recorded" => Some(format!("payment:{}", field("id")?)),
        "stock.movement" if !is_crdt_envelope => Some(format!("stock_movement:{}", field("id")?)),
        "product.created" => Some(format!("product:{}:create", field("sku")?)),
        "product.deleted" => Some(format!("product:{}:delete", field("sku")?)),
        "customer.erased" => Some(format!("customer:{}:erase", field("customer_id")?)),
        "location.created" => Some(format!("location:{}:create", field("id")?)),
        "location.deleted" => Some(format!("location:{}:delete", field("id")?)),
        // NOT keyed by the location id, for the same reason settings
        // are not keyed by name below: the arm upserts the whole
        // profile, so each update is a distinct effect on that row —
        // a rename, then a rename back, are two effects, and a
        // `location:<id>:update` key would apply only the first and
        // silently drop the rest. The create/delete keys above are
        // safe because each names a once-per-row-identity transition
        // the receipt must not replay; delivery-level dedup by item
        // id is the honest receipt for updates.
        "location.updated" => None,
        // NOT keyed by the setting's NAME. The arm writes the VALUE
        // (`set_with_policy` overwrites the row), so each update is a distinct
        // effect on that value, not a repeat of the first write: two terminals
        // setting the same key to different values are two effects, and a
        // third change back to an earlier value is a THIRD effect, not a repeat
        // of the first. A `setting:<key>` key made the pull apply only the
        // first of them and silently drop the rest (SETTINGS-SYNC-LAST-WRITE-
        // LOST-01, measured) — the newer value never landed on any terminal.
        // Delivery-level dedup by item id is the honest receipt here; the
        // arm's own ingest policy decides staleness.
        "settings.update" | "settings.change" => None,
        // A flat stock.adjusted, an envelope with no deltas to name, and
        // any unknown action: no single effect to name (see the doc
        // comment). A merged stock envelope returned its payload-hash key
        // above.
        _ => None,
    }
}
