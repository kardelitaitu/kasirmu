use super::*;

#[test]
fn setting_item_debug_never_prints_the_value() {
    let item = SettingItem::new("store.name", "sk_live_value_must_not_leak");
    let debug = format!("{item:?}");
    assert!(
        !debug.contains("sk_live_value_must_not_leak"),
        "Debug must redact the value, got: {debug}"
    );
    assert!(debug.contains("store.name"), "key stays visible: {debug}");
}
