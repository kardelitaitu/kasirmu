//! Tests for the data-management DTOs — sibling test file per AGENTS.md,
//! wired from `data_dto.rs`.
//!
//! The contract under test is a security one: the export/import argument
//! DTOs carry the package password, and their manual `Debug` impls exist
//! solely so that password can never reach a log line that formats the
//! args. A derived `Debug` (or a manual impl edited to print the field)
//! would leak the credential that decrypts a full store export.

use super::*;

const SENTINEL: &str = "sentinel-password-must-never-print-7f3a";

#[test]
fn export_args_debug_redacts_password_but_keeps_diagnostic_fields() {
    let args = ExportDataArgs {
        types: vec!["products".into(), "sales".into()],
        password: SENTINEL.into(),
        output_path: "exports/export.kasirpkg".into(),
        date_from: Some("2026-01-01".into()),
        date_to: None,
    };
    for rendered in [format!("{args:?}"), format!("{args:#?}")] {
        assert!(
            !rendered.contains(SENTINEL),
            "export password leaked into Debug output: {rendered}"
        );
        assert!(
            rendered.contains("<redacted>"),
            "redaction marker missing: {rendered}"
        );
        // Redaction must not blank the whole struct: operators still need
        // the non-secret fields to diagnose a failed export.
        assert!(rendered.contains("products"), "{rendered}");
        assert!(rendered.contains("exports/export.kasirpkg"), "{rendered}");
        assert!(rendered.contains("2026-01-01"), "{rendered}");
    }
}

#[test]
fn import_preview_args_debug_redacts_password() {
    let args = ImportPreviewArgs {
        file_path: "imports/incoming.kasirpkg".into(),
        password: SENTINEL.into(),
    };
    for rendered in [format!("{args:?}"), format!("{args:#?}")] {
        assert!(
            !rendered.contains(SENTINEL),
            "import-preview password leaked into Debug output: {rendered}"
        );
        assert!(rendered.contains("<redacted>"), "{rendered}");
        assert!(rendered.contains("imports/incoming.kasirpkg"), "{rendered}");
    }
}

#[test]
fn import_data_args_debug_redacts_password() {
    let args = ImportDataArgs {
        file_path: "imports/incoming.kasirpkg".into(),
        password: SENTINEL.into(),
    };
    for rendered in [format!("{args:?}"), format!("{args:#?}")] {
        assert!(
            !rendered.contains(SENTINEL),
            "import password leaked into Debug output: {rendered}"
        );
        assert!(rendered.contains("<redacted>"), "{rendered}");
        assert!(rendered.contains("imports/incoming.kasirpkg"), "{rendered}");
    }
}
