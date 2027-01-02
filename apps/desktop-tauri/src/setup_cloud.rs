//! Cloud connectivity phases for the desktop shell: debug auto-provision,
//! server-origin attestation (ADR #55) and the background sync daemon.
//!
//! Extracted from `run()`'s setup closure (2026-12-10, SC-3). The
//! auto-provision half is `cfg(debug_assertions)` only — release builds never
//! touch `sync_bootstrap`, which is why the module stays compiled but
//! `#[allow(dead_code)]`.

use crate::commands;
use crate::state::AppState;
use tauri::Manager;

/// Infallible by construction: every phase degrades with a
/// warning rather than failing the boot -- so this returns `()`
/// instead of a `Result` that is always `Ok`, like the other
/// `setup_*` phases.
/// Generic over the runtime so tests can drive the real body
/// on a mock app.
pub(crate) fn configure<R: tauri::Runtime>(app: &mut tauri::App<R>) {
    // ── Auto-provision cloud sync (debug builds only) ────────
    // A fresh dev DB ships with an empty `sync_server_url` and sync
    // disabled, so the background daemon silently no-ops until the
    // user manually configures Settings → Sync. If the cloud server
    // (`DEBUG_SYNC_ORIGIN` — the local Docker stack) is up, request a JWT and
    // persist the connection. Spawned BEFORE the sync daemon so the
    // daemon's first tick (60–120s out) sees the fresh config. Never
    // runs in release builds — an existing configuration is never
    // touched.
    #[cfg(debug_assertions)]
    {
        let bootstrap_db = app.state::<AppState>().db.clone();
        platform_startup::spawn_once("sync auto-provision", async move {
            crate::sync_bootstrap::auto_provision_local_sync(bootstrap_db).await;
        });
    }

    // ── Attest the server origin (ADR #55) ──────────────────────
    // The cascade is what makes `main -> fallback` real: it asks each
    // compiled origin to prove it holds the license keypair and caches the
    // winner for the process, which `license_server_url()` then prefers.
    // Fire-and-forget on purpose: boot is never blocked on a probe, and an
    // unreachable MAIN degrades to the canonical default exactly as it does
    // today until the cascade resolves to the fallback.
    // Captured by the attestation coroutine below; cloned here because
    // `app` is still borrowed by later closures in this block.
    let derive_db = app.state::<AppState>().db.clone();
    platform_startup::spawn_once("server origin attestation", async move {
        let nonce = kasirmu_core::attestation::generate_nonce();
        let attested = kasirmu_core::attestation::resolve_attested_origin(&nonce).await;
        match &attested {
            Some(resolved) => tracing::info!(
                origin = %resolved.url,
                source = resolved.source.as_str(),
                "server origin attested"
            ),
            None => tracing::warn!(
                "no server origin could be attested; staying on the compiled default"
            ),
        }
        // ── Point sync at the origin we just resolved ─────────
        // Auth and sync are one host (ADR #55), so the sync URL is a
        // fact this device already holds. This is NOT the debug-only
        // `sync auto-provision` above: that one writes a loopback URL
        // and a token, and is gated off in release. This writes the
        // real attested origin and nothing else — no credential, and
        // deliberately not `enabled`, because the status probe asks a
        // public endpoint and enabling sync without a working
        // credential would draw a green pill over failing pushes.
        // `derive_sync_url_if_unset` leaves an operator's URL alone.
        // Only an origin that actually attested may be persisted: when
        // the cascade resolves nothing (offline first boot, both names
        // unreachable), `resolved_origin()` would hand back the env
        // override or the compiled MAIN default, and storing either
        // would freeze it as the sync URL — the env override would
        // outlive the process that set it, and a stored MAIN would
        // block a later boot's attested FALLBACK from ever deriving,
        // which is the exact migration ADR #55 exists for.
        let conn = derive_db.lock().await;
        let attested_url = attested.as_ref().map(|resolved| resolved.url.as_str());
        if let Err(e) =
            derive_sync_url_from_attested_origin(&conn, attested_url, cfg!(debug_assertions))
        {
            tracing::warn!(
                error = %e,
                "could not derive the sync server URL from the attested origin;                          sync settings left untouched"
            );
        }
    });
    // ── Background sync daemon ────────────────────────────────
    let db = app.state::<AppState>().db.clone();
    let app_handle = app.handle().clone();
    // SYNC-10: a settings change made on ANOTHER terminal and pulled
    // by either daemon is re-emitted as the `settings_updated` Tauri
    // event — the same wire shape the frontend SettingsContext
    // listens for — so the UI refetches the changed scope. Local
    // saves already publish the domain event; this closes the loop
    // for the sync-applied path. The sink is shared by the SQLite
    // and PostgreSQL daemons.
    // R10 #3: the sink emits through the bridge's EventSink seam, built
    // from the running AppState's BridgeCtx, not a raw handle.
    let settings_sink =
        commands::sync::settings_changed_sink(app.state::<AppState>().bridge_ctx().emitter.clone());
    let sqlite_sink = settings_sink.clone();
    let pg_sink = settings_sink.clone();
    // `start_with_sink` spawns its own worker loop and returns, so
    // this launcher is a one-shot: registering it as a daemon marked
    // the healthy sync loop exited-unexpectedly (and dead) on every
    // boot, masking a real death in the registry (mobile twin fixed
    // in 6096581c03). Worker liveness is the sync daemon's own
    // status, not this launcher's.
    platform_startup::spawn_once("sync daemon", async move {
        let state = app_handle.state::<AppState>();
        state.sync_daemon.start_with_sink(db, sqlite_sink).await;
    });

    // ── Background PostgreSQL sync daemon ─────────────────────
    // The optional PG transport. The daemon no-ops on every tick
    // while `pg_sync.enabled` is off and re-reads the connection
    // settings each cycle, so this unconditional spawn mirrors the
    // SQLite daemon's — the pg_sync_start / pg_sync_stop commands
    // control the same instance.
    let pg_db = app.state::<AppState>().db.clone();
    let pg_app_handle = app.handle().clone();
    // Same one-shot launcher shape as the SQLite sync daemon above:
    // `start_with_sink` spawns the PG worker loop and returns.
    platform_startup::spawn_once("pg sync daemon", async move {
        let state = pg_app_handle.state::<AppState>();
        state.pg_sync_daemon.start_with_sink(pg_db, pg_sink).await;
    });
}

/// Persist the sync server URL from the boot attestation cascade.
///
/// `Some(origin)` is an origin that proved it holds the license
/// keypair this boot; it is stored only when no sync URL is
/// configured yet. `None` — nothing attested — stores nothing, so a
/// later boot that does attest (possibly the fallback name) can
/// still derive, and a transient env override is never frozen into
/// settings. Returns whether a URL was written.
///
/// A debug build never derives: its sync URL belongs to the loopback
/// auto-provision above, which only runs while no URL is configured.
/// Persisting the attested production origin would race it — if
/// attestation lands first, auto-provision sees a configured URL and
/// skips on this and every later boot, leaving the dev install
/// pointed at production instead of the local stack. Attestation
/// still caches the origin for the license path; only this write is
/// release-only. The flag is a parameter so both behaviours are
/// testable in one build.
fn derive_sync_url_from_attested_origin(
    conn: &rusqlite::Connection,
    attested_origin: Option<&str>,
    debug_build: bool,
) -> Result<bool, kasirmu_core::CoreError> {
    match (debug_build, attested_origin) {
        (false, Some(origin)) => kasirmu_core::derive_sync_url_if_unset(conn, origin),
        _ => Ok(false),
    }
}

#[cfg(test)]
#[path = "setup_cloud_tests.rs"]
mod setup_cloud_tests;
