use super::*;

/// One negative-margin case: the field name `validate_layout` must
/// report, paired with the setter that makes that margin negative.
type NegativeMarginCase = (&'static str, fn(&mut ReceiptLayout));

fn content() -> ReceiptContent {
    ReceiptContent {
        required_fields: vec!["store_name".into(), "total".into()],
        footer_text: "thank you".into(),
        show_tax: true,
        show_currency: false,
        decimal_separator: "dot".into(),
        tax_id_label: None,
        tax_regime: None,
    }
}

fn layout() -> ReceiptLayout {
    ReceiptLayout {
        paper_width_mm: Some(80),
        margin_top_mm: Some(0),
        margin_bottom_mm: None,
        margin_left_mm: None,
        margin_right_mm: None,
        show_logo: None,
        print_copies: Some(1),
        show_table_number: None,
        footer_note: None,
    }
}

#[test]
fn validate_content_accepts_every_closed_code_and_separator() {
    for sep in ["dot", "comma", "none"] {
        let mut c = content();
        c.required_fields = RECEIPT_ELEMENT_CODES.iter().map(|s| (*s).into()).collect();
        c.decimal_separator = sep.into();
        assert!(validate_content(&c).is_ok(), "separator {sep}");
    }
    let mut c = content();
    c.required_fields.clear();
    assert!(
        validate_content(&c).is_ok(),
        "no mandatory fields is a choice"
    );
}

#[test]
fn validate_content_refuses_unknown_duplicate_and_miscased_codes() {
    for fields in [
        vec!["store_name", "logo"],
        vec!["total", "total"],
        vec!["Total"],
        vec![" total"],
        vec![""],
    ] {
        let mut c = content();
        c.required_fields = fields.iter().map(|s| (*s).into()).collect();
        let err = validate_content(&c).expect_err("must refuse");
        assert_eq!(err.field, "required_fields", "{fields:?}");
    }
}

#[test]
fn validate_content_footer_cap_counts_chars_not_bytes() {
    let mut c = content();
    c.footer_text = "é".repeat(500);
    assert!(validate_content(&c).is_ok(), "500 multibyte chars fit");
    c.footer_text = "é".repeat(501);
    let err = validate_content(&c).expect_err("501 chars refuse");
    assert_eq!(err.field, "footer_text");
}

#[test]
fn validate_content_refuses_unlisted_decimal_separators() {
    for sep in ["Dot", "DOT", "", "dot ", ".", "comma,"] {
        let mut c = content();
        c.decimal_separator = sep.into();
        let err = validate_content(&c).expect_err("must refuse");
        assert_eq!(err.field, "decimal_separator", "{sep:?}");
    }
}

#[test]
fn parse_json_object_accepts_objects_and_refuses_every_other_shape() {
    let map = parse_json_object(r#"{"a":1,"b":{"c":[true,null]}}"#, "cfg").unwrap();
    assert_eq!(map["a"], 1);
    assert!(parse_json_object("{}", "cfg").unwrap().is_empty());
    for raw in [
        "[]", "[1]", "\"x\"", "42", "null", "true", "", "{", "not json",
    ] {
        let err = parse_json_object(raw, "cfg").expect_err("must refuse");
        assert_eq!(err.field, "cfg", "{raw:?}");
        assert!(
            err.message.contains("JSON object"),
            "{raw:?}: {}",
            err.message
        );
    }
}

#[test]
fn validate_layout_scope_is_workspace_or_terminal_only() {
    for scope in ["workspace", "terminal"] {
        assert!(validate_layout(scope, &layout()).is_ok(), "{scope}");
    }
    for scope in ["entity", "Workspace", "TERMINAL", "", " workspace"] {
        let err = validate_layout(scope, &layout()).expect_err("must refuse");
        assert_eq!(err.field, "scope_type", "{scope:?}");
    }
}

#[test]
fn validate_layout_paper_width_bounds_are_inclusive() {
    for width in [20, 58, 80, 120] {
        let mut l = layout();
        l.paper_width_mm = Some(width);
        assert!(validate_layout("terminal", &l).is_ok(), "{width}");
    }
    for width in [19, 121, 0, -80] {
        let mut l = layout();
        l.paper_width_mm = Some(width);
        let err = validate_layout("terminal", &l).expect_err("must refuse");
        assert_eq!(err.field, "paper_width_mm", "{width}");
    }
}

#[test]
fn validate_layout_refuses_each_negative_margin_by_name() {
    let setters: [NegativeMarginCase; 4] = [
        ("margin_top_mm", |l| l.margin_top_mm = Some(-1)),
        ("margin_bottom_mm", |l| l.margin_bottom_mm = Some(-1)),
        ("margin_left_mm", |l| l.margin_left_mm = Some(-1)),
        ("margin_right_mm", |l| l.margin_right_mm = Some(-1)),
    ];
    for (name, set) in setters {
        let mut l = layout();
        set(&mut l);
        let err = validate_layout("workspace", &l).expect_err("must refuse");
        assert_eq!(err.field, name);
    }
}

#[test]
fn validate_layout_copies_and_footer_note_bounds() {
    let mut l = layout();
    l.print_copies = Some(0);
    assert!(
        validate_layout("terminal", &l).is_ok(),
        "zero copies is off"
    );
    l.print_copies = Some(-1);
    assert_eq!(
        validate_layout("terminal", &l).expect_err("refuse").field,
        "print_copies"
    );
    let mut l = layout();
    l.footer_note = Some("é".repeat(500));
    assert!(validate_layout("terminal", &l).is_ok());
    l.footer_note = Some("é".repeat(501));
    assert_eq!(
        validate_layout("terminal", &l).expect_err("refuse").field,
        "footer_note"
    );
}

#[test]
fn validate_layout_all_unset_falls_through() {
    let l = ReceiptLayout {
        paper_width_mm: None,
        margin_top_mm: None,
        margin_bottom_mm: None,
        margin_left_mm: None,
        margin_right_mm: None,
        show_logo: None,
        print_copies: None,
        show_table_number: None,
        footer_note: None,
    };
    assert!(validate_layout("workspace", &l).is_ok());
}

#[test]
fn receipt_source_wire_names_match_serde() {
    for source in [
        ReceiptSource::Entity,
        ReceiptSource::Terminal,
        ReceiptSource::Workspace,
        ReceiptSource::Legacy,
        ReceiptSource::Unset,
    ] {
        let wire = serde_json::to_value(source).unwrap();
        assert_eq!(wire, serde_json::Value::String(source.as_str().into()));
    }
}

#[test]
fn pinned_code_and_key_lists_are_unique() {
    assert_eq!(RECEIPT_ELEMENT_CODES.len(), 10);
    assert_eq!(LEGACY_RECEIPT_KEYS.len(), 10);
    for list in [RECEIPT_ELEMENT_CODES, LEGACY_RECEIPT_KEYS] {
        let unique: std::collections::HashSet<_> = list.iter().collect();
        assert_eq!(unique.len(), list.len());
    }
    assert!(
        LEGACY_RECEIPT_KEYS
            .iter()
            .all(|k| k.starts_with("receipt."))
    );
}
