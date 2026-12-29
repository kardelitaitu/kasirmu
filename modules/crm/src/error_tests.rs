//! Unit tests for `error`.
//!
//! Moved out of `error.rs` to satisfy the AGENTS.md section 2 rule that unit
//! tests live in a sibling `*_tests.rs` file rather than inside a production
//! `.rs` file. Wired from `error.rs` with:
//!   `#[cfg(test)] #[path = "error_tests.rs"] mod tests;`

use super::*;

#[test]
fn crm_error_validation_message() {
    let err = CrmError::validation("name", "must not be empty");
    assert!(matches!(
        err,
        CrmError::Validation { field, .. } if field == "name"
    ));
    assert_eq!(
        format!("{err}"),
        "validation error on name: must not be empty"
    );
}

#[test]
fn crm_error_not_found_message() {
    let err = CrmError::NotFound {
        entity: "customer",
        id: "bad-id".into(),
    };
    assert_eq!(format!("{err}"), "not found: customer bad-id");
}

#[test]
fn crm_error_from_rusqlite() {
    let rusqlite_err = rusqlite::Error::QueryReturnedNoRows;
    let err = CrmError::from(rusqlite_err);
    assert!(matches!(err, CrmError::Db(_)));
}

/// The Db and Namespace variants keep their distinguishing display
/// prefixes so logs can tell a storage failure from a governance refusal.
#[test]
fn crm_error_db_and_namespace_display_prefixes() {
    let db = CrmError::from(rusqlite::Error::QueryReturnedNoRows);
    assert!(
        format!("{db}").starts_with("database error: "),
        "unexpected Db display: {db}"
    );
    let ns = CrmError::from(NamespaceError::Db("boom".into()));
    let rendered = format!("{ns}");
    assert!(
        rendered.starts_with("namespace error: ") && rendered.contains("boom"),
        "unexpected Namespace display: {rendered}"
    );
}
