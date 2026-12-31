use super::*;

#[test]
fn not_found_names_the_entity_and_exits_three() {
    let err = CliError::not_found("product", "NOPE");
    assert_eq!(err.to_string(), "Product not found: NOPE");
    assert_eq!(err.kind(), "not_found");
    assert_eq!(err.exit_code(), 3);
}

#[test]
fn validation_names_the_field_and_exits_four() {
    let err = CliError::Validation {
        field: "price",
        message: "price must be >= 0".into(),
    };
    assert_eq!(err.to_string(), "Validation error: price must be >= 0");
    assert_eq!(err.kind(), "validation");
    assert_eq!(err.exit_code(), 4);
    // Non-finding errors are never silent: text mode carries the Error:
    // line, JSON mode the single error document with the stable fields.
    let text = err
        .report_text(false)
        .expect("validation reports in text mode");
    assert!(text.starts_with("Error: "), "{text}");
    let document: serde_json::Value = serde_json::from_str(
        &err.report_text(true)
            .expect("validation reports in JSON mode"),
    )
    .unwrap();
    assert_eq!(document["error"]["kind"], "validation");
    assert_eq!(document["error"]["code"], 4);
    assert_eq!(document["error"]["field"], "price");
}

#[test]
fn conflict_exits_five() {
    let err = CliError::Conflict {
        message: "product already exists (sku)".into(),
    };
    assert_eq!(err.kind(), "conflict");
    assert_eq!(err.exit_code(), 5);
}

#[test]
fn runtime_exits_one() {
    let err = CliError::Runtime(anyhow::anyhow!("disk full"));
    assert_eq!(err.to_string(), "disk full");
    assert_eq!(err.kind(), "runtime");
    assert_eq!(err.exit_code(), 1);
}

#[test]
fn classify_recovers_a_handler_raised_cli_error() {
    let error = anyhow::Error::from(CliError::not_found("sale", "abc"));
    let classified = CliError::classify(error);
    assert!(matches!(classified, CliError::NotFound { .. }));
    assert_eq!(classified.exit_code(), 3);
}

#[test]
fn classify_maps_a_core_not_found() {
    let error = anyhow::Error::from(CoreError::NotFound {
        entity: "customer",
        id: "c1".into(),
    });
    let classified = CliError::classify(error);
    assert!(matches!(classified, CliError::NotFound { .. }));
    assert_eq!(classified.exit_code(), 3);
}

#[test]
fn classify_maps_a_core_validation() {
    let error = anyhow::Error::from(CoreError::Validation {
        field: "price",
        message: "negative".into(),
    });
    let classified = CliError::classify(error);
    assert_eq!(classified.exit_code(), 4);
    assert_eq!(classified.kind(), "validation");
}

#[test]
fn classify_finds_a_core_error_behind_context() {
    let core = CoreError::Validation {
        field: "price",
        message: "negative".into(),
    };
    let error = anyhow::Error::from(core).context("creating product");
    let classified = CliError::classify(error);
    assert_eq!(classified.exit_code(), 4);
}

#[test]
fn classify_leaves_plain_strings_as_runtime() {
    let classified = CliError::classify(anyhow::anyhow!("plain failure"));
    assert_eq!(classified.exit_code(), 1);
}

#[test]
fn implements_std_error() {
    let err = CliError::not_found("user", "u1");
    let _: &dyn std::error::Error = &err;
}

#[test]
fn finding_is_exit_one_runtime_kind_and_reports_nothing_extra() {
    let finding = CliError::Finding("2 problem(s) found".to_string());
    assert_eq!(finding.kind(), "runtime", "findings keep the runtime kind");
    assert_eq!(finding.exit_code(), 1);
    assert_eq!(finding.to_string(), "2 problem(s) found");
    // The command already printed its findings; report must add nothing,
    // in either output mode.
    assert_eq!(finding.report_text(false), None);
    assert_eq!(finding.report_text(true), None);
}
