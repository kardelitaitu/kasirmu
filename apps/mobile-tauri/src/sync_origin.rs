//! Persisting the sync server URL from the boot attestation cascade.
//!
//! `app_setup.rs` is compiled only for the real app
//! (`#[cfg(not(test))]`), so this decision lived where no test could
//! reach it — and it was wrong there: the cascade result was discarded
//! and the URL derived unconditionally from `resolved_origin()`, which
//! on a boot where nothing attested hands back the env override or the
//! compiled MAIN default. Storing either freezes it: a transient env
//! override outlives its process, and a stored MAIN blocks a later
//! attested FALLBACK of a later boot from ever deriving — the exact migration
//! ADR #55 exists for. Same extraction as `lan_identity`; the desktop
//! twin is `setup_cloud.rs` (1c1f44791).

/// Store the sync URL from an origin that attested this boot.
///
/// `Some(origin)` proved it holds the license keypair; it is stored
/// only when no sync URL is configured yet, so an operator URL always
/// wins. `None` — nothing attested — stores nothing, so a later boot
/// that does attest can still derive. Returns whether a URL was
/// written.
pub(crate) fn derive_sync_url_from_attested_origin(
    conn: &rusqlite::Connection,
    attested_origin: Option<&str>,
) -> Result<bool, kasirmu_core::CoreError> {
    match attested_origin {
        Some(origin) => kasirmu_core::derive_sync_url_if_unset(conn, origin),
        None => Ok(false),
    }
}

#[cfg(test)]
#[path = "sync_origin_tests.rs"]
mod sync_origin_tests;
