//! Unit tests for the settings-domain error taxonomy.
//!
//! Moved out of `error.rs` to satisfy the AGENTS.md section 2 rule that unit
//! tests live in a sibling `*_tests.rs` file rather than inside a production
//! `.rs` file. Wired from `error.rs` with:
//!   `#[cfg(test)] #[path = "error_tests.rs"] mod tests;`

use super::*;

#[test]
fn settings_error_validation_message() {
    let err = SettingsError::validation("key", "must not be empty");
    assert!(matches!(
        err,
        SettingsError::Validation { field, .. } if field == "key"
    ));
    assert_eq!(
        format!("{err}"),
        "validation error on key: must not be empty"
    );
}

#[test]
fn settings_error_not_found_message() {
    let err = SettingsError::NotFound {
        entity: "setting",
        id: "missing_key".into(),
    };
    assert_eq!(format!("{err}"), "not found: setting missing_key");
}

#[test]
fn settings_error_from_rusqlite() {
    let rusqlite_err = rusqlite::Error::QueryReturnedNoRows;
    let err = SettingsError::from(rusqlite_err);
    assert!(matches!(err, SettingsError::Db(_)));
    assert_eq!(
        format!("{err}"),
        format!("database error: {}", rusqlite::Error::QueryReturnedNoRows),
        "the Db display names its layer, like its sibling variants"
    );
}

#[test]
fn settings_error_from_namespace_keeps_the_violation() {
    use kasirmu_core::db::namespaced::{ModuleId, NamespaceError};
    use std::error::Error as _;

    // The namespace refusal is how a foreign-table reach surfaces through
    // this crate: conversion must keep the variant (callers match on it),
    // the message must name the table and owner, and the source chain
    // must stay intact for diagnostics.
    let err = SettingsError::from(NamespaceError::Foreign {
        table: "sales".into(),
        owner: ModuleId("sales"),
        self_owner: ModuleId("settings"),
    });
    assert!(
        matches!(
            err,
            SettingsError::Namespace(NamespaceError::Foreign { .. })
        ),
        "expected the namespace variant, got {err:?}"
    );
    let message = format!("{err}");
    assert!(
        message.contains("sales") && message.contains("settings"),
        "message must name table and module, got: {message}"
    );
    assert!(
        message.starts_with("namespace error: "),
        "the Namespace display names its layer, got: {message}"
    );
    assert!(err.source().is_some(), "source chain must stay intact");
}
