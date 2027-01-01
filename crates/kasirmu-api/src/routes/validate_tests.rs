//! Pins for `valid_tenant`: the strict identity classification
//! (empty / whitespace / control refused, never trimmed into a tenant
//! the caller did not name) plus the domain rules layered on top of
//! it -- the `[A-Za-z0-9_-]` charset and the 64-byte cap.

use super::{unique_query_params, valid_tenant};

#[test]
fn valid_tenant_accepts_ordinary_ids_up_to_the_cap() {
    for tenant in ["a", "tenant-a", "tenant_b-1", "T1"] {
        assert!(valid_tenant(tenant), "{tenant:?} must stay accepted");
    }
    assert!(valid_tenant(&"t".repeat(64)), "64 is the cap, not 63");
}

#[test]
fn valid_tenant_refuses_empty_blank_padded_and_control_ids() {
    for tenant in [
        "",
        " ",
        " tenant-a",
        "tenant-a ",
        "tenant a",
        "\t",
        "tenant\ta",
        "tenant\na",
        "\u{a0}tenant-a",
        "tenant-a\u{a0}",
        "\u{1}",
        "tenant\u{1}a",
        "\0",
    ] {
        assert!(
            !valid_tenant(tenant),
            "{tenant:?}: a blank, padded or garbled tenant must be refused, \
             never trimmed into the tenant it almost names"
        );
    }
}

#[test]
fn valid_tenant_refuses_charset_and_cap_violations_beyond_the_seam() {
    assert!(
        !valid_tenant(&"t".repeat(65)),
        "a 65-byte tenant must be refused; the cap bounds scoped keys"
    );
    for tenant in ["a:b", "a/b", "a.b", "tenant!", "tenant-\u{e9}"] {
        assert!(
            !valid_tenant(tenant),
            "{tenant:?}: outside [A-Za-z0-9_-], so it can carry key \
             structure into a scoped settings key"
        );
    }
}

#[test]
fn unique_query_params_refuses_a_repeated_known_key_only() {
    let pairs = |raw: &[(&str, &str)]| {
        raw.iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect::<Vec<_>>()
    };
    // Repeated known key: refused, whichever values it carries —
    // including the same value twice, which is still two answers to
    // one question.
    for raw in [
        vec![("limit", "1"), ("limit", "2")],
        vec![("limit", "1"), ("limit", "1")],
        vec![("status", "completed"), ("x", "1"), ("status", "voided")],
    ] {
        assert!(
            unique_query_params(pairs(&raw), &["limit", "status"]).is_err(),
            "{raw:?} must be refused, not narrowed"
        );
    }
    // Unknown parameters stay ignored, repeated or not; known keys
    // pass through exactly once with their value untouched.
    let params = unique_query_params(
        pairs(&[("limit", "5"), ("utm", "a"), ("utm", "b")]),
        &["limit", "status"],
    )
    .unwrap();
    assert_eq!(params.get("limit").map(String::as_str), Some("5"));
    // A case-variant is a different (unknown) key, as before: it does
    // not collide with the known spelling and is ignored downstream.
    let params = unique_query_params(pairs(&[("limit", "5"), ("Limit", "9")]), &["limit"]).unwrap();
    assert_eq!(params.get("limit").map(String::as_str), Some("5"));
}
