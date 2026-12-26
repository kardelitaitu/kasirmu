//! Tests for the image GC daemon (spec 0046b §3.4/§3.7).

use std::io::Write;

use super::{run_image_gc_cycle, run_image_gc_cycle_pg};

/// Helper: seed an image_refs row with a given refcount and age.
fn seed_ref(
    conn: &rusqlite::Connection,
    tenant_id: &str,
    hash: &str,
    refcount: i32,
    age_secs: i64,
) {
    let now = chrono::Utc::now();
    let updated = now - chrono::Duration::seconds(age_secs);
    conn.execute(
        "INSERT INTO image_refs (tenant_id, hash, refcount, bytes, updated_at)
         VALUES (?1, ?2, ?3, 100, ?4)
         ON CONFLICT(tenant_id, hash) DO UPDATE SET refcount = ?3, updated_at = ?4",
        rusqlite::params![
            tenant_id,
            hash,
            refcount,
            updated.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
        ],
    )
    .unwrap();
}

#[test]
fn gc_cleans_orphaned_refs() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = kasirmu_core::Store::new(&conn);

    // Seed a ref that is orphaned (refcount=0, old).
    seed_ref(&conn, "tenant-a", "aaaaaaaaaaaaaaaa", 0, 90000);
    // Seed a ref that is still active (refcount>0).
    seed_ref(&conn, "tenant-a", "bbbbbbbbbbbbbbbb", 1, 100);
    // Seed a ref that is orphaned but too recent (should NOT be swept).
    seed_ref(&conn, "tenant-a", "cccccccccccccccc", 0, 100);

    let hashes = store.gc_images("tenant-a", 86400).unwrap();
    // Only "aaaaaaaaaaaaaaaa" should be GC'd (refcount=0 + old enough).
    assert_eq!(hashes, vec!["aaaaaaaaaaaaaaaa".to_owned()]);
}

#[test]
fn gc_removes_files_when_present() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = kasirmu_core::Store::new(&conn);

    // A `ScratchDir` guard, bound for the whole test: the file is written into
    // this directory, GC'd, and asserted gone afterwards, so the guard has to
    // outlive every use. The old `kasirmu_test_support::scratch_dir` returned a
    // `PathBuf` that is never deleted, which leaked one `oz-gc-*` directory per
    // run; `ScratchDir` removes the directory when it drops.
    let scratch = kasirmu_test_support::ScratchDir::new("oz-gc");
    let tmp = scratch.path().to_path_buf();
    std::fs::create_dir_all(&tmp).unwrap();

    // Write a file that will be GC'd.
    let file_path = tmp.join("aaaaaaaaaaaaaaaa.webp");
    {
        let mut f = std::fs::File::create(&file_path).unwrap();
        f.write_all(b"test data").unwrap();
    }
    assert!(file_path.exists());

    seed_ref(&conn, "tenant-a", "aaaaaaaaaaaaaaaa", 0, 90000);
    let hashes = store.gc_images("tenant-a", 86400).unwrap();
    assert_eq!(hashes, vec!["aaaaaaaaaaaaaaaa".to_owned()]);

    // Simulate the GC file deletion (same logic as run_image_gc_cycle).
    for hash in &hashes {
        let path = tmp.join(format!("{hash}.webp"));
        let _ = std::fs::remove_file(&path);
    }
    assert!(!file_path.exists(), "GC should delete the file");

    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn gc_noop_when_no_orphans() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = kasirmu_core::Store::new(&conn);

    seed_ref(&conn, "tenant-a", "aaaaaaaaaaaaaaaa", 1, 90000);
    seed_ref(&conn, "tenant-a", "bbbbbbbbbbbbbbbb", 2, 100);

    let hashes = store.gc_images("tenant-a", 86400).unwrap();
    assert!(hashes.is_empty(), "active refs should not be GC'd");
}

#[test]
fn gc_respects_grace_period() {
    let conn = kasirmu_core::migrations::fresh_db();
    let store = kasirmu_core::Store::new(&conn);

    // Very recent grace (0 seconds) — should still ignore new orphans.
    seed_ref(&conn, "tenant-a", "aaaaaaaaaaaaaaaa", 0, 1); // 1 second old
    let hashes = store.gc_images("tenant-a", 86400).unwrap();
    assert!(hashes.is_empty(), "new orphans should not be GC'd");

    // Short grace period (0 seconds) — should sweep everything with refcount=0.
    let hashes = store.gc_images("tenant-a", 0).unwrap();
    assert_eq!(hashes, vec!["aaaaaaaaaaaaaaaa".to_owned()]);
}
/// **IMG-01.** One content-addressed file, two tenants' rows. Tenant A retires
/// its last product that used the photo; the sweep must reclaim A's spine row
/// and LEAVE the file, because tenant B is still serving it.
#[tokio::test]
async fn gc_keeps_a_file_another_tenant_still_references() {
    let scratch = kasirmu_test_support::ScratchDir::new("oz-gc-shared");
    let dir = scratch.path().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    let hash = "dddddddddddddddd";
    let file_path = dir.join(format!("{hash}.webp"));
    std::fs::write(&file_path, b"a photo two merchants both use").unwrap();

    let conn = kasirmu_core::migrations::fresh_db();
    seed_ref(&conn, "tenant-a", hash, 0, 90_000);
    seed_ref(&conn, "tenant-b", hash, 1, 90_000);
    let db = std::sync::Arc::new(tokio::sync::Mutex::new(conn));

    run_image_gc_cycle(&db, &dir).await;

    assert!(
        file_path.exists(),
        "the file tenant B still references must survive tenant A's sweep"
    );
    let conn = db.lock().await;
    let a: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM image_refs WHERE tenant_id = 'tenant-a'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let b: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM image_refs WHERE tenant_id = 'tenant-b'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(a, 0, "the swept tenant loses its orphaned row");
    assert_eq!(b, 1, "the other tenant's active ref is untouched");
}

/// The guard must not stop a legitimate reclaim: with no other tenant holding
/// the hash, the sweep still deletes the file (the pre-fix behaviour).
#[tokio::test]
async fn gc_deletes_a_file_no_tenant_references() {
    let scratch = kasirmu_test_support::ScratchDir::new("oz-gc-lone");
    let dir = scratch.path().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    let hash = "eeeeeeeeeeeeeeee";
    let file_path = dir.join(format!("{hash}.webp"));
    std::fs::write(&file_path, b"an orphan nobody wants").unwrap();

    let conn = kasirmu_core::migrations::fresh_db();
    seed_ref(&conn, "tenant-a", hash, 0, 90_000);
    let db = std::sync::Arc::new(tokio::sync::Mutex::new(conn));

    run_image_gc_cycle(&db, &dir).await;

    assert!(
        !file_path.exists(),
        "a hash no tenant references must still be reclaimed"
    );
}

/// A cycle that cannot even list tenants must delete nothing: the tenant
/// query failing (here, the spine table is gone) is a stop, not a sweep of
/// an empty tenant list that happens to leave files alone by luck. The file
/// assertion is what distinguishes "refused to run" from "ran and deleted".
#[tokio::test]
async fn gc_cycle_with_unreadable_spine_deletes_nothing() {
    let scratch = kasirmu_test_support::ScratchDir::new("oz-gc-broken");
    let dir = scratch.path().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    let file_path = dir.join("ffffffffffffffff.webp");
    std::fs::write(&file_path, b"must survive a broken spine").unwrap();

    let conn = kasirmu_core::migrations::fresh_db();
    conn.execute("DROP TABLE image_refs", []).unwrap();
    let db = std::sync::Arc::new(tokio::sync::Mutex::new(conn));

    run_image_gc_cycle(&db, &dir).await;

    assert!(
        file_path.exists(),
        "a cycle that cannot read the spine must not delete files"
    );
}

/// A delete that fails for a reason other than "already gone" keeps the
/// entry and does not abort the cycle: the row is still swept (the spine
/// said orphan), the undeletable path stays for an operator to see, and the
/// cycle returns normally instead of panicking the daemon task.
#[tokio::test]
async fn gc_cycle_survives_an_undeletable_file() {
    let scratch = kasirmu_test_support::ScratchDir::new("oz-gc-undeletable");
    let dir = scratch.path().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    // A directory where the file should be: remove_file refuses it with a
    // non-NotFound error on every supported platform.
    let blocked = dir.join("1111111111111111.webp");
    std::fs::create_dir_all(&blocked).unwrap();

    let conn = kasirmu_core::migrations::fresh_db();
    seed_ref(&conn, "tenant-a", "1111111111111111", 0, 90_000);
    let db = std::sync::Arc::new(tokio::sync::Mutex::new(conn));

    run_image_gc_cycle(&db, &dir).await;

    assert!(
        blocked.exists(),
        "the undeletable path must be left in place"
    );
    let conn = db.lock().await;
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM image_refs", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        rows, 0,
        "the orphaned row is swept even when the file is not"
    );
}

// ── Postgres cycle ───────────────────────────────────────────────────
//
// The SQLite cycle above is only half the daemon: a PG deployment runs
// `run_image_gc_cycle_pg`, which had no executed coverage at all — the
// IMG-01 cross-tenant guard, the grace period and the file deletion were
// proven only against SQLite, so a PG-only divergence (tenant listing,
// cutoff comparison, still-referenced read) would ship silently. One
// combined test, because the cycle deliberately sweeps EVERY tenant in
// the database: two such tests in parallel would sweep each other's
// fixtures. Follows the crate's established skip pattern: ignored
// without the `pg-tests` feature, loud failure with it when the
// resource is unreachable.

/// Env var naming the Postgres test database (see the skip pattern above).
const OZ_TEST_PG_URL_ENV: &str = "OZ_TEST_PG_URL";

async fn pg_pool() -> Option<deadpool_postgres::Pool> {
    let url = std::env::var(OZ_TEST_PG_URL_ENV)
        .unwrap_or_else(|_| "postgres://postgres:postgres@localhost:15432/postgres".into());
    match crate::db::DbPool::connect_postgres(&url, false, 4, true).await {
        Ok(crate::db::DbPool::Postgres(p)) => Some(p),
        Ok(crate::db::DbPool::Sqlite(_)) => {
            eprintln!("PG integration test skipped: OZ_TEST_PG_URL is not a Postgres URL");
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but OZ_TEST_PG_URL is not a Postgres URL");
            #[cfg(not(feature = "pg-tests"))]
            None
        }
        Err(e) => {
            eprintln!("PG integration test skipped: {e}");
            #[cfg(feature = "pg-tests")]
            panic!("PG test enabled but the resource is unreachable - see the skip message above");
            #[cfg(not(feature = "pg-tests"))]
            None
        }
    }
}

async fn seed_ref_pg(
    pool: &deadpool_postgres::Pool,
    tenant_id: &str,
    hash: &str,
    refcount: i64,
    updated_at: &str,
) {
    let client = pool.get().await.unwrap();
    client
        .execute(
            "INSERT INTO image_refs (tenant_id, hash, refcount, bytes, updated_at)
             VALUES ($1, $2, $3, 100, $4)
             ON CONFLICT (tenant_id, hash) DO UPDATE
             SET refcount = $3, updated_at = $4",
            &[&tenant_id, &hash, &refcount, &updated_at],
        )
        .await
        .unwrap();
}

async fn ref_rows_pg(pool: &deadpool_postgres::Pool, tenant_id: &str, hash: &str) -> i64 {
    let client = pool.get().await.unwrap();
    client
        .query_one(
            "SELECT COUNT(*)::BIGINT FROM image_refs WHERE tenant_id = $1 AND hash = $2",
            &[&tenant_id, &hash],
        )
        .await
        .unwrap()
        .get(0)
}

#[cfg_attr(not(feature = "pg-tests"), ignore)]
#[tokio::test]
async fn pg_gc_cycle_keeps_shared_files_and_reclaims_lone_orphans() {
    let Some(pool) = pg_pool().await else { return };
    let pid = std::process::id();
    let tenant_a = format!("tenant-gc-a-{pid}");
    let tenant_b = format!("tenant-gc-b-{pid}");
    let shared = format!("gcshared{pid}");
    let lone = format!("gclone{pid}");
    let recent = format!("gcrecent{pid}");
    let active = format!("gcactive{pid}");
    let missing = format!("gcmissing{pid}");
    let old = "2000-01-01T00:00:00.000Z";
    let now = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);

    let scratch = kasirmu_test_support::ScratchDir::new("oz-gc-pg");
    let dir = scratch.path().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    for hash in [&shared, &lone, &recent, &active] {
        std::fs::write(dir.join(format!("{hash}.webp")), b"image bytes").unwrap();
    }
    // `missing` deliberately has no file: an already-gone file is not an
    // error and must not stop the sweep.

    // IMG-01: A retired the shared photo long ago, B still serves it.
    seed_ref_pg(&pool, &tenant_a, &shared, 0, old).await;
    seed_ref_pg(&pool, &tenant_b, &shared, 1, old).await;
    // Lone orphan past grace: reclaim row and file.
    seed_ref_pg(&pool, &tenant_a, &lone, 0, old).await;
    // Orphan inside the grace period: keep row and file.
    seed_ref_pg(&pool, &tenant_a, &recent, 0, &now).await;
    // Active ref however old: keep row and file.
    seed_ref_pg(&pool, &tenant_a, &active, 2, old).await;
    // Orphan whose file is already gone: sweep the row, no failure.
    seed_ref_pg(&pool, &tenant_a, &missing, 0, old).await;

    run_image_gc_cycle_pg(&pool, &dir).await;

    assert!(
        dir.join(format!("{shared}.webp")).exists(),
        "IMG-01 (PG): the file tenant B still references must survive tenant A's sweep"
    );
    assert_eq!(ref_rows_pg(&pool, &tenant_a, &shared).await, 0);
    assert_eq!(ref_rows_pg(&pool, &tenant_b, &shared).await, 1);

    assert!(
        !dir.join(format!("{lone}.webp")).exists(),
        "a lone orphan past grace must be reclaimed on PG too"
    );
    assert_eq!(ref_rows_pg(&pool, &tenant_a, &lone).await, 0);

    assert!(dir.join(format!("{recent}.webp")).exists());
    assert_eq!(ref_rows_pg(&pool, &tenant_a, &recent).await, 1);

    assert!(dir.join(format!("{active}.webp")).exists());
    assert_eq!(ref_rows_pg(&pool, &tenant_a, &active).await, 1);

    assert_eq!(
        ref_rows_pg(&pool, &tenant_a, &missing).await,
        0,
        "an orphan with no file left is swept without failing the cycle"
    );
}
