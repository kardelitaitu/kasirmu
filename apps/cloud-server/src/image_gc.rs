//! Background image GC daemon for the cloud sync server (spec 0046b §3.4/§3.7).
//!
//! Sweeps `image_refs` rows where `refcount = 0` and `updated_at` is older than
//! the grace period (24 hours), then deletes the corresponding files from the
//! image volume.  Runs on an hourly interval.
//!
//! **Two backends, one algorithm (M8).** The sweep reads the spine from the
//! backend the deployment actually uses: [`start_image_gc_loop`] for the SQLite
//! branch, [`start_image_gc_loop_pg`] for Postgres. The Postgres branch used to
//! be missing entirely, so a PG deployment collected nothing — rows and files
//! alike accumulated until the volume filled. Both cycles share
//! [`delete_image_file`] and the IMG-01 cross-tenant guard, which must stay
//! intact: the file store is content-addressed in one directory while refcounts
//! are per tenant, so one tenant's zero-refcount row says nothing about whether
//! the FILE is still needed.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::metrics;
use deadpool_postgres::Pool;
use kasirmu_core::db::Store;
use rusqlite::Connection;
use tokio::sync::Mutex;
use tracing::{error, info, warn};

/// Grace period for orphaned image refs (seconds).  A hash with `refcount = 0`
/// must sit untouched for this long before the file is deleted.
const GC_GRACE_SECS: i64 = 86400; // 24 hours

/// How often the GC sweep runs.
const GC_INTERVAL_SECS: u64 = 3600; // 1 hour

/// Delete one image file from the volume, returning the bytes it freed.
///
/// Read the size BEFORE deletion — once the row is swept from `image_refs` the
/// file size is the only bytes signal left. `None` means nothing was freed:
/// the file was already gone (not an error) or the delete failed (warned).
fn delete_image_file(hash: &str, image_dir: &Path) -> Option<i64> {
    let path = image_dir.join(format!("{hash}.webp"));
    let size = std::fs::metadata(&path)
        .map(|m| m.len() as i64)
        .unwrap_or(0);
    match std::fs::remove_file(&path) {
        Ok(()) => Some(size),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // File already gone — not an error.
            None
        }
        Err(e) => {
            warn!(hash, error = %e, "image GC: failed to delete file");
            None
        }
    }
}

/// Report-mode legacy-volume audit, run once per GC cycle: names any
/// stored file the serve gate now refuses (oversize bytes/dimensions
/// or hash mismatch) so a pre-gate poisoned file is operator-visible.
/// Report only — quarantine is a deliberate operator action, never a
/// background rename under a live spine row.
fn audit_legacy_volume(image_dir: &Path) {
    let audit = kasirmu_api::routes::images::audit_image_volume(image_dir, false);
    if !audit.refused.is_empty() {
        warn!(
            scanned = audit.scanned,
            ok = audit.ok,
            refused = ?audit.refused,
            "image GC: legacy files on volume fail the serve gate (quarantine via audit_image_volume)"
        );
    }
}

/// Start the background image GC loop on a shared SQLite connection.
///
/// Spawns a `tokio` task that runs every hour.  Each cycle:
/// 1. Queries all distinct tenant IDs from `image_refs`.
/// 2. For each tenant, calls `Store::gc_images` with a 24-hour grace period.
/// 3. Deletes the corresponding files from `image_dir`.
/// 4. Logs the freed bytes and count.
pub fn start_image_gc_loop(db: Arc<Mutex<Connection>>, image_dir: PathBuf) {
    tokio::spawn(async move {
        info!("image GC loop started (interval = 1 hour, grace = 24 hours)");

        // Run immediately on startup so orphaned files don't accumulate.
        run_image_gc_cycle(&db, &image_dir).await;

        let mut interval = tokio::time::interval(Duration::from_secs(GC_INTERVAL_SECS));
        interval.tick().await; // skip the immediate first tick

        loop {
            interval.tick().await;
            run_image_gc_cycle(&db, &image_dir).await;
        }
    });
}

/// Start the background image GC loop against Postgres.
///
/// Same interval, grace period and IMG-01 guard as the SQLite loop; only the
/// spine reads differ. This is the arm a PG deployment runs (see `main`), so
/// orphaned images are actually collected there.
pub fn start_image_gc_loop_pg(pool: Pool, image_dir: PathBuf) {
    tokio::spawn(async move {
        info!("image GC loop started on PostgreSQL (interval = 1 hour, grace = 24 hours)");

        run_image_gc_cycle_pg(&pool, &image_dir).await;

        let mut interval = tokio::time::interval(Duration::from_secs(GC_INTERVAL_SECS));
        interval.tick().await; // skip the immediate first tick

        loop {
            interval.tick().await;
            run_image_gc_cycle_pg(&pool, &image_dir).await;
        }
    });
}

/// Execute a single GC cycle.
async fn run_image_gc_cycle(db: &Arc<Mutex<Connection>>, image_dir: &Path) {
    let result = tokio::task::spawn_blocking({
        let db = db.clone();
        let image_dir = image_dir.to_path_buf();
        move || {
            let conn = db.blocking_lock();
            let store = Store::new(&conn);

            // Collect distinct tenant IDs from image_refs.
            let tenants: Vec<String> = match conn
                .prepare("SELECT DISTINCT tenant_id FROM image_refs")
                .and_then(|mut stmt| {
                    let rows = stmt.query_map([], |row| row.get(0))?;
                    rows.collect::<Result<Vec<_>, _>>()
                }) {
                Ok(t) => t,
                Err(e) => {
                    error!(error = %e, "image GC: failed to query tenants");
                    return;
                }
            };

            let mut total_freed_bytes: i64 = 0;
            let mut total_count: usize = 0;
            // M4: the bytes gauge is aggregate (no tenant label), so every
            // tenant's usage is folded in — not only the ones that happened
            // to have rows to sweep.
            let mut total_used_bytes: i64 = 0;

            for tenant_id in &tenants {
                match store.gc_images(tenant_id, GC_GRACE_SECS) {
                    Ok(hashes) => {
                        let count = hashes.len();
                        total_used_bytes += store.image_bytes_used(tenant_id).unwrap_or(0);
                        if count == 0 {
                            continue;
                        }
                        let mut freed_bytes: i64 = 0;
                        let mut deleted: usize = 0;
                        for hash in &hashes {
                            // **IMG-01.** The file store is content-addressed in ONE
                            // directory while the refcounts are per tenant, so this
                            // tenant's zero-refcount row says nothing about whether the
                            // FILE is still needed: another tenant may reference the same
                            // hash. Deleting it would break their images permanently (their
                            // ref still exists, so `missing_hashes` never asks for a
                            // re-push). Read failure keeps the file on purpose — an orphan
                            // file costs bytes, a wrongly deleted one costs the image.
                            match store.image_hash_still_referenced(hash) {
                                Ok(true) => {
                                    tracing::debug!(
                                        hash,
                                        tenant = %tenant_id,
                                        "image GC: file is still referenced by another tenant — keeping it"
                                    );
                                    continue;
                                }
                                Ok(false) => {}
                                Err(e) => {
                                    warn!(
                                        hash,
                                        error = %e,
                                        "image GC: could not tell whether another tenant needs the file — keeping it"
                                    );
                                    continue;
                                }
                            }
                            if let Some(size) = delete_image_file(hash, &image_dir) {
                                deleted += 1;
                                freed_bytes += size;
                            }
                        }
                        // `deleted`, not `count`: a hash whose file another tenant
                        // still needs is swept from THIS tenant's spine but its file
                        // stays (IMG-01), and the counter exists to say what was
                        // actually reclaimed.
                        total_count += deleted;
                        total_freed_bytes += freed_bytes;
                        // Observability (spec 0046b §3.7): a rising GC counter
                        // confirms the sweep is reclaiming space. The bytes
                        // gauge is aggregate and is set once per cycle, after
                        // this loop.
                        metrics::IMAGE_GC_DELETED_TOTAL.inc_by(deleted as f64);
                        info!(
                            tenant = %tenant_id,
                            swept = count,
                            deleted,
                            "image GC: swept {count} orphaned hashes for tenant {tenant_id}, deleted {deleted} files"
                        );
                    }
                    Err(e) => {
                        error!(tenant = %tenant_id, error = %e, "image GC: gc_images failed");
                    }
                }
            }

            // M4: one process-wide value, no tenant label — the per-tenant
            // figure this used to publish was the leak the metrics auth fix
            // closed.
            metrics::set_image_bytes_gauge(total_used_bytes);

            if total_count > 0 {
                info!(
                    tenants = tenants.len(),
                    total_count, total_freed_bytes, "image GC cycle complete"
                );
            }
            audit_legacy_volume(&image_dir);
        }
    });

    if let Err(e) = result.await {
        error!(error = %e, "image GC: spawn_blocking panicked");
    }
}

/// Execute a single GC cycle against Postgres.
///
/// Mirrors [`run_image_gc_cycle`] statement for statement: same tenant list
/// (across all tenants — the GC is the one reader that is deliberately not
/// tenant-scoped), same 24-hour grace, same IMG-01 file guard, same metrics.
async fn run_image_gc_cycle_pg(pool: &Pool, image_dir: &Path) {
    // M8 residual (2026-12-26): `image_refs` carries the tenant_isolation
    // policy now, so the two cross-tenant reads below are only trustworthy when
    // this role sees the whole table. A non-bypassing role under FORCE RLS
    // would read one tenant — the IMG-01 guard would then answer "nobody needs
    // this file" for a file another tenant still uses, and the tenant list would
    // silently omit rows. Decline the cycle loudly instead of deleting a shared
    // file; there is no data loss, only retained bytes, and the WARN names the
    // fix (a GC role with BYPASSRLS, or FORCE off for this table).
    let client = match pool.get().await {
        Ok(client) => client,
        Err(e) => {
            error!(error = %e, "image GC (Postgres): could not take a connection — skipping this cycle");
            return;
        }
    };
    match kasirmu_api::pg::image_refs_globally_visible(&client).await {
        Ok(true) => {}
        Ok(false) => {
            warn!(
                "image GC (Postgres): the current role cannot see all of image_refs \
                 (RLS is enforced for it) — skipping this cycle to avoid deleting a \
                 file another tenant still references; run the GC as a BYPASSRLS role"
            );
            return;
        }
        Err(e) => {
            error!(error = %e, "image GC (Postgres): could not read the image_refs RLS posture — skipping this cycle");
            return;
        }
    }

    let tenants = match kasirmu_api::pg::image_ref_tenants(pool).await {
        Ok(t) => t,
        Err(e) => {
            error!(error = %e, "image GC (Postgres): failed to query tenants");
            return;
        }
    };

    let mut total_freed_bytes: i64 = 0;
    let mut total_count: usize = 0;
    let mut total_used_bytes: i64 = 0;

    for tenant_id in &tenants {
        let hashes = match kasirmu_api::pg::gc_images(pool, tenant_id, GC_GRACE_SECS).await {
            Ok(h) => h,
            Err(e) => {
                error!(tenant = %tenant_id, error = %e, "image GC (Postgres): gc_images failed");
                continue;
            }
        };
        let count = hashes.len();
        total_used_bytes += kasirmu_api::pg::image_bytes_used(pool, tenant_id)
            .await
            .unwrap_or(0);
        if count == 0 {
            continue;
        }
        let mut freed_bytes: i64 = 0;
        let mut deleted: usize = 0;
        for hash in &hashes {
            // **IMG-01** — the same cross-tenant guard as the SQLite cycle.
            // NOTE `image_hash_still_referenced` is intentionally NOT
            // tenant-scoped: after this tenant's row was deleted it answers
            // "does ANY tenant still reference this hash".
            match kasirmu_api::pg::image_hash_still_referenced(pool, hash).await {
                Ok(true) => {
                    tracing::debug!(
                        hash,
                        tenant = %tenant_id,
                        "image GC (Postgres): file is still referenced by another tenant — keeping it"
                    );
                    continue;
                }
                Ok(false) => {}
                Err(e) => {
                    warn!(
                        hash,
                        error = %e,
                        "image GC (Postgres): could not tell whether another tenant needs the file — keeping it"
                    );
                    continue;
                }
            }
            if let Some(size) = delete_image_file(hash, image_dir) {
                deleted += 1;
                freed_bytes += size;
            }
        }
        total_count += deleted;
        total_freed_bytes += freed_bytes;
        metrics::IMAGE_GC_DELETED_TOTAL.inc_by(deleted as f64);
        info!(
            tenant = %tenant_id,
            swept = count,
            deleted,
            "image GC (Postgres): swept {count} orphaned hashes for tenant {tenant_id}, deleted {deleted} files"
        );
    }

    metrics::set_image_bytes_gauge(total_used_bytes);

    if total_count > 0 {
        info!(
            tenants = tenants.len(),
            total_count, total_freed_bytes, "image GC (Postgres) cycle complete"
        );
    }
    audit_legacy_volume(image_dir);
}

#[cfg(test)]
#[path = "image_gc_tests.rs"]
mod tests;
