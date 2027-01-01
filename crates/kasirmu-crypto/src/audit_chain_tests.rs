use super::*;

/// Baseline field set for the sensitivity matrix. Every field is part of
/// the hash contract: changing any one of them must change the entry
/// hash, or an attacker could rewrite that field in `audit_log` without
/// breaking the chain.
fn baseline() -> String {
    compute_audit_entry_hash(
        Some("prevhash"),
        "id-1",
        "user-1",
        "sale.void",
        Some("sale"),
        Some("sale-9"),
        "details here",
        "ok",
        "2026-12-27T10:00:00Z",
    )
}

#[test]
fn entry_hash_matches_the_canonical_payload_known_answer() {
    // Known answer computed independently of this crate: SHA-256 of the
    // documented payload
    // `prevhash|id-1|user-1|sale.void|sale|sale-9|details here|ok|2026-12-27T10:00:00Z`.
    // A field reorder, a dropped field, or a separator change breaks this
    // pin — which is the point: stored chains were hashed with exactly
    // this format, so the format may never drift silently.
    assert_eq!(
        baseline(),
        "b81550e0a698a9a0643780b84784c81ef32c99e6510b7e1d1a63df6e48481395"
    );
    assert_eq!(baseline().len(), 64);
}

#[test]
fn payload_is_the_exact_pipe_joined_field_list() {
    assert_eq!(
        audit_hash_payload(
            Some("prevhash"),
            "id-1",
            "user-1",
            "sale.void",
            Some("sale"),
            Some("sale-9"),
            "details here",
            "ok",
            "2026-12-27T10:00:00Z",
        ),
        "prevhash|id-1|user-1|sale.void|sale|sale-9|details here|ok|2026-12-27T10:00:00Z"
    );
}

#[test]
fn absent_optional_fields_hash_as_empty_segments() {
    // Genesis rows have no previous hash and untargeted actions have no
    // target; both hash as empty segments, never as a placeholder word
    // an attacker could collide with a real value.
    assert_eq!(
        audit_hash_payload(
            None,
            "id-1",
            "user-1",
            "sale.void",
            None,
            None,
            "details here",
            "ok",
            "2026-12-27T10:00:00Z",
        ),
        "|id-1|user-1|sale.void|||details here|ok|2026-12-27T10:00:00Z"
    );
    assert_eq!(
        compute_audit_entry_hash(
            None,
            "id-1",
            "user-1",
            "sale.void",
            None,
            None,
            "details here",
            "ok",
            "2026-12-27T10:00:00Z",
        ),
        "14c09c6847e4c77e2357a5eb0f8dce51ec0a45c211eb8e467900269e1000863a"
    );
    // `None` and `Some("")` are the same segment by contract.
    assert_eq!(
        compute_audit_entry_hash(
            None,
            "id-1",
            "user-1",
            "sale.void",
            None,
            None,
            "d",
            "ok",
            "t",
        ),
        compute_audit_entry_hash(
            Some(""),
            "id-1",
            "user-1",
            "sale.void",
            Some(""),
            Some(""),
            "d",
            "ok",
            "t",
        )
    );
}

#[test]
fn every_field_is_covered_by_the_entry_hash() {
    let base = baseline();
    let variants = [
        // previous_hash: re-linking an entry to another chain head.
        compute_audit_entry_hash(
            Some("otherprev"),
            "id-1",
            "user-1",
            "sale.void",
            Some("sale"),
            Some("sale-9"),
            "details here",
            "ok",
            "2026-12-27T10:00:00Z",
        ),
        // id
        compute_audit_entry_hash(
            Some("prevhash"),
            "id-2",
            "user-1",
            "sale.void",
            Some("sale"),
            Some("sale-9"),
            "details here",
            "ok",
            "2026-12-27T10:00:00Z",
        ),
        // user_id: re-attributing the action to another operator.
        compute_audit_entry_hash(
            Some("prevhash"),
            "id-1",
            "user-2",
            "sale.void",
            Some("sale"),
            Some("sale-9"),
            "details here",
            "ok",
            "2026-12-27T10:00:00Z",
        ),
        // action
        compute_audit_entry_hash(
            Some("prevhash"),
            "id-1",
            "user-1",
            "sale.complete",
            Some("sale"),
            Some("sale-9"),
            "details here",
            "ok",
            "2026-12-27T10:00:00Z",
        ),
        // target_type
        compute_audit_entry_hash(
            Some("prevhash"),
            "id-1",
            "user-1",
            "sale.void",
            Some("refund"),
            Some("sale-9"),
            "details here",
            "ok",
            "2026-12-27T10:00:00Z",
        ),
        // target_id
        compute_audit_entry_hash(
            Some("prevhash"),
            "id-1",
            "user-1",
            "sale.void",
            Some("sale"),
            Some("sale-10"),
            "details here",
            "ok",
            "2026-12-27T10:00:00Z",
        ),
        // details
        compute_audit_entry_hash(
            Some("prevhash"),
            "id-1",
            "user-1",
            "sale.void",
            Some("sale"),
            Some("sale-9"),
            "details edited",
            "ok",
            "2026-12-27T10:00:00Z",
        ),
        // outcome: flipping a refusal into a success.
        compute_audit_entry_hash(
            Some("prevhash"),
            "id-1",
            "user-1",
            "sale.void",
            Some("sale"),
            Some("sale-9"),
            "details here",
            "denied",
            "2026-12-27T10:00:00Z",
        ),
        // created_at: backdating the entry.
        compute_audit_entry_hash(
            Some("prevhash"),
            "id-1",
            "user-1",
            "sale.void",
            Some("sale"),
            Some("sale-9"),
            "details here",
            "ok",
            "2026-12-27T10:00:01Z",
        ),
    ];
    for variant in variants {
        assert_ne!(variant, base, "every hashed field must move the hash");
    }
}

#[test]
fn checkpoint_payload_and_wire_constants_are_pinned() {
    // The checkpoint settings row and the keyed-hash prefix are stored
    // formats: renaming either orphans existing checkpoints/rows, so
    // both are pinned verbatim.
    assert_eq!(checkpoint_payload(0, ""), "0|");
    assert_eq!(checkpoint_payload(42, "headhash"), "42|headhash");
    assert_eq!(checkpoint_payload(u64::MAX, "h"), "18446744073709551615|h");
    assert_eq!(AUDIT_KEYED_HASH_PREFIX, "h1:");
    assert_eq!(AUDIT_HEAD_CHECKPOINT_KEY, "audit.chain.head.v1");
}

#[test]
fn entry_hash_is_sha256_of_the_canonical_payload_for_varied_inputs() {
    // Twin parity: the legacy SHA-256 chain (`compute_audit_entry_hash`)
    // and the keyed HMAC chain (over `audit_hash_payload`) must cover
    // exactly the same bytes, or a field could be covered by one chain
    // and rewritable under the other. The known-answer pins tie the two
    // at two points; this ties them across empty, unicode, separator-
    // bearing, and long inputs.
    use sha2::{Digest, Sha256};
    let long = "x".repeat(4096);
    type Case<'a> = (
        Option<&'a str>,
        &'a str,
        &'a str,
        &'a str,
        Option<&'a str>,
        Option<&'a str>,
        &'a str,
        &'a str,
        &'a str,
    );
    let cases: [Case; 5] = [
        (None, "", "", "", None, None, "", "", ""),
        (
            Some("h1:abc"),
            "id-\u{00e9}",
            "user-\u{1f600}",
            "sale.void",
            Some("sale"),
            Some("sale-9"),
            "d\u{00e9}tails \u{2014} \u{00fc}",
            "ok",
            "2026-12-27T10:00:00Z",
        ),
        (
            Some("prev|with|pipes"),
            "id|1",
            "user|1",
            "a|b",
            Some("t|t"),
            Some("t|i"),
            "details|here",
            "o|k",
            "2026|12|27",
        ),
        (
            Some(""),
            "id",
            "user",
            "act",
            Some(""),
            Some(""),
            "d",
            "ok",
            "t",
        ),
        (
            Some(&long),
            &long,
            "user",
            "act",
            Some("sale"),
            Some(&long),
            &long,
            "ok",
            "t",
        ),
    ];
    for (prev, id, user, action, tt, ti, details, outcome, created) in cases {
        let payload = audit_hash_payload(prev, id, user, action, tt, ti, details, outcome, created);
        let expected = hex::encode(Sha256::digest(payload.as_bytes()));
        assert_eq!(
            compute_audit_entry_hash(prev, id, user, action, tt, ti, details, outcome, created),
            expected,
            "legacy hash must be SHA-256 of the canonical payload"
        );
    }
}

#[test]
fn hazard_pipe_boundary_shift_preserves_payload_and_hash() {
    // HAZARD PIN, not a desired contract: fields are pipe-joined without
    // escaping or length prefixes, so moving a `|` across an adjacent
    // field boundary yields the identical payload — and therefore the
    // identical legacy hash and the identical keyed HMAC. An attacker
    // with write access to `audit_log` but without the install key can,
    // for a row whose free-text details already contain a `|`, move text
    // across the details/outcome boundary this way and
    // verification still passes, checkpoint included. Closing this
    // needs a versioned, unambiguous payload format plus dual-verify
    // migration in the core audit walk; until then this pin keeps the
    // weakness measured instead of rediscovered. Invert it when the
    // versioned format lands.
    let original = audit_hash_payload(
        Some("prevhash"),
        "id-1",
        "user-1",
        "sale.void",
        Some("sale"),
        Some("sale-9"),
        "refund|approved",
        "ok",
        "2026-12-27T10:00:00Z",
    );
    let shifted = audit_hash_payload(
        Some("prevhash"),
        "id-1",
        "user-1",
        "sale.void",
        Some("sale"),
        Some("sale-9"),
        "refund",
        "approved|ok",
        "2026-12-27T10:00:00Z",
    );
    assert_eq!(original, shifted);
    assert_eq!(
        compute_audit_entry_hash(
            Some("prevhash"),
            "id-1",
            "user-1",
            "sale.void",
            Some("sale"),
            Some("sale-9"),
            "refund|approved",
            "ok",
            "2026-12-27T10:00:00Z",
        ),
        compute_audit_entry_hash(
            Some("prevhash"),
            "id-1",
            "user-1",
            "sale.void",
            Some("sale"),
            Some("sale-9"),
            "refund",
            "approved|ok",
            "2026-12-27T10:00:00Z",
        )
    );
}
