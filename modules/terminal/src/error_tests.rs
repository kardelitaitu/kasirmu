//! Unit tests for `error`.
//!
//! Moved out of `error.rs` to satisfy the AGENTS.md section 2 rule that unit
//! tests live in a sibling `*_tests.rs` file rather than inside a production
//! `.rs` file. Wired from `error.rs` with:
//!   `#[cfg(test)] #[path = "error_tests.rs"] mod tests;`

use super::*;

#[test]
fn terminal_error_validation_message() {
    let err = TerminalError::validation("name", "must not be empty");
    assert!(matches!(
        err,
        TerminalError::Validation { field, .. } if field == "name"
    ));
    assert_eq!(
        format!("{err}"),
        "validation error on name: must not be empty"
    );
}

#[test]
fn terminal_error_not_found_message() {
    let err = TerminalError::NotFound {
        entity: "terminal",
        id: "bad-id".into(),
    };
    assert_eq!(format!("{err}"), "not found: terminal bad-id");
}

#[test]
fn terminal_error_from_rusqlite() {
    let rusqlite_err = rusqlite::Error::QueryReturnedNoRows;
    let err = TerminalError::from(rusqlite_err);
    assert!(matches!(err, TerminalError::Db(_)));
    // The Display prefix is what an operator greps logs for: a database
    // failure must not read as a validation or namespace refusal.
    let shown = format!("{err}");
    // The inner reason rides along: a constant display would leave an
    // operator with "database error" and nothing to act on.
    assert_eq!(
        shown,
        format!("database error: {}", rusqlite::Error::QueryReturnedNoRows),
        "Db display must name the database and keep the reason"
    );
}

#[test]
fn terminal_error_from_namespace() {
    use kasirmu_core::db::namespaced::NamespaceError;

    let err = TerminalError::from(NamespaceError::Sql("unquotable statement".into()));
    assert!(matches!(err, TerminalError::Namespace(_)));
    let shown = format!("{err}");
    assert!(
        shown.starts_with("namespace error: ") && shown.contains("unquotable statement"),
        "Namespace display must name the namespace and keep the reason, got {shown:?}"
    );
}
