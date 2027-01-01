//! Encrypted kasir.mu data export/import format (`.kasirpkg`).
//!
//! The format implementation lives in `kasirmu-export` since 2026-12-30
//! (core-ceiling extraction); this module keeps the historical
//! `kasirmu_core::kasirpkg` paths and the [`CoreError`] surface, converting
//! `ExportError` back variant-for-variant so refusal kinds and messages
//! are unchanged.

use std::collections::HashMap;

use crate::error::CoreError;

pub use kasirmu_export::kasirpkg::{
    KasirpkgHeader, KasirpkgPayload, MAX_COMPRESSED_PACKAGE_BYTES, MAX_DECOMPRESSED_BYTES,
    MAX_PAYLOAD_NODES, MAX_ROWS_PER_COLLECTION,
};

/// Refuse a package whose compressed size crosses
/// [`MAX_COMPRESSED_PACKAGE_BYTES`] before it is read into memory.
///
/// # Errors
///
/// [`CoreError::PackageLimitExceeded`] naming the compressed-size bound.
pub fn check_package_size(size: u64) -> Result<(), CoreError> {
    Ok(kasirmu_export::kasirpkg::check_package_size(size)?)
}

/// Export data into an encrypted `.kasirpkg` byte vector.
///
/// # Errors
///
/// Returns [`CoreError::Validation`] if `password` is empty or all
/// whitespace, and `CoreError::Internal` if the header cannot fit or
/// encryption setup fails.
pub fn export_kasirpkg(
    password: &str,
    store_name: &str,
    app_version: &str,
    data_types: Vec<String>,
    features: HashMap<String, String>,
    payload: &KasirpkgPayload,
) -> Result<Vec<u8>, CoreError> {
    Ok(kasirmu_export::kasirpkg::export_kasirpkg(
        password,
        store_name,
        app_version,
        data_types,
        features,
        payload,
    )?)
}

/// Import (decrypt + decompress + parse) an `.kasirpkg` byte vector.
///
/// Import is bounded (H4): [`MAX_COMPRESSED_PACKAGE_BYTES`] on the file,
/// [`MAX_DECOMPRESSED_BYTES`] on the decoded JSON, and
/// [`MAX_ROWS_PER_COLLECTION`] on every collection.
///
/// # Errors
///
/// [`CoreError::PackageLimitExceeded`] when the package crosses one of
/// those bounds, and `CoreError::Internal` if decryption or decompression
/// fails (wrong password or corrupt data).
pub fn import_kasirpkg(
    data: &[u8],
    password: &str,
) -> Result<(KasirpkgHeader, KasirpkgPayload), CoreError> {
    Ok(kasirmu_export::kasirpkg::import_kasirpkg(data, password)?)
}

/// Fixed key the `fuzz` seam decrypts with; see
/// `kasirmu_export::kasirpkg::FUZZ_KASIRPKG_KEY`.
#[cfg(feature = "fuzz")]
pub use kasirmu_export::kasirpkg::FUZZ_KASIRPKG_KEY;

/// Fuzz-only import entry; see
/// `kasirmu_export::kasirpkg::fuzz_import_kasirpkg`.
///
/// # Errors
///
/// Exactly the errors [`import_kasirpkg`] returns.
#[cfg(feature = "fuzz")]
pub fn fuzz_import_kasirpkg(data: &[u8]) -> Result<(KasirpkgHeader, KasirpkgPayload), CoreError> {
    Ok(kasirmu_export::kasirpkg::fuzz_import_kasirpkg(data)?)
}
