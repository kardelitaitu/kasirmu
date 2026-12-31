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
        debug.starts_with("SettingItem {"),
        "Debug names the type: {debug}"
    );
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

/// Mutation (2026-12-30): `#[serde(skip)]` on `value`, and dropping the
/// `Clone` or `PartialEq`/`Eq` derives, all survived the whole suite —
/// nothing serialised, cloned, or compared a `SettingItem`. The derives
/// are the public wire/equality contract of this re-exported record: a
/// skipped field silently loses the setting on the wire, and equality
/// must distinguish value and stamp, not just the key.
#[test]
fn setting_item_serde_round_trip_carries_every_field() {
    let mut item = SettingItem::new("store.name", "Toko");
    item.updated_at = "2026-12-30T10:00:00.000Z".into();

    let wire = serde_json::to_value(&item).unwrap();
    assert_eq!(
        wire,
        serde_json::json!({
            "key": "store.name",
            "value": "Toko",
            "updated_at": "2026-12-30T10:00:00.000Z",
        }),
        "every field must reach the wire under its own name"
    );
    let back: SettingItem = serde_json::from_value(wire).unwrap();
    assert_eq!(back, item, "round trip must preserve the whole record");

    let mut cloned = item.clone();
    assert_eq!(cloned, item);
    cloned.value = "Toko Baru".into();
    assert_ne!(cloned, item, "a different value is a different record");
    assert_eq!(item.value, "Toko", "mutating the clone must not alias");

    let mut restamped = item.clone();
    restamped.updated_at = "2026-12-30T11:00:00.000Z".into();
    assert_ne!(restamped, item, "a different stamp is a different record");
}

/// Mutation (2026-12-31): `#[serde(default)]` on `updated_at` survived
/// — the round-trip fixture always carried every field. A wire record
/// missing a field is malformed, not a record with a fabricated empty
/// stamp/value/key: deserialisation must refuse each omission.
#[test]
fn setting_item_wire_refuses_missing_fields() {
    for wire in [
        serde_json::json!({ "value": "Toko", "updated_at": "2026-12-31T00:00:00.000Z" }),
        serde_json::json!({ "key": "store.name", "updated_at": "2026-12-31T00:00:00.000Z" }),
        serde_json::json!({ "key": "store.name", "value": "Toko" }),
    ] {
        assert!(
            serde_json::from_value::<SettingItem>(wire.clone()).is_err(),
            "missing-field wire record must refuse: {wire}"
        );
    }
}
