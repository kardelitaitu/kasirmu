use super::*;

#[test]
fn barcode_new_defaults_to_any_symbology() {
    let b = Barcode::new("12345");
    assert_eq!(b.code, "12345");
    assert_eq!(b.symbology, BarcodeSymbology::Any);
}

#[test]
fn device_info_display_format() {
    let info = DeviceInfo::new("OZ", "Mock", "0001");
    assert_eq!(info.display(), "OZ Mock (0001)");
}

#[test]
fn barcode_with_explicit_symbology() {
    let b = Barcode {
        code: "012345678905".into(),
        symbology: BarcodeSymbology::Ean13,
    };
    assert_eq!(b.code, "012345678905");
    assert_eq!(b.symbology, BarcodeSymbology::Ean13);
}

#[test]
fn device_info_empty_serial() {
    let info = DeviceInfo::new("test", "dev", "");
    assert_eq!(info.display(), "test dev ()");
}

#[test]
fn device_info_long_fields() {
    let info = DeviceInfo::new("Honeywell", "Voyager 1450g", "ABC123XYZ");
    assert_eq!(info.vendor, "Honeywell");
    assert_eq!(info.model, "Voyager 1450g");
    assert_eq!(info.serial, "ABC123XYZ");
}

#[test]
fn barcode_symbology_debug_and_clone() {
    let variants = [
        BarcodeSymbology::Any,
        BarcodeSymbology::Ean13,
        BarcodeSymbology::UpcA,
        BarcodeSymbology::Code128,
        BarcodeSymbology::Qr,
        BarcodeSymbology::Pdf417,
    ];
    for &v in &variants {
        let cloned = v;
        assert_eq!(format!("{cloned:?}"), format!("{v:?}"));
    }
}

#[test]
fn barcode_eq_and_hash() {
    use std::collections::HashSet;
    let b1 = Barcode::new("ABC");
    let b2 = Barcode::new("ABC");
    let b3 = Barcode::new("XYZ");
    assert_eq!(b1, b2);
    assert_ne!(b1, b3);

    let mut set = HashSet::new();
    set.insert(b1);
    set.insert(b2);
    set.insert(b3);
    assert_eq!(set.len(), 2, "only 2 distinct barcodes: ABC and XYZ");
}

#[test]
fn device_info_eq() {
    let a = DeviceInfo::new("a", "b", "c");
    let b = DeviceInfo::new("a", "b", "c");
    let c = DeviceInfo::new("x", "y", "z");
    assert_eq!(a, b);
    assert_ne!(a, c);
}

#[test]
fn barcode_serde_roundtrip() {
    let b = Barcode {
        code: "12345".into(),
        symbology: BarcodeSymbology::Ean13,
    };
    let json = serde_json::to_string(&b).unwrap();
    let back: Barcode = serde_json::from_str(&json).unwrap();
    assert_eq!(back, b);
}

#[test]
fn device_info_serde_roundtrip() {
    let info = DeviceInfo::new("OZ", "Mock", "0001");
    let json = serde_json::to_string(&info).unwrap();
    let back: DeviceInfo = serde_json::from_str(&json).unwrap();
    assert_eq!(back, info);
}

// ── Empty / unnormalized identity ─────────────────────────────────

#[test]
fn empty_identity_is_stored_verbatim_and_renders_empty() {
    // DeviceInfo performs no validation or normalization: drivers that
    // cannot read a serial report "" and the setup wizard shows what
    // was reported. Pin that — a future "helpful" placeholder or trim
    // changes identity comparisons and log lines everywhere.
    let info = DeviceInfo::new("", "", "");
    assert_eq!(info.vendor, "");
    assert_eq!(info.model, "");
    assert_eq!(info.serial, "");
    assert_eq!(info.display(), "  ()");
    assert_eq!(info, DeviceInfo::new("", "", ""));
    assert_ne!(info, DeviceInfo::new("", "", "x"));

    let json = serde_json::to_string(&info).unwrap();
    let back: DeviceInfo = serde_json::from_str(&json).unwrap();
    assert_eq!(back, info);
}

#[test]
fn identity_fields_are_not_trimmed_or_normalized() {
    let info = DeviceInfo::new(" Acme ", "M 1", " s-1 ");
    assert_eq!(info.vendor, " Acme ");
    assert_eq!(info.display(), " Acme  M 1 ( s-1 )");
}

#[test]
fn device_info_hash_agrees_with_equality() {
    use std::collections::HashSet;
    let mut set = HashSet::new();
    set.insert(DeviceInfo::new("a", "b", "c"));
    set.insert(DeviceInfo::new("a", "b", "c"));
    set.insert(DeviceInfo::new("a", "b", "d"));
    set.insert(DeviceInfo::new("", "", ""));
    assert_eq!(set.len(), 3);
}

#[test]
fn device_info_serde_wire_shape_is_stable() {
    let info = DeviceInfo::new("OZ", "Mock", "0001");
    assert_eq!(
        serde_json::to_string(&info).unwrap(),
        "{\"vendor\":\"OZ\",\"model\":\"Mock\",\"serial\":\"0001\"}"
    );
}

#[test]
fn empty_barcode_code_is_stored_verbatim() {
    // Barcode::new does not reject or normalize: an empty read stays
    // empty (callers decide what an empty scan means), and it is
    // distinct from a literal "0".
    let b = Barcode::new("");
    assert_eq!(b.code, "");
    assert_eq!(b.symbology, BarcodeSymbology::Any);
    assert_eq!(b, Barcode::new(""));
    assert_ne!(b, Barcode::new("0"));
    assert_eq!(
        serde_json::to_string(&b).unwrap(),
        "{\"code\":\"\",\"symbology\":\"Any\"}"
    );
    let back: Barcode = serde_json::from_str("{\"code\":\"\",\"symbology\":\"Any\"}").unwrap();
    assert_eq!(back, b);
}

#[test]
fn barcode_code_is_not_trimmed() {
    assert_eq!(Barcode::new(" 0123 ").code, " 0123 ");
}

#[test]
fn barcode_symbology_wire_names_are_stable() {
    let cases = [
        (BarcodeSymbology::Any, "\"Any\""),
        (BarcodeSymbology::Ean13, "\"Ean13\""),
        (BarcodeSymbology::UpcA, "\"UpcA\""),
        (BarcodeSymbology::Code128, "\"Code128\""),
        (BarcodeSymbology::Qr, "\"Qr\""),
        (BarcodeSymbology::Pdf417, "\"Pdf417\""),
    ];
    for (symbology, wire) in cases {
        assert_eq!(
            serde_json::to_string(&symbology).unwrap(),
            wire,
            "{symbology:?}"
        );
        let back: BarcodeSymbology = serde_json::from_str(wire).unwrap();
        assert_eq!(back, symbology);
    }
}
