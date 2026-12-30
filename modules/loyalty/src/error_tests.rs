//! Unit tests for `error`.
//!
//! Moved out of `error.rs` to satisfy the AGENTS.md section 2 rule that unit
//! tests live in a sibling `*_tests.rs` file rather than inside a production
//! `.rs` file. Wired from `error.rs` with:
//!   `#[cfg(test)] #[path = "error_tests.rs"] mod tests;`

use super::*;

#[test]
fn loyalty_error_validation_message() {
    let err = LoyaltyError::validation("card_number", "must not be empty");
    assert!(matches!(
        err,
        LoyaltyError::Validation { field, .. } if field == "card_number"
    ));
    assert_eq!(
        format!("{err}"),
        "validation error on card_number: must not be empty"
    );
}

#[test]
fn loyalty_error_not_found_message() {
    let err = LoyaltyError::NotFound {
        entity: "loyalty_account",
        id: "cust-xxx".into(),
    };
    assert_eq!(format!("{err}"), "not found: loyalty_account cust-xxx");
}

#[test]
fn loyalty_error_from_rusqlite() {
    let rusqlite_err = rusqlite::Error::QueryReturnedNoRows;
    let err = LoyaltyError::from(rusqlite_err);
    assert!(matches!(err, LoyaltyError::Db(_)));
}

#[test]
fn loyalty_error_from_namespace_keeps_its_variant() {
    // Mutation pin: the Db/Namespace display prefixes could be swapped
    // without any test noticing, and the Namespace `#[from]` conversion
    // was never exercised directly. A namespace refusal (the repository
    // reaching outside its grant) must surface as its own variant, not
    // be misreported as a database failure an operator would chase in
    // the wrong layer.
    let err = LoyaltyError::from(NamespaceError::Sql("ungranted table".into()));
    assert!(matches!(err, LoyaltyError::Namespace(_)));
    assert!(
        format!("{err}").starts_with("namespace error: ")
            && format!("{err}").contains("ungranted table"),
        "Namespace variant must keep its own prefix, got: {err}"
    );

    let err = LoyaltyError::from(rusqlite::Error::QueryReturnedNoRows);
    assert!(matches!(err, LoyaltyError::Db(_)));
    assert!(
        format!("{err}").starts_with("database error: "),
        "Db variant must keep its own prefix, got: {err}"
    );
}

#[test]
fn loyalty_error_validation_preserves_the_named_field() {
    // Mutation pin: hardcoding the field to "card_number" in
    // `LoyaltyError::validation` survived the whole suite, because the
    // only existing caller in tests named that one field. The field is
    // how a caller tells which input was refused, so a validation error
    // for any other field must keep its own name and message.
    for (field, message) in [
        ("points", "must not be negative"),
        ("customer_id", "must not be blank"),
    ] {
        let err = LoyaltyError::validation(field, message);
        assert!(
            matches!(
                &err,
                LoyaltyError::Validation { field: got_field, message: got_message }
                    if *got_field == field && got_message == message
            ),
            "validation error must preserve field {field:?} and its message, got: {err:?}"
        );
    }
}
