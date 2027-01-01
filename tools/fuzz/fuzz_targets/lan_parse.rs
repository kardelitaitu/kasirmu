//! Fuzz target for LAN wire-line parsing (`kasirmu-lan`).
//!
//! Every byte a LAN peer sends lands in one of these parsers before
//! any trust decision: `LanEvent::parse` (table/kds/crdt typed events
//! or raw JSON), and `event_station_scope`, whose inner `ScopeProbe`
//! deserialization decides which peers a KDS line is delivered to
//! (fail-open: unparsable means deliver to all). `should_deliver`
//! composes the probe with a subscription. All of them must be total
//! over arbitrary peer text: no panic, and the fail-open contract
//! must hold (a line with no readable scope is delivered).
//!
//! The peer `DiscoverMsg` deserialization
//! (`{"op":"discover",...}`, a private struct in `peer.rs`) is
//! reached through the doc-hidden `fuzz_parse_discover_msg` seam,
//! which runs the same deserialize + `op` check + subscription
//! normalisation phase 1 runs.
//!
//! Oracles are exact, not no-panic: discarding results would let
//! regressions pass forever as long as nothing crashed — a
//! `should_deliver` that always delivers (station filter dead), an
//! `event_station_scope` that reads the wrong field and reports an
//! empty broadcast scope for every KDS line, a discover normaliser
//! that stops dropping padded/oversized identities (replay-queue
//! identity sharing, unbounded retained station list), or a typed
//! parse that swaps families. So this target asserts:
//!
//! - delivery is an iff: a station-scoped peer receives a line
//!   exactly when the scope is unreadable/empty (fail open) or
//!   intersects its station ids / device id, probed with
//!   subscriptions built from the line's own scope (member,
//!   non-member, and device-id-only match);
//! - a typed KDS event's scope equals its own `stations` verbatim,
//!   and (guarded against duplicate-key / escaped-key spellings a
//!   `serde_json::Value` probe cannot see) the scope of any
//!   `kds.`-prefixed JSON line equals the line's `stations` field
//!   exactly — absent means `Some([])`, an array of strings means
//!   that array, anything else means `None` (fail open);
//! - typed table/kds/crdt events round-trip: re-serialising and
//!   re-parsing yields the same family and tag (and stations);
//! - the discover verdict itself, both ways: a line the independent
//!   reading calls a well-formed discover must be accepted, and one
//!   with a missing/wrong `op`, a non-bool `want_*`, a non-array or
//!   mixed-type `station_ids`, or a non-string `device_id` must be
//!   refused (discarding refusals would let a parser that started
//!   refusing every valid discover pass forever);
//! - the typed verdict itself, both ways: a `{"type":"<known tag>"`
//!   line whose scalar fields all satisfy the variant's schema must
//!   parse typed (deleting or renaming a variant, or making an
//!   optional field required, must not silently demote it to
//!   `RawJson`), and one violating the schema (missing required
//!   field, wrong-typed field) must fall back to `RawJson` (a
//!   plausible-default regression must not invent the field);
//! - scalar payload fidelity: every scalar field present on a typed
//!   line reappears verbatim in the re-serialisation, and
//!   re-serialising the re-parse is byte-identical;
//! - absent-field defaults materialise exactly as documented: an
//!   absent optional re-serialises as `null`, an absent defaulted
//!   string/bool/stations as `""`/`false`/`[]`, and an absent
//!   `lease_ttl_ms` as 300000 (a default silently becoming `0`
//!   would expire every lease on arrival while every present-field
//!   check still passed);
//! - nested payload fidelity, input to first serialisation (byte
//!   idempotence alone cannot see a field dropped on the first
//!   parse): `items`/`batch` element counts and each element's
//!   known scalar fields survive verbatim, nested defaults
//!   materialise (`tenant_id` -> `"default"`, envelope `v` -> 1,
//!   `modifiers` -> `[]`), and a `table` object's known scalar
//!   fields survive verbatim;
//! - metamorphic demotion: a typed event's own serialisation with
//!   trailing garbage appended, or truncated by one byte, must
//!   demote to `RawJson` (and a KDS line's scope must fail open) —
//!   a parser that started accepting a prefix of a frame would
//!   otherwise pass every whole-line check; the same metamorphic
//!   refusal holds for an accepted discover line (trailing
//!   garbage, a second object, one-byte truncation, or a BOM
//!   prefix must refuse — the `Value` verdict oracle abstains on
//!   lines `Value` itself cannot parse, so without this a
//!   prefix-accepting discover parser would pass), and a BOM
//!   prefix must demote a typed wire line and fail its scope open;
//! - duplicate and escaped key spellings are adjudicated, not
//!   skipped: a repeated known top-level key (plain or `\uXXXX`
//!   escaped) must refuse a discover line, demote a typed line to
//!   `RawJson`, and fail the station scope open, while an escaped
//!   spelling of a known key must be read as that key and duplicate
//!   unknown keys stay accepted (the struct deserializers ignore
//!   unknown fields, duplicates included);
//! - nested payload verdicts, both ways: a non-empty `items` /
//!   `batch` array or a `table` object is adjudicated against the
//!   nested struct schema (Option fields such as an item's
//!   `course` / a queue item's `last_error` absent-or-null, integer
//!   vs float
//!   quantities, the `status` / `priority` enum spellings, the `v`
//!   u32 bound, and repeated known nested keys however spelled), so
//!   a valid ticket/batch/table demoting to `RawJson` — or a
//!   malformed one parsing typed and inventing fields — fails here
//!   instead of passing as no-panic;
//! - padding asymmetry between the doors: typed/scope parsing
//!   trims Unicode whitespace (a CRLF- or NBSP-padded KDS line
//!   keeps its type and station scope), while discover accepts
//!   only JSON whitespace padding (CRLF yes, NBSP/BOM no);
//! - an accepted discover line's `want_queue` / `want_tables` and
//!   normalised subscription equal an independent `Value`-based
//!   reading of the wire fields run through the documented
//!   normalisation (device id 1..=128 bytes, at most 64 stations of
//!   1..=128 bytes, strict identity spelling — no whitespace or
//!   control characters — malformed entries dropped, no signal
//!   means no subscription).
//!
//! Input is capped at 65535 bytes — the largest frame the LAN
//! transport admits — and decoded lossily: `LanEvent::parse` takes
//! `&str`, so the UTF-8 boundary is the transport's, not the
//! parser's. Besides the input verbatim, the harness also feeds
//! prefix-forced variants (`{"type":"kds.` / `table.` / `crdt.` +
//! input) so mutations reach the typed deserializers and the
//! ScopeProbe instead of dying on the tag-prefix check, plus a
//! subscription built from the input for `should_deliver`.
//!
//! Requires the `kasirmu-lan-fuzz` feature:
//!   `cargo fuzz run --features kasirmu-lan-fuzz lan_parse`
//! Seed corpus: `corpus/lan_parse/`.

#![no_main]

use libfuzzer_sys::fuzz_target;

#[cfg(feature = "kasirmu-lan-fuzz")]
use kasirmu_lan::{
    LanEvent, PeerSubscription, event_station_scope, fuzz_parse_discover_msg, should_deliver,
};

mod lan_parse_nested;

#[cfg(feature = "kasirmu-lan-fuzz")]
use lan_parse_nested::{RawTree, check_nested_fidelity, nested_ok};

/// Strict identity spelling, mirroring `foundation::identity::
/// classify_identity` as applied by `subscription_from_wire`:
/// non-empty, no whitespace, no control characters.
#[cfg(feature = "kasirmu-lan-fuzz")]
fn strict_identity(id: &str) -> bool {
    !id.is_empty() && !id.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// The delivery contract as an iff, given a subscription and the
/// line's already-read station scope.
#[cfg(feature = "kasirmu-lan-fuzz")]
fn expected_delivery(subscription: Option<&PeerSubscription>, scope: Option<&Vec<String>>) -> bool {
    let Some(sub) = subscription else {
        return true;
    };
    if sub.station_ids.is_empty() {
        return true;
    }
    match scope {
        None => true,
        Some(stations) if stations.is_empty() => true,
        Some(stations) => stations.iter().any(|target| {
            sub.station_ids.iter().any(|mine| mine == target)
                || sub.device_id.as_deref() == Some(target.as_str())
        }),
    }
}

/// Decoded top-level keys of a JSON object line, in wire order,
/// duplicates included. This is the one reading a `serde_json::Value`
/// probe cannot give: `Value` collapses duplicate keys (last wins)
/// and forgets escaped spellings, while the struct deserializers
/// refuse a repeated known field however it is spelled and read an
/// escaped known key as that field. Nested objects' keys are not
/// top-level and never counted. `None` when the line is not a
/// scannable object (callers only consult this after a `Value`
/// parse succeeded, so `None` there means abstain, never guess).
#[cfg(feature = "kasirmu-lan-fuzz")]
fn top_level_keys(line: &str) -> Option<Vec<String>> {
    let bytes = line.as_bytes();
    let mut i = 0usize;
    let skip_ws = |i: &mut usize| {
        while *i < bytes.len() && matches!(bytes[*i], b' ' | b'\t' | b'\n' | b'\r') {
            *i += 1;
        }
    };
    // Decode one JSON string token starting at the opening quote.
    fn scan_string(bytes: &[u8], i: &mut usize) -> Option<String> {
        if bytes.get(*i) != Some(&b'"') {
            return None;
        }
        *i += 1;
        let mut out = String::default();
        loop {
            let byte = *bytes.get(*i)?;
            *i += 1;
            match byte {
                b'"' => return Some(out),
                b'\\' => {
                    let esc = *bytes.get(*i)?;
                    *i += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let hex = |bytes: &[u8], i: &mut usize| -> Option<u32> {
                                let mut value = 0u32;
                                for _ in 0..4 {
                                    let digit = (*bytes.get(*i)? as char).to_digit(16)?;
                                    value = value * 16 + digit;
                                    *i += 1;
                                }
                                Some(value)
                            };
                            let unit = hex(bytes, i)?;
                            if (0xD800..0xDC00).contains(&unit) {
                                // High surrogate: a low one must follow.
                                if bytes.get(*i) != Some(&b'\\') || bytes.get(*i + 1) != Some(&b'u')
                                {
                                    return None;
                                }
                                *i += 2;
                                let low = hex(bytes, i)?;
                                if !(0xDC00..0xE000).contains(&low) {
                                    return None;
                                }
                                let code = 0x10000 + ((unit - 0xD800) << 10) + (low - 0xDC00);
                                out.push(char::from_u32(code)?);
                            } else {
                                out.push(char::from_u32(unit)?);
                            }
                        }
                        _ => return None,
                    }
                }
                0x00..=0x1F => return None,
                _ => {
                    // Copy the whole UTF-8 scalar, not one byte.
                    let start = *i - 1;
                    let width = if byte < 0x80 {
                        1
                    } else if byte >= 0xF0 {
                        4
                    } else if byte >= 0xE0 {
                        3
                    } else {
                        2
                    };
                    let end = start + width;
                    out.push_str(std::str::from_utf8(bytes.get(start..end)?).ok()?);
                    *i = end;
                }
            }
        }
    }
    // Skip one JSON value (structure only; validity is the Value
    // parse's job, already done by the caller).
    fn skip_value(bytes: &[u8], i: &mut usize) -> Option<()> {
        let mut depth = 0usize;
        loop {
            let byte = *bytes.get(*i)?;
            match byte {
                b'"' => {
                    scan_string(bytes, i)?;
                }
                b'{' | b'[' => {
                    depth += 1;
                    *i += 1;
                }
                b'}' | b']' => {
                    if depth == 0 {
                        return Some(());
                    }
                    depth -= 1;
                    *i += 1;
                    if depth == 0 {
                        return Some(());
                    }
                }
                b',' if depth == 0 => return Some(()),
                _ => *i += 1,
            }
        }
    }

    skip_ws(&mut i);
    if bytes.get(i) != Some(&b'{') {
        return None;
    }
    i += 1;
    let mut keys = Vec::new();
    skip_ws(&mut i);
    if bytes.get(i) == Some(&b'}') {
        return Some(keys);
    }
    loop {
        skip_ws(&mut i);
        keys.push(scan_string(bytes, &mut i)?);
        skip_ws(&mut i);
        if bytes.get(i) != Some(&b':') {
            return None;
        }
        i += 1;
        skip_ws(&mut i);
        skip_value(bytes, &mut i)?;
        skip_ws(&mut i);
        match bytes.get(i) {
            Some(b',') => i += 1,
            Some(b'}') => return Some(keys),
            _ => return None,
        }
    }
}

/// Whether `keys` repeats any of `known` (decoded spellings, so an
/// escaped repeat counts exactly like a plain one).
#[cfg(feature = "kasirmu-lan-fuzz")]
pub(crate) fn repeats_known(keys: &[String], known: &[&str]) -> bool {
    known
        .iter()
        .any(|name| keys.iter().filter(|key| key.as_str() == *name).count() > 1)
}

/// Whether a discover line must be accepted, by an independent
/// reading of the wire shape. A repeated known key — plain or
/// escaped spelling — must be refused (the struct deserializer
/// refuses duplicates even though `Value` keeps the last); an
/// escaped known key reads as that key. `None` only when JSON
/// `Value` itself refuses (an unknown field may carry a number
/// `Value` rejects but the struct's ignored-any path accepts).
#[cfg(feature = "kasirmu-lan-fuzz")]
fn discover_expected_accept(line: &str) -> Option<bool> {
    let value = serde_json::from_str::<serde_json::Value>(line).ok()?;
    let Some(object) = value.as_object() else {
        return Some(false);
    };
    let keys = top_level_keys(line)?;
    if repeats_known(
        &keys,
        &[
            "op",
            "want_queue",
            "want_tables",
            "station_ids",
            "device_id",
        ],
    ) {
        return Some(false);
    }
    if object.get("op").and_then(|op| op.as_str()) != Some("discover") {
        return Some(false);
    }
    for key in ["want_queue", "want_tables"] {
        match object.get(key) {
            None | Some(serde_json::Value::Bool(_)) => {}
            Some(_) => return Some(false),
        }
    }
    match object.get("station_ids") {
        None => {}
        Some(serde_json::Value::Array(items)) if items.iter().all(|item| item.is_string()) => {}
        Some(_) => return Some(false),
    }
    match object.get("device_id") {
        None | Some(serde_json::Value::Null) | Some(serde_json::Value::String(_)) => {}
        Some(_) => return Some(false),
    }
    Some(true)
}

/// Scalar field kinds in the typed-event schemas, for the exact
/// typed-verdict and payload-fidelity oracles.
#[cfg(feature = "kasirmu-lan-fuzz")]
#[derive(Clone, Copy)]
pub(crate) enum FieldKind {
    /// Required string.
    ReqStr,
    /// `Option<String>`: absent, null, or string.
    OptStr,
    /// `#[serde(default)] String`: absent or string, never null.
    DefStr,
    /// `#[serde(default)] bool`: absent or bool.
    DefBool,
    /// `Option<i64>`: absent, null, or integer.
    OptI64,
    /// Defaulted `u64`: absent or non-negative integer.
    DefU64,
    /// `#[serde(default)] Vec<String>`: absent or string array.
    Stations,
    /// Required `i64`.
    ReqI64,
    /// `#[serde(default)] i64`: absent or integer.
    DefI64,
    /// Required `f64`: any JSON number (integer spellings included).
    ReqF64,
    /// Required `bool`.
    ReqBool,
    /// Defaulted `u32` (sync envelope `v`): absent or bounded.
    DefU32,
    /// Required queue-item `status`: the snake_case enum spellings.
    ReqStatus,
    /// Defaulted queue-item `priority`: absent, or the PascalCase
    /// unit-variant spellings the derive emits (`Critical` /
    /// `Normal` / `Low` — lowercase is a different wire and refuses).
    DefPriority,
}

#[cfg(feature = "kasirmu-lan-fuzz")]
pub(crate) fn kind_ok(kind: FieldKind, value: Option<&serde_json::Value>) -> bool {
    use serde_json::Value;
    match (kind, value) {
        (FieldKind::ReqStr, Some(Value::String(_))) => true,
        (FieldKind::OptStr, None | Some(Value::Null) | Some(Value::String(_))) => true,
        (FieldKind::DefStr, None | Some(Value::String(_))) => true,
        (FieldKind::DefBool, None | Some(Value::Bool(_))) => true,
        (FieldKind::OptI64, None | Some(Value::Null)) => true,
        (FieldKind::OptI64, Some(value)) => value.is_i64(),
        (FieldKind::DefU64, None) => true,
        (FieldKind::DefU64, Some(value)) => value.is_u64(),
        (FieldKind::Stations, None) => true,
        (FieldKind::Stations, Some(Value::Array(items))) => {
            items.iter().all(|item| item.is_string())
        }
        (FieldKind::ReqI64, Some(value)) => value.is_i64(),
        (FieldKind::DefI64, None) => true,
        (FieldKind::DefI64, Some(value)) => value.is_i64(),
        (FieldKind::ReqF64, Some(value)) => value.is_number(),
        (FieldKind::ReqBool, Some(Value::Bool(_))) => true,
        (FieldKind::DefU32, None) => true,
        (FieldKind::DefU32, Some(value)) => {
            value.as_u64().is_some_and(|v| v <= u64::from(u32::MAX))
        }
        (FieldKind::ReqStatus, Some(Value::String(status))) => {
            matches!(status.as_str(), "pending" | "synced" | "failed")
        }
        (FieldKind::DefPriority, None) => true,
        (FieldKind::DefPriority, Some(Value::String(priority))) => {
            matches!(priority.as_str(), "Critical" | "Normal" | "Low")
        }
        _ => false,
    }
}

/// Scalar schema per known tag. Nested payloads (`table`, `items`,
/// `batch`) have their own schemas in `lan_parse_nested`.
#[cfg(feature = "kasirmu-lan-fuzz")]
fn field_spec(tag: &str) -> Option<&'static [(&'static str, FieldKind)]> {
    use FieldKind::*;
    Some(match tag {
        "table.status_changed" => &[("occurred_at", ReqStr)],
        "table.lock_acquired" => &[
            ("table_id", ReqStr),
            ("terminal_id", ReqStr),
            ("terminal_label", OptStr),
            ("held_cart_id", OptStr),
            ("lease_ttl_ms", DefU64),
            ("acquired_at", ReqStr),
        ],
        "table.lock_released" => &[
            ("table_id", ReqStr),
            ("terminal_id", ReqStr),
            ("released_at", ReqStr),
        ],
        "table.claim_requested" => &[
            ("table_id", ReqStr),
            ("requester_terminal_id", ReqStr),
            ("requested_at", ReqStr),
        ],
        "kds.order_placed" => &[
            ("kds_order_id", ReqStr),
            ("sale_id", ReqStr),
            ("store_id", OptStr),
            ("stations", Stations),
            ("display_number", OptI64),
            ("table_number", OptStr),
            ("ticket_prefix", DefStr),
            ("notes", DefStr),
            ("priority", DefBool),
            ("occurred_at", ReqStr),
        ],
        "kds.line_item_bumped" => &[
            ("kds_order_id", ReqStr),
            ("sale_id", ReqStr),
            ("line_item_id", ReqStr),
            ("stations", Stations),
            ("to_status", DefStr),
            ("bumped_by", OptStr),
            ("occurred_at", ReqStr),
        ],
        "kds.order_ready" => &[
            ("kds_order_id", ReqStr),
            ("sale_id", ReqStr),
            ("stations", Stations),
            ("display_number", OptI64),
            ("ready_at", OptStr),
            ("bumped_by", OptStr),
            ("occurred_at", ReqStr),
        ],
        "kds.order_recalled" => &[
            ("kds_order_id", ReqStr),
            ("sale_id", ReqStr),
            ("line_item_id", OptStr),
            ("stations", Stations),
            ("recall_to", ReqStr),
            ("reason", OptStr),
            ("occurred_at", ReqStr),
        ],
        "crdt.delta_broadcast" => &[("origin_terminal_id", ReqStr), ("occurred_at", ReqStr)],
        _ => return None,
    })
}

/// Whether a line must parse as a typed event (`Some(true)`), must
/// fall back to `RawJson` (`Some(false)`), or cannot be adjudicated
/// here (`None`: not an exact-prefix known-tag line, or a nested
/// payload whose raw shape cannot be aligned). Escaped known keys
/// read as that key and a
/// repeated known key must demote to `RawJson`. Only exact
/// `{"type":"<tag>"` lines are judged — that is the spelling the
/// producer emits and the fast-path prefix recognises; reordered or
/// respaced lines are not pinned either way.
#[cfg(feature = "kasirmu-lan-fuzz")]
fn typed_expected(trimmed: &str) -> Option<bool> {
    let value = serde_json::from_str::<serde_json::Value>(trimmed).ok()?;
    let object = value.as_object()?;
    let tag = object.get("type")?.as_str()?;
    let spec = field_spec(tag)?;
    if !trimmed.starts_with(&format!("{{\"type\":\"{tag}\"")) {
        return None;
    }
    let keys = top_level_keys(trimmed)?;
    // Only the nested payload this variant actually carries is a
    // known key: `items` on order_placed, `batch` on the CRDT
    // broadcast, `table` on status_changed. The other nested names
    // are unknown fields on this variant, and the struct
    // deserializers ignore unknown fields, duplicates included —
    // counting all three for every tag refused lines production
    // rightly parses typed (Fuzz Nightly crash 9a362a2c: a repeated
    // escaped `batch` on a kds.order_placed line).
    let nested: &[&str] = match tag {
        "kds.order_placed" => &["items"],
        "crdt.delta_broadcast" => &["batch"],
        "table.status_changed" => &["table"],
        _ => &[],
    };
    let known: Vec<&str> = std::iter::once("type")
        .chain(spec.iter().map(|(name, _)| *name))
        .chain(nested.iter().copied())
        .collect();
    if repeats_known(&keys, &known) {
        return Some(false);
    }
    if !spec
        .iter()
        .all(|(name, kind)| kind_ok(*kind, object.get(*name)))
    {
        return Some(false);
    }
    let raw: RawTree = serde_json::from_str(trimmed).ok()?;
    nested_ok(tag, object, &raw)
}

/// Scalar payload fidelity: every scalar field present on the input
/// line reappears with the same value in the re-serialisation. A
/// field dropped to its default, renamed on the wire, or swapped
/// with a sibling fails here even though the tag round-trips.
#[cfg(feature = "kasirmu-lan-fuzz")]
fn check_scalar_fidelity(trimmed: &str, tag: &str, wire: &str) {
    let Some(spec) = field_spec(tag) else {
        return;
    };
    // An unknown field may carry a number `Value` refuses while the
    // typed parser's ignored-any path accepted the line; then this
    // reading cannot judge fidelity.
    let Ok(input) = serde_json::from_str::<serde_json::Value>(trimmed) else {
        return;
    };
    let Some(input) = input.as_object() else {
        return;
    };
    let output: serde_json::Value =
        serde_json::from_str(wire).expect("serialised typed event is JSON");
    let output = output
        .as_object()
        .expect("serialised typed event is an object");
    for (name, kind) in spec {
        if let Some(expected) = input.get(*name) {
            assert_eq!(
                output.get(*name),
                Some(expected),
                "typed {tag} re-serialisation must preserve {name} verbatim"
            );
        } else {
            // Absent-field defaults are part of the wire contract:
            // pin the materialised value, not just its presence.
            let expected = match kind {
                FieldKind::ReqStr
                | FieldKind::ReqI64
                | FieldKind::ReqF64
                | FieldKind::ReqBool
                | FieldKind::ReqStatus => {
                    unreachable!("typed {tag} without required {name}")
                }
                FieldKind::DefI64 => serde_json::json!(0),
                FieldKind::DefU32 => serde_json::json!(1),
                FieldKind::DefPriority => serde_json::json!("Normal"),
                FieldKind::OptStr | FieldKind::OptI64 => serde_json::Value::Null,
                FieldKind::DefStr => serde_json::Value::String(String::default()),
                FieldKind::DefBool => serde_json::Value::Bool(false),
                FieldKind::Stations => serde_json::Value::Array(Vec::new()),
                // The only DefU64 field is lease_ttl_ms, whose
                // documented default is DEFAULT_TABLE_LEASE_TTL_MS.
                FieldKind::DefU64 => serde_json::json!(300_000),
            };
            assert_eq!(
                output.get(*name),
                Some(&expected),
                "typed {tag} absent {name} must materialise its documented default"
            );
        }
    }
    check_nested_fidelity(tag, input, output);
}

/// Metamorphic demotion of a typed event's own serialisation:
/// trailing garbage (a second frame glued on, a stray byte),
/// one-byte truncation, and a BOM prefix (which `str::trim` does
/// not strip, unlike Unicode whitespace) must all demote to
/// `RawJson`, never parse as a typed prefix. For KDS the station
/// scope must fail open on the mutated line instead of scoping
/// delivery by a partial read.
#[cfg(feature = "kasirmu-lan-fuzz")]
fn check_wire_mutations(wire: &str, is_kds: bool) {
    // Padding acceptance, the other direction: the plain transport
    // frames lines with CRLF and `LanEvent::parse` trims, so a
    // CRLF-padded typed line must stay typed (and keep its station
    // scope) instead of demoting to a broadcast RawJson.
    let padded = format!("\r\n {wire} \t\r\n");
    assert!(
        !matches!(LanEvent::parse(&padded), LanEvent::RawJson(_)),
        "CRLF-padded typed line must stay typed: {padded:?}"
    );
    if is_kds {
        assert_eq!(
            event_station_scope(&padded),
            event_station_scope(wire),
            "CRLF-padded kds line must keep its station scope"
        );
    }
    for mutated in [
        format!("{wire} {{}}"),
        format!("{wire}x"),
        format!("\u{feff}{wire}"),
        wire[..wire.len() - 1].to_owned(),
    ] {
        assert!(
            matches!(LanEvent::parse(&mutated), LanEvent::RawJson(_)),
            "mutated typed line must demote to RawJson: {mutated:?}"
        );
        if is_kds {
            assert_eq!(
                event_station_scope(&mutated),
                None,
                "mutated kds line scope must fail open: {mutated:?}"
            );
        }
    }
}

/// Metamorphic refusal of an accepted discover line, mirroring
/// `check_wire_mutations`: trailing garbage, a second object,
/// one-byte truncation, and a BOM prefix must all refuse. The
/// verdict oracle cannot adjudicate these lines itself (a
/// `serde_json::Value` parse fails on them, so it abstains), so
/// without this check a discover parser that started accepting a
/// prefix of a frame — gluing a second frame's subscription onto
/// the first — would pass every whole-line check.
#[cfg(feature = "kasirmu-lan-fuzz")]
fn check_discover_mutations(trimmed: &str) {
    // JSON whitespace is the only padding this door accepts: a
    // CRLF-framed discover negotiates the identical subscription,
    // while NBSP padding (which the typed door's Unicode trim
    // strips) refuses here — the asymmetry is pinned, not assumed.
    assert_eq!(
        fuzz_parse_discover_msg(&format!("\r\n {trimmed} \t\r\n")),
        fuzz_parse_discover_msg(trimmed),
        "CRLF-padded discover must negotiate identically"
    );
    for mutated in [
        format!("{trimmed} {{}}"),
        format!("{trimmed}x"),
        format!("\u{feff}{trimmed}"),
        format!("\u{a0}{trimmed}\u{a0}"),
        trimmed[..trimmed.len() - 1].to_owned(),
    ] {
        assert!(
            fuzz_parse_discover_msg(&mutated).is_none(),
            "mutated discover line must refuse: {mutated:?}"
        );
    }
}

#[cfg(feature = "kasirmu-lan-fuzz")]
fn check_discover(line: &str, scope: Option<&Vec<String>>) {
    let parsed = fuzz_parse_discover_msg(line);
    if let Some(expected) = discover_expected_accept(line) {
        assert_eq!(
            parsed.is_some(),
            expected,
            "discover verdict must match the independent wire reading"
        );
    }
    let Some((want_queue, want_tables, subscription)) = parsed else {
        return;
    };
    check_discover_mutations(line.trim());

    // Bounds/strictness invariants hold even when the independent
    // Value reading below is unavailable (e.g. an unknown field
    // carries a number Value refuses but the struct ignores).
    if let Some(sub) = &subscription {
        assert!(
            sub.device_id.is_some() || !sub.station_ids.is_empty(),
            "subscription with no signal must be None, not Some(empty)"
        );
        if let Some(device_id) = &sub.device_id {
            assert!(
                device_id.len() <= 128 && strict_identity(device_id),
                "accepted device_id must be a bounded strict identity: {device_id:?}"
            );
        }
        assert!(
            sub.station_ids.len() <= 64,
            "accepted subscription over the 64-station cap"
        );
        for station in &sub.station_ids {
            assert!(
                station.len() <= 128 && strict_identity(station),
                "accepted station id must be a bounded strict identity: {station:?}"
            );
        }
    }

    // Exact cross-check against an independent reading of the wire
    // fields. Inside the Some arm, duplicate known keys are
    // impossible (the struct deserializer refuses them), so the
    // Value reading (last-key-wins) cannot disagree on shape.
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(line)
        && let Some(object) = value.as_object()
    {
        assert_eq!(
            object.get("op").and_then(|op| op.as_str()),
            Some("discover"),
            "accepted discover line must carry op=discover"
        );
        assert_eq!(
            want_queue,
            object
                .get("want_queue")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            "want_queue must echo the wire field"
        );
        assert_eq!(
            want_tables,
            object
                .get("want_tables")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            "want_tables must echo the wire field"
        );

        // Documented normalisation, replicated: oversized/empty
        // dropped before the 64-station cap, then strict-identity
        // filtering; no surviving signal means no subscription.
        let raw_device = object
            .get("device_id")
            .and_then(|v| v.as_str())
            .map(str::to_owned);
        let device_id = raw_device
            .filter(|id| !id.is_empty() && id.len() <= 128)
            .filter(|id| strict_identity(id));
        let raw_stations: Vec<String> = object
            .get("station_ids")
            .and_then(|v| v.as_array())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        let station_ids: Vec<String> = raw_stations
            .into_iter()
            .filter(|id| !id.is_empty() && id.len() <= 128)
            .take(64)
            .filter(|id| strict_identity(id))
            .collect();
        let expected = if station_ids.is_empty() && device_id.is_none() {
            None
        } else {
            Some(PeerSubscription {
                device_id,
                station_ids,
            })
        };
        assert_eq!(
            subscription, expected,
            "normalised subscription must equal the documented normalisation"
        );
    }

    // The negotiated subscription's delivery answer is exact too,
    // not discarded.
    assert_eq!(
        should_deliver(subscription.as_ref(), line),
        expected_delivery(subscription.as_ref(), scope),
        "discover subscription delivery must follow the iff contract"
    );
}

#[cfg(feature = "kasirmu-lan-fuzz")]
fn check_line(line: &str) {
    let trimmed = line.trim();
    let event = LanEvent::parse(line);
    let scope = event_station_scope(line);

    // Exact typed verdict, both ways (see `typed_expected`).
    if let Some(expected_typed) = typed_expected(trimmed) {
        assert_eq!(
            !matches!(event, LanEvent::RawJson(_)),
            expected_typed,
            "typed verdict must match the variant schema reading"
        );
    }

    check_discover(line, scope.as_ref());

    // Typed classification: family matches the tag prefix, the raw
    // fallback is the trimmed line verbatim, and a typed event
    // round-trips through serialisation to the same family/tag.
    match &event {
        LanEvent::RawJson(raw) => {
            assert_eq!(raw, trimmed, "RawJson must carry the trimmed line");
        }
        LanEvent::Table(table) => {
            assert!(
                trimmed.starts_with("{\"type\":\"table."),
                "table event from a non-table line"
            );
            let wire = serde_json::to_string(table).expect("table event serialises");
            assert!(
                wire.starts_with(&format!("{{\"type\":\"{}\"", table.tag())),
                "serialised table event must lead with its tag"
            );
            check_scalar_fidelity(trimmed, table.tag(), &wire);
            check_wire_mutations(&wire, false);
            match LanEvent::parse(&wire) {
                LanEvent::Table(again) => {
                    assert_eq!(
                        serde_json::to_string(&again).expect("re-parse serialises"),
                        wire,
                        "table re-serialisation must be byte-idempotent"
                    );
                    assert_eq!(again.tag(), table.tag(), "table round-trip changed tag")
                }
                _ => panic!("table event did not round-trip as table"),
            }
        }
        LanEvent::Kds(kds) => {
            assert!(
                trimmed.starts_with("{\"type\":\"kds."),
                "kds event from a non-kds line"
            );
            // The delivery scope is the event's own stations,
            // verbatim — not merely Some, and never an empty
            // broadcast scope substituted for a scoped event.
            assert_eq!(
                scope.as_deref(),
                Some(kds.stations()),
                "typed KDS scope must equal the event stations"
            );
            let wire = serde_json::to_string(kds).expect("kds event serialises");
            assert!(
                wire.starts_with(&format!("{{\"type\":\"{}\"", kds.tag())),
                "serialised kds event must lead with its tag"
            );
            check_scalar_fidelity(trimmed, kds.tag(), &wire);
            check_wire_mutations(&wire, true);
            match LanEvent::parse(&wire) {
                LanEvent::Kds(again) => {
                    assert_eq!(
                        serde_json::to_string(&again).expect("re-parse serialises"),
                        wire,
                        "kds re-serialisation must be byte-idempotent"
                    );
                    assert_eq!(again.tag(), kds.tag(), "kds round-trip changed tag");
                    assert_eq!(
                        again.stations(),
                        kds.stations(),
                        "kds round-trip changed stations"
                    );
                }
                _ => panic!("kds event did not round-trip as kds"),
            }
        }
        LanEvent::Crdt(crdt) => {
            assert!(
                trimmed.starts_with("{\"type\":\"crdt."),
                "crdt event from a non-crdt line"
            );
            let wire = serde_json::to_string(crdt).expect("crdt event serialises");
            assert!(
                wire.starts_with(&format!("{{\"type\":\"{}\"", crdt.tag())),
                "serialised crdt event must lead with its tag"
            );
            check_scalar_fidelity(trimmed, crdt.tag(), &wire);
            check_wire_mutations(&wire, false);
            match LanEvent::parse(&wire) {
                LanEvent::Crdt(again) => {
                    assert_eq!(
                        serde_json::to_string(&again).expect("re-parse serialises"),
                        wire,
                        "crdt re-serialisation must be byte-idempotent"
                    );
                    assert_eq!(again.tag(), crdt.tag(), "crdt round-trip changed tag")
                }
                _ => panic!("crdt event did not round-trip as crdt"),
            }
        }
        LanEvent::Discovery(_) => {
            panic!("LanEvent::parse must never yield Discovery")
        }
    }

    // ScopeProbe via its public entry: only kds.-prefixed lines have
    // a scope opinion; everything else is None (fail open). The
    // prefix check is on the TRIMMED line, mirroring LanEvent::parse:
    // a whitespace-padded KDS line is received as a typed event, so
    // it must keep its station scope instead of failing open.
    if !trimmed.starts_with("{\"type\":\"kds.") {
        assert!(scope.is_none(), "non-kds line must have no station scope");
    } else {
        // Exact scope reading for any kds.-prefixed JSON line,
        // including unknown variants the typed parser refuses: the
        // probe must read the `stations` field itself, escaped
        // spelling included (`stat\u0069ons` is that field). A
        // repeated `stations` key makes the struct probe refuse,
        // so the scope fails open (`None`) even though `Value`
        // would keep the last spelling.
        if let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed)
            && let Some(object) = value.as_object()
            && let Some(keys) = top_level_keys(trimmed)
        {
            let expected: Option<Vec<String>> = if repeats_known(&keys, &["stations"]) {
                None
            } else {
                match object.get("stations") {
                    None => Some(Vec::new()),
                    Some(serde_json::Value::Array(items))
                        if items.iter().all(|item| item.is_string()) =>
                    {
                        Some(
                            items
                                .iter()
                                .filter_map(|item| item.as_str().map(str::to_owned))
                                .collect(),
                        )
                    }
                    Some(_) => None,
                }
            };
            assert_eq!(
                scope, expected,
                "station scope must equal the line's stations field exactly"
            );
        }
    }

    // Delivery composition, exact in both directions: no
    // subscription and Expo always deliver; a scoped peer delivers
    // iff the scope is unreadable/empty or intersects.
    assert!(should_deliver(None, line), "no subscription must deliver");
    let expo = PeerSubscription {
        device_id: None,
        station_ids: vec![],
    };
    assert!(
        should_deliver(Some(&expo), line),
        "expo subscription must deliver"
    );
    let scoped = PeerSubscription {
        device_id: Some(line.chars().take(16).collect()),
        station_ids: vec![line.chars().take(8).collect(), "grill".to_owned()],
    };
    assert_eq!(
        should_deliver(Some(&scoped), line),
        expected_delivery(Some(&scoped), scope.as_ref()),
        "scoped delivery must follow the iff contract"
    );

    // Scope-derived probes: the three arms a fixed subscription
    // almost never reaches — station member, non-member (must
    // skip), and device-id-only match (producer fills `stations`
    // with device ids).
    if let Some(stations) = &scope
        && let Some(member) = stations.first()
    {
        let by_station = PeerSubscription {
            device_id: None,
            station_ids: vec![member.clone()],
        };
        assert!(
            should_deliver(Some(&by_station), line),
            "station member must receive its scoped line"
        );

        let mut non_member = format!("{member}-not-a-station");
        while stations.contains(&non_member) {
            non_member.push('x');
        }
        let by_non_member = PeerSubscription {
            device_id: Some(non_member.clone()),
            station_ids: vec![non_member],
        };
        assert!(
            !should_deliver(Some(&by_non_member), line),
            "non-member scoped peer must skip a scoped line"
        );

        let by_device = PeerSubscription {
            device_id: Some(member.clone()),
            station_ids: vec!["some-other-station".to_owned()],
        };
        // Only a pure device-id probe when the station arm cannot
        // also match.
        if !stations.iter().any(|s| s == "some-other-station") {
            assert!(
                should_deliver(Some(&by_device), line),
                "device-id match must receive its scoped line"
            );
        }
    }
}

#[cfg(feature = "kasirmu-lan-fuzz")]
fuzz_target!(|data: &[u8]| {
    if data.len() > 65535 {
        return;
    }
    let text = String::from_utf8_lossy(data);
    check_line(&text);
    // Prefix-forced variants: reach the typed table/kds/crdt
    // deserializers and the ScopeProbe with arbitrary tails.
    for prefix in [
        "{\"type\":\"kds.",
        "{\"type\":\"table.",
        "{\"type\":\"crdt.",
    ] {
        let mut forced = String::with_capacity(prefix.len() + text.len());
        forced.push_str(prefix);
        forced.push_str(&text);
        if forced.len() <= 65535 {
            check_line(&forced);
        }
    }
});

#[cfg(not(feature = "kasirmu-lan-fuzz"))]
fuzz_target!(|_data: &[u8]| {
    // Stub: kasirmu-lan-fuzz feature not enabled. Run with:
    //   cargo fuzz run --features kasirmu-lan-fuzz lan_parse
});
