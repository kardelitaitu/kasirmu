//! Sibling unit tests for `boolean.rs`.

use super::*;

#[test]
fn exact_accepts_only_0_and_1() {
    assert_eq!(exact("is_active", 0), Ok(false));
    assert_eq!(exact("is_active", 1), Ok(true));
    for bad in [2_i64, -1, i64::MIN, i64::MAX] {
        let err = exact("is_active", bad).unwrap_err();
        assert_eq!(err.field, "is_active");
        assert_eq!(err.value, bad);
        assert_eq!(
            err.to_string(),
            format!("column is_active: expected boolean 0 or 1, got {bad}")
        );
    }
}

crate::exact_bool_deserializer!(de_is_active, "is_active");

#[derive(Debug, serde::Deserialize)]
struct WireRow {
    #[serde(deserialize_with = "de_is_active")]
    is_active: bool,
}

#[test]
fn wire_boolean_refuses_non_boolean_by_name() {
    assert!(
        serde_json::from_str::<WireRow>(r#"{"is_active":true}"#)
            .unwrap()
            .is_active
    );
    assert!(
        !serde_json::from_str::<WireRow>(r#"{"is_active":false}"#)
            .unwrap()
            .is_active
    );
    // A peer sending a number for a boolean column refuses naming the
    // field — 2/-1 (corrupt) and 0/1 (wrong wire type) alike.
    for bad in ["2", "-1", "0", "1", "\"yes\"", "null"] {
        let err = serde_json::from_str::<WireRow>(&format!(r#"{{"is_active":{bad}}}"#))
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("is_active: expected boolean"),
            "refusal must name the field, got: {err}"
        );
    }
}
