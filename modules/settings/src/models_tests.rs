use super::*;

#[test]
fn setting_item_debug_never_prints_the_value() {
    let mut item = SettingItem::new("store.name", "sk_live_value_must_not_leak");
    item.updated_at = "2026-12-29T10:00:00.000Z".into();
    let debug = format!("{item:?}");
    assert!(
        !debug.contains("sk_live_value_must_not_leak"),
        "Debug must redact the value, got: {debug}"
    );
    assert!(debug.contains("store.name"), "key stays visible: {debug}");
    assert!(
        debug.contains("[redacted]"),
        "value renders as the redaction marker: {debug}"
    );
    assert!(
        debug.contains("2026-12-29T10:00:00.000Z"),
        "stamp stays visible for diagnostics: {debug}"
    );
}

/// Mutation (2026-12-29): `new` stamping a fabricated `updated_at`
/// survived, because no test read the fields back. A freshly built item
/// has not been persisted, so it carries key and value and no stamp.
#[test]
fn setting_item_new_carries_key_and_value_with_no_stamp_yet() {
    let item = SettingItem::new("store.name", "Toko");
    assert_eq!(item.key, "store.name");
    assert_eq!(item.value, "Toko");
    assert_eq!(item.updated_at, "");
}
