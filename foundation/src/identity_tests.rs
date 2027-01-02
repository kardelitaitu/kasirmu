//! Identity-seam tests: the tolerant normalisers, the strict
//! classifier, and the CRDT tenant gate ported from the tablet and
//! desktop shell copies this module replaces. The shell tests pinned
//! these cases per copy; they now pin the one implementation every
//! consumer shares, so a drift here fails once, here.

use super::*;

#[test]
fn padded_identity_is_trimmed_before_use() {
    // A pasted server address / tenant id with surrounding whitespace
    // failed every dial verbatim, and mismatched the same tenant
    // unpadded at the exact-match CRDT gate.
    assert_eq!(
        trimmed_identity(Some("  192.168.1.20:9180\n".to_string())),
        Some("192.168.1.20:9180".to_string())
    );
    assert_eq!(
        trimmed_identity(Some(" tenant-a \n".to_string())),
        Some("tenant-a".to_string())
    );
    // Interior whitespace is part of the value, not paste noise.
    assert_eq!(
        trimmed_identity(Some(" tenant a ".to_string())),
        Some("tenant a".to_string())
    );
}

#[test]
fn blank_identity_reads_as_absent() {
    assert_eq!(trimmed_identity(None), None);
    assert_eq!(trimmed_identity(Some(String::default())), None);
    assert_eq!(trimmed_identity(Some("   ".to_string())), None);
    assert_eq!(trimmed_identity(Some("\t\n".to_string())), None);
}

#[test]
fn borrowed_identity_trims_and_reads_blank_as_absent() {
    // The borrowed form judges in place: same tolerant rule as the
    // owned form, no allocation, interior whitespace and control
    // characters kept as spelled.
    assert_eq!(trimmed_identity_ref(Some(" tenant-a \n")), Some("tenant-a"));
    assert_eq!(trimmed_identity_ref(Some(" tenant a ")), Some("tenant a"));
    assert_eq!(
        trimmed_identity_ref(Some(" tenant-\u{7}a ")),
        Some("tenant-\u{7}a")
    );
    assert_eq!(trimmed_identity_ref(None), None);
    assert_eq!(trimmed_identity_ref(Some("")), None);
    assert_eq!(trimmed_identity_ref(Some("   ")), None);
    assert_eq!(trimmed_identity_ref(Some("\t\n")), None);
}

#[test]
fn strict_control_identity_trims_padding_but_refuses_control() {
    assert_eq!(
        trimmed_identity_strict_control(Some("  android-abc123\n".to_string())),
        Some("android-abc123".to_string())
    );
    assert_eq!(trimmed_identity_strict_control(None), None);
    assert_eq!(
        trimmed_identity_strict_control(Some("   ".to_string())),
        None
    );
    // A control character surviving the trim is garbled material:
    // refused as absent, never returned verbatim to flip or share a
    // terminal binding.
    assert_eq!(
        trimmed_identity_strict_control(Some("android-\u{7}abc".to_string())),
        None
    );
    assert_eq!(
        trimmed_identity_strict_control(Some("\u{1b}[31mred".to_string())),
        None
    );
    assert_eq!(
        trimmed_identity_strict_control(Some("host\u{7f}name".to_string())),
        None
    );
    // The tolerant form keeps what the strict form refuses: the two
    // disciplines are distinct on purpose.
    assert_eq!(
        trimmed_identity(Some("android-\u{7}abc".to_string())),
        Some("android-\u{7}abc".to_string())
    );
}

#[test]
fn first_strict_control_identity_skips_blank_and_garbled_candidates() {
    // Precedence over candidate identities (the tablet's
    // COMPUTERNAME/HOSTNAME env pair, boot resolution's caller id
    // then env): a present-but-blank first candidate must not shadow
    // the next name. The mobile health door read the pair with
    // `env::var(COMPUTERNAME).or_else(HOSTNAME)` and classified only
    // the winner, so an environment exporting `COMPUTERNAME=` fell
    // through to minting a fresh random device id instead of using
    // the HOSTNAME identity the terminal row names.
    assert_eq!(
        first_trimmed_identity_strict_control([Some(String::default()), Some("pos-host".into())]),
        Some("pos-host".to_string())
    );
    // Whitespace-only is blank too, and padding on the winning
    // candidate is trimmed so the exact-match row is found.
    assert_eq!(
        first_trimmed_identity_strict_control([Some("   ".into()), Some("  pos-host\n".into())]),
        Some("pos-host".to_string())
    );
    // A control-carrying candidate is garbled material, not an
    // identity: it falls through instead of missing every row.
    assert_eq!(
        first_trimmed_identity_strict_control([
            Some("pos\u{7}host".into()),
            Some("pos-host".into())
        ]),
        Some("pos-host".to_string())
    );
    // The first candidate still wins when it actually names one.
    assert_eq!(
        first_trimmed_identity_strict_control([
            Some("  pos-computer ".into()),
            Some("pos-host".into())
        ]),
        Some("pos-computer".to_string())
    );
    // No candidate naming an identity is no identity, never a
    // shared blank one; absent candidates are skipped the same way.
    assert_eq!(
        first_trimmed_identity_strict_control([None, Some("  ".into())]),
        None
    );
    assert_eq!(
        first_trimmed_identity_strict_control([Some("\u{7}".into()), None]),
        None
    );
}

#[test]
fn classify_identity_accepts_a_minted_identity_verbatim() {
    assert_eq!(classify_identity("sale-1"), Ok(()));
    assert_eq!(classify_identity("tenant-a"), Ok(()));
    assert_eq!(classify_identity("default"), Ok(()));
    // Non-ASCII letters are not whitespace or control: a minted id
    // carrying them is still a clean identity.
    assert_eq!(classify_identity("toko-é"), Ok(()));
}

#[test]
fn classify_identity_refuses_empty_whitespace_and_control() {
    assert_eq!(classify_identity(""), Err(IdentityFault::Empty));
    // Padding is refused, never trimmed into the identity the
    // payload almost named.
    assert_eq!(classify_identity(" sale-1"), Err(IdentityFault::Whitespace));
    assert_eq!(classify_identity("sale-1 "), Err(IdentityFault::Whitespace));
    assert_eq!(classify_identity("sale 1"), Err(IdentityFault::Whitespace));
    assert_eq!(classify_identity("   "), Err(IdentityFault::Whitespace));
    // Tab/newline are both whitespace and control; whitespace wins.
    assert_eq!(classify_identity("sale\t1"), Err(IdentityFault::Whitespace));
    assert_eq!(classify_identity("sale\n1"), Err(IdentityFault::Whitespace));
    assert_eq!(classify_identity("sale\u{7}1"), Err(IdentityFault::Control));
    assert_eq!(classify_identity("\u{1b}sale"), Err(IdentityFault::Control));
    assert_eq!(classify_identity("sale\u{7f}"), Err(IdentityFault::Control));
    // First offending character decides the fault class.
    assert_eq!(
        classify_identity("sale\u{7} 1"),
        Err(IdentityFault::Control)
    );
    assert_eq!(
        classify_identity("sale \u{7}1"),
        Err(IdentityFault::Whitespace)
    );
}

#[test]
fn classify_allowing_whitespace_keeps_spelling_but_refuses_blank_and_control() {
    // Key-segment identities are stored and matched as spelled:
    // padding and interior whitespace are part of the key.
    assert_eq!(classify_identity_allowing_whitespace("branch-a"), Ok(()));
    assert_eq!(classify_identity_allowing_whitespace("branch a"), Ok(()));
    assert_eq!(classify_identity_allowing_whitespace(" req-1 "), Ok(()));
    // Blank names nothing, whitespace-only included.
    assert_eq!(
        classify_identity_allowing_whitespace(""),
        Err(IdentityFault::Empty)
    );
    assert_eq!(
        classify_identity_allowing_whitespace("   "),
        Err(IdentityFault::Empty)
    );
    assert_eq!(
        classify_identity_allowing_whitespace("\t\n"),
        Err(IdentityFault::Empty)
    );
    // Control is garbled wherever it hides — behind allowed
    // whitespace, or spelled as the whitespace itself (tab).
    assert_eq!(
        classify_identity_allowing_whitespace("branch \u{7}a"),
        Err(IdentityFault::Control)
    );
    assert_eq!(
        classify_identity_allowing_whitespace("branch\ta"),
        Err(IdentityFault::Control)
    );
    assert_eq!(
        classify_identity_allowing_whitespace("\u{1b}branch"),
        Err(IdentityFault::Control)
    );
}

#[test]
fn crdt_batch_mixed_with_another_tenants_item_is_refused() {
    // The gate judged only the first item, then the whole batch was
    // inserted into this store's outbox: a batch led by this store's
    // own item smuggled another tenant's mutations in behind it.
    assert!(!crdt_batch_belongs_to_store(
        Some("tenant-a"),
        ["tenant-a", "tenant-b"]
    ));
    assert!(!crdt_batch_belongs_to_store(
        Some("tenant-a"),
        ["tenant-a", "tenant-a", "tenant-b"]
    ));
}

#[test]
fn crdt_batch_blank_first_item_does_not_smuggle_another_tenant() {
    // Blank is unstamped and applies on its own, so a blank first item
    // waved the rest of the batch through unjudged.
    assert!(!crdt_batch_belongs_to_store(
        Some("tenant-a"),
        ["", "tenant-b"]
    ));
    assert!(!crdt_batch_belongs_to_store(
        Some("tenant-a"),
        ["  ", "tenant-b"]
    ));
}

#[test]
fn crdt_batch_mixing_two_tenants_is_refused_for_unstamped_store() {
    // An unstamped store keeps the legacy apply for a single tenant's
    // batch, but a batch naming two tenants cannot belong to one store.
    assert!(!crdt_batch_belongs_to_store(None, ["tenant-a", "tenant-b"]));
    assert!(!crdt_batch_belongs_to_store(
        Some("  "),
        ["tenant-a", "tenant-b"]
    ));
}

#[test]
fn crdt_batch_padded_same_tenant_applies() {
    assert!(crdt_batch_belongs_to_store(
        Some(" tenant-a "),
        [" tenant-a", "tenant-a ", ""]
    ));
}

#[test]
fn crdt_batch_single_other_tenant_item_is_refused() {
    assert!(!crdt_batch_belongs_to_store(Some("tenant-a"), ["tenant-b"]));
}

#[test]
fn crdt_batch_unstamped_or_empty_keeps_legacy_apply() {
    assert!(crdt_batch_belongs_to_store(Some("tenant-a"), ["", "  "]));
    assert!(crdt_batch_belongs_to_store(None, ["tenant-a"]));
    assert!(crdt_batch_belongs_to_store(
        Some("tenant-a"),
        std::iter::empty()
    ));
    assert!(crdt_batch_belongs_to_store(None, std::iter::empty()));
}

#[test]
fn validate_identity_names_the_field_and_refuses_inexact_spellings() {
    assert!(validate_identity("terminal_id", "term-1").is_ok());
    for bad in ["", "   ", " term-1", "term-1 ", "term 1", "term\u{1}1"] {
        let err = validate_identity("terminal_id", bad).unwrap_err();
        assert_eq!(err.field, "terminal_id", "{bad:?}");
        assert!(
            err.message.contains("whitespace/control"),
            "{bad:?}: {}",
            err.message
        );
    }
}

#[test]
fn validate_optional_identity_exact_absent_is_legitimate_present_must_be_canonical() {
    assert!(validate_optional_identity_exact("category_id", None).is_ok());
    assert!(validate_optional_identity_exact("category_id", Some("cat-1")).is_ok());
    for bad in ["", " cat-1 ", "cat\u{7}-1"] {
        assert!(
            validate_optional_identity_exact("category_id", Some(bad)).is_err(),
            "{bad:?} must refuse"
        );
    }
}

#[test]
fn first_noncanonical_reference_names_the_first_bad_present_value() {
    assert_eq!(
        first_noncanonical_reference(&[("category_id", None), ("store_id", Some("store-1"))]),
        None
    );
    assert_eq!(
        first_noncanonical_reference(&[("category_id", Some(" cat-1 ")), ("store_id", Some(""))]),
        Some(("category_id", " cat-1 "))
    );
}

#[test]
fn validate_identity_exact_keeps_interior_whitespace_but_refuses_padding() {
    assert!(validate_identity_exact("device_id", "front register 1").is_ok());
    for bad in ["", "   ", " dev-1", "dev-1 ", "dev\u{1}1", "dev\t1"] {
        let err = validate_identity_exact("device_id", bad).unwrap_err();
        assert_eq!(err.field, "device_id", "{bad:?}");
    }
}

#[test]
fn invisible_only_identity_is_blank_but_visible_plus_format_is_not() {
    // Format and control characters are not Unicode whitespace, so a
    // trim-based blank check alone lets an invisible-only identity
    // through as a real, matchable credential.
    for blank in [
        "",
        "   ",
        "\u{00a0}",
        "\u{00ad}",
        "\u{200b}",
        "\u{200c}",
        "\u{200d}",
        "\u{2060}",
        "\u{feff}",
        "\u{0001}",
        " \u{200b}\u{feff} ",
        // The wider format class: arabic letter mark, deprecated
        // format control, interlinear annotation anchor, variation
        // selectors (both planes), tag space, combining grapheme
        // joiner, mongolian vowel separator, bidi override.
        "\u{061c}",
        "\u{206a}",
        "\u{fff9}",
        "\u{fe0f}",
        "\u{e0100}",
        "\u{e0020}",
        "\u{034f}",
        "\u{180e}",
        "\u{202e}",
        // Renders-as-nothing beyond `Cf`.
        "\u{2800}",
        "\u{115f}",
        "\u{180b}",
        " \u{206a}\u{fe0f} ",
    ] {
        assert!(is_blank_identity(blank), "{blank:?} must be blank");
    }
    for real in [
        "x",
        " cust-1 ",
        "cust-\u{200b}1",
        "GC-\u{feff}1",
        "GC\u{206a}-1",
        "GC\u{fe0f}-1",
    ] {
        assert!(!is_blank_identity(real), "{real:?} must not be blank");
    }
}

#[test]
fn identity_bearing_core_strips_edge_whitespace_and_controls_only() {
    // Exact spelling is its own bearing core.
    assert_eq!(identity_bearing_core("cat-food"), "cat-food");
    // Edge whitespace padding.
    assert_eq!(identity_bearing_core("  cat-food  "), "cat-food");
    // Edge control characters (ESC is control, not whitespace, so
    // a whitespace trim alone would miss these).
    assert_eq!(identity_bearing_core("\u{1b}cat-food\u{1b}"), "cat-food");
    // Mixed edge whitespace and controls, both ends.
    assert_eq!(
        identity_bearing_core(" \u{1b}\t cat-food \u{7} "),
        "cat-food"
    );
    // Interior control is part of the spelling: a different
    // identity, not a near-miss of the core.
    assert_eq!(identity_bearing_core("cat-\u{1b}food"), "cat-\u{1b}food");
    // Interior whitespace likewise stays.
    assert_eq!(
        identity_bearing_core(" front register 1 "),
        "front register 1"
    );
    // Nothing but edge material bears on no identity.
    assert_eq!(identity_bearing_core("\u{1b} \u{7}"), "");
    assert_eq!(identity_bearing_core(""), "");
}

#[test]
fn blank_verbatim_reads_absent_and_padded_round_trips() {
    // A blank stored secret is no secret; a padded real secret is
    // exact material and must not be re-spelled by trimming.
    assert_eq!(present_verbatim(None), None);
    assert_eq!(present_verbatim(Some(String::default())), None);
    assert_eq!(present_verbatim(Some(" \t\n".to_string())), None);
    assert_eq!(
        present_verbatim(Some(" s3cret ".to_string())),
        Some(" s3cret ".to_string())
    );
    assert_eq!(present_verbatim_ref(None), None);
    assert_eq!(present_verbatim_ref(Some("   ")), None);
    assert_eq!(present_verbatim_ref(Some(" s3cret ")), Some(" s3cret "));
}
